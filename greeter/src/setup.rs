// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 처음 켤 때 계정을 만드는 시스템 버스 서비스(buntd-setup)와 로그인 화면이 함께 쓰는 것: 이름, 오류 이름,
//! 처음 켜기의 앞 단계(언어·시간대·Wi-Fi)에서 받는 값의 검사, 새 계정의 홈에 남기는 파일.
//! root와 로그인 화면 사용자만 부른다 (/usr/share/dbus-1/system.d/org.buntos.Setup1.conf).
//!
//! 바뀐 곳(2026-12-12, 설치기·복구 설계안 6.6절): 전에는 lib.rs 안의 상수 묶음이었다. 처음 켜기를 언어·Wi-Fi·계정
//! 단계로 넓히면서 buntd-setup이 받는 값의 규칙을 GTK 없이 여기 모았다(buntd-setup은 GTK를 링크하지 않는다)

use std::{
    fs, io,
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub const BUS_NAME: &str = "org.buntos.Setup1";
pub const OBJECT_PATH: &str = "/org/buntos/Setup1";
pub const INTERFACE: &str = "org.buntos.Setup1";
/// D-Bus 오류 이름의 앞부분. 뒤에 [`crate::account::Invalid::error_name`] 등이 붙는다
pub const ERROR_PREFIX: &str = "org.buntos.Setup1.Error";
/// 정규 계정이 이미 있어 처음 계정 만들기를 하지 않는다
pub const ERROR_ACCOUNT_EXISTS: &str = "AccountExists";
pub const ERROR_ACCESS_DENIED: &str = "AccessDenied";
pub const ERROR_FAILED: &str = "Failed";
/// 받는 값이 규칙에 맞지 않는다 (목록에 없는 언어, 시간대 이름 등)
pub const ERROR_INVALID_ARGUMENT: &str = "InvalidArgument";
/// 아직 지원하지 않는 Wi-Fi 보안 방식 (802.1X)
pub const ERROR_UNSUPPORTED: &str = "Unsupported";
/// Wi-Fi에 연결하지 못했다 (암호가 틀렸거나 NetworkManager가 포기했다). 만든 연결은 지웠다
pub const ERROR_WIFI_FAILED: &str = "WifiFailed";
/// 로그인 화면을 띄우는 사용자 (Debian greetd 패키지의 sysusers.d/greetd.conf)
pub const GREETER_USER: &str = "_greetd";

/// 시간대 데이터베이스. timedated도 이 아래에 있는 이름만 받는다
pub const ZONEINFO: &str = "/usr/share/zoneinfo";

/// 처음 켜기에서 고를 수 있는 입력 소스 (fcitx5의 입력기 이름)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSource {
    /// 영문 배열 (메뉴 막대의 "ABC")
    Abc,
    /// 한국어 두벌식 (fcitx5-hangul)
    Hangul,
}

impl InputSource {
    pub const ALL: [InputSource; 2] = [InputSource::Abc, InputSource::Hangul];

    /// fcitx5 프로필의 항목 이름이자 D-Bus로 넘기는 이름
    pub fn fcitx_name(self) -> &'static str {
        match self {
            Self::Abc => "keyboard-us",
            Self::Hangul => "hangul",
        }
    }

    pub fn from_fcitx_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|source| source.fcitx_name() == name)
    }

    /// 표시 언어를 고르면 처음에 켜 두는 입력 소스. 한국어는 이미지의 기본(/etc/xdg/fcitx5/profile)과 같다
    pub fn defaults_for(language_code: &str) -> Vec<InputSource> {
        match language_code {
            "ko" => vec![Self::Abc, Self::Hangul],
            _ => vec![Self::Abc],
        }
    }
}

