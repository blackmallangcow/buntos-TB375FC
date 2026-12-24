// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! PackageKit(org.freedesktop.PackageKit, 시스템 버스)로 패키지를 설치하고 지우고 업데이트한다. 앱 스토어(GNOME
//! Software)와 같은 서비스를 쓴다. 권한은 PackageKit이 polkit으로 묻는다: 설치와 제거는 관리자 인증 창(bunt-shell)이
//! 뜨고, 목록 갱신과 미리 해 보기(SIMULATE), 이미 깔린 패키지의 업데이트(system-update)는 묻지 않는다.
//!
//! 일 하나가 트랜잭션 하나다: CreateTransaction으로 객체를 받아 신호를 듣고, 메서드 하나를 부르고, Finished를
//! 기다린다. 부른 쪽이 버스를 떠나도 시작한 일은 끝까지 돈다. 수는 pk-enum.h(packagekit 1.3~1.4)와 같다.
//!
//! 바뀐 곳(2026-12-23): 패키지 매니저(packages)에만 있던 것을 시스템 설정의 소프트웨어 업데이트와 셸의 업데이트
//! 확인이 함께 쓰게 떼어 냈다. 업데이트를 가르는 일은 updates.rs에 있다

pub mod updates;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gio::{glib, prelude::*};

const NAME: &str = "org.freedesktop.PackageKit";
const PATH: &str = "/org/freedesktop/PackageKit";
const MANAGER: &str = "org.freedesktop.PackageKit";
const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// PkBitfield: 1 << PK_TRANSACTION_FLAG_ENUM_*. ONLY_TRUSTED는 서명을 확인한 저장소의 패키지만 받는다
pub const FLAG_ONLY_TRUSTED: u64 = 1 << 1;
pub const FLAG_SIMULATE: u64 = 1 << 2;
pub const FLAG_ALLOW_REINSTALL: u64 = 1 << 4;
pub const FLAG_ALLOW_DOWNGRADE: u64 = 1 << 6;
/// PkBitfield: 1 << PK_FILTER_ENUM_*
const FILTER_NONE: u64 = 1 << 1;
const FILTER_INSTALLED: u64 = 1 << 2;

/// PK_ROLE_ENUM_*: 트랜잭션이 하는 일
const ROLE_INSTALL_PACKAGES: u32 = 11;
const ROLE_REFRESH_CACHE: u32 = 13;
const ROLE_UPDATE_PACKAGES: u32 = 22;

/// PK_EXIT_ENUM_SUCCESS
const EXIT_SUCCESS: u32 = 1;
/// PK_EXIT_ENUM_CANCELLED
const EXIT_CANCELLED: u32 = 3;
/// PK_EXIT_ENUM_NEED_UNTRUSTED: 서명한 저장소에 없는 패키지를 믿을지 물어야 한다
const EXIT_NEED_UNTRUSTED: u32 = 8;

/// PK_ERROR_ENUM_*. 사람에게 까닭을 알릴 수 있는 것만 적는다
pub mod error {
    pub const NO_NETWORK: u32 = 2;
    pub const PACKAGE_DOWNLOAD_FAILED: u32 = 10;
    pub const DEP_RESOLUTION_FAILED: u32 = 13;
    pub const TRANSACTION_CANCELLED: u32 = 17;
    pub const CANNOT_REMOVE_SYSTEM_PACKAGE: u32 = 20;
    pub const CANNOT_GET_LOCK: u32 = 26;
    pub const FILE_CONFLICTS: u32 = 35;
    pub const PACKAGE_CONFLICTS: u32 = 36;
    pub const REPO_NOT_AVAILABLE: u32 = 37;
    pub const INVALID_PACKAGE_FILE: u32 = 38;
    pub const PACKAGE_CORRUPT: u32 = 40;
    pub const ALL_PACKAGES_ALREADY_INSTALLED: u32 = 41;
    pub const NO_MORE_MIRRORS_TO_TRY: u32 = 43;
    pub const INCOMPATIBLE_ARCHITECTURE: u32 = 45;
    pub const NO_SPACE_ON_DEVICE: u32 = 46;
    pub const NOT_AUTHORIZED: u32 = 48;
    pub const CANNOT_FETCH_SOURCES: u32 = 64;
}

