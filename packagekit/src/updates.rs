// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 업데이트 목록을 사람에게 보일 것으로 가른다: buntOS 자체 컴포넌트, 나머지 패키지, 커널.
//!
//! 자체 컴포넌트 넷은 늘 같은 판으로 함께 나오므로(tools/package) 하나로 센다. 커널은 빌드마다 꾸러미 이름이
//! 달라(`buntos-<보드>-kernel-<빌드>`) apt의 업데이트에 오지 않는다. 이름으로 찾아 지금 것보다 새 빌드가 있는지 본다.
//! 커널 꾸러미를 깔면 부트 이미지를 굽는 일까지 꾸러미가 하고(buntos-bootimg), 깔 때는 사람이 고른다(설치기·복구
//! 설계안 7.2절)

use crate::{Failure, PackageLine, Watch, info};

/// 자체 컴포넌트 꾸러미 (tools/package)
pub const COMPONENTS: [&str; 4] = [
    "buntos-desktop",
    "buntos-agent",
    "buntos-face",
    "buntos-foot",
];
/// 세션이 쓰는 라이브러리를 의존성으로 잡아 둔 꾸러미 (apt-guard). 이것이 지워지면 다음 로그인에 화면이 뜨지 않을 수 있다
const RUNTIME: &str = "buntos-runtime";

/// 업데이트할 패키지 하나
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub name: String,
    pub version: String,
    pub security: bool,
}

/// 지금 할 수 있는 업데이트
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Updates {
    /// buntOS 자체 컴포넌트의 새 판
    pub buntos: Option<String>,
    /// 나머지 패키지 (이름 차례)
    pub packages: Vec<Update>,
    /// 업데이트하면서 지우는 패키지 (이름 차례)
    pub removals: Vec<String>,
    /// update_packages에 넘길 패키지 ID
    pub ids: Vec<String>,
}

impl Updates {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// 미리 해 보니 지운다는 패키지를 더한다. 목록을 읽은 뒤 바뀐 것이 있으면 목록에는 없다
    pub fn add_removals(&mut self, lines: &[PackageLine]) {
        self.removals.extend(crate::plan(lines).remove);
        self.removals.sort();
        self.removals.dedup();
    }

    pub fn security_count(&self) -> usize {
        self.packages
            .iter()
            .filter(|update| update.security)
            .count()
    }

    /// 업데이트하면 buntOS가 지워지는가. 저장소의 패키지가 서로 맞지 않을 때(Debian이 라이브러리를 갈아타는 며칠)
    /// 생길 수 있고, 그때는 하지 않는다
    pub fn removes_buntos(&self) -> bool {
        self.removals
            .iter()
            .any(|name| name == RUNTIME || COMPONENTS.contains(&name.as_str()))
    }
}

/// get_updates의 줄을 가른다
pub fn sort(lines: &[PackageLine]) -> Updates {
    let mut updates = Updates::default();
    for line in lines {
        match line.info {
            info::LOW
            | info::ENHANCEMENT
            | info::NORMAL
            | info::BUGFIX
            | info::IMPORTANT
            | info::SECURITY
            | info::CRITICAL
            | info::INSTALL
            | info::INSTALLING => {
                if COMPONENTS.contains(&line.name()) {
                    updates.buntos = Some(line.version().to_owned());
                } else {
                    updates.packages.push(Update {
                        name: line.name().to_owned(),
                        version: line.version().to_owned(),
                        security: line.info == info::SECURITY,
                    });
                }
            }
            info::REMOVE | info::REMOVING | info::OBSOLETE | info::OBSOLETING => {
                updates.removals.push(line.name().to_owned());
            }
            // 막힌 것(BLOCKED)과 낮은 판으로 바꾸는 것(DOWNGRADE)은 PackageKit도 하지 않는다
            _ => continue,
        }
        updates.ids.push(line.id.clone());
    }
    updates.packages.sort_by(|a, b| a.name.cmp(&b.name));
    updates.packages.dedup();
    updates.removals.sort();
    updates.removals.dedup();
    updates
}

