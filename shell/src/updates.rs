// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 하루에 한 번 업데이트를 확인하고, 새것이 있으면 알린다. 받아 설치하는 것은 사람이 시스템 설정의 소프트웨어
//! 업데이트에서 한다(settings/src/pages/update.rs).
//!
//! 목록을 언제 받았는지는 PackageKit이 적어 두므로 시스템 설정이나 앱 스토어가 받은 지 하루가 안 됐으면 받지 않는다.
//! 같은 업데이트를 두 번 알리지 않게 마지막으로 알린 것의 지문을 GSettings에 남긴다

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

use bunt_i18n::{FluentArgs, Translations};
use bunt_packagekit::{
    self as packagekit, Failure, Watch,
    updates::{self, Batch, BoardOffers, KernelRelease, Updates},
};
use gtk4::{gio, glib, prelude::*};

use crate::{menubar, shell_settings};

const ENABLED_KEY: &str = "check-for-updates";
const NOTIFIED_KEY: &str = "notified-updates";
/// 로그인 뒤 이만큼 지나 처음 본다. 로그인 직후의 바쁜 때와 Wi-Fi가 아직 붙지 않은 때를 피한다
const FIRST_DELAY: Duration = Duration::from_secs(5 * 60);
/// 받을 때가 됐는지 보는 간격. 잠든 시간은 세지 않으므로 하루짜리 타이머를 걸지 않는다
const POLL: Duration = Duration::from_secs(3600);
/// 목록을 받는 간격 (초)
const PERIOD: u32 = 24 * 3600;

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
/// 알림의 앱. 이름과 아이콘, 알림 설정이 시스템 설정의 것이 된다
const APP: &str = "org.buntos.Settings";
/// 누르면 여는 페이지 (settings/src/pages/mod.rs)
const PAGE: &str = "update";

struct Checker {
    tr: Rc<Translations>,
    settings: gio::Settings,
    checking: Cell<bool>,
    /// 떠 있는 알림. 새 알림은 이것을 바꾼다
    notification: Cell<u32>,
    subscription: RefCell<Option<gio::SignalSubscription>>,
}

pub fn start(tr: &Rc<Translations>) {
    let Some(settings) = shell_settings() else {
        return;
    };
    let checker = Rc::new(Checker {
        tr: tr.clone(),
        settings,
        checking: Cell::new(false),
        notification: Cell::new(0),
        subscription: RefCell::default(),
    });
    glib::timeout_add_local_once(FIRST_DELAY, move || {
        glib::spawn_future_local(checker.clone().check());
        glib::timeout_add_local(POLL, move || {
            glib::spawn_future_local(checker.clone().check());
            glib::ControlFlow::Continue
        });
    });
}

impl Checker {
    async fn check(self: Rc<Self>) {
        if self.checking.replace(true) {
            return;
        }
        if let Err(failure) = self.look().await {
            // 다음 시간에 다시 해 본다
            eprintln!("bunt-shell: checking for updates: {}", failure.details);
        }
        self.checking.set(false);
    }

    async fn look(&self) -> Result<(), Failure> {
        if !self.settings.boolean(ENABLED_KEY) || !worth_downloading() {
            return Ok(());
        }
        if !is_due(packagekit::seconds_since_refresh().await?) {
            return Ok(());
        }
        let watch = Watch {
            background: true,
            ..Watch::default()
        };
        packagekit::refresh_cache(&watch).await?;
        let mut updates = updates::sort(&packagekit::get_updates(&watch).await?);
        // 하면 안 되는 업데이트는 알리지 않는다
        if updates.parts_break_buntos() {
            updates.parts = Batch::default();
        }
        let board = match running_kernel() {
            Some(running) => updates::board_offers(&running.board, Some(&running), &watch).await?,
            None => BoardOffers::default(),
        };
        if updates == Updates::default() && board == BoardOffers::default() {
            return Ok(());
        }
        let fingerprint = fingerprint(&updates, &board);
        if self.settings.string(NOTIFIED_KEY) == fingerprint {
            return Ok(());
        }
        match self.notify(&summary(&self.tr, &updates, &board)).await {
            Ok(()) => {
                let _ = self.settings.set_string(NOTIFIED_KEY, &fingerprint);
            }
            Err(err) => eprintln!("bunt-shell: update notification: {err}"),
        }
        Ok(())
    }

    async fn notify(&self, body: &str) -> Result<(), glib::Error> {
        let bus = gio::bus_get_future(gio::BusType::Session).await?;
        let hints = HashMap::from([("desktop-entry", APP.to_variant())]);
        let arguments = (
            APP,
            self.notification.get(),
            APP,
            self.tr.get("updates-title"),
            body,
            // 누르면 하는 일. 이름은 보이지 않는다
            vec!["default", ""],
            hints,
            -1i32,
        )
            .to_variant();
        let reply = bus
            .call_future(
                Some(NOTIFICATIONS),
                NOTIFICATIONS_PATH,
                NOTIFICATIONS,
                "Notify",
                Some(&arguments),
                None,
                gio::DBusCallFlags::NONE,
                -1,
            )
            .await?;
        let id = reply.child_value(0).get::<u32>().unwrap_or_default();
        self.notification.set(id);
        self.subscription.replace(Some(bus.subscribe_to_signal(
            None,
            Some(NOTIFICATIONS),
            Some("ActionInvoked"),
            Some(NOTIFICATIONS_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if signal.parameters.get::<(u32, String)>() == Some((id, "default".to_owned())) {
                    menubar::open_settings(Some(PAGE));
                }
            },
        )));
        Ok(())
    }
}