/// D-Bus로 받은 입력 소스 이름들을 검사한다. ABC가 맨 앞에 꼭 있어야 하고(첫 항목이 fcitx5의 "끈" 상태다),
/// 모르는 이름과 겹친 이름은 받지 않는다
pub fn parse_input_sources(names: &[String]) -> Option<Vec<InputSource>> {
    let sources: Vec<InputSource> = names
        .iter()
        .map(|name| InputSource::from_fcitx_name(name))
        .collect::<Option<_>>()?;
    if sources.first() != Some(&InputSource::Abc) {
        return None;
    }
    for (index, source) in sources.iter().enumerate() {
        if sources[..index].contains(source) {
            return None;
        }
    }
    Some(sources)
}

/// 새 계정의 fcitx5 프로필(~/.config/fcitx5/profile). 이미지 기본과 같으면 만들지 않는다(None): 그러면
/// 나중에 이미지의 기본이 바뀌어도 따라간다
pub fn fcitx_profile(sources: &[InputSource]) -> Option<String> {
    if sources == InputSource::defaults_for("ko") {
        return None;
    }
    let mut text = String::from(
        "# 처음 켜기에서 고른 입력 소스 (buntd-setup). 시스템 설정의 키보드 페이지에서 바꾼다\n\n\
         [Groups/0]\nName=Default\nDefault Layout=us\n",
    );
    // 켠 상태의 입력기: ABC 다음 항목, 없으면 ABC
    let active = sources.get(1).unwrap_or(&InputSource::Abc);
    text.push_str(&format!("DefaultIM={}\n", active.fcitx_name()));
    for (index, source) in sources.iter().enumerate() {
        text.push_str(&format!(
            "\n[Groups/0/Items/{index}]\nName={}\nLayout=\n",
            source.fcitx_name()
        ));
    }
    text.push_str("\n[GroupOrder]\n0=Default\n");
    Some(text)
}

/// 시간대 이름(Asia/Seoul)의 꼴을 본다. 경로를 벗어나는 이름(.., 절대 경로)과 이상한 글자는 받지 않는다.
/// 파일이 있는지는 [`timezone_exists`]가 본다
pub fn check_timezone_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('/')
        && name.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
        })
}

/// 시간대 데이터베이스(`root`)에 그 이름의 파일이 있는지 (심볼릭 링크는 따라간다. Debian의 별칭이 링크다)
pub fn timezone_exists(root: &Path, name: &str) -> bool {
    check_timezone_name(name) && root.join(name).is_file()
}

/// /etc/locale.conf나 /etc/default/locale 꼴의 글에서 LANG 값. 따옴표는 벗기고, 여러 번 나오면 마지막 값이다
/// (로그인 화면 세션 greeter-session과 같은 규칙)
pub fn lang_from(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("LANG="))
        .map(|value| value.trim().trim_matches('"').trim_matches('\'').to_owned())
        .rfind(|value| !value.is_empty())
}

/// 시스템 언어: /etc/locale.conf 다음 /etc/default/locale (뒤가 이긴다)
pub fn system_lang() -> Option<String> {
    let mut text = String::new();
    for path in ["/etc/locale.conf", "/etc/default/locale"] {
        if let Ok(part) = fs::read_to_string(path) {
            text.push_str(&part);
            text.push('\n');
        }
    }
    lang_from(&text)
}

/// Wi-Fi 보안 방식. settings/src/network_manager.rs의 Security와 같은 규칙이다(그쪽은 GLib 값을 쓰고
/// 이쪽은 buntd-setup이 GTK 없이 쓴다)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    Wep,
    /// WPA/WPA2 개인용 (PSK)
    Personal,
    /// WPA3 개인용 (SAE)
    Wpa3,
    /// 802.1X (회사·학교)
    Enterprise,
}

