// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 업데이트 목록을 사람에게 보일 것으로 가른다: buntOS, 나머지 패키지(앱과 시스템 부품), 커널.
//!
//! buntOS와 나머지는 따로 설치한다. 나머지는 Debian의 것이라 한 번에 수백 개가 바뀌기도 하고 저장소가 며칠씩 서로 맞지
//! 않기도 하는데, 그것이 buntOS의 새 판을 막지 않게 한다.
//!
//! buntOS 저장소의 패키지는 모두 이름이 `buntos-`로 시작하고(보드의 apt 고정이 그것만 받는다) 같은 판으로 함께 나오므로
//! 하나로 센다. 커널은 빌드마다 꾸러미 이름이 달라(`buntos-<보드>-kernel-<빌드>`) apt의 업데이트에 오지 않는다. 이름으로 찾아
//! 지금 것보다 새 빌드가 있는지 본다. 커널 꾸러미를 깔면 부트 이미지를 굽는 일까지 꾸러미가 하고(buntos-bootimg), 깔 때는
//! 사람이 고른다(설치기·복구 설계안 7.2절). 보드 파일의 꾸러미(`buntos-<보드>-board`)도 그것 없이 나온 이미지에서는 apt의
//! 업데이트에 오지 않으므로 이름으로 찾아 한 번 깐다

use crate::{Failure, PackageLine, Watch, info};

/// buntOS 저장소의 꾸러미 이름은 이것으로 시작한다
const PREFIX: &str = "buntos-";
/// 화면과 셸. buntOS의 판은 이 꾸러미의 판이다
pub const DESKTOP: &str = "buntos-desktop";
/// 세션이 쓰는 라이브러리를 의존성으로 잡아 둔 꾸러미 (apt-guard). 이것이 지워지면 다음 로그인에 화면이 뜨지 않을 수 있다
const RUNTIME: &str = "buntos-runtime";

/// buntOS의 꾸러미인가. 커널도 그렇다
pub fn is_buntos(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// 커널 꾸러미(`buntos-<보드>-kernel-<빌드>`)면 빌드 번호
pub fn kernel_build(name: &str) -> Option<u32> {
    let (_board, build) = name.strip_prefix(PREFIX)?.split_once("-kernel-")?;
    parse_build(build)
}

/// 업데이트할 패키지 하나
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub name: String,
    pub version: String,
    pub security: bool,
}

/// 한 번에 설치할 것
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Batch {
    /// 새 판이 나온 패키지 (이름 차례)
    pub packages: Vec<Update>,
    /// 설치하면서 지우는 패키지 (이름 차례)
    pub removals: Vec<String>,
    /// update_packages에 넘길 패키지 ID. 새로 깔리거나 지워지는 것은 apt가 정하므로 넣지 않는다
    pub ids: Vec<String>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// 미리 해 본 결과에서 지우는 패키지를 옮긴다. 업데이트 목록은 모두 한꺼번에 할 때의 것이라 이 묶음만 할 때와 다르다
    pub fn set_removals(&mut self, simulated: &[PackageLine]) {
        self.removals = crate::plan(simulated).remove;
        self.tidy();
    }

    pub fn security_count(&self) -> usize {
        self.packages
            .iter()
            .filter(|update| update.security)
            .count()
    }

    fn tidy(&mut self) {
        self.packages.sort_by(|a, b| a.name.cmp(&b.name));
        self.packages.dedup();
        self.removals.sort();
        self.removals.dedup();
    }
}

/// 지금 할 수 있는 업데이트
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Updates {
    pub buntos: Batch,
    /// 앱과 시스템 부품: buntOS가 아닌 패키지 모두
    pub parts: Batch,
}

impl Updates {
    /// 새 buntOS의 판
    pub fn version(&self) -> Option<&str> {
        let mut packages = self.buntos.packages.iter();
        packages
            .find(|update| update.name == DESKTOP)
            .map(|update| update.version.as_str())
    }

    /// buntOS의 새 판이 이 기기의 패키지와 맞지 않아, 설치하면 buntOS가 지워지는가
    pub fn buntos_is_broken(&self) -> bool {
        self.buntos
            .removals
            .iter()
            .any(|name| name == DESKTOP || name == RUNTIME)
    }

    /// 앱과 시스템 부품을 설치하면 buntOS의 것이 지워지는가. Debian이 라이브러리를 갈아타는 며칠 동안 그럴 수 있고,
    /// 그때는 하지 않는다. 옛 커널은 지워도 된다
    pub fn parts_break_buntos(&self) -> bool {
        self.parts
            .removals
            .iter()
            .any(|name| is_buntos(name) && kernel_build(name).is_none())
    }
}

