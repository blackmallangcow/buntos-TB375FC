// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! buntd-setup: 처음 켤 때 계정을 만드는 시스템 서비스. 시스템 버스의 org.buntos.Setup1을 내고
//! 버스 활성화로 뜨며, 잠시 쓰이지 않으면 끝난다. 정규 계정이 하나도 없을 때만 계정을 만든다.
//! root와 로그인 화면 사용자(_greetd)만 부를 수 있다 (D-Bus 정책과 여기서 한 번 더 본다).
//!
//! 바뀐 곳(2026-12-12, 설치기·복구 설계안 6.6절): 처음 켜기의 앞 단계를 받는다. 계정이 생기기 전이라 로그인 화면
//! 사용자에게 polkit 권한을 넓히지 않고, 정규 계정이 하나도 없을 때만 이 서비스가 root로 대신한다.
//! - SetLanguage: 시스템 언어(/etc/locale.conf, /etc/default/locale). 로그인 화면과 새 계정의 세션 언어가 된다
//! - SetTimezone: 시간대(timedatectl)
//! - JoinWifi: NetworkManager 시스템 연결로 Wi-Fi에 잇는다(새 계정도 쓴다). 실패하면 만든 연결을 지운다
//! - CreateFirstAccount: CreateAccount에 입력 소스를 더 받고, 새 홈에 세션 언어·입력 소스·얼굴 등록 표시를 남긴다
//!
//! `--credential`: 시험·개발용 계정을 systemd 자격 증명 buntos.account에서 같은 규칙으로 만든다
//! (buntos-account.service가 greetd보다 먼저 실행한다. 형식은 account::parse_credential)