/// PK_INFO_ENUM_*: 미리 해 보기에서 패키지마다 오는 할 일과, 업데이트 목록의 갈래
pub mod info {
    pub const INSTALLED: u32 = 1;
    pub const AVAILABLE: u32 = 2;
    pub const LOW: u32 = 3;
    pub const ENHANCEMENT: u32 = 4;
    pub const NORMAL: u32 = 5;
    pub const BUGFIX: u32 = 6;
    pub const IMPORTANT: u32 = 7;
    pub const SECURITY: u32 = 8;
    pub const BLOCKED: u32 = 9;
    pub const UPDATING: u32 = 11;
    pub const INSTALLING: u32 = 12;
    pub const REMOVING: u32 = 13;
    pub const OBSOLETING: u32 = 15;
    pub const REINSTALLING: u32 = 19;
    pub const DOWNGRADING: u32 = 20;
    pub const CRITICAL: u32 = 26;
    pub const INSTALL: u32 = 27;
    pub const REMOVE: u32 = 28;
    pub const OBSOLETE: u32 = 29;
    pub const DOWNGRADE: u32 = 30;
}

/// PK_STATUS_ENUM_*: 진행 상황의 단계
pub mod status {
    pub const WAIT: u32 = 1;
    pub const SETUP: u32 = 2;
    pub const QUERY: u32 = 4;
    pub const REMOVE: u32 = 6;
    pub const REFRESH_CACHE: u32 = 7;
    pub const DOWNLOAD: u32 = 8;
    pub const INSTALL: u32 = 9;
    pub const UPDATE: u32 = 10;
    pub const CLEANUP: u32 = 11;
    pub const DEP_RESOLVE: u32 = 13;
    pub const SIG_CHECK: u32 = 14;
    pub const COMMIT: u32 = 16;
    pub const DOWNLOAD_REPOSITORY: u32 = 20;
    pub const DOWNLOAD_PACKAGELIST: u32 = 21;
    pub const LOADING_CACHE: u32 = 27;
    pub const WAITING_FOR_LOCK: u32 = 30;
    pub const WAITING_FOR_AUTH: u32 = 31;
}

/// 일이 실패한 까닭
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// PK_ERROR_ENUM_*. 서비스에 닿지 못했으면 None
    pub code: Option<u32>,
    pub details: String,
}

impl Failure {
    fn other(details: impl Into<String>) -> Self {
        Self {
            code: None,
            details: details.into(),
        }
    }

    /// 사람이 인증 창을 닫았거나 일을 취소했다. 실패로 알리지 않는다
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self.code,
            Some(error::NOT_AUTHORIZED | error::TRANSACTION_CANCELLED)
        )
    }
}

/// 미리 해 보기나 설치에서 패키지 하나에 온 알림
#[derive(Debug, Clone, PartialEq)]
pub struct PackageLine {
    pub info: u32,
    /// name;version;arch;data
    pub id: String,
    pub summary: String,
}

impl PackageLine {
    pub fn name(&self) -> &str {
        package_name(&self.id)
    }

    pub fn version(&self) -> &str {
        self.id.split(';').nth(1).unwrap_or_default()
    }
}

/// 패키지 ID(name;version;arch;data)에서 이름
pub fn package_name(id: &str) -> &str {
    id.split(';').next().unwrap_or(id)
}

/// 진행 상황 (Percentage의 101은 모른다는 뜻이다)
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub status: u32,
    pub percentage: Option<u32>,
    /// 지금 멈출 수 있다. 내려받는 동안만 참이고, dpkg가 돌기 시작하면 거짓이 된다
    pub can_cancel: bool,
}

/// 도는 일을 멈추는 손잡이. 일을 맡길 때 함께 넘기고(Watch), 돌지 않을 때 부르면 아무 일도 없다
#[derive(Clone, Default)]
pub struct Cancel(Rc<RefCell<Option<(gio::DBusConnection, String)>>>);

