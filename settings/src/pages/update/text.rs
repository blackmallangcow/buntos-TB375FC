// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 소프트웨어 업데이트 페이지의 문구. 꾸러미, 스냅숏, 트랜잭션 같은 말 대신 무엇이 바뀌었고 무엇을 하는 중인지로 적는다

use bunt_i18n::{FluentArgs, Translations};
use bunt_packagekit::{
    self as packagekit, Failure, status,
    updates::{Batch, KernelRelease, split_version},
};
use gtk4::{glib, prelude::*};

use super::{Job, Task};
use crate::{
    pages::interface_settings,
    updates::{Changes, HelperError, System},
};

/// 바뀐 것에 이름을 적는 개수. 더 많으면 수만 적는다
const NAMED_CHANGES: usize = 2;
/// 1.0.5까지 꾸러미의 판에 있던 번호. buntOS의 번호가 아니라서 보이지 않는다
const UNNUMBERED: &str = "0.1.0";

pub fn count(tr: &Translations, id: &str, count: usize) -> String {
    let mut args = FluentArgs::new();
    args.set("count", count);
    tr.get_with(id, &args)
}

/// 빌드 번호는 이름이라 자릿수를 나누지 않는다. 글로 넣는다
pub fn build(tr: &Translations, id: &str, build: u32) -> String {
    let mut args = FluentArgs::new();
    args.set("build", build.to_string());
    tr.get_with(id, &args)
}

/// "#393 → #395"
pub fn kernel_change(tr: &Translations, from: Option<&KernelRelease>, to: u32) -> String {
    let mut args = FluentArgs::new();
    args.set("to", to.to_string());
    let Some(from) = from else {
        return build(tr, "update-kernel", to);
    };
    args.set("from", from.build.to_string());
    tr.get_with("update-kernel-change", &args)
}

/// "1.0.5 → 1.0.6". 번호가 같으면 빌드로 가른다: "1.0.6 (r1020 → r1031)"
pub fn version_change(from: Option<&str>, to: &str) -> String {
    let (number, build) = split_version(to);
    match from.map(split_version) {
        Some((old, _)) if old == UNNUMBERED => number.to_owned(),
        Some((old, _)) if old != number => format!("{old} → {number}"),
        Some((_, old)) if old != build => format!("{number} ({old} → {build})"),
        _ => number.to_owned(),
    }
}

/// "370개 · 보안 고침 12개 포함 · 1.2 GB"
pub fn parts(tr: &Translations, parts: &Batch, size: Option<u64>) -> String {
    let mut args = FluentArgs::new();
    args.set("count", parts.packages.len());
    args.set("security", parts.security_count());
    let text = match parts.security_count() {
        0 => tr.get_with("update-parts-count", &args),
        _ => tr.get_with("update-parts-security", &args),
    };
    match size {
        Some(size) if size > 0 => format!("{text} · {}", glib::format_size(size)),
        _ => text,
    }
}

pub fn size(tr: &Translations, id: &str, size: u64) -> String {
    let mut args = FluentArgs::new();
    args.set("size", glib::format_size(size).to_string());
    tr.get_with(id, &args)
}

pub fn reason(tr: &Translations, id: &str, reason: String) -> String {
    let mut args = FluentArgs::new();
    args.set("reason", reason);
    tr.get_with(id, &args)
}

/// 복구 화면을 안내하는 문장. 여는 키를 모르는 기기에서는 None이다
pub fn recovery(tr: &Translations, id: &str, system: &System) -> Option<String> {
    let mut args = FluentArgs::new();
    args.set("key", system.recovery_key?.name());
    Some(tr.get_with(id, &args))
}

/// 도는 일의 제목
pub fn job_title(job: &Job) -> &'static str {
    match job.task {
        Task::Check => "update-checking",
        Task::Other => "update-waiting",
        Task::Buntos { .. } | Task::Kernel { .. } | Task::Parts { .. } => match job.progress.status
        {
            status::WAITING_FOR_LOCK => "update-waiting",
            status::WAITING_FOR_AUTH => "update-authorizing",
            status::DOWNLOAD => match job.task {
                Task::Kernel { .. } => "update-kernel-downloading",
                Task::Parts { .. } => "update-parts-downloading",
                _ => "update-downloading",
            },
            status::INSTALL
            | status::UPDATE
            | status::COMMIT
            | status::REMOVE
            | status::CLEANUP => match job.task {
                Task::Kernel { .. } => "update-kernel-installing",
                Task::Parts { .. } => "update-parts-installing",
                _ => "update-installing",
            },
            _ => "update-preparing",
        },
    }
}