/// 자체 컴포넌트의 판에서 사람에게 보일 부분. `0.1.0+r1020.g1a2b3c4d5e6f`의 뒤는 커밋이라 뗀다
pub fn short_version(version: &str) -> &str {
    version
        .split_once(".g")
        .map_or(version, |(version, _commit)| version)
}

/// 빌드 번호가 붙은 우리 커널. 이름은 `<커널 판>-<보드>-<빌드>`(예: 7.2.12-tb375fc-393)다
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelRelease {
    pub board: String,
    pub build: u32,
}

impl KernelRelease {
    /// `uname -r`이나 boot.info의 release. 우리 커널이 아니면(데스크톱의 Debian 커널) None이다
    pub fn parse(release: &str) -> Option<Self> {
        let mut parts = release.trim().rsplitn(3, '-');
        let build = parse_build(parts.next()?)?;
        let board = parts.next()?;
        let version = parts.next()?;
        // Debian의 이름(7.2.12-2-arm64, 7.2.12-arm64-16k)과 헷갈리지 않게 보드 이름을 글자로 시작하게 한다
        let named = board.starts_with(|c: char| c.is_ascii_lowercase())
            && board
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        (named && version.starts_with(|c: char| c.is_ascii_digit())).then(|| Self {
            board: board.to_owned(),
            build,
        })
    }

    /// 이 보드의 커널 꾸러미 이름에서 빌드 번호를 뺀 앞부분
    fn package_prefix(&self) -> String {
        format!("buntos-{}-kernel-", self.board)
    }
}

fn parse_build(text: &str) -> Option<u32> {
    let digits = !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    (digits && !text.starts_with('0'))
        .then(|| text.parse().ok())
        .flatten()
}

/// 저장소에 있는 새 커널
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kernel {
    pub build: u32,
    /// install_packages에 넘길 패키지 ID
    pub id: String,
}

/// 저장소에서 지금 커널보다 새 빌드를 찾는다. 가장 새것 하나다
pub async fn newer_kernel(
    current: &KernelRelease,
    watch: &Watch,
) -> Result<Option<Kernel>, Failure> {
    let lines = crate::search_names(&current.package_prefix(), watch).await?;
    Ok(newest_kernel(&lines, current))
}