use std::{
    collections::HashMap,
    fs,
    future::Future,
    io::Write,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bunt_greeter::{
    account::{self, Invalid, NewAccount},
    setup::{self, HomeFiles, Security},
};
use zbus::{
    fdo, interface,
    message::Header,
    names::{BusName, InterfaceName},
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

/// 이만큼 아무도 부르지 않으면 끝난다. 다음 호출이 다시 띄운다
const IDLE_EXIT: Duration = Duration::from_secs(120);
/// 계정을 만든 뒤에는 답을 보낼 틈만 두고 끝난다 (더 만들 일이 없다)
const DONE_EXIT: Duration = Duration::from_secs(3);
/// 계정 만들기는 한 번에 하나다 (자격 증명과 D-Bus 요청이 겹칠 때)
const LOCK_PATH: &str = "/run/buntd-setup.lock";
/// 새 계정이 드는 그룹: 관리자(sudo. Debian polkit도 이 그룹을 관리자로 본다), 화면·GPU·입력 장치
const GROUPS: [&str; 4] = ["sudo", "video", "render", "input"];
const SHELL: &str = "/bin/bash";
const CREDENTIAL: &str = "buntos.account";

/// Wi-Fi 연결을 기다리는 최대 시간. 로그인 화면에는 비밀 에이전트가 없어 암호가 틀리면 NetworkManager가
/// 곧바로 포기한다. 이 시간은 DHCP가 늦을 때를 위한 것이다
const WIFI_TIMEOUT: Duration = Duration::from_secs(90);
const WIFI_POLL: Duration = Duration::from_millis(300);
const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const NM_ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const NM_ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const NM_CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";
/// NMDeviceType의 Wi-Fi
const NM_DEVICE_WIFI: u32 = 2;
/// NMActiveConnectionState
const NM_ACTIVE_ACTIVATED: u32 = 2;
const NM_ACTIVE_DEACTIVATED: u32 = 4;

/// D-Bus 오류. 이름은 org.buntos.Setup1.Error.<변형 이름>이다 (setup::ERROR_PREFIX,
/// account::Invalid::error_name과 같다)
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.buntos.Setup1.Error")]
enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    InvalidFullName(String),
    InvalidAccountName(String),
    AccountNameTaken(String),
    PasswordTooShort(String),
    InvalidPassword(String),
    AccountExists(String),
    AccessDenied(String),
    Failed(String),
    /// 목록에 없는 언어, 꼴이 맞지 않는 시간대·경로·암호 (setup::ERROR_INVALID_ARGUMENT)
    InvalidArgument(String),
    /// 802.1X Wi-Fi (setup::ERROR_UNSUPPORTED)
    Unsupported(String),
    /// Wi-Fi에 잇지 못했다. 만든 연결은 지웠다 (setup::ERROR_WIFI_FAILED)
    WifiFailed(String),
}

impl From<Invalid> for Error {
    fn from(invalid: Invalid) -> Self {
        let message = invalid.to_string();
        match invalid {
            Invalid::FullName => Self::InvalidFullName(message),
            Invalid::AccountName => Self::InvalidAccountName(message),
            Invalid::AccountNameTaken => Self::AccountNameTaken(message),
            Invalid::PasswordTooShort => Self::PasswordTooShort(message),
            Invalid::Password => Self::InvalidPassword(message),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::Failed(err.to_string())
    }
}

impl From<fdo::Error> for Error {
    fn from(err: fdo::Error) -> Self {
        Self::ZBus(err.into())
    }
}

impl From<zbus::zvariant::Error> for Error {
    fn from(err: zbus::zvariant::Error) -> Self {
        Self::Failed(err.to_string())
    }
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => serve(),
        Some("--credential") => from_credential(),
        Some(other) => {
            eprintln!("buntd-setup: unknown argument {other}");
            ExitCode::from(2)
        }
    }
}

#[derive(Default)]
struct Activity {
    last: Option<Instant>,
    busy: u32,
    created: bool,
}

struct Setup {
    activity: Arc<Mutex<Activity>>,
}

#[interface(name = "org.buntos.Setup1")]
impl Setup {
    /// 정규 계정이 없을 때 관리자 계정을 만들고 uid를 돌려준다
    async fn create_account(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        full_name: &str,
        account_name: &str,
        password: &str,
    ) -> Result<u32, Error> {
        let result = self
            .guarded(async {
                // 바뀐 곳(2026-12-12): 부른 쪽 확인을 check_caller로 옮겼다(새 메서드들과 같이 쓴다)
                check_caller(&header, connection, "CreateAccount").await?;
                create(&NewAccount {
                    account_name: account_name.to_owned(),
                    full_name: full_name.to_owned(),
                    password: password.to_owned(),
                })
            })
            .await;
        self.update(|activity| activity.created |= result.is_ok());
        result
    }

    /// 처음 켜기의 마지막 단계: 관리자 계정을 만들고, 새 홈에 앞 단계의 결과(세션 언어, 입력 소스)와 로그인 뒤
    /// 얼굴 등록 카드를 띄우라는 표시를 남긴다. `input_sources`는 fcitx5 입력기 이름이고 ABC(keyboard-us)가 맨
    /// 앞이어야 한다. 홈 파일을 쓰지 못해도 계정은 남긴다(로그만 남긴다)
    async fn create_first_account(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        full_name: &str,
        account_name: &str,
        password: &str,
        input_sources: Vec<String>,
    ) -> Result<u32, Error> {
        let result = self
            .guarded(async {
                check_caller(&header, connection, "CreateFirstAccount").await?;
                let sources = setup::parse_input_sources(&input_sources).ok_or_else(|| {
                    Error::InvalidArgument(format!("unknown input sources {input_sources:?}"))
                })?;
                let uid = create(&NewAccount {
                    account_name: account_name.to_owned(),
                    full_name: full_name.to_owned(),
                    password: password.to_owned(),
                })?;
                let files = HomeFiles {
                    // 시스템 언어는 SetLanguage가 정했다. 목록에 없는 값(C.UTF-8 등)이면 세션 기본을 따른다
                    lang: setup::system_lang().filter(|lang| supported_locale(lang)),
                    fcitx_profile: setup::fcitx_profile(&sources),
                    face: true,
                };
                if let Err(err) = write_first_run_files(account_name, uid, &files) {
                    eprintln!(
                        "buntd-setup: could not write the first-run files of {account_name}: {err}"
                    );
                }
                Ok(uid)
            })
            .await;
        self.update(|activity| activity.created |= result.is_ok());
        result
    }

    /// 시스템 언어를 바꾼다. `locale`은 bunt_i18n::LANGUAGES의 로캘이어야 한다
    async fn set_language(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        locale: &str,
    ) -> Result<(), Error> {
        self.guarded(async {
            check_caller(&header, connection, "SetLanguage").await?;
            first_run_open()?;
            if !supported_locale(locale) {
                return Err(Error::InvalidArgument(format!(
                    "unsupported locale {locale:?}"
                )));
            }
            // 바뀐 곳(2026-12-12 맥 VM 시험): localectl 대신 로캘 파일을 직접 쓴다. Debian이 localed의 SetLocale을
            // root에게도 막아 언어 단계가 늘 Access denied였다 (setup::write_system_locale)
            setup::write_system_locale(Path::new("/etc"), locale).map_err(|err| {
                eprintln!("buntd-setup: could not set the system locale: {err}");
                Error::Failed(format!("could not set the system locale: {err}"))
            })
        })
        .await
    }

    /// 시간대를 바꾼다 (Asia/Seoul 꼴, 시간대 데이터베이스에 있는 것만)
    async fn set_timezone(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        zone: &str,
    ) -> Result<(), Error> {
        self.guarded(async {
            check_caller(&header, connection, "SetTimezone").await?;
            first_run_open()?;
            if !setup::timezone_exists(Path::new(setup::ZONEINFO), zone) {
                return Err(Error::InvalidArgument(format!(
                    "unknown time zone {zone:?}"
                )));
            }
            run(
                Command::new("timedatectl").args(["set-timezone", zone]),
                None,
            )
        })
        .await
    }

    /// Wi-Fi 장치(`device`)로 액세스 포인트(`access_point`)에 시스템 연결을 만들어 잇고, 이어질 때까지 기다린다.
    /// 보안 방식은 부른 쪽이 아니라 액세스 포인트의 값으로 정한다. 잇지 못하면 만든 연결을 지우고 WifiFailed다
    async fn join_wifi(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        device: ObjectPath<'_>,
        access_point: ObjectPath<'_>,
        password: &str,
    ) -> Result<(), Error> {
        self.guarded(async {
            check_caller(&header, connection, "JoinWifi").await?;
            first_run_open()?;
            join_wifi(connection, &device, &access_point, password).await
        })
        .await
    }
}

impl Setup {
    fn update(&self, f: impl FnOnce(&mut Activity)) {
        let mut activity = self.activity.lock().unwrap();
        f(&mut activity);
        activity.last = Some(Instant::now());
    }

    /// 일하는 동안 끝나지 않게 센다
    async fn guarded<T>(&self, work: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
        self.update(|activity| activity.busy += 1);
        let result = work.await;
        self.update(|activity| activity.busy -= 1);
        result
    }
}

/// 부른 쪽이 root나 로그인 화면 사용자인지 본다
async fn check_caller(
    header: &Header<'_>,
    connection: &zbus::Connection,
    method: &str,
) -> Result<(), Error> {
    let sender = header
        .sender()
        .ok_or_else(|| Error::AccessDenied("no sender".into()))?;
    let caller = fdo::DBusProxy::new(connection)
        .await?
        .get_connection_unix_user(BusName::from(sender.to_owned()))
        .await?;
    if !caller_allowed(caller) {
        eprintln!("buntd-setup: refused {method} from uid {caller}");
        return Err(Error::AccessDenied(
            "only root and the login window may set up the first account".into(),
        ));
    }
    Ok(())
}

/// 처음 켜기 중인지: 정규 계정이 하나도 없다. 계정이 생긴 뒤에는 앞 단계를 받지 않는다
fn first_run_open() -> Result<(), Error> {
    let passwd = fs::read_to_string(account::PASSWD)?;
    if account::regular_users(&passwd).is_empty() {
        Ok(())
    } else {
        Err(Error::AccountExists(
            "a regular account already exists".into(),
        ))
    }
}

fn supported_locale(locale: &str) -> bool {
    bunt_i18n::LANGUAGES
        .iter()
        .any(|language| language.locale == locale)
}

/// 새 계정의 홈에 처음 켜기의 결과를 쓴다. 홈은 /etc/passwd의 것이고 그 계정의 것이어야 한다
fn write_first_run_files(account_name: &str, uid: u32, files: &HomeFiles) -> std::io::Result<()> {
    let passwd = fs::read_to_string(account::PASSWD)?;
    let user = account::parse_passwd(&passwd)
        .into_iter()
        .find(|user| user.name == account_name && user.uid == uid)
        .ok_or_else(|| std::io::Error::other("the new account is missing from /etc/passwd"))?;
    let home = PathBuf::from(&user.home);
    if fs::symlink_metadata(&home)?.uid() != uid {
        return Err(std::io::Error::other(format!(
            "{} does not belong to uid {uid}",
            home.display()
        )));
    }
    setup::write_home_files(&home, files)
}

/// NetworkManager 객체의 속성 하나
async fn nm_property(
    connection: &zbus::Connection,
    path: &ObjectPath<'_>,
    interface: &'static str,
    name: &str,
) -> Result<OwnedValue, Error> {
    let properties = fdo::PropertiesProxy::builder(connection)
        .destination(NM)?
        .path(path.clone())?
        .build()
        .await?;
    Ok(properties
        .get(InterfaceName::from_static_str_unchecked(interface), name)
        .await?)
}

async fn nm_u32(
    connection: &zbus::Connection,
    path: &ObjectPath<'_>,
    interface: &'static str,
    name: &str,
) -> Result<u32, Error> {
    Ok(u32::try_from(
        nm_property(connection, path, interface, name).await?,
    )?)
}

/// NetworkManager의 AddAndActivateConnection에 넘기는 보안 설정 (a{sa{sv}}). SSID는 액세스 포인트에서 채운다.
/// settings/src/network_manager.rs의 security_settings와 같은 값이다
fn wifi_settings(
    security: Security,
    password: &str,
) -> HashMap<&'static str, HashMap<&'static str, Value<'_>>> {
    let mut settings = HashMap::new();
    let Some(key_mgmt) = security.key_mgmt() else {
        return settings;
    };
    let mut section = HashMap::new();
    section.insert("key-mgmt", Value::from(key_mgmt));
    if security == Security::Wep {
        section.insert("wep-key0", Value::from(password));
        section.insert(
            "wep-key-type",
            Value::from(Security::wep_key_type(password)),
        );
    } else {
        section.insert("psk", Value::from(password));
    }
    settings.insert("802-11-wireless-security", section);
    settings
}