impl Cancel {
    /// 멈춰 달라고 한다. 멈추면 일은 TRANSACTION_CANCELLED로 끝난다
    pub fn request(&self) {
        let Some((bus, path)) = self.0.borrow().clone() else {
            return;
        };
        bus.call(
            Some(NAME),
            &path,
            TRANSACTION,
            "Cancel",
            None,
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            |result| {
                if let Err(err) = result {
                    eprintln!("PackageKit: could not cancel: {}", err.message());
                }
            },
        );
    }
}

/// 일을 지켜보는 쪽이 받는 것과 정하는 것
#[derive(Clone)]
pub struct Watch {
    pub on_progress: Rc<dyn Fn(Progress)>,
    pub cancel: Cancel,
    /// 사람이 기다리지 않는 일(셸의 하루 한 번 확인). PackageKit이 다른 일에 양보한다
    pub background: bool,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            on_progress: Rc::new(|_| {}),
            cancel: Cancel::default(),
            background: false,
        }
    }
}

impl Watch {
    pub fn new(on_progress: Rc<dyn Fn(Progress)>) -> Self {
        Self {
            on_progress,
            ..Self::default()
        }
    }
}

/// 끝난 일이 남긴 것
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Outcome {
    pub packages: Vec<PackageLine>,
    /// 받을 크기(바이트). 미리 해 보기가 알려 준다. 이미 받아 둔 것은 빠진다
    pub download_size: u64,
}

enum Event {
    Package(PackageLine),
    Error(u32, String),
    Finished(u32),
    DownloadSize(u64),
    /// 서비스가 버스에서 사라졌다. 남은 일은 끝나지 않는다
    Gone,
}

/// 트랜잭션 하나의 신호를 듣는다. 놓으면 듣지 않는다
struct Listener {
    receiver: async_channel::Receiver<Event>,
    progress: Rc<Cell<Progress>>,
    cancel: Cancel,
    _signals: [gio::SignalSubscription; 3],
}

impl Listener {
    fn new(bus: &gio::DBusConnection, path: &str, watch: &Watch) -> Self {
        let (sender, receiver) = async_channel::unbounded();
        let on_signal = sender.clone();
        let transaction = bus.subscribe_to_signal(
            Some(NAME),
            Some(TRANSACTION),
            None,
            Some(path),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some(event) = parse_signal(signal.signal_name, signal.parameters) {
                    let _ = on_signal.try_send(event);
                }
            },
        );
        // 새 일은 멈출 수 있는 채로 시작하고, 서비스는 바뀔 때만 알린다
        let progress = Rc::new(Cell::new(Progress {
            can_cancel: true,
            ..Progress::default()
        }));
        let current = progress.clone();
        let report = watch.on_progress.clone();
        let on_size = sender.clone();
        let properties = bus.subscribe_to_signal(
            Some(NAME),
            Some(PROPERTIES),
            Some("PropertiesChanged"),
            Some(path),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let changed = glib::VariantDict::new(Some(&signal.parameters.child_value(1)));
                if let Some(size) = property::<u64>(&changed, "DownloadSizeRemaining") {
                    let _ = on_size.try_send(Event::DownloadSize(size));
                }
                let next = update_progress(current.get(), &changed);
                if current.replace(next) != next {
                    report(next);
                }
            },
        );
        let owner = bus.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            None,
            Some(NAME),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some((_, _, new)) = signal.parameters.get::<(String, String, String)>()
                    && new.is_empty()
                {
                    let _ = sender.try_send(Event::Gone);
                }
            },
        );
        watch.cancel.0.replace(Some((bus.clone(), path.to_owned())));
        Self {
            receiver,
            progress,
            cancel: watch.cancel.clone(),
            _signals: [transaction, properties, owner],
        }
    }

    /// 일이 끝날 때까지 기다린다
    async fn finish(self) -> Result<Outcome, Failure> {
        let mut outcome = Outcome::default();
        let mut failure = None;
        while let Ok(event) = self.receiver.recv().await {
            match event {
                Event::Package(line) => outcome.packages.push(line),
                // 받는 동안에는 남은 크기라 줄어든다. 처음 값이 받을 크기다
                Event::DownloadSize(size) => {
                    outcome.download_size = outcome.download_size.max(size);
                }
                Event::Error(code, details) => {
                    // 뒤의 오류는 앞의 오류에서 이어진 것이다
                    failure.get_or_insert(Failure {
                        code: Some(code),
                        details,
                    });
                }
                Event::Gone => break,
                Event::Finished(exit) => return finished(exit, failure, outcome),
            }
        }
        Err(failure.unwrap_or_else(|| Failure::other("PackageKit went away")))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.cancel.0.take();
    }
}

