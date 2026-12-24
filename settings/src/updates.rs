// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 소프트웨어 업데이트 페이지가 쓰는 시스템의 사실과 되돌리기. 되돌릴 시점과 커널은 root만 볼 수 있어 도우미
//! update-control(data/root/usr/libexec/buntos)이 내고, 시점 뒤에 바뀐 것은 apt의 기록(누구나 읽는다)에서 센다.
//! 받기와 설치는 PackageKit(bunt-packagekit)이 한다

use std::{collections::BTreeSet, ffi::OsStr, io::Read as _, path::Path};

use bunt_packagekit::updates::{DESKTOP, KernelRelease, is_buntos, kernel_build};
use gtk4::{gio, glib, prelude::*};

const HELPER: &str = "/usr/libexec/buntos/update-control";
/// apt가 한 일의 기록. 달마다 하나씩 접히므로(logrotate) 바로 앞 것까지 본다
const HISTORY: &str = "/var/log/apt/history.log";
const HISTORY_ROTATED: &str = "/var/log/apt/history.log.1.gz";

/// 되돌리면 커널이 어떻게 되나
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelAfter {
    /// 그대로. 부트 이미지를 루트에 두는 기기에서는 스냅숏의 것이라 이야기할 것이 없다
    Keep,
    /// 이전 커널로 함께 바뀐다
    Previous,
    /// 맞는 커널이 남아 있지 않아 되돌릴 수 없다
    Missing,
}

/// 되돌릴 시점. 설치나 업데이트 바로 앞에 apt-guard가 만든 스냅숏이다
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    /// apt-YYYYMMDD-HHMMSS (기기 시각)
    pub name: String,
    pub kernel: KernelAfter,
}

impl Point {
    /// 만든 때를 YYYYMMDDHHMMSS로
    fn stamp(&self) -> String {
        digits(&self.name)
    }

    pub fn time(&self) -> Option<glib::DateTime> {
        let stamp = self.stamp();
        let part = |from: usize, to: usize| stamp.get(from..to)?.parse::<i32>().ok();
        glib::DateTime::from_local(
            part(0, 4)?,
            part(4, 6)?,
            part(6, 8)?,
            part(8, 10)?,
            part(10, 12)?,
            f64::from(part(12, 14)?),
        )
        .ok()
    }
}

/// `update-control status`가 낸 것
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct System {
    /// 되돌릴 시점 (새것부터)
    pub points: Vec<Point>,
    /// /home이 루트 밖에 있어 되돌려도 사용자 파일이 그대로인가
    pub home_apart: bool,
    /// 루트 여유가 이보다 적으면 시점을 만들지 못해 설치가 멈춘다 (GB)
    pub min_free_gb: u64,
    /// 되돌린 뒤 아직 다시 시작하지 않았다
    pub rollback_pending: bool,
    /// 도는 프로그램이 업데이트로 바뀐 옛 파일을 쓰고 있다
    pub restart: bool,
    /// 다음 부팅의 커널. 부트 이미지를 루트 밖에 두는 기기에서만 있다
    pub boot_kernel: Option<KernelRelease>,
    /// 바꿀 수 있는 이전 커널
    pub previous_kernel: Option<KernelRelease>,
    /// 켤 때 누르고 있으면 복구 화면이 뜨는 키. 보드가 알려 준 기기에서만 있다
    pub recovery_key: Option<RecoveryKey>,
}

/// 복구 화면을 여는 키 (bsp/README.md의 `board/<보드>.conf`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryKey {
    VolumeDown,
    VolumeUp,
}

impl RecoveryKey {
    /// 모르는 이름이면 None. 틀린 키를 알려 주느니 말하지 않는다
    fn parse(name: &str) -> Option<Self> {
        match name {
            "volume-down" => Some(Self::VolumeDown),
            "volume-up" => Some(Self::VolumeUp),
            _ => None,
        }
    }

    /// 문구가 고르는 이름 (Fluent의 $key)
    pub fn name(self) -> &'static str {
        match self {
            Self::VolumeDown => "volume-down",
            Self::VolumeUp => "volume-up",
        }
    }
}