async fn join_wifi(
    connection: &zbus::Connection,
    device: &ObjectPath<'_>,
    access_point: &ObjectPath<'_>,
    password: &str,
) -> Result<(), Error> {
    if !setup::is_nm_path(device.as_str(), "Devices")
        || !setup::is_nm_path(access_point.as_str(), "AccessPoint")
    {
        return Err(Error::InvalidArgument(
            "not a NetworkManager device and access point".into(),
        ));
    }
    if nm_u32(connection, device, NM_DEVICE, "DeviceType").await? != NM_DEVICE_WIFI {
        return Err(Error::InvalidArgument("not a Wi-Fi device".into()));
    }
    let security = Security::from_flags(
        nm_u32(connection, access_point, NM_ACCESS_POINT, "Flags").await?,
        nm_u32(connection, access_point, NM_ACCESS_POINT, "WpaFlags").await?,
        nm_u32(connection, access_point, NM_ACCESS_POINT, "RsnFlags").await?,
    );
    if security == Security::Enterprise {
        return Err(Error::Unsupported(
            "802.1X networks are not supported".into(),
        ));
    }
    if !setup::check_wifi_password(security, password) {
        return Err(Error::InvalidArgument(
            "the password does not fit the network's security".into(),
        ));
    }
    // root가 부르므로 permissions가 빈 시스템 연결이 되고, 암호도 시스템에 둔다(새 계정이 로그인해도 이어진다)
    let reply = connection
        .call_method(
            Some(NM),
            NM_PATH,
            Some(NM),
            "AddAndActivateConnection",
            &(wifi_settings(security, password), device, access_point),
        )
        .await?;
    let (saved, active): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize()?;
    let deadline = Instant::now() + WIFI_TIMEOUT;
    let outcome = loop {
        // 실패한 활성 연결은 곧바로 사라진다(속성을 읽지 못한다)
        let state = nm_u32(connection, &active, NM_ACTIVE, "State").await.ok();
        match state {
            Some(NM_ACTIVE_ACTIVATED) => break Ok(()),
            Some(NM_ACTIVE_DEACTIVATED) | None => break Err("the connection was deactivated"),
            Some(_) if Instant::now() >= deadline => break Err("timed out"),
            Some(_) => async_io::Timer::after(WIFI_POLL).await,
        };
    };
    match outcome {
        Ok(()) => {
            eprintln!("buntd-setup: joined Wi-Fi ({security:?})");
            Ok(())
        }
        Err(reason) => {
            // 틀린 암호가 든 연결을 남기지 않는다. 지우면 아직 잇는 중인 연결도 끊긴다
            if let Err(err) = connection
                .call_method(Some(NM), saved.as_str(), Some(NM_CONNECTION), "Delete", &())
                .await
            {
                eprintln!("buntd-setup: could not delete the failed Wi-Fi connection: {err}");
            }
            eprintln!("buntd-setup: could not join Wi-Fi ({security:?}): {reason}");
            Err(Error::WifiFailed(reason.into()))
        }
    }
}