fn finished(exit: u32, failure: Option<Failure>, outcome: Outcome) -> Result<Outcome, Failure> {
    match (exit, failure) {
        (EXIT_SUCCESS, _) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
        (EXIT_CANCELLED, None) => Err(Failure {
            code: Some(error::TRANSACTION_CANCELLED),
            details: String::new(),
        }),
        (EXIT_NEED_UNTRUSTED, None) => Err(Failure::other("the package is not trusted")),
        (exit, None) => Err(Failure::other(format!(
            "the transaction ended with status {exit}"
        ))),
    }
}

fn property<T: glib::variant::FromVariant>(dict: &glib::VariantDict, name: &str) -> Option<T> {
    dict.lookup_value(name, None)?.get()
}

/// 바뀐 속성을 진행 상황에 얹는다
fn update_progress(mut progress: Progress, changed: &glib::VariantDict) -> Progress {
    if let Some(status) = property(changed, "Status") {
        progress.status = status;
    }
    if let Some(percentage) = property::<u32>(changed, "Percentage") {
        progress.percentage = (percentage <= 100).then_some(percentage);
    }
    if let Some(can_cancel) = property(changed, "AllowCancel") {
        progress.can_cancel = can_cancel;
    }
    progress
}

async fn system_bus() -> Result<gio::DBusConnection, Failure> {
    gio::bus_get_future(gio::BusType::System)
        .await
        .map_err(|err| Failure::other(err.message()))
}

/// 서비스의 메서드 하나를 부른다
async fn call_service(
    bus: &gio::DBusConnection,
    method: &str,
    arguments: Option<&glib::Variant>,
    reply: &str,
) -> Result<glib::Variant, Failure> {
    bus.call_future(
        Some(NAME),
        PATH,
        MANAGER,
        method,
        arguments,
        Some(glib::VariantTy::new(reply).expect("valid type")),
        gio::DBusCallFlags::NONE,
        -1,
    )
    .await
    .map_err(|err| Failure::other(err.message()))
}