impl System {
    fn parse(text: &str) -> Self {
        let mut system = Self::default();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match (words.next(), words.next()) {
                (Some("home"), Some(place)) => system.home_apart = place == "apart",
                (Some("min-free-gb"), Some(size)) => {
                    system.min_free_gb = size.parse().unwrap_or_default();
                }
                (Some("rollback"), Some("pending")) => system.rollback_pending = true,
                (Some("restart"), Some("yes")) => system.restart = true,
                (Some("boot-kernel"), Some(release)) => {
                    system.boot_kernel = KernelRelease::parse(release);
                }
                (Some("previous-kernel"), Some(release)) => {
                    system.previous_kernel = KernelRelease::parse(release);
                }
                (Some("recovery-key"), Some(key)) => system.recovery_key = RecoveryKey::parse(key),
                (Some("snapshot"), Some(name)) => system.points.push(Point {
                    name: name.to_owned(),
                    kernel: match words.next() {
                        Some("previous") => KernelAfter::Previous,
                        Some("none") => KernelAfter::Missing,
                        _ => KernelAfter::Keep,
                    },
                }),
                _ => {}
            }
        }
        system.points.reverse();
        system
    }

    /// 다시 시작하면 바뀌는 커널
    pub fn pending_kernel(&self, running: Option<&KernelRelease>) -> Option<u32> {
        let boot = self.boot_kernel.as_ref()?;
        (running? != boot).then_some(boot.build)
    }
}

/// 도우미가 실패한 까닭
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperError {
    /// 인증 창에서 취소했다 (pkexec 126)
    Dismissed,
    /// 관리자가 아니거나 암호를 맞히지 못했다 (pkexec 127)
    NotAuthorized,
    /// 다른 설치가 도는 중이다
    Busy,
    /// 이미 되돌려 다시 시작을 기다린다
    Pending,
    /// 그 커널이 이제 없다
    KernelGone,
    Other(String),
}

/// `pkexec update-control 인자…`. 표준 출력을 돌려준다
async fn helper(arguments: &[&str]) -> Result<String, HelperError> {
    let other = |err: glib::Error| HelperError::Other(err.message().to_owned());
    let mut argv: Vec<&OsStr> = vec![OsStr::new("pkexec"), OsStr::new(HELPER)];
    argv.extend(arguments.iter().map(OsStr::new));
    let process = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(other)?;
    let (stdout, stderr) = process.communicate_utf8_future(None).await.map_err(other)?;
    let stderr = stderr.map(|text| text.to_string()).unwrap_or_default();
    let status = process.has_exited().then(|| process.exit_status());
    if status == Some(0) {
        return Ok(stdout.map(|text| text.to_string()).unwrap_or_default());
    }
    Err(helper_error(status, &stderr))
}

fn helper_error(status: Option<i32>, stderr: &str) -> HelperError {
    // 까닭은 마지막 줄에 있다 ("update-control: …")
    let message = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    match status {
        Some(3) => HelperError::Busy,
        Some(4) => HelperError::Pending,
        Some(5) => HelperError::KernelGone,
        Some(126) => HelperError::Dismissed,
        Some(127) if message.is_empty() || stderr.contains("Not authorized") => {
            HelperError::NotAuthorized
        }
        _ => HelperError::Other(message.to_owned()),
    }
}

/// 되돌릴 시점, 커널, 다시 시작해야 하는지. 묻지 않고 된다
pub async fn system() -> Result<System, HelperError> {
    helper(&["status"]).await.map(|text| System::parse(&text))
}