/// 제목 아래 줄: "84 MB 중 42%"
pub fn job_detail(tr: &Translations, job: &Job) -> Option<String> {
    match job_title(job) {
        "update-downloading" | "update-kernel-downloading" | "update-parts-downloading" => {}
        "update-installing" | "update-kernel-installing" | "update-parts-installing" => {
            return Some(tr.get("update-keep-power"));
        }
        _ => return None,
    }
    let mut args = FluentArgs::new();
    args.set("percent", job.progress.percentage?);
    match job.task.size() {
        Some(size) if size > 0 => {
            args.set("size", glib::format_size(size).to_string());
            Some(tr.get_with("update-progress-size", &args))
        }
        _ => Some(tr.get_with("update-progress-percent", &args)),
    }
}

/// 다시 시작하라는 줄의 제목과 설명. 다시 시작할 까닭이 없으면 None이다. since_boot는 켠 뒤에 바뀐 것이다
pub fn restart(
    tr: &Translations,
    system: &System,
    running: Option<&KernelRelease>,
    since_boot: &Changes,
) -> Option<(String, Option<String>)> {
    if system.rollback_pending {
        return Some((
            tr.get("update-restart-rollback"),
            Some(tr.get("update-restart-rollback-note")),
        ));
    }
    let kernel = system.pending_kernel(running);
    if system.restart {
        // 이전 커널로 바꾼 뒤일 수도 있으므로 기록의 커널이 아니라 켜질 커널을 적는다
        let changed = Changes {
            kernel,
            ..since_boot.clone()
        };
        let names = updated_names(tr, &changed);
        let names = names.join(&tr.get("update-list-separator"));
        Some((
            tr.get("update-restart-updates"),
            (!names.is_empty()).then_some(names),
        ))
    } else {
        kernel.map(|kernel| {
            (
                tr.get("update-restart-kernel"),
                Some(build(tr, "update-kernel", kernel)),
            )
        })
    }
}

/// 업데이트한 것: ["buntOS", "커널 #395", "그 밖의 10개"]
fn updated_names(tr: &Translations, changes: &Changes) -> Vec<String> {
    let mut names = Vec::new();
    if changes.buntos {
        names.push("buntOS".to_owned());
    }
    if let Some(kernel) = changes.kernel {
        names.push(build(tr, "update-kernel", kernel));
    }
    if changes.upgraded > 0 {
        let id = if names.is_empty() {
            "update-parts"
        } else {
            "update-others"
        };
        names.push(count(tr, id, changes.upgraded));
    }
    names
}

/// 되돌릴 시점의 설명: "buntOS, 커널 #395, 그 밖의 10개 업데이트 전", "mpv 설치 전"
pub fn before(tr: &Translations, changes: &Changes) -> Option<String> {
    let few = |names: &[String]| {
        if names.len() > NAMED_CHANGES {
            count(tr, "update-apps", names.len())
        } else {
            names.join(&tr.get("update-and"))
        }
    };
    let updated = updated_names(tr, changes).join(&tr.get("update-list-separator"));
    let clauses: Vec<String> = [
        ("update-change-updated", updated),
        ("update-change-installed", few(&changes.installed)),
        ("update-change-removed", few(&changes.removed)),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .map(|(id, names)| {
        let mut args = FluentArgs::new();
        args.set("names", names);
        tr.get_with(id, &args)
    })
    .collect();
    if clauses.is_empty() {
        return None;
    }
    let mut args = FluentArgs::new();
    args.set("list", clauses.join(&tr.get("update-clause-separator")));
    Some(tr.get_with("update-point-before", &args))
}

/// PackageKit의 실패를 사람의 말로. 까닭을 모르면 서비스가 준 글을 그대로 보인다
pub fn failure(tr: &Translations, failure: &Failure) -> String {
    use packagekit::error::*;
    let id = match failure.code {
        Some(
            NO_NETWORK
            | PACKAGE_DOWNLOAD_FAILED
            | REPO_NOT_AVAILABLE
            | NO_MORE_MIRRORS_TO_TRY
            | CANNOT_FETCH_SOURCES,
        ) => "update-failure-network",
        Some(CANNOT_GET_LOCK) => "update-failure-lock",
        Some(NO_SPACE_ON_DEVICE) => "update-failure-space",
        Some(DEP_RESOLUTION_FAILED | FILE_CONFLICTS | PACKAGE_CONFLICTS) => {
            "update-failure-mismatch"
        }
        Some(INVALID_PACKAGE_FILE | PACKAGE_CORRUPT) => "update-failure-corrupt",
        None if failure.details.contains("ServiceUnknown") => "update-failure-service",
        _ => return details(tr, &failure.details),
    };
    tr.get(id)
}

fn details(tr: &Translations, details: &str) -> String {
    let mut args = FluentArgs::new();
    // 저장소마다 한 줄씩 올 수 있다. 전체는 로그에 남는다
    let first = details.trim().lines().next().unwrap_or_default();
    args.set("error", first.to_owned());
    tr.get_with("update-failure-details", &args)
}

/// 도우미가 실패한 까닭. 사람이 취소했으면 None이다
pub fn helper_failure(tr: &Translations, error: &HelperError) -> Option<String> {
    let id = match error {
        HelperError::Dismissed => return None,
        HelperError::NotAuthorized => "update-failure-not-authorized",
        HelperError::Busy => "update-failure-lock",
        HelperError::Pending => "update-failure-pending",
        HelperError::KernelGone => "update-failure-kernel-gone",
        HelperError::Other(text) => return Some(details(tr, text)),
    };
    Some(tr.get(id))
}

/// "오늘 오전 9:30", "12월 18일 오후 8:05". 메뉴 막대의 시계처럼 고른 12·24시간제를 따른다
pub fn when(tr: &Translations, time: &glib::DateTime) -> String {
    let use_24h =
        interface_settings().is_some_and(|settings| settings.string("clock-format") == "24h");
    let format = |id: &str| {
        time.format(&tr.get(id))
            .map(|text| text.to_string())
            .unwrap_or_default()
    };
    let day =
        glib::DateTime::now_local().map_or("update-day-year-format", |now| day_id(&now, time));
    let mut args = FluentArgs::new();
    args.set(
        "day",
        match day {
            "update-today" | "update-yesterday" => tr.get(day),
            pattern => format(pattern),
        },
    );
    args.set(
        "time",
        format(if use_24h {
            "update-time-format-24h"
        } else {
            "update-time-format-12h"
        }),
    );
    tr.get_with("update-when", &args)
}

fn day_id(now: &glib::DateTime, time: &glib::DateTime) -> &'static str {
    let same_day = |now: &glib::DateTime| now.ymd() == time.ymd();
    if same_day(now) {
        "update-today"
    } else if now.add_days(-1).is_ok_and(|yesterday| same_day(&yesterday)) {
        "update-yesterday"
    } else if now.year() == time.year() {
        "update-day-format"
    } else {
        "update-day-year-format"
    }
}

