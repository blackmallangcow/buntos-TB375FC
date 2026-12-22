// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 내장 화면의 밝기와 자동 밝기. 제어 센터의 디스플레이 막대와 자동 밝기 단추가 쓴다. 밝기는
//! /sys/class/backlight에서 읽고 logind로 바꾼다. 자동 밝기는 조도 센서를 읽는 사용자 서비스
//! (buntos-auto-brightness)이고, 시스템 설정의 디스플레이 페이지와 같은 스위치다.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use bunt_i18n::Translations;
use gtk4::{self as gtk, gio, glib, prelude::*};

/// 밝기 막대가 밖에서 바뀐 밝기(자동 밝기, 단축키, 시스템 설정)를 읽는 간격
const POLL: Duration = Duration::from_millis(100);
/// 사람이 막대를 움직인 뒤 이만큼은 밖의 값으로 막대를 옮기지 않는다(끄는 동안 막대가 손가락과 다투지 않게)
const HOLD: Duration = Duration::from_millis(500);

/// 내장 화면의 밝기 (/sys/class/backlight). 바꾸기는 logind가 한다
#[derive(Clone)]
pub struct Backlight {
    name: String,
    max: u32,
}

impl Backlight {
    pub fn find() -> Option<Self> {
        let entry = std::fs::read_dir("/sys/class/backlight")
            .ok()?
            .flatten()
            .next()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let max = read_number(entry.path().join("max_brightness"))?;
        (max > 0).then_some(Self { name, max })
    }

    fn get(&self) -> f64 {
        let path = PathBuf::from("/sys/class/backlight")
            .join(&self.name)
            .join("brightness");
        f64::from(read_number(path).unwrap_or(self.max)) / f64::from(self.max)
    }

    fn set(&self, fraction: f64) {
        let value = (fraction.clamp(0.01, 1.0) * f64::from(self.max)).round() as u32;
        let Ok(bus) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) else {
            return;
        };
        bus.call(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            Some(&("backlight", self.name.as_str(), value).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            |result| {
                if let Err(err) = result {
                    eprintln!("bunt-shell: SetBrightness: {err}");
                }
            },
        );
    }

    /// 밝기 막대: 해 아이콘과 막대
    pub fn slider(self, tr: &Translations) -> gtk::Box {
        let scale = gtk::Scale::builder()
            .orientation(gtk::Orientation::Horizontal)
            .adjustment(&gtk::Adjustment::new(self.get(), 0.0, 1.0, 0.01, 0.1, 0.0))
            .hexpand(true)
            .build();
        scale.update_property(&[gtk::accessible::Property::Label(&tr.get("cc-brightness"))]);
        let touched = Rc::new(Cell::new(None::<Instant>));
        let setter = self.clone();
        let user = touched.clone();
        let handler = scale.connect_value_changed(move |scale| {
            user.set(Some(Instant::now()));
            setter.set(scale.value());
        });
        self.follow(&scale, handler, touched);
        let slider = gtk::Box::builder()
            .spacing(6)
            .css_classes(["slider-row"])
            .build();
        slider.append(&gtk::Image::from_icon_name("display-brightness-symbolic"));
        slider.append(&scale);
        slider
    }

    /// 패널이 열려 있는 동안 밝기 막대가 밖에서 바뀐 밝기를 따라간다. 자동 밝기(buntos-auto-brightness)가 천천히
    /// 바꾸는 것도 보인다. 막대를 옮길 때는 값을 다시 쓰지 않게 막대의 신호를 막고, 사람이 방금 움직였으면 기다린다.
    /// 막대가 사라지면(패널을 닫으면 다시 만든다) 멈춘다
    fn follow(
        self,
        scale: &gtk::Scale,
        handler: glib::SignalHandlerId,
        touched: Rc<Cell<Option<Instant>>>,
    ) {
        let weak = scale.downgrade();
        glib::timeout_add_local(POLL, move || {
            let Some(scale) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !scale.is_mapped() || touched.get().is_some_and(|at| at.elapsed() < HOLD) {
                return glib::ControlFlow::Continue;
            }
            let now = self.get();
            let step = 1.0 / f64::from(self.max);
            if (scale.value() - now).abs() > step * 1.5 {
                scale.block_signal(&handler);
                scale.set_value(now);
                scale.unblock_signal(&handler);
            }
            glib::ControlFlow::Continue
        });
    }
}

fn read_number(path: PathBuf) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// 자동 밝기의 사용자 서비스와 조도 센서. 시스템 설정의 디스플레이 페이지(settings/src/pages/display.rs)와 같다
const AUTO_UNIT: &str = "buntos-auto-brightness.service";
const LIGHT_SENSOR: &str = "tb375fc-als";

/// 이 기기에 자동 밝기가 있는지: 서비스와 조도 센서가 둘 다 있을 때
pub fn auto_available() -> bool {
    Path::new("/usr/lib/systemd/user").join(AUTO_UNIT).exists()
        && std::fs::read_dir("/sys/bus/iio/devices").is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                std::fs::read_to_string(entry.path().join("name"))
                    .is_ok_and(|name| name.trim() == LIGHT_SENSOR)
            })
        })
}

/// 켜져 있다는 표시이자 사용자가 맞춘 밝기 보정값(서비스가 쓴다)
fn auto_config() -> PathBuf {
    glib::user_config_dir()
        .join("buntos")
        .join("auto-brightness")
}

pub fn auto_enabled() -> bool {
    auto_config().exists()
}

pub fn set_auto(on: bool) {
    let config = auto_config();
    if !on {
        let _ = std::fs::remove_file(&config);
    } else if !config.exists() {
        if let Some(dir) = config.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&config, "0\n");
    }
    // enable이라야 다음 로그인에도 뜬다. 끄면 표시 파일이 없어 ConditionPathExists로도 뜨지 않는다
    let verb = if on { "enable" } else { "disable" };
    let argv = ["systemctl", "--user", verb, "--now", AUTO_UNIT].map(std::ffi::OsStr::new);
    if let Err(err) = gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
        eprintln!("bunt-shell: auto-brightness {verb}: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_from_sysfs_files() {
        let dir = std::env::temp_dir().join(format!("bunt-shell-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("max_brightness");
        std::fs::write(&file, "937\n").unwrap();
        assert_eq!(read_number(file), Some(937));
        assert_eq!(read_number(dir.join("missing")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