/// 깔려 있는 buntOS의 판
pub async fn installed_version() -> Option<String> {
    let process = gio::Subprocess::newv(
        &["dpkg-query", "--show", "--showformat=${Version}", DESKTOP].map(OsStr::new),
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .ok()?;
    let (stdout, _) = process.communicate_utf8_future(None).await.ok()?;
    stdout
        .map(|text| text.trim().to_owned())
        .filter(|version| !version.is_empty())
}

/// 다음 부팅부터 그 시점으로 돌린다. 관리자 인증을 묻는다
pub async fn roll_back(point: &Point) -> Result<(), HelperError> {
    helper(&["rollback", &point.name]).await.map(|_| ())
}

/// 다음 부팅의 커널을 이전 커널로 바꾼다. 관리자 인증을 묻는다
pub async fn use_previous_kernel(build: u32) -> Result<(), HelperError> {
    helper(&["previous-kernel", &build.to_string()])
        .await
        .map(|_| ())
}

/// apt가 한 번 돌 때 한 일
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Change {
    /// 시작한 때 YYYYMMDDHHMMSS (기기 시각)
    start: String,
    /// 사람이 고른 것만. 딸려 온 의존성(automatic)은 세지 않는다
    installed: Vec<String>,
    upgraded: Vec<String>,
    removed: Vec<String>,
}

/// 어느 동안 바뀐 것
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changes {
    /// buntOS 자체 컴포넌트가 바뀌었다
    pub buntos: bool,
    /// 깐 커널의 빌드 번호 가운데 가장 새것
    pub kernel: Option<u32>,
    pub installed: Vec<String>,
    pub upgraded: usize,
    pub removed: Vec<String>,
}

/// apt의 기록을 읽는다. 옛것부터다
pub fn history() -> Vec<Change> {
    let mut changes = parse_history(&read_gzip(Path::new(HISTORY_ROTATED)).unwrap_or_default());
    changes.extend(parse_history(
        &std::fs::read_to_string(HISTORY).unwrap_or_default(),
    ));
    changes
}

fn read_gzip(path: &Path) -> Option<String> {
    let file = gio::File::for_path(path)
        .read(gio::Cancellable::NONE)
        .ok()?;
    let unzip = gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip);
    let mut text = String::new();
    gio::ConverterInputStream::new(&file, &unzip)
        .into_read()
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// 숫자만 이어 붙인다. 스냅숏 이름과 기록의 시각을 같은 꼴로 만든다
fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// 기록은 빈 줄로 나뉜 묶음이고, 줄마다 `이름: 값`이다. 목록은 `꾸러미:아키텍처 (판, …), …`이다
fn parse_history(text: &str) -> Vec<Change> {
    text.split("\n\n")
        .filter_map(|block| {
            let mut change = Change::default();
            for line in block.lines() {
                let Some((key, value)) = line.split_once(": ") else {
                    continue;
                };
                match key {
                    "Start-Date" => change.start = digits(value),
                    "Install" | "Reinstall" => change.installed.extend(package_names(value)),
                    "Upgrade" | "Downgrade" => change.upgraded.extend(package_names(value)),
                    "Remove" | "Purge" => change.removed.extend(package_names(value)),
                    _ => {}
                }
            }
            (!change.start.is_empty()).then_some(change)
        })
        .collect()
}

fn package_names(list: &str) -> impl Iterator<Item = String> {
    list.split("), ").filter_map(|entry| {
        let (package, details) = entry.split_once(" (")?;
        let automatic = details.trim_end_matches(')').ends_with("automatic");
        (!automatic).then(|| package.split(':').next().unwrap_or(package).to_owned())
    })
}

/// 이 시점을 만들고 나서 다음 시점까지 바뀐 것. 무엇을 하기 전의 상태인지 알려 준다. 가장 새 시점은 지금까지다
pub fn changes_after(point: &Point, next: Option<&Point>, history: &[Change]) -> Changes {
    let (from, to) = (point.stamp(), next.map(Point::stamp));
    merge(
        history.iter().filter(|change| {
            change.start >= from && to.as_ref().is_none_or(|to| change.start < *to)
        }),
    )
}

/// 이번에 켠 뒤에 바뀐 것
pub fn changes_since_boot(history: &[Change]) -> Changes {
    let booted = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|text| text.split('.').next()?.parse::<i32>().ok())
        .and_then(|uptime| {
            let now = glib::DateTime::now_local().ok()?;
            let booted = now.add_seconds(-f64::from(uptime)).ok()?;
            booted.format("%Y%m%d%H%M%S").ok()
        });
    booted.map_or_else(Changes::default, |booted| {
        merge(
            history
                .iter()
                .filter(|change| change.start.as_str() >= booted.as_str()),
        )
    })
}

