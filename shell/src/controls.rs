// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 제어 센터에 놓을 수 있는 항목의 목록. 제어 센터(control_center.rs)와 제어 항목 편집(control_editor.rs)은
//! 이 목록만 보고 그린다.
//!
//! 항목을 새로 만들려면 [`CONTROLS`]에 하나 더하고 이름을 세 언어의 bunt-shell.ftl에 넣는다. 놓을 자리, 크기 바꾸기,
//! 편집 화면의 갤러리와 검색은 따라온다. 상태가 밖에서도 바뀌면 [`subscribe`]에 그 신호를 더한다.

use bunt_i18n::Translations;
use gtk4::{self as gtk, gio, prelude::*};

use crate::{
    backlight::{self, Backlight},
    control_center::{Services, dark_mode, do_not_disturb, set_dark_mode, set_do_not_disturb},
    control_layout::{self, Layout, Size},
    shell_settings, sound, stay_awake,
};

/// 놓은 항목과 차례, 크기를 적는 셸 설정 키 (data/org.buntos.shell.gschema.xml)
const LAYOUT_KEY: &str = "control-center-layout";
/// 셸 설정이 없을 때(개발 중 이미지 밖에서 실행)의 배치. 스키마의 기본값과 같다
const DEFAULT_LAYOUT: [&str; 10] = [
    "wifi:medium",
    "focus:medium",
    "bluetooth:medium",
    "stay-awake:medium",
    "dark-mode:small",
    "low-power:small",
    "screenshot:small",
    "lock-screen:small",
    "display:wide",
    "sound:wide",
];

/// 크기를 고를 수 있는 항목의 크기들. 첫 번째가 새로 더할 때의 크기다
const TOGGLE_SIZES: &[Size] = &[Size::Small, Size::Medium, Size::Large];
const BUTTON_SIZES: &[Size] = &[Size::Small, Size::Medium];
const SLIDER_SIZES: &[Size] = &[Size::Wide];

/// 편집 화면의 분류 (이 차례로 보인다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Connections,
    Display,
    Sound,
    Focus,
    Battery,
    Screenshot,
    Lock,
    Apps,
}

impl Group {
    pub const ALL: [Self; 8] = [
        Self::Connections,
        Self::Display,
        Self::Sound,
        Self::Focus,
        Self::Battery,
        Self::Screenshot,
        Self::Lock,
        Self::Apps,
    ];

    /// 이름의 메시지 ID, 아이콘, 아이콘 타일의 색 (style.css의 .cc-group-icon)
    pub fn look(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Connections => ("cc-group-connections", "network-wireless-symbolic", "blue"),
            Self::Display => ("cc-display", "display-brightness-symbolic", "blue"),
            Self::Sound => ("sound-title", "audio-volume-high-symbolic", "pink"),
            Self::Focus => ("cc-focus", "org.buntos.Focus-symbolic", "indigo"),
            Self::Battery => ("cc-group-battery", "battery-level-80-symbolic", "green"),
            Self::Screenshot => ("cc-screenshot", "org.buntos.CaptureScreen-symbolic", "gray"),
            Self::Lock => ("menu-lock-screen", "system-lock-screen-symbolic", "gray"),
            Self::Apps => ("cc-group-apps", "view-app-grid-symbolic", "gray"),
        }
    }
}

/// 켜고 끄는 항목의 지금 모습
pub struct State {
    pub on: bool,
    /// 이름 아래의 글 (켬, 끔, 네트워크 이름)
    pub status: String,
    /// 누를 수 있는지. 장치가 없으면 흐리게 두고 까닭을 status에 적는다
    pub usable: bool,
    /// 항목의 이름(메시지 ID)과 아이콘을 바꿔야 할 때 (유선만 있는 컴퓨터의 네트워크)
    pub instead: Option<(&'static str, &'static str)>,
}

impl State {
    fn switch(tr: &Translations, on: bool) -> Self {
        Self {
            on,
            status: switch_text(tr, on),
            usable: true,
            instead: None,
        }
    }
}