/// 일 하나를 끝까지 돌린다
async fn run(
    method: &'static str,
    arguments: glib::Variant,
    watch: &Watch,
) -> Result<Outcome, Failure> {
    let bus = system_bus().await?;
    let reply = call_service(&bus, "CreateTransaction", None, "(o)").await?;
    let path = reply
        .child_value(0)
        .str()
        .ok_or_else(|| Failure::other("no transaction path"))?
        .to_owned();
    let listener = Listener::new(&bus, &path, watch);

    // 언어와 대화형을 먼저 알린다. 실패해도 일에는 지장이 없다
    let hints = vec![
        format!(
            "locale={}",
            std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".to_owned())
        ),
        format!("interactive={}", !watch.background),
        format!("background={}", watch.background),
    ];
    let _ = bus
        .call_future(
            Some(NAME),
            &path,
            TRANSACTION,
            "SetHints",
            Some(&(hints,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await;
    // 관리자 인증을 기다릴 수 있으므로 제한 시간을 두지 않는다. 메서드는 일을 맡으면 바로 돌아온다
    bus.call_future(
        Some(NAME),
        &path,
        TRANSACTION,
        method,
        Some(&arguments),
        None,
        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
        i32::MAX,
    )
    .await
    .map_err(|err| Failure::other(err.message()))?;
    listener.finish().await
}

fn parse_signal(name: &str, parameters: &glib::Variant) -> Option<Event> {
    match name {
        "Package" => {
            let (info, id, summary) = parameters.get::<(u32, String, String)>()?;
            // 업데이트 목록에서는 위쪽 16비트에 중요도가 따로 온다
            let info = info & 0xffff;
            Some(Event::Package(PackageLine { info, id, summary }))
        }
        "ErrorCode" => {
            let (code, details) = parameters.get::<(u32, String)>()?;
            Some(Event::Error(code, details))
        }
        "Finished" => {
            let (exit, _runtime) = parameters.get::<(u32, u32)>()?;
            Some(Event::Finished(exit))
        }
        _ => None,
    }
}

/// apt 패키지 목록을 받는다. 묻지 않고 된다
pub async fn refresh_cache(watch: &Watch) -> Result<(), Failure> {
    run("RefreshCache", (false,).to_variant(), watch)
        .await
        .map(|_| ())
}

/// 목록을 마지막으로 받은 지 몇 초인지. PackageKit으로 받은 적이 없으면 None이다(터미널의 apt update는 세지 않는다)
pub async fn seconds_since_refresh() -> Result<Option<u32>, Failure> {
    let bus = system_bus().await?;
    let arguments = (ROLE_REFRESH_CACHE,).to_variant();
    let reply = call_service(&bus, "GetTimeSinceAction", Some(&arguments), "(u)").await?;
    let seconds = reply.child_value(0).get::<u32>();
    Ok(seconds.filter(|seconds| *seconds != u32::MAX))
}

/// .deb를 설치한다. FLAG_SIMULATE를 주면 하지 않고 할 일만 알려 준다
pub async fn install_files(
    flags: u64,
    path: &str,
    watch: &Watch,
) -> Result<Vec<PackageLine>, Failure> {
    let files = vec![path.to_owned()];
    run("InstallFiles", (flags, files).to_variant(), watch)
        .await
        .map(|outcome| outcome.packages)
}

/// 패키지를 지운다. allow_deps면 이 패키지에 기대는 패키지도 함께 지운다. autoremove면 이것 때문에 들어온 의존성도
/// 지운다. FLAG_SIMULATE를 주면 지우지 않고 할 일만 알려 준다
pub async fn remove_packages(
    flags: u64,
    ids: Vec<String>,
    allow_deps: bool,
    autoremove: bool,
    watch: &Watch,
) -> Result<Vec<PackageLine>, Failure> {
    run(
        "RemovePackages",
        (flags, ids, allow_deps, autoremove).to_variant(),
        watch,
    )
    .await
    .map(|outcome| outcome.packages)
}

/// 지금 목록에 있는 업데이트(apt full-upgrade가 할 일). 고정한(hold) 패키지는 오지 않는다
pub async fn get_updates(watch: &Watch) -> Result<Vec<PackageLine>, Failure> {
    run("GetUpdates", (FILTER_NONE,).to_variant(), watch)
        .await
        .map(|outcome| outcome.packages)
}

/// 업데이트를 설치한다. ids는 get_updates가 준 것이어야 한다. 이미 깔린 패키지를 올리는 일이라 관리자 인증을 묻지
/// 않는다(PackageKit의 기본 정책 system-update). FLAG_SIMULATE를 주면 하지 않고 할 일과 받을 크기를 알려 준다
pub async fn update_packages(
    flags: u64,
    ids: Vec<String>,
    watch: &Watch,
) -> Result<Outcome, Failure> {
    run("UpdatePackages", (flags, ids).to_variant(), watch).await
}

/// 저장소의 패키지를 설치한다. 관리자 인증을 묻는다. FLAG_SIMULATE를 주면 하지 않고 할 일과 받을 크기를 알려 준다
pub async fn install_packages(
    flags: u64,
    ids: Vec<String>,
    watch: &Watch,
) -> Result<Outcome, Failure> {
    run("InstallPackages", (flags, ids).to_variant(), watch).await
}

/// 이름에 이 글이 든 패키지. 깔렸으면 INSTALLED, 저장소에만 있으면 AVAILABLE이다
pub async fn search_names(text: &str, watch: &Watch) -> Result<Vec<PackageLine>, Failure> {
    let texts = vec![text.to_owned()];
    run("SearchNames", (FILTER_NONE, texts).to_variant(), watch)
        .await
        .map(|outcome| outcome.packages)
}

/// 설치된 패키지의 패키지 ID. 없으면 빈 목록이다
pub async fn resolve_installed(names: &[String]) -> Result<Vec<String>, Failure> {
    let outcome = run(
        "Resolve",
        (FILTER_INSTALLED, names.to_vec()).to_variant(),
        &Watch::default(),
    )
    .await?;
    Ok(outcome
        .packages
        .into_iter()
        .filter(|line| line.info == info::INSTALLED)
        .map(|line| line.id)
        .collect())
}

/// 지금 도는 설치나 업데이트
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// 트랜잭션 경로
    pub path: String,
    /// 업데이트다. 거짓이면 새 패키지를 설치하는 중이다
    pub update: bool,
}

/// 지금 도는 설치나 업데이트를 찾는다. 시스템 설정을 닫았다 다시 열어도, 앱 스토어가 시작했어도 찾는다
pub async fn running_change() -> Option<Running> {
    let bus = system_bus().await.ok()?;
    let reply = call_service(&bus, "GetTransactionList", None, "(ao)")
        .await
        .ok()?;
    for path in reply.child_value(0).iter() {
        let Some(path) = path.str() else { continue };
        let Some(properties) = transaction_properties(&bus, path).await else {
            continue;
        };
        let role = property::<u32>(&properties, "Role").unwrap_or_default();
        let flags = property::<u64>(&properties, "TransactionFlags").unwrap_or_default();
        if is_change(role, flags) {
            return Some(Running {
                path: path.to_owned(),
                update: role == ROLE_UPDATE_PACKAGES,
            });
        }
    }
    None
}

fn is_change(role: u32, flags: u64) -> bool {
    matches!(role, ROLE_UPDATE_PACKAGES | ROLE_INSTALL_PACKAGES) && flags & FLAG_SIMULATE == 0
}

async fn transaction_properties(
    bus: &gio::DBusConnection,
    path: &str,
) -> Option<glib::VariantDict> {
    let reply = bus
        .call_future(
            Some(NAME),
            path,
            PROPERTIES,
            "GetAll",
            Some(&(TRANSACTION,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
        .ok()?;
    Some(glib::VariantDict::new(Some(&reply.child_value(0))))
}

/// 이미 도는 일(running_change)을 이어서 지켜본다. 그 사이 끝났으면 바로 돌아온다
pub async fn follow(path: &str, watch: &Watch) -> Result<(), Failure> {
    let bus = system_bus().await?;
    let listener = Listener::new(&bus, path, watch);
    let Some(properties) = transaction_properties(&bus, path).await else {
        return Ok(());
    };
    let progress = update_progress(listener.progress.get(), &properties);
    listener.progress.set(progress);
    (watch.on_progress)(progress);
    listener.finish().await.map(|_| ())
}

/// 미리 해 보기의 알림을 사람에게 보일 할 일로 나눈다
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Plan {
    pub install: Vec<String>,
    pub update: Vec<String>,
    pub remove: Vec<String>,
}

pub fn plan(lines: &[PackageLine]) -> Plan {
    let mut plan = Plan::default();
    for line in lines {
        let list = match line.info {
            info::INSTALLING | info::INSTALL | info::REINSTALLING => &mut plan.install,
            info::UPDATING | info::DOWNGRADING | info::DOWNGRADE => &mut plan.update,
            info::REMOVING | info::REMOVE | info::OBSOLETING | info::OBSOLETE => &mut plan.remove,
            _ => continue,
        };
        let name = line.name().to_owned();
        if !list.contains(&name) {
            list.push(name);
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(info: u32, id: &str) -> PackageLine {
        PackageLine {
            info,
            id: id.to_owned(),
            summary: String::new(),
        }
    }

    #[test]
    fn names_come_from_package_ids() {
        assert_eq!(package_name("hello;1.0;arm64;installed"), "hello");
        assert_eq!(package_name("hello"), "hello");
    }

    #[test]
    fn the_severity_of_an_update_is_left_out() {
        // packagekitd 1.3.4가 업데이트 목록에서 보낸 값
        for (sent, kind) in [(327_685u32, info::NORMAL), (524_296, info::SECURITY)] {
            let signal = (sent, "bash;5.3-4;arm64;debian", "GNU Bourne Again SHell").to_variant();
            let Some(Event::Package(line)) = parse_signal("Package", &signal) else {
                panic!("not a package");
            };
            assert_eq!(line.info, kind);
        }
    }

    #[test]
    fn a_plan_groups_what_will_happen() {
        let plan = plan(&[
            line(info::INSTALLING, "app;1;arm64;local"),
            line(info::INSTALLING, "libfoo;2;arm64;debian"),
            line(info::INSTALL, "libfoo;2;arm64;debian"),
            line(info::UPDATING, "libc6;3;arm64;debian"),
            line(info::REMOVING, "old;1;arm64;installed"),
            line(info::INSTALLED, "other;1;arm64;installed"),
        ]);
        assert_eq!(plan.install, ["app", "libfoo"]);
        assert_eq!(plan.update, ["libc6"]);
        assert_eq!(plan.remove, ["old"]);
    }

    #[test]
    fn progress_keeps_what_did_not_change() {
        let changed = |entries: &[(&str, glib::Variant)]| {
            let dict = glib::VariantDict::new(None);
            for (key, value) in entries {
                dict.insert_value(key, value);
            }
            dict
        };
        let progress = update_progress(
            Progress::default(),
            &changed(&[
                ("Status", status::DOWNLOAD.to_variant()),
                ("Percentage", 40u32.to_variant()),
                ("AllowCancel", true.to_variant()),
            ]),
        );
        assert_eq!(progress.percentage, Some(40));
        assert!(progress.can_cancel);
        // 101은 모른다는 뜻이다. 다른 값은 그대로 둔다
        let progress = update_progress(progress, &changed(&[("Percentage", 101u32.to_variant())]));
        assert_eq!(progress.percentage, None);
        assert_eq!(progress.status, status::DOWNLOAD);
        assert!(progress.can_cancel);
    }

    #[test]
    fn only_real_installs_and_updates_are_changes() {
        assert!(is_change(ROLE_UPDATE_PACKAGES, FLAG_ONLY_TRUSTED));
        assert!(is_change(ROLE_INSTALL_PACKAGES, 0));
        assert!(!is_change(ROLE_UPDATE_PACKAGES, FLAG_SIMULATE));
        assert!(!is_change(ROLE_REFRESH_CACHE, 0));
    }

    #[test]
    fn a_failed_transaction_tells_its_first_error() {
        let failure = Failure::other("disk full");
        assert_eq!(
            finished(2, Some(failure.clone()), Outcome::default()),
            Err(failure)
        );
        assert!(
            finished(EXIT_CANCELLED, None, Outcome::default())
                .unwrap_err()
                .is_cancelled()
        );
        // 끝까지 갔으면 도중의 오류(받지 못한 저장소 하나)는 실패가 아니다
        let warned = Some(Failure::other("one mirror failed"));
        assert!(finished(EXIT_SUCCESS, warned, Outcome::default()).is_ok());
    }

    #[test]
    fn a_closed_authentication_window_is_not_a_failure() {
        let closed = Failure {
            code: Some(error::NOT_AUTHORIZED),
            details: String::new(),
        };
        assert!(closed.is_cancelled());
        let failed = Failure {
            code: Some(error::NO_SPACE_ON_DEVICE),
            details: String::new(),
        };
        assert!(!failed.is_cancelled());
        assert!(!Failure::other("x").is_cancelled());
    }
}