/// root와 로그인 화면 사용자만 처음 계정을 만들 수 있다
fn caller_allowed(uid: u32) -> bool {
    if uid == 0 {
        return true;
    }
    let passwd = fs::read_to_string(account::PASSWD).unwrap_or_default();
    account::parse_passwd(&passwd)
        .iter()
        .any(|user| user.name == setup::GREETER_USER && user.uid == uid)
}

fn serve() -> ExitCode {
    let activity = Arc::new(Mutex::new(Activity {
        last: Some(Instant::now()),
        ..Activity::default()
    }));
    let service = Setup {
        activity: activity.clone(),
    };
    let connection = zbus::blocking::connection::Builder::system()
        .and_then(|builder| builder.name(setup::BUS_NAME))
        .and_then(|builder| builder.serve_at(setup::OBJECT_PATH, service))
        .and_then(|builder| builder.build());
    let _connection = match connection {
        Ok(connection) => connection,
        Err(err) => {
            eprintln!("buntd-setup: failed to provide {}: {err}", setup::BUS_NAME);
            return ExitCode::FAILURE;
        }
    };
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let activity = activity.lock().unwrap();
        let idle = activity.last.map_or(Duration::ZERO, |last| last.elapsed());
        if activity.busy == 0 && (idle >= IDLE_EXIT || (activity.created && idle >= DONE_EXIT)) {
            return ExitCode::SUCCESS;
        }
    }
}