/// get_updates의 줄을 가른다. 딸려서 새로 깔리는 것(INSTALL)은 세지 않고, 막힌 것(BLOCKED)과 낮은 판으로 바꾸는
/// 것(DOWNGRADE)은 PackageKit도 하지 않는다
pub fn sort(lines: &[PackageLine]) -> Updates {
    let mut updates = Updates::default();
    let mut removals = Vec::new();
    for line in lines {
        match line.info {
            info::LOW
            | info::ENHANCEMENT
            | info::NORMAL
            | info::BUGFIX
            | info::IMPORTANT
            | info::SECURITY
            | info::CRITICAL => {
                let batch = if is_buntos(line.name()) {
                    &mut updates.buntos
                } else {
                    &mut updates.parts
                };
                batch.packages.push(Update {
                    name: line.name().to_owned(),
                    version: line.version().to_owned(),
                    security: line.info == info::SECURITY,
                });
                batch.ids.push(line.id.clone());
            }
            info::REMOVE | info::REMOVING | info::OBSOLETE | info::OBSOLETING => {
                removals.push(line.name().to_owned());
            }
            _ => {}
        }
    }
    // 지워지는 것은 거의 늘 Debian이 라이브러리를 갈아타서다
    if !updates.parts.is_empty() {
        updates.parts.removals = removals;
    }
    updates.buntos.tidy();
    updates.parts.tidy();
    updates
}