/// 여러 번 한 것을 합친다. 깔았다 지운 것처럼 되돌아온 것은 세지 않는다
fn merge<'a>(history: impl Iterator<Item = &'a Change>) -> Changes {
    let mut installed = BTreeSet::new();
    let mut upgraded = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for change in history {
        for name in &change.installed {
            if !removed.remove(name) {
                installed.insert(name.clone());
            }
        }
        for name in &change.upgraded {
            if !installed.contains(name) {
                upgraded.insert(name.clone());
            }
        }
        for name in &change.removed {
            upgraded.remove(name);
            if !installed.remove(name) {
                removed.insert(name.clone());
            }
        }
    }
    let mut changes = Changes::default();
    let mut ours = |name: &String| {
        if let Some(build) = kernel_build(name) {
            changes.kernel = changes.kernel.max(Some(build));
            return true;
        }
        let component = is_buntos(name);
        changes.buntos |= component;
        component
    };
    installed.retain(|name| !ours(name));
    upgraded.retain(|name| !ours(name));
    // 옛 커널을 지운 것은 알릴 일이 아니다
    removed.retain(|name| kernel_build(name).is_none());
    changes.installed = installed.into_iter().collect();
    changes.upgraded = upgraded.len();
    changes.removed = removed.into_iter().collect();
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str) -> Point {
        Point {
            name: name.to_owned(),
            kernel: KernelAfter::Keep,
        }
    }

    #[test]
    fn reads_what_the_helper_says() {
        let system = System::parse(
            "boot-kernel 7.2.12-tb375fc-395\n\
             previous-kernel 7.2.12-tb375fc-393\n\
             restart yes\n\
             snapshots yes\n\
             min-free-gb 3\n\
             home apart\n\
             snapshot apt-20261211-192144 none\n\
             snapshot apt-20261212-093000 previous\n\
             snapshot apt-20261213-093000 keep\n",
        );
        let points: Vec<_> = system
            .points
            .iter()
            .map(|point| (point.name.as_str(), point.kernel))
            .collect();
        assert_eq!(
            points,
            [
                ("apt-20261213-093000", KernelAfter::Keep),
                ("apt-20261212-093000", KernelAfter::Previous),
                ("apt-20261211-192144", KernelAfter::Missing),
            ]
        );
        assert!(system.home_apart && system.restart && !system.rollback_pending);
        assert_eq!(system.min_free_gb, 3);
        let running = KernelRelease::parse("7.2.12-tb375fc-393");
        assert_eq!(system.pending_kernel(running.as_ref()), Some(395));
        assert_eq!(system.previous_kernel, running);
        let running = KernelRelease::parse("7.2.12-tb375fc-395");
        assert_eq!(system.pending_kernel(running.as_ref()), None);
    }

    #[test]
    fn a_board_without_a_boot_image_says_nothing_about_kernels() {
        let system = System::parse("snapshots yes\nhome inside\nsnapshot apt-20261211-192144\n");
        assert_eq!(system.points[0].kernel, KernelAfter::Keep);
        assert_eq!(system.boot_kernel, None);
        assert_eq!(system.recovery_key, None);
        let running = KernelRelease::parse("7.2.12-2-amd64");
        assert_eq!(system.pending_kernel(running.as_ref()), None);
        assert_eq!(System::parse("snapshots no\n"), System::default());
    }

    #[test]
    fn the_board_says_which_key_opens_recovery() {
        let key = |text| System::parse(text).recovery_key;
        assert_eq!(
            key("recovery-key volume-down\n"),
            Some(RecoveryKey::VolumeDown)
        );
        assert_eq!(key("recovery-key volume-up\n"), Some(RecoveryKey::VolumeUp));
        assert_eq!(key("recovery-key home\n"), None);
    }

    #[test]
    fn a_point_knows_when_it_was_made() {
        let time = point("apt-20261211-092144").time().unwrap();
        assert_eq!(time.format("%F %T").unwrap(), "2026-12-11 09:21:44");
        assert!(point("apt-2026").time().is_none());
    }

    #[test]
    fn helper_failures_have_a_reason() {
        assert_eq!(helper_error(Some(126), ""), HelperError::Dismissed);
        assert_eq!(
            helper_error(
                Some(127),
                "Error executing command as another user: Not authorized\n\nThis incident has been reported.\n"
            ),
            HelperError::NotAuthorized
        );
        assert_eq!(helper_error(Some(3), ""), HelperError::Busy);
        assert_eq!(
            helper_error(Some(1), "note\nupdate-control: cannot open the lock\n\n"),
            HelperError::Other("update-control: cannot open the lock".to_owned())
        );
        // 신호로 끝났다
        assert_eq!(helper_error(None, ""), HelperError::Other(String::new()));
    }

    const LOG: &str = "