fn from_credential() -> ExitCode {
    let Some(directory) = std::env::var_os("CREDENTIALS_DIRECTORY") else {
        eprintln!(
            "buntd-setup: CREDENTIALS_DIRECTORY is not set (run from buntos-account.service)"
        );
        return ExitCode::FAILURE;
    };
    let path = PathBuf::from(directory).join(CREDENTIAL);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("buntd-setup: {}: {err}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let new = match account::parse_credential(&text) {
        Ok(new) => new,
        Err(invalid) => {
            eprintln!("buntd-setup: {CREDENTIAL}: {invalid}");
            return ExitCode::FAILURE;
        }
    };
    match create(&new) {
        Ok(uid) => {
            eprintln!(
                "buntd-setup: created the account {} (uid {uid}) from the {CREDENTIAL} credential",
                new.account_name
            );
            ExitCode::SUCCESS
        }
        Err(Error::AccountExists(_)) => {
            eprintln!("buntd-setup: a regular account already exists; {CREDENTIAL} is ignored");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("buntd-setup: failed to create the account from {CREDENTIAL}: {err:?}");
            ExitCode::FAILURE
        }
    }
}

/// 계정을 만든다: useradd(홈 폴더, 같은 이름의 그룹, 관리자·장치 그룹, 별칭), chpasswd(암호).
/// AccountsService는 별칭(GECOS)과 계정을 /etc/passwd에서 스스로 읽는다
fn create(new: &NewAccount) -> Result<u32, Error> {
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(LOCK_PATH)?;
    lock.lock()?;

    let passwd = fs::read_to_string(account::PASSWD)?;
    if !account::regular_users(&passwd).is_empty() {
        return Err(Error::AccountExists(
            "a regular account already exists".into(),
        ));
    }
    let full_name = account::check_full_name(&new.full_name)?;
    account::check_account_name(&new.account_name)?;
    account::check_password(&new.password)?;
    let group = fs::read_to_string(account::GROUP)?;
    if account::is_name_taken(&new.account_name, &passwd, &group) {
        return Err(Invalid::AccountNameTaken.into());
    }
    let groups: Vec<&str> = GROUPS
        .into_iter()
        .filter(|name| account::group_exists(name, &group))
        .collect();

    run(
        Command::new("useradd").args([
            "--create-home",
            "--user-group",
            "--shell",
            SHELL,
            "--comment",
            &full_name,
            "--groups",
            &groups.join(","),
            "--",
            &new.account_name,
        ]),
        None,
    )?;
    let input = format!("{}:{}\n", new.account_name, new.password);
    if let Err(err) = run(&mut Command::new("chpasswd"), Some(&input)) {
        // 암호 없는 계정을 남기지 않는다
        let _ = run(
            Command::new("userdel").args(["--remove", "--", &new.account_name]),
            None,
        );
        return Err(err);
    }

    let passwd = fs::read_to_string(account::PASSWD)?;
    let uid = account::parse_passwd(&passwd)
        .into_iter()
        .find(|user| user.name == new.account_name)
        .map(|user| user.uid)
        .ok_or_else(|| Error::Failed("the new account is missing from /etc/passwd".into()))?;
    eprintln!(
        "buntd-setup: created {} (uid {uid}, groups {})",
        new.account_name,
        groups.join(",")
    );
    Ok(uid)
}