/// buntOS의 판을 사람이 부르는 번호와 빌드로 가른다: `1.0.6+r1020.g1a2b3c4d5e6f`는 1.0.6과 r1020이다. 뒤는 커밋이다
pub fn split_version(version: &str) -> (&str, &str) {
    let (number, rest) = version.split_once('+').unwrap_or((version, ""));
    let build = rest.split_once('.').map_or(rest, |(build, _commit)| build);
    (number, build)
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

/// 이 보드의 것 가운데 이름으로 찾아야 하는 것
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BoardOffers {
    /// 지금 것보다 새 커널
    pub kernel: Option<Kernel>,
    /// 보드 파일의 꾸러미(`buntos-<보드>-board`)가 아직 없으면 그 패키지 ID. install_packages로 한 번 깔면 그 뒤로는
    /// 업데이트에 온다. buntos-desktop은 보드를 가리지 않아 이것에 기댈 수 없다
    pub support: Option<String>,
}

/// 저장소에서 이 보드의 새 커널과 아직 없는 보드 꾸러미를 찾는다. 커널을 따로 다루지 않는 기기면 kernel이 None이다
pub async fn board_offers(
    board: &str,
    kernel: Option<&KernelRelease>,
    watch: &Watch,
) -> Result<BoardOffers, Failure> {
    let lines = crate::search_names(&format!("{PREFIX}{board}-"), watch).await?;
    Ok(BoardOffers {
        kernel: kernel.and_then(|current| newest_kernel(&lines, current)),
        support: missing_support(&lines, board),
    })
}

/// 가장 새 빌드 하나. 이미 깐 것(INSTALLED)은 고르지 않는다. 깔았다가 이전 커널로 돌아온 것이고, 그 커널은 되돌리기에 남아
/// 있다
fn newest_kernel(lines: &[PackageLine], current: &KernelRelease) -> Option<Kernel> {
    let prefix = format!("{PREFIX}{}-", current.board);
    lines
        .iter()
        .filter(|line| line.info == info::AVAILABLE && line.name().starts_with(&prefix))
        .filter_map(|line| {
            let build = kernel_build(line.name())?;
            (build > current.build).then(|| Kernel {
                build,
                id: line.id.clone(),
            })
        })
        .max_by_key(|kernel| kernel.build)
}

fn missing_support(lines: &[PackageLine], board: &str) -> Option<String> {
    let name = format!("{PREFIX}{board}-board");
    let mut found = lines.iter().filter(|line| line.name() == name);
    let line = found.next()?;
    let installed = line.info == info::INSTALLED || found.any(|line| line.info == info::INSTALLED);
    (!installed).then(|| line.id.clone())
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
    fn buntos_and_the_rest_are_installed_apart() {
        let updates = sort(&[
            line(info::NORMAL, "buntos-desktop;1.0.6+r1020.gabc;arm64;buntos"),
            line(info::NORMAL, "buntos-agent;1.0.6+r1020.gabc;arm64;buntos"),
            line(
                info::NORMAL,
                "buntos-tb375fc-board;1.0.6+r1020.gabc;arm64;buntos",
            ),
            line(info::SECURITY, "openssl;3.6-2;arm64;debian"),
            line(info::NORMAL, "bash;5.3-4;arm64;debian"),
            line(info::INSTALL, "libnew;1;arm64;debian"),
            line(info::REMOVE, "libold;1;arm64;installed"),
            line(info::BLOCKED, "stuck;2;arm64;debian"),
            line(info::DOWNGRADE, "older;1;arm64;debian"),
        ]);
        let names = |batch: &Batch| -> Vec<String> {
            batch.packages.iter().map(|u| u.name.clone()).collect()
        };
        assert_eq!(updates.version(), Some("1.0.6+r1020.gabc"));
        assert_eq!(
            names(&updates.buntos),
            ["buntos-agent", "buntos-desktop", "buntos-tb375fc-board"]
        );
        assert_eq!(updates.buntos.ids.len(), 3);
        assert_eq!(names(&updates.parts), ["bash", "openssl"]);
        assert_eq!(updates.parts.security_count(), 1);
        assert_eq!(updates.parts.removals, ["libold"]);
        // 딸려 오는 것은 apt가 정하고, 막힌 것과 낮은 판은 하지 않는다
        assert_eq!(
            updates.parts.ids,
            ["openssl;3.6-2;arm64;debian", "bash;5.3-4;arm64;debian"]
        );
        assert!(!updates.buntos_is_broken() && !updates.parts_break_buntos());
    }

    #[test]
    fn nothing_new_is_nothing_to_do() {
        for lines in [
            vec![line(info::BLOCKED, "stuck;2;arm64;debian")],
            // buntOS의 새 판이 부르는 것뿐이면 부품의 업데이트가 아니다
            vec![
                line(info::NORMAL, "buntos-desktop;1.0.6+r1020.gabc;arm64;buntos"),
                line(info::INSTALL, "libnew;1;arm64;debian"),
                line(info::REMOVE, "libold;1;arm64;installed"),
            ],
        ] {
            assert!(sort(&lines).parts.is_empty());
        }
    }

    #[test]
    fn an_update_that_removes_buntos_is_noticed() {
        let bash = line(info::NORMAL, "bash;5.3-4;arm64;debian");
        for (name, broken) in [
            ("buntos-desktop", true),
            ("buntos-runtime", true),
            ("buntos-mesa", true),
            ("buntos-tb375fc-kernel-391", false),
            ("libold", false),
        ] {
            let removed = |info| line(info, &format!("{name};1;arm64;installed"));
            let listed = sort(&[bash.clone(), removed(info::REMOVE)]);
            let mut simulated = sort(std::slice::from_ref(&bash));
            simulated.parts.set_removals(&[
                line(info::UPDATING, "bash;5.3-4;arm64;debian"),
                removed(info::REMOVING),
            ]);
            for updates in [listed, simulated] {
                assert_eq!(updates.parts.removals, [name]);
                assert_eq!(updates.parts_break_buntos(), broken, "{name}");
                assert!(!updates.buntos_is_broken());
            }
        }
        // buntOS의 새 판이 제 꾸러미 하나를 없애는 것은 막지 않는다
        let ours = line(info::NORMAL, "buntos-desktop;1.0.6;arm64;buntos");
        for (name, broken) in [("buntos-runtime", true), ("buntos-foot", false)] {
            let mut updates = sort(std::slice::from_ref(&ours));
            updates
                .buntos
                .set_removals(&[line(info::REMOVING, &format!("{name};1;arm64;installed"))]);
            assert_eq!(updates.buntos_is_broken(), broken, "{name}");
        }
    }

    #[test]
    fn versions_have_a_number_and_a_build() {
        assert_eq!(
            split_version("1.0.6+r1020.g1a2b3c4d5e6f"),
            ("1.0.6", "r1020")
        );
        assert_eq!(
            split_version("1.0.6+r1020.g1a2b3c4d5e6f+dirty"),
            ("1.0.6", "r1020")
        );
        assert_eq!(split_version("1.0.6"), ("1.0.6", ""));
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

    #[test]
    fn the_board_package_is_offered_until_it_is_installed() {
        let id = "buntos-tb375fc-board;1.0.6+r1020.gabc;arm64;buntos";
        let kernel = "buntos-tb375fc-kernel-395;7.2.12-395;arm64;buntos";
        let available = [line(info::AVAILABLE, kernel), line(info::AVAILABLE, id)];
        assert_eq!(missing_support(&available, "tb375fc").as_deref(), Some(id));
        assert_eq!(missing_support(&available, "tb371fc"), None);
        assert_eq!(missing_support(&available[..1], "tb375fc"), None);
        let installed = [
            line(info::AVAILABLE, id),
            line(
                info::INSTALLED,
                "buntos-tb375fc-board;1.0.5;arm64;installed",
            ),
        ];
        assert_eq!(missing_support(&installed, "tb375fc"), None);
    }
}