impl Security {
    /// AccessPoint의 Flags, WpaFlags, RsnFlags로 정한다 (NM80211ApFlags, NM80211ApSecurityFlags)
    pub fn from_flags(flags: u32, wpa: u32, rsn: u32) -> Self {
        const PRIVACY: u32 = 0x1;
        const KEY_MGMT_PSK: u32 = 0x100;
        const KEY_MGMT_802_1X: u32 = 0x200;
        const KEY_MGMT_SAE: u32 = 0x400;
        let key_mgmt = wpa | rsn;
        if key_mgmt & KEY_MGMT_802_1X != 0 {
            Self::Enterprise
        } else if key_mgmt & KEY_MGMT_PSK != 0 {
            Self::Personal
        } else if key_mgmt & KEY_MGMT_SAE != 0 {
            Self::Wpa3
        } else if flags & PRIVACY != 0 {
            Self::Wep
        } else {
            Self::Open
        }
    }

    pub fn is_secured(self) -> bool {
        self != Self::Open
    }

    /// 802-11-wireless-security의 key-mgmt 값 (열린 네트워크와 802.1X는 없음)
    pub fn key_mgmt(self) -> Option<&'static str> {
        match self {
            Self::Open | Self::Enterprise => None,
            Self::Wep => Some("none"),
            Self::Personal => Some("wpa-psk"),
            Self::Wpa3 => Some("sae"),
        }
    }

    /// WEP의 wep-key-type: 5·13자(ASCII)나 10·26자(16진수)는 키(1), 그 밖은 암호 문구(2)
    pub fn wep_key_type(password: &str) -> u32 {
        if matches!(password.len(), 5 | 10 | 13 | 26) {
            1
        } else {
            2
        }
    }
}

/// Wi-Fi 암호를 검사한다. 열린 네트워크는 빈 암호만, WPA 개인용은 8~63자 ASCII나 64자 16진수, WPA3와 WEP는
/// 1~128바이트다. 제어 문자는 어느 쪽도 받지 않는다(설정 파일 줄을 깨뜨린다)
pub fn check_wifi_password(security: Security, password: &str) -> bool {
    if password.chars().any(char::is_control) {
        return false;
    }
    match security {
        Security::Open => password.is_empty(),
        Security::Enterprise => false,
        Security::Personal => {
            (8..=63).contains(&password.len()) && password.is_ascii()
                || password.len() == 64 && password.chars().all(|c| c.is_ascii_hexdigit())
        }
        Security::Wpa3 | Security::Wep => (1..=128).contains(&password.len()),
    }
}

/// NetworkManager 객체 경로가 그 종류의 것인지 (예: /org/freedesktop/NetworkManager/AccessPoint/12)
pub fn is_nm_path(path: &str, kind: &str) -> bool {
    path.strip_prefix("/org/freedesktop/NetworkManager/")
        .and_then(|rest| rest.strip_prefix(kind))
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
}

/// 새 계정의 홈에 남기는 처음 켜기의 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeFiles {
    /// 세션 언어(LANG). 시스템 설정의 언어 페이지와 같은 파일에 적는다. None이면 적지 않는다(세션 기본)
    pub lang: Option<String>,
    /// fcitx5 프로필 ([`fcitx_profile`]). None이면 이미지 기본을 쓴다
    pub fcitx_profile: Option<String>,
    /// 로그인한 뒤 얼굴 등록 카드를 한 번 띄운다
    pub face: bool,
}

/// 세션 언어 파일. settings/src/system.rs의 language_file과 같은 자리다
pub const LANGUAGE_FILE: &str = ".config/environment.d/50-buntos-language.conf";
pub const FCITX_PROFILE: &str = ".config/fcitx5/profile";
/// 로그인한 뒤 얼굴 등록 카드를 띄우라는 표시. 세션(/usr/libexec/buntos/first-run)이 읽고 지운다
pub const FACE_MARK: &str = ".local/state/buntos/first-run-face";