/// 이미 깐 것(INSTALLED)은 고르지 않는다. 깔았다가 이전 커널로 돌아온 것이고, 그 커널은 되돌리기에 남아 있다
fn newest_kernel(lines: &[PackageLine], current: &KernelRelease) -> Option<Kernel> {
    let prefix = current.package_prefix();
    lines
        .iter()
        .filter(|line| line.info == info::AVAILABLE)
        .filter_map(|line| {
            let build = parse_build(line.name().strip_prefix(&prefix)?)?;
            (build > current.build).then(|| Kernel {
                build,
                id: line.id.clone(),
            })
        })
        .max_by_key(|kernel| kernel.build)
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
    fn our_components_count_as_one() {
        let updates = sort(&[
            line(info::NORMAL, "buntos-desktop;0.1.0+r1020.gabc;arm64;buntos"),
            line(info::NORMAL, "buntos-agent;0.1.0+r1020.gabc;arm64;buntos"),
            line(info::SECURITY, "openssl;3.6-2;arm64;debian"),
            line(info::NORMAL, "bash;5.3-4;arm64;debian"),
            line(info::INSTALL, "libnew;1;arm64;debian"),
            line(info::REMOVE, "libold;1;arm64;installed"),
            line(info::BLOCKED, "stuck;2;arm64;debian"),
            line(info::DOWNGRADE, "older;1;arm64;debian"),
        ]);
        assert_eq!(updates.buntos.as_deref(), Some("0.1.0+r1020.gabc"));
        let names: Vec<&str> = updates.packages.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["bash", "libnew", "openssl"]);
        assert_eq!(updates.security_count(), 1);
        assert_eq!(updates.removals, ["libold"]);
        // 막힌 것과 낮은 판은 부탁하지 않는다
        assert_eq!(updates.ids.len(), 6);
        assert!(!updates.removes_buntos());
    }

    #[test]
    fn blocked_updates_alone_are_nothing_to_do() {
        assert!(sort(&[line(info::BLOCKED, "stuck;2;arm64;debian")]).is_empty());
    }

    #[test]
    fn an_update_that_removes_buntos_is_noticed() {
        for name in ["buntos-desktop", "buntos-runtime"] {
            let updates = sort(&[line(info::REMOVE, &format!("{name};1;arm64;installed"))]);
            assert!(updates.removes_buntos(), "{name}");
        }
    }

    #[test]
    fn a_rehearsal_can_add_removals() {
        let mut updates = sort(&[
            line(info::NORMAL, "bash;5.3-4;arm64;debian"),
            line(info::REMOVE, "libold;1;arm64;installed"),
        ]);
        updates.add_removals(&[
            line(info::UPDATING, "bash;5.3-4;arm64;debian"),
            line(info::REMOVING, "libold;1;arm64;installed"),
            line(info::REMOVING, "buntos-runtime;1;arm64;installed"),
        ]);
        assert_eq!(updates.removals, ["buntos-runtime", "libold"]);
        assert!(updates.removes_buntos());
    }

    #[test]
    fn versions_lose_their_commit() {
        assert_eq!(short_version("0.1.0+r1020.g1a2b3c4d5e6f"), "0.1.0+r1020");
        assert_eq!(short_version("5.3-4"), "5.3-4");
    }

    #[test]
    fn only_our_kernels_have_a_build() {
        let ours = KernelRelease::parse("7.2.12-tb375fc-393\n").unwrap();
        assert_eq!((ours.board.as_str(), ours.build), ("tb375fc", 393));
        for other in [
            "7.2.12-2-arm64",
            "7.2.12+deb14-arm64-16k",
            "7.2.12-tb375fc",
            "7.2-1-2",
            "6.8.0-1021-gke",
            "tb375fc-393",
            "",
        ] {
            assert_eq!(KernelRelease::parse(other), None, "{other}");
        }
    }

    #[test]
    fn the_newest_kernel_wins() {
        let current = KernelRelease::parse("7.2.12-tb375fc-393").unwrap();
        let lines = [
            line(
                info::INSTALLED,
                "buntos-tb375fc-kernel-393;7.2.12-393;arm64;installed",
            ),
            line(
                info::AVAILABLE,
                "buntos-tb375fc-kernel-391;7.2.12-391;arm64;buntos",
            ),
            line(
                info::AVAILABLE,
                "buntos-tb375fc-kernel-395;7.2.12-395;arm64;buntos",
            ),
            line(
                info::AVAILABLE,
                "buntos-tb375fc-kernel-1002;7.2.13-1002;arm64;buntos",
            ),
            line(
                info::AVAILABLE,
                "buntos-tb375fc-kernel-headers;1;arm64;buntos",
            ),
            // 다른 보드의 커널은 번호가 커도 이 기기의 것이 아니다
            line(
                info::AVAILABLE,
                "buntos-tb371fc-kernel-2000;7.3.6-2000;arm64;buntos",
            ),
        ];
        let newest = newest_kernel(&lines, &current).unwrap();
        assert_eq!(newest.build, 1002);
        assert!(newest.id.starts_with("buntos-tb375fc-kernel-1002;"));
        // 이미 깔려 있는 것은 새것이 아니다
        let installed = [line(
            info::INSTALLED,
            "buntos-tb375fc-kernel-395;7.2.12-395;arm64;installed",
        )];
        assert_eq!(newest_kernel(&installed, &current), None);
    }
}