/// 계정 도구를 깨끗한 환경에서 실행한다. 입력(암호)은 표준 입력으로만 넘기고 로그에 남기지 않는다
fn run(command: &mut Command, input: Option<&str>) -> Result<(), Error> {
    let program = command.get_program().to_string_lossy().into_owned();
    command
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|err| Error::Failed(format!("{program}: {err}")))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(input.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(Error::Failed(format!(
            "{program}: {}: {}",
            output.status,
            stderr.trim()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text<'a>(section: &'a HashMap<&str, Value<'_>>, key: &str) -> Option<&'a str> {
        match section.get(key)? {
            Value::Str(value) => Some(value.as_str()),
            _ => None,
        }
    }

    #[test]
    fn wifi_settings_follow_the_access_point_security() {
        assert!(wifi_settings(Security::Open, "").is_empty());
        assert!(wifi_settings(Security::Enterprise, "x").is_empty());

        let personal = wifi_settings(Security::Personal, "password1");
        let section = &personal["802-11-wireless-security"];
        assert_eq!(text(section, "key-mgmt"), Some("wpa-psk"));
        assert_eq!(text(section, "psk"), Some("password1"));

        let wpa3 = wifi_settings(Security::Wpa3, "password1");
        assert_eq!(
            text(&wpa3["802-11-wireless-security"], "key-mgmt"),
            Some("sae")
        );

        // WEP: 5·10·13·26자는 키(1), 그 밖은 암호 문구(2). 암호는 psk가 아니라 wep-key0에 든다
        for (password, key_type) in [
            ("abcdefghijklm", 1u32),
            ("my passphrase", 1),
            ("passphrase!", 2),
        ] {
            let wep = wifi_settings(Security::Wep, password);
            let section = &wep["802-11-wireless-security"];
            assert_eq!(text(section, "key-mgmt"), Some("none"));
            assert_eq!(text(section, "wep-key0"), Some(password));
            assert!(!section.contains_key("psk"));
            assert_eq!(section.get("wep-key-type"), Some(&Value::U32(key_type)));
        }
    }

    #[test]
    fn only_listed_locales_are_accepted() {
        assert!(supported_locale("ko_KR.UTF-8"));
        assert!(supported_locale("zh_CN.UTF-8"));
        assert!(!supported_locale("C.UTF-8"));
        assert!(!supported_locale("ko_KR.UTF-8 extra"));
        assert!(!supported_locale(""));
    }
}