Start-Date: 2026-12-10  08:00:00
Commandline: apt-get install vlc
Install: vlc:arm64 (3.0.23-1), libvlc5:arm64 (3.0.23-1, automatic)
End-Date: 2026-12-10  08:00:09

Start-Date: 2026-12-11  19:21:50
Commandline: packagekit role='update-packages'
Requested-By: user (1000)
Install: libnew1:arm64 (1.0-1, automatic)
Upgrade: buntos-desktop:arm64 (1.0.5+r1000.gaaa, 1.0.6+r1020.gbbb), openssl:arm64 (3.6-1, 3.6-2), bash:arm64 (5.3-3, 5.3-4)
Remove: libold1:arm64 (0.9-1)
End-Date: 2026-12-11  19:23:02

Start-Date: 2026-12-12  09:30:05
Install: buntos-tb375fc-kernel-395:arm64 (7.2.12-395), buntos-tb375fc-board:arm64 (1.0.6+r1020.gbbb), mpv:arm64 (0.40-1), cmus:arm64 (2.12)
Upgrade: openssl:arm64 (3.6-2, 3.6-3)
End-Date: 2026-12-12  09:31:00

Start-Date: 2026-12-12  10:00:00
Remove: cmus:arm64 (2.12), buntos-tb375fc-kernel-391:arm64 (7.2.12-391)
End-Date: 2026-12-12  10:00:03
";

    #[test]
    fn changes_are_counted_from_the_point_on() {
        let history = parse_history(LOG);
        assert_eq!(history.len(), 4);
        let (first, second) = (point("apt-20261211-192144"), point("apt-20261212-093000"));
        // 첫 시점은 다음 시점 앞까지
        assert_eq!(
            changes_after(&first, Some(&second), &history),
            Changes {
                buntos: true,
                upgraded: 2,
                removed: vec!["libold1".to_owned()],
                ..Changes::default()
            }
        );
        // 다음 시점이 없으면 지금까지. 두 번 올린 openssl은 한 번 센다
        assert_eq!(
            changes_after(&first, None, &history),
            Changes {
                buntos: true,
                kernel: Some(395),
                installed: vec!["mpv".to_owned()],
                upgraded: 2,
                removed: vec!["libold1".to_owned()],
            }
        );
        assert_eq!(
            changes_after(&second, None, &history),
            Changes {
                buntos: true,
                kernel: Some(395),
                installed: vec!["mpv".to_owned()],
                upgraded: 1,
                removed: vec![],
            }
        );
        assert_eq!(
            changes_after(&point("apt-20261213-000000"), None, &history),
            Changes::default()
        );
    }

    #[test]
    fn what_was_undone_is_not_a_change() {
        let history = parse_history(
            "Start-Date: 2026-12-12  09:00:00\nInstall: mpv:arm64 (0.40-1)\n\n\
             Start-Date: 2026-12-12  09:10:00\nPurge: mpv:arm64 (0.40-1), foot:arm64 (1.2)\n\n\
             Start-Date: 2026-12-12  09:20:00\nInstall: foot:arm64 (1.2)\n",
        );
        assert_eq!(
            changes_after(&point("apt-20261212-085959"), None, &history),
            Changes::default()
        );
    }
}