/// 켜고 끄는 항목의 상태 글
pub fn switch_text(tr: &Translations, on: bool) -> String {
    tr.get(if on { "cc-on" } else { "cc-off" })
}

/// 누르면 하는 일
pub enum Press {
    /// 셸의 동작 (app.<이름>). 동작이 꺼져 있으면 항목을 흐리게 둔다
    Action(&'static str),
    /// 앱 열기 (.desktop ID). 설치하지 않았으면 항목이 없다
    App(&'static str),
}

impl Press {
    pub fn usable(&self) -> bool {
        match self {
            Self::Action(name) => {
                gio::Application::default().is_some_and(|app| app.is_action_enabled(name))
            }
            Self::App(_) => true,
        }
    }

    pub fn run(&self) {
        match self {
            Self::Action(name) => {
                if let Some(app) = gio::Application::default() {
                    app.activate_action(name, None);
                }
            }
            Self::App(id) => {
                let context =
                    gtk::gdk::Display::default().map(|display| display.app_launch_context());
                if let Some(info) = gio_unix::DesktopAppInfo::new(id)
                    && let Err(err) = info.launch(&[], context.as_ref())
                {
                    eprintln!("bunt-shell: failed to start {id}: {err}");
                }
            }
        }
    }
}

/// 항목이 하는 일
pub enum Kind {
    /// 켜고 끈다
    Switch {
        read: fn(&Services, &Translations) -> State,
        set: fn(&Services, bool),
    },
    /// 한 번 눌러 하는 일 (스크린샷, 화면 잠금)
    Button(Press),
    /// 막대 (밝기, 음량)
    Slider(fn(&Services, &Translations) -> Option<gtk::Box>),
}

/// 제어 항목 하나
pub struct Control {
    /// 설정에 적는 이름. 바꾸면 이미 놓은 항목이 사라진다
    pub id: &'static str,
    /// 보이는 이름 (메시지 ID)
    pub name: &'static str,
    pub icon: &'static str,
    /// 켰을 때의 아이콘이 다르면
    pub on_icon: Option<&'static str>,
    pub group: Group,
    pub sizes: &'static [Size],
    /// 켰을 때 기호의 색 (style.css의 .cc-control.<색>). 정하지 않으면 파랑이다
    pub tint: Option<&'static str>,
    /// 이 컴퓨터에 있는 항목인지. 없으면 제어 센터와 편집 화면에서 뺀다
    pub present: fn(&Services) -> bool,
    pub kind: Kind,
}

/// 켜고 끄는 항목의 기본 모양
const fn switch(
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    group: Group,
    read: fn(&Services, &Translations) -> State,
    set: fn(&Services, bool),
) -> Control {
    Control {
        id,
        name,
        icon,
        on_icon: None,
        group,
        sizes: TOGGLE_SIZES,
        tint: None,
        present: |_| true,
        kind: Kind::Switch { read, set },
    }
}

const fn button(
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    group: Group,
    press: Press,
) -> Control {
    Control {
        id,
        name,
        icon,
        on_icon: None,
        group,
        sizes: BUTTON_SIZES,
        tint: None,
        present: |_| true,
        kind: Kind::Button(press),
    }
}

const fn slider(
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    group: Group,
    present: fn(&Services) -> bool,
    build: fn(&Services, &Translations) -> Option<gtk::Box>,
) -> Control {
    Control {
        id,
        name,
        icon,
        on_icon: None,
        group,
        sizes: SLIDER_SIZES,
        tint: None,
        present,
        kind: Kind::Slider(build),
    }
}

const CALCULATOR: &str = "org.gnome.Calculator.desktop";
const SLEEP_ICON: &str = "org.buntos.Sleep-symbolic";

/// 모든 제어 항목. 분류 안에서 이 차례로 보인다
pub static CONTROLS: [Control; 15] = [
    Control {
        present: |services| services.network.has_wifi() || services.network.available(),
        ..switch(
            "wifi",
            "wifi-title",
            "network-wireless-symbolic",
            Group::Connections,
            wifi,
            |services, on| services.network.set_wifi_enabled(on),
        )
    },
    switch(
        "bluetooth",
        "bluetooth-title",
        "bluetooth-symbolic",
        Group::Connections,
        bluetooth,
        |services, on| services.bluetooth.set_powered(on),
    ),
    switch(
        "dark-mode",
        "cc-dark-mode",
        "org.buntos.Appearance-symbolic",
        Group::Display,
        |_, tr| State::switch(tr, dark_mode()),
        |_, on| set_dark_mode(on),
    ),
    Control {
        present: |_| backlight::auto_available(),
        ..switch(
            "auto-brightness",
            "cc-auto-brightness",
            "display-brightness-symbolic",
            Group::Display,
            |_, tr| State::switch(tr, backlight::auto_enabled()),
            |_, on| backlight::set_auto(on),
        )
    },
    slider(
        "display",
        "cc-display",
        "display-brightness-symbolic",
        Group::Display,
        |_| Backlight::find().is_some(),
        |_, tr| Some(Backlight::find()?.slider(tr)),
    ),
    slider(
        "sound",
        "sound-title",
        "audio-volume-high-symbolic",
        Group::Sound,
        |services| services.sound.volume().is_some(),
        |services, tr| Some(sound::slider(tr, &services.sound)),
    ),
    Control {
        tint: Some("indigo"),
        ..switch(
            "focus",
            "cc-focus",
            "org.buntos.Focus-symbolic",
            Group::Focus,
            |_, tr| State::switch(tr, do_not_disturb()),
            |_, on| set_do_not_disturb(on),
        )
    },
    Control {
        on_icon: Some(stay_awake::ON_ICON),
        tint: Some("orange"),
        present: |services| services.stay_awake.current().is_some(),
        ..switch(
            "stay-awake",
            "cc-stay-awake",
            stay_awake::OFF_ICON,
            Group::Battery,
            |services, tr| State::switch(tr, services.stay_awake.current() == Some(true)),
            |services, on| services.stay_awake.set(on),
        )
    },
    Control {
        present: |services| {
            services
                .power
                .modes()
                .iter()
                .any(|mode| mode == "power-saver")
        },
        ..switch(
            "low-power",
            "cc-low-power",
            "org.buntos.LowPower-symbolic",
            Group::Battery,
            |services, tr| State::switch(tr, services.power.low_power()),
            |services, on| {
                services
                    .power
                    .set_mode(if on { "power-saver" } else { "balanced" })
            },
        )
    },
    button(
        "screenshot",
        "cc-screenshot",
        "org.buntos.CaptureScreen-symbolic",
        Group::Screenshot,
        Press::Action("screenshot"),
    ),
    button(
        "screen-recording",
        "cc-screen-recording",
        "org.buntos.RecordScreen-symbolic",
        Group::Screenshot,
        Press::Action("screen-recording"),
    ),
    button(
        "lock-screen",
        "menu-lock-screen",
        "system-lock-screen-symbolic",
        Group::Lock,
        Press::Action("lock-screen"),
    ),
    button(
        "sleep",
        "menu-sleep",
        SLEEP_ICON,
        Group::Lock,
        Press::Action("sleep"),
    ),
    Control {
        present: |_| gio_unix::DesktopAppInfo::new(CALCULATOR).is_some(),
        ..button(
            "calculator",
            "cc-calculator",
            "accessories-calculator-symbolic",
            Group::Apps,
            Press::App(CALCULATOR),
        )
    },
    button(
        "clipboard",
        "clipboard-title",
        "edit-paste-symbolic",
        Group::Apps,
        Press::Action("clipboard-history"),
    ),
];

fn wifi(services: &Services, tr: &Translations) -> State {
    let network = &services.network;
    if !network.has_wifi() {
        // 유선만 있는 컴퓨터: 연결된 것만 보인다
        return State {
            on: true,
            status: tr.get("cc-wired"),
            usable: false,
            instead: Some(("network-title", "network-wired-symbolic")),
        };
    }
    let mut state = State::switch(tr, network.wifi_enabled());
    if state.on
        && let Some(ssid) = network.ssid()
    {
        state.status = ssid;
    }
    state
}

fn bluetooth(services: &Services, tr: &Translations) -> State {
    let bluetooth = &services.bluetooth;
    let mut state = State::switch(tr, bluetooth.powered());
    if !bluetooth.available() {
        state.usable = false;
        state.status = tr.get("cc-unavailable");
    }
    state
}

pub fn find(id: &str) -> Option<&'static Control> {
    CONTROLS.iter().find(|control| control.id == id)
}

/// 놓은 항목 가운데 이 컴퓨터에 있는 것과 그 크기
pub fn shown(layout: &Layout, services: &Services) -> Vec<(&'static Control, Size)> {
    layout
        .items()
        .iter()
        .filter_map(|item| {
            let control = find(&item.id)?;
            let size = if control.sizes.contains(&item.size) {
                item.size
            } else {
                control.sizes[0]
            };
            (control.present)(services).then_some((control, size))
        })
        .collect()
}

/// 이렇게 놓으면 제어 센터에 다 들어가는지
pub fn fits(layout: &Layout, services: &Services) -> bool {
    let sizes: Vec<Size> = shown(layout, services)
        .into_iter()
        .map(|(_, size)| size)
        .collect();
    control_layout::fits(&sizes)
}

pub fn load_layout() -> Layout {
    match shell_settings() {
        Some(settings) => {
            let values = settings.strv(LAYOUT_KEY);
            Layout::parse(values.iter().map(|value| value.as_str()))
        }
        None => Layout::parse(DEFAULT_LAYOUT),
    }
}

pub fn save_layout(layout: &Layout) {
    if let Some(settings) = shell_settings()
        && let Err(err) = settings.set_strv(LAYOUT_KEY, layout.to_values())
    {
        eprintln!("bunt-shell: {LAYOUT_KEY}: {err}");
    }
}

/// 제어 항목의 상태가 밖에서 바뀔 때마다 `changed`를 부른다
pub fn subscribe(services: &Services, changed: impl Fn() + Clone + 'static) {
    let listener = changed.clone();
    services.network.subscribe(move |_| listener());
    let listener = changed.clone();
    services.bluetooth.subscribe(move |_| listener());
    let listener = changed.clone();
    services.power.subscribe(move |_| listener());
    services.stay_awake.subscribe(move |_| changed());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_layout::{COLUMNS, place};

    #[test]
    fn every_control_has_its_own_name_in_the_settings() {
        for (index, control) in CONTROLS.iter().enumerate() {
            assert!(!control.id.contains(':'), "{}", control.id);
            assert!(!control.sizes.is_empty(), "{}", control.id);
            assert!(
                CONTROLS[index + 1..]
                    .iter()
                    .all(|other| other.id != control.id),
                "{} is there twice",
                control.id
            );
        }
        assert!(find("stay-awake").is_some());
        assert!(find("missing").is_none());
    }

    #[test]
    fn the_schema_and_the_shell_have_the_same_default_layout() {
        let schema = include_str!("../data/org.buntos.shell.gschema.xml");
        let values: Vec<String> = DEFAULT_LAYOUT
            .iter()
            .map(|value| format!("'{value}'"))
            .collect();
        let default = format!("<default>[{}]</default>", values.join(", "));
        let key = schema
            .split_once(&format!("<key name=\"{LAYOUT_KEY}\" type=\"as\">"))
            .expect("the key is in the schema")
            .1;
        assert!(key.trim_start().starts_with(&default), "{default}");
    }

    #[test]
    fn the_default_layout_has_no_gaps() {
        let layout = Layout::parse(DEFAULT_LAYOUT);
        let mut sizes = Vec::new();
        for item in layout.items() {
            let control = find(&item.id).expect("a known control");
            assert!(control.sizes.contains(&item.size), "{}", item.id);
            sizes.push(item.size);
        }
        let cells: usize = sizes
            .iter()
            .map(|size| {
                let (width, height) = size.span();
                width * height
            })
            .sum();
        assert_eq!(cells, place(&sizes).1 * COLUMNS);
    }
}