impl HomeFiles {
    /// (홈 안의 경로, 내용, 권한) 목록
    pub fn entries(&self) -> Vec<(&'static str, String, u32)> {
        let mut entries = Vec::new();
        if let Some(lang) = &self.lang {
            entries.push((
                LANGUAGE_FILE,
                format!("# 처음 켜기에서 고른 표시 언어 (buntd-setup)\nLANG={lang}\n"),
                0o644,
            ));
        }
        if let Some(profile) = &self.fcitx_profile {
            entries.push((FCITX_PROFILE, profile.clone(), 0o644));
        }
        if self.face {
            entries.push((FACE_MARK, "face\n".to_owned(), 0o600));
        }
        entries
    }
}

/// root가 새 계정의 홈(`home`)에 파일을 쓰고 그 계정의 것으로 만든다. 홈은 방금 useradd가 만든 것이지만,
/// 이미 있는 항목이 심볼릭 링크이거나 그 계정의 것이 아니면 따라가지 않고 멈춘다. 이미 있는 파일은 덮지 않는다
pub fn write_home_files(home: &Path, files: &HomeFiles) -> io::Result<()> {
    let meta = fs::symlink_metadata(home)?;
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory",
            home.display()
        )));
    }
    let (uid, gid) = (meta.uid(), meta.gid());
    for (relative, content, mode) in files.entries() {
        let path = home.join(relative);
        let parent = path.parent().expect("a file inside the home");
        make_dirs(home, parent, uid, gid)?;
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
        {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        file.write_all(content.as_bytes())?;
        std::os::unix::fs::fchown(&file, Some(uid), Some(gid))?;
    }
    Ok(())
}