#[cfg(test)]
mod tests {
    use bunt_packagekit::{Cancel, PackageLine, Progress, info, updates::sort};

    use super::*;
    use crate::updates::RecoveryKey;

    fn korean() -> Translations {
        Translations::from_source(
            "ko",
            include_str!("../../../../i18n/ko/bunt-settings-update.ftl"),
        )
    }

    fn job(task: Task, status: u32, percentage: Option<u32>) -> Job {
        Job {
            task,
            progress: Progress {
                status,
                percentage,
                can_cancel: false,
            },
            cancel: Cancel::default(),
        }
    }

    fn line(info: u32, id: &str) -> PackageLine {
        PackageLine {
            info,
            id: id.to_owned(),
            summary: String::new(),
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn recovery_is_opened_with_the_key_of_the_device() {
        let tr = korean();
        let mut system = System::default();
        assert_eq!(recovery(&tr, "update-recovery-note", &system), None);
        for (key, name) in [
            (RecoveryKey::VolumeDown, "음량 아래 키"),
            (RecoveryKey::VolumeUp, "음량 위 키"),
        ] {
            system.recovery_key = Some(key);
            for id in ["update-recovery-note", "update-kernel-description"] {
                let text = recovery(&tr, id, &system).unwrap();
                assert!(text.contains(&format!(" {name}를 ")), "{text}");
            }
        }
    }

    #[test]
    fn a_new_version_is_named_by_its_number() {
        let new = "1.0.6+r1020.gabc";
        for (from, text) in [
            (Some("1.0.5+r1002.gdef"), "1.0.5 → 1.0.6"),
            (Some("1.0.6+r1010.gdef"), "1.0.6 (r1010 → r1020)"),
            (Some("0.1.0+r1002.gdef"), "1.0.6"),
            (None, "1.0.6"),
        ] {
            assert_eq!(version_change(from, new), text);
        }
    }

    #[test]
    fn parts_are_counted_not_named() {
        let tr = korean();
        let mut batch = sort(&[
            line(info::NORMAL, "bash;5.3-4;arm64;debian"),
            line(info::NORMAL, "nano;9;arm64;debian"),
        ])
        .parts;
        assert_eq!(parts(&tr, &batch, None), "2개");
        batch.packages[0].security = true;
        let size = 1_200_000_000;
        assert_eq!(
            parts(&tr, &batch, Some(size)),
            format!("2개 · 보안 고침 1개 포함 · {}", glib::format_size(size))
        );
    }

    #[test]
    fn a_job_says_what_it_is_doing() {
        let tr = korean();
        let text = |job: &Job| (tr.get(job_title(job)), job_detail(&tr, job));
        let size = Some(84_000_000);
        let expected = format!("{} 중 42%", glib::format_size(84_000_000));
        for (task, title) in [
            (Task::Buntos { size }, "내려받는 중…"),
            (Task::Kernel { size }, "커널을 내려받는 중…"),
            (Task::Parts { size }, "앱과 시스템 부품을 내려받는 중…"),
        ] {
            assert_eq!(
                text(&job(task, status::DOWNLOAD, Some(42))),
                (title.to_owned(), Some(expected.clone()))
            );
        }
        // 다시 열어 이어서 보는 설치는 크기를 모른다
        assert_eq!(
            job_detail(
                &tr,
                &job(Task::Buntos { size: None }, status::DOWNLOAD, Some(42))
            ),
            Some("42%".to_owned())
        );
        assert_eq!(
            text(&job(Task::Kernel { size }, status::INSTALL, Some(10))),
            (
                "커널을 설치하는 중…".to_owned(),
                Some("끝날 때까지 전원을 끄지 마십시오.".to_owned())
            )
        );
        // 목록을 받는 것도 내려받는 일이지만 설치하는 것처럼 보이지 않게 한다
        assert_eq!(
            text(&job(Task::Check, status::DOWNLOAD, Some(5))),
            ("업데이트를 확인하는 중…".to_owned(), None)
        );
    }

    #[test]
    fn a_point_is_named_by_what_came_after_it() {
        let tr = korean();
        let text = |changes: Changes| before(&tr, &changes);
        assert_eq!(
            text(Changes {
                buntos: true,
                kernel: Some(1395),
                upgraded: 10,
                ..Changes::default()
            })
            .unwrap(),
            "buntOS, 커널 #1395, 그 밖의 10개 업데이트 전"
        );
        assert_eq!(
            text(Changes {
                upgraded: 4,
                installed: names(&["mpv", "vlc"]),
                removed: names(&["a", "b", "c"]),
                ..Changes::default()
            })
            .unwrap(),
            "앱과 시스템 부품 4개 업데이트, mpv·vlc 설치, 앱 3개 제거 전"
        );
        assert_eq!(text(Changes::default()), None);
    }

    #[test]
    fn restarting_finishes_what_is_pending() {
        let tr = korean();
        let running = KernelRelease::parse("7.2.12-tb375fc-393");
        let updated = Changes {
            buntos: true,
            kernel: Some(395),
            upgraded: 10,
            installed: names(&["mpv"]),
            ..Changes::default()
        };
        let text = |system: &System| restart(&tr, system, running.as_ref(), &updated);
        let mut system = System {
            boot_kernel: running.clone(),
            ..System::default()
        };
        assert_eq!(text(&system), None);
        system.boot_kernel = KernelRelease::parse("7.2.12-tb375fc-395");
        assert_eq!(
            text(&system),
            Some((
                "다시 시작하면 커널이 바뀝니다".to_owned(),
                Some("커널 #395".to_owned())
            ))
        );
        system.restart = true;
        assert_eq!(
            text(&system),
            Some((
                "다시 시작하면 끝납니다".to_owned(),
                Some("buntOS, 커널 #395, 그 밖의 10개".to_owned())
            ))
        );
        // 되돌렸으면 그 앞의 업데이트 이야기는 하지 않는다
        system.rollback_pending = true;
        assert_eq!(
            text(&system).unwrap().0,
            "다시 시작하면 되돌리기가 끝납니다"
        );
    }

    #[test]
    fn days_are_named_when_they_are_near() {
        let at =
            |day: &str| glib::DateTime::from_iso8601(day, Some(&glib::TimeZone::utc())).unwrap();
        let now = at("2027-01-01T00:10:00");
        for (day, id) in [
            ("2027-01-01T00:01:00", "update-today"),
            ("2026-12-31T23:59:00", "update-yesterday"),
            ("2026-12-30T23:59:00", "update-day-year-format"),
        ] {
            assert_eq!(day_id(&now, &at(day)), id, "{day}");
        }
        assert_eq!(
            day_id(&at("2026-12-22T09:00:00"), &at("2026-12-18T20:05:00")),
            "update-day-format"
        );
    }

    #[test]
    fn a_cancelled_password_is_not_an_error() {
        let tr = korean();
        assert_eq!(helper_failure(&tr, &HelperError::Dismissed), None);
        assert_eq!(
            helper_failure(&tr, &HelperError::Other("no space".to_owned())),
            Some("오류: no space".to_owned())
        );
    }
}