/// 인터넷에 닿고, 쓴 만큼 요금을 내는 연결(휴대전화의 핫스팟 등)이 아닌가
fn worth_downloading() -> bool {
    let monitor = gio::NetworkMonitor::default();
    monitor.is_network_available() && !monitor.is_network_metered()
}

/// 받은 지 하루가 지났거나 받은 적이 없는가
fn is_due(age: Option<u32>) -> bool {
    age.is_none_or(|age| age >= PERIOD)
}

fn running_kernel() -> Option<KernelRelease> {
    KernelRelease::parse(&std::fs::read_to_string("/proc/sys/kernel/osrelease").ok()?)
}

/// 같은 업데이트인지 견줄 짧은 글
fn fingerprint(updates: &Updates, board: &BoardOffers) -> String {
    let mut ids: Vec<&str> = [&updates.buntos, &updates.parts]
        .into_iter()
        .flat_map(|batch| &batch.ids)
        .chain(board.kernel.as_ref().map(|kernel| &kernel.id))
        .chain(&board.support)
        .map(String::as_str)
        .collect();
    ids.sort_unstable();
    glib::compute_checksum_for_string(glib::ChecksumType::Sha256, ids.join("\n"))
        .map(Into::into)
        .unwrap_or_default()
}

/// "buntOS 1.0.6, 커널 #395, 앱과 시스템 부품 10개(보안 고침 3개)"
fn summary(tr: &Translations, updates: &Updates, board: &BoardOffers) -> String {
    let mut names = Vec::new();
    let mut args = FluentArgs::new();
    if let Some(version) = updates.version() {
        let (number, _build) = updates::split_version(version);
        names.push(format!("buntOS {number}"));
    } else if !updates.buntos.is_empty() || board.support.is_some() {
        names.push("buntOS".to_owned());
    }
    if let Some(kernel) = &board.kernel {
        // 번호는 이름이라 자릿수를 나누지 않는다
        args.set("build", kernel.build.to_string());
        names.push(tr.get_with("updates-kernel", &args));
    }
    let parts = &updates.parts;
    args.set("count", parts.packages.len());
    args.set("security", parts.security_count());
    if parts.security_count() > 0 {
        names.push(tr.get_with("updates-packages-security", &args));
    } else if !parts.packages.is_empty() {
        names.push(tr.get_with("updates-packages", &args));
    }
    names.join(&tr.get("updates-separator"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bunt_packagekit::{PackageLine, info, updates::Kernel};

    fn updates(lines: &[(u32, &str)]) -> Updates {
        let lines: Vec<PackageLine> = lines
            .iter()
            .map(|(info, id)| PackageLine {
                info: *info,
                id: (*id).to_owned(),
                summary: String::new(),
            })
            .collect();
        updates::sort(&lines)
    }

    fn kernel(build: u32) -> BoardOffers {
        BoardOffers {
            kernel: Some(Kernel {
                build,
                id: format!("buntos-tb375fc-kernel-{build};7.2.12-{build};arm64;buntos"),
            }),
            support: None,
        }
    }

    fn support() -> BoardOffers {
        BoardOffers {
            kernel: None,
            support: Some("buntos-tb375fc-board;1.0.6+r1020.gabc;arm64;buntos".to_owned()),
        }
    }

    #[test]
    fn lists_are_received_once_a_day() {
        assert!(is_due(None));
        assert!(is_due(Some(PERIOD)));
        assert!(!is_due(Some(PERIOD - 1)));
    }

    #[test]
    fn the_same_updates_have_the_same_fingerprint() {
        let bash = (info::NORMAL, "bash;5.3-4;arm64;debian");
        let openssl = (info::SECURITY, "openssl;3.6-2;arm64;debian");
        let none = BoardOffers::default();
        let first = fingerprint(&updates(&[bash, openssl]), &none);
        // 서비스가 다른 차례로 줘도 같다
        assert_eq!(first, fingerprint(&updates(&[openssl, bash]), &none));
        assert_ne!(first, fingerprint(&updates(&[bash]), &none));
        for board in [kernel(395), support()] {
            assert_ne!(first, fingerprint(&updates(&[bash, openssl]), &board));
        }
    }

    #[test]
    fn the_notification_says_what_is_new() {
        let tr = Translations::from_source("ko", include_str!("../../i18n/ko/bunt-shell.ftl"));
        let many = updates(&[
            (info::NORMAL, "buntos-desktop;1.0.6+r1020.gabc;arm64;buntos"),
            (info::NORMAL, "bash;5.3-4;arm64;debian"),
            (info::SECURITY, "openssl;3.6-2;arm64;debian"),
        ]);
        assert_eq!(
            summary(&tr, &many, &kernel(1395)),
            "buntOS 1.0.6, 커널 #1395, 앱과 시스템 부품 2개(보안 고침 1개)"
        );
        let one = updates(&[(info::NORMAL, "bash;5.3-4;arm64;debian")]);
        let none = BoardOffers::default();
        assert_eq!(summary(&tr, &one, &none), "앱과 시스템 부품 1개");
        let nothing = Updates::default();
        assert_eq!(summary(&tr, &nothing, &kernel(395)), "커널 #395");
        assert_eq!(summary(&tr, &nothing, &support()), "buntOS");
    }
}