/// `home` 아래 `dir`까지의 폴더를 만든다. 새로 만든 폴더는 그 계정의 것(0700)이고, 이미 있는 것은 그 계정의
/// 진짜 폴더여야 한다
fn make_dirs(home: &Path, dir: &Path, uid: u32, gid: u32) -> io::Result<()> {
    let relative = dir
        .strip_prefix(home)
        .map_err(|_| io::Error::other("outside the home"))?;
    let mut current = PathBuf::from(home);
    for part in relative.components() {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() && meta.uid() == uid => {}
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} is not a directory of the new account",
                    current.display()
                )));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::DirBuilder::new().mode(0o700).create(&current)?;
                std::os::unix::fs::chown(&current, Some(uid), Some(gid))?;
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_sources_need_abc_first_and_no_repeats() {
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parse_input_sources(&names(&["keyboard-us", "hangul"])),
            Some(vec![InputSource::Abc, InputSource::Hangul])
        );
        assert_eq!(
            parse_input_sources(&names(&["keyboard-us"])),
            Some(vec![InputSource::Abc])
        );
        assert_eq!(parse_input_sources(&names(&["hangul"])), None);
        assert_eq!(parse_input_sources(&names(&[])), None);
        assert_eq!(
            parse_input_sources(&names(&["keyboard-us", "keyboard-us"])),
            None
        );
        assert_eq!(
            parse_input_sources(&names(&["keyboard-us", "pinyin"])),
            None
        );
    }

    #[test]
    fn the_default_korean_sources_leave_the_image_profile_alone() {
        assert_eq!(fcitx_profile(&InputSource::defaults_for("ko")), None);
        let abc = fcitx_profile(&InputSource::defaults_for("en")).unwrap();
        assert!(abc.contains("[Groups/0/Items/0]\nName=keyboard-us\n"));
        assert!(abc.contains("DefaultIM=keyboard-us\n"));
        assert!(!abc.contains("hangul"));
        assert_eq!(InputSource::defaults_for("zh-Hans"), vec![InputSource::Abc]);
    }

    #[test]
    fn the_image_profile_is_the_korean_default() {
        // 이미지 기본 프로필이 바뀌면 defaults_for("ko")와 fcitx_profile의 None도 함께 바꿔야 한다
        let image = include_str!("../../image/mkosi.extra/etc/xdg/fcitx5/profile");
        let items: Vec<&str> = image
            .lines()
            .filter_map(|line| line.strip_prefix("Name="))
            .filter(|name| *name != "Default")
            .collect();
        let expected: Vec<&str> = InputSource::defaults_for("ko")
            .into_iter()
            .map(InputSource::fcitx_name)
            .collect();
        assert_eq!(items, expected);
    }

    #[test]
    fn timezone_names_stay_inside_the_database() {
        assert!(check_timezone_name("Asia/Seoul"));
        assert!(check_timezone_name("America/Argentina/Buenos_Aires"));
        assert!(check_timezone_name("Etc/GMT+9"));
        assert!(check_timezone_name("UTC"));
        assert!(!check_timezone_name(""));
        assert!(!check_timezone_name("/etc/passwd"));
        assert!(!check_timezone_name("../../etc/shadow"));
        assert!(!check_timezone_name("Asia/../../etc"));
        assert!(!check_timezone_name("Asia//Seoul"));
        assert!(!check_timezone_name("Asia/Seoul\n"));
        assert!(!check_timezone_name("Asia/Se oul"));
        assert!(!check_timezone_name(&"A".repeat(65)));
    }

    #[test]
    fn timezone_must_be_a_file_in_the_database() {
        let root = std::env::temp_dir().join(format!("buntd-setup-zone-{}", std::process::id()));
        fs::create_dir_all(root.join("Asia")).unwrap();
        fs::write(root.join("Asia/Seoul"), "TZif").unwrap();
        assert!(timezone_exists(&root, "Asia/Seoul"));
        assert!(!timezone_exists(&root, "Asia"));
        assert!(!timezone_exists(&root, "Asia/Tokyo"));
        assert!(!timezone_exists(&root, "../Asia/Seoul"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lang_is_read_like_the_login_window() {
        assert_eq!(
            lang_from("LANG=ko_KR.UTF-8\n").as_deref(),
            Some("ko_KR.UTF-8")
        );
        assert_eq!(
            lang_from("LANG=\"C.UTF-8\"\nLANG=zh_CN.UTF-8\n").as_deref(),
            Some("zh_CN.UTF-8")
        );
        assert_eq!(lang_from("LANGUAGE=en\n#LANG=en\n"), None);
        assert_eq!(lang_from(""), None);
    }

    #[test]
    fn security_follows_the_access_point_flags() {
        assert_eq!(Security::from_flags(0, 0, 0), Security::Open);
        assert_eq!(Security::from_flags(1, 0, 0), Security::Wep);
        assert_eq!(Security::from_flags(1, 0, 0x100), Security::Personal);
        assert_eq!(Security::from_flags(1, 0, 0x400), Security::Wpa3);
        // WPA2/WPA3 전환 모드는 WPA2로 붙는다(settings와 같다)
        assert_eq!(Security::from_flags(1, 0, 0x500), Security::Personal);
        assert_eq!(Security::from_flags(1, 0x200, 0), Security::Enterprise);
    }

    #[test]
    fn wifi_passwords_follow_the_security() {
        assert!(check_wifi_password(Security::Open, ""));
        assert!(!check_wifi_password(Security::Open, "x"));
        assert!(!check_wifi_password(Security::Personal, "short"));
        assert!(check_wifi_password(Security::Personal, "12345678"));
        assert!(check_wifi_password(Security::Personal, &"a".repeat(63)));
        // 64자는 16진수 키일 때만 받는다
        assert!(!check_wifi_password(Security::Personal, &"g".repeat(64)));
        assert!(check_wifi_password(Security::Personal, &"0f".repeat(32)));
        assert!(!check_wifi_password(Security::Personal, "비밀번호입니다아"));
        assert!(!check_wifi_password(Security::Personal, "12345678\n"));
        assert!(check_wifi_password(Security::Wpa3, "s"));
        assert!(!check_wifi_password(Security::Wpa3, ""));
        assert!(check_wifi_password(Security::Wep, "abcde"));
        assert!(!check_wifi_password(Security::Enterprise, "anything"));
        assert_eq!(Security::wep_key_type("abcde"), 1);
        assert_eq!(Security::wep_key_type("a long passphrase"), 2);
    }

    #[test]
    fn network_manager_paths_are_checked_by_kind() {
        assert!(is_nm_path(
            "/org/freedesktop/NetworkManager/AccessPoint/12",
            "AccessPoint"
        ));
        assert!(is_nm_path(
            "/org/freedesktop/NetworkManager/Devices/3",
            "Devices"
        ));
        assert!(!is_nm_path(
            "/org/freedesktop/NetworkManager/Devices/3",
            "AccessPoint"
        ));
        assert!(!is_nm_path(
            "/org/freedesktop/NetworkManager/Devices/",
            "Devices"
        ));
        assert!(!is_nm_path(
            "/org/freedesktop/NetworkManager/Devices/3/4",
            "Devices"
        ));
        assert!(!is_nm_path("/org/other/Devices/3", "Devices"));
    }

    fn temp_home(name: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("buntd-setup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn home_files_are_written_once_and_owned_by_the_account() {
        let home = temp_home("home");
        let files = HomeFiles {
            lang: Some("zh_CN.UTF-8".into()),
            fcitx_profile: fcitx_profile(&[InputSource::Abc]),
            face: true,
        };
        write_home_files(&home, &files).unwrap();
        let language = fs::read_to_string(home.join(LANGUAGE_FILE)).unwrap();
        assert_eq!(lang_from(&language).as_deref(), Some("zh_CN.UTF-8"));
        assert!(
            fs::read_to_string(home.join(FCITX_PROFILE))
                .unwrap()
                .contains("keyboard-us")
        );
        assert_eq!(fs::read_to_string(home.join(FACE_MARK)).unwrap(), "face\n");
        let owner = fs::metadata(&home).unwrap().uid();
        for path in [
            ".config",
            ".config/environment.d",
            ".local/state/buntos",
            FACE_MARK,
        ] {
            assert_eq!(
                fs::metadata(home.join(path)).unwrap().uid(),
                owner,
                "{path}"
            );
        }
        assert_eq!(
            fs::metadata(home.join(".local/state")).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(home.join(FACE_MARK)).unwrap().mode() & 0o777,
            0o600
        );
        // 두 번째는 있는 파일을 덮지 않는다
        let again = HomeFiles {
            lang: Some("en_US.UTF-8".into()),
            ..files
        };
        write_home_files(&home, &again).unwrap();
        let language = fs::read_to_string(home.join(LANGUAGE_FILE)).unwrap();
        assert_eq!(lang_from(&language).as_deref(), Some("zh_CN.UTF-8"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn nothing_is_written_for_the_defaults() {
        let home = temp_home("empty");
        let files = HomeFiles {
            lang: None,
            fcitx_profile: None,
            face: false,
        };
        assert!(files.entries().is_empty());
        write_home_files(&home, &files).unwrap();
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn symlinks_in_the_home_are_not_followed() {
        let home = temp_home("link");
        let outside = temp_home("outside");
        std::os::unix::fs::symlink(&outside, home.join(".config")).unwrap();
        let files = HomeFiles {
            lang: Some("ko_KR.UTF-8".into()),
            fcitx_profile: None,
            face: false,
        };
        assert!(write_home_files(&home, &files).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        // 파일 자리의 링크도 따라가지 않는다
        fs::remove_file(home.join(".config")).unwrap();
        fs::create_dir_all(home.join(".config/environment.d")).unwrap();
        let target = outside.join("victim");
        std::os::unix::fs::symlink(&target, home.join(LANGUAGE_FILE)).unwrap();
        // 이미 있는 것으로 보고 건너뛴다(링크를 따라 쓰지 않는다)
        write_home_files(&home, &files).unwrap();
        assert!(!target.exists());
        fs::remove_dir_all(&home).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }
}
