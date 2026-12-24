// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 디스플레이: macOS처럼 맨 위에 화면 배치 판을 두고, 판에서 고른 화면 하나를 아래에서 다룬다.
//! 컴포지터 API(org.buntos.Compositor1)로 화면 자리와 주 디스플레이를 바꾸고(정렬 시트), 고급에서
//! 해상도, 주사율, 화면 크기(배율)를 바꾼다. 내장 화면이면 밝기(/sys/class/backlight를 읽고 logind로
//! 쓴다)와 클램쉘 모드 자리(2차에서 동작)가 보인다.
//! 화면 크기는 macOS처럼 "더 큰 텍스트 ↔ 더 많은 공간" 가운데 고르고, 고른 것이 어떤 해상도처럼
//! 보이는지 알린다. 화면에 보내는 실제 해상도는 그대로다
//! 「다음으로 사용」으로 한 화면을 다른 화면의 미러(복제본)로 쓸 수 있다(SetOutputMirror). 복제본은 배치 판에서
//! 원본 뒤에 겹쳐 그리고, 원본 쪽에는 「미러링 중지」를 둔다. 복제본의 화면 크기는 원본을 따르므로 숨긴다
//! 고급의 「회전」으로 세워 쓰는 모니터를 바로 보이게 돌린다(SetOutputRotation). macOS처럼 돌린 뒤 15초 안에
//! 「유지」를 누르지 않으면 이전 회전으로 되돌린다: 잘못 돌리면 화면을 읽고 누르기가 어렵다

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    time::{Duration, Instant},
};

use bunt_i18n::{FluentArgs, Translations};
use gtk4::{self as gtk, gio, glib, prelude::*};

use super::{
    Context,
    display_layout::{Canvas, Screen},
};
use crate::{
    dbus::{self, Debounce, Props, Remote},
    widgets::{self, BadgeSize, Tint, badge},
};

const COMPOSITOR: &str = "org.buntos.Compositor";
const COMPOSITOR_PATH: &str = "/org/buntos/Compositor";
const COMPOSITOR_INTERFACE: &str = "org.buntos.Compositor1";
const LOGIN: &str = "org.freedesktop.login1";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION: &str = "org.freedesktop.login1.Session";
const BACKLIGHT_DIR: &str = "/sys/class/backlight";
/// 밝기 막대가 밖에서 바뀐 밝기(자동 밝기, 제어 센터, 단축키)를 읽는 간격
const BACKLIGHT_POLL: Duration = Duration::from_millis(100);
/// 사람이 막대를 움직인 뒤 이만큼은 밖의 값으로 막대를 옮기지 않는다
const BACKLIGHT_HOLD: Duration = Duration::from_millis(500);
const ICON: &str = "video-display-symbolic";
const REFRESH_DELAY: Duration = Duration::from_millis(300);
/// 배치 판의 크기 (페이지, 정렬 시트)
const CANVAS_SIZE: (i32, i32) = (460, 170);
const SHEET_CANVAS_SIZE: (i32, i32) = (520, 300);
/// 고를 수 있는 회전: 모니터를 시계 방향으로 돌린 각도 (컴포지터의 SetOutputRotation과 같다)
const ROTATIONS: [u32; 4] = [0, 90, 180, 270];
/// 회전을 바꾼 뒤 「유지」를 기다리는 시간. 지나면 이전 회전으로 되돌린다 (macOS와 같은 15초)
const KEEP_SECONDS: u32 = 15;

#[derive(Clone, Debug, PartialEq)]
struct Output {
    name: String,
    description: String,
    builtin: bool,
    width: i32,
    height: i32,
    /// mHz
    refresh: i32,
    scale: f64,
    /// (너비, 높이, mHz), 선호 모드가 먼저
    modes: Vec<(i32, i32, i32)>,
    /// 고를 수 있는 배율 (작은 것부터)
    scales: Vec<f64>,
    /// 화면 크기로 고른 기본 배율
    preferred_scale: f64,
    /// 화면 배치의 자리와 논리 크기
    x: i32,
    y: i32,
    logical_width: i32,
    logical_height: i32,
    /// 메뉴 막대와 Dock이 있는 화면
    primary: bool,
    /// 이 화면이 복제하는 원본 화면의 이름. 미러가 아니면 빈 문자열 (예전 컴포지터는 이 값이 없다)
    mirror_of: String,
    /// 모니터를 시계 방향으로 돌린 각도. 예전 컴포지터는 이 값이 없고 회전을 바꾸지 못하므로 줄을 숨긴다
    rotation: Option<u32>,
}

/// 「다음으로 사용」의 항목
#[derive(Clone, Debug, PartialEq)]
enum UseAs {
    Main,
    Extended,
    /// 이 화면이 복제할 원본 화면 (커넥터 이름)
    Mirror(String),
}

/// 컴포지터에 보낼 요청. 차례대로 보낸다: 컴포지터도 받은 차례대로 처리한다
#[derive(Clone, Debug, PartialEq)]
enum Change {
    /// SetOutputMirror. `source`가 비면 미러를 끝낸다
    Mirror { name: String, source: String },
    /// SetPrimaryOutput
    Primary(String),
}

impl Output {
    fn from_props(props: &Props) -> Self {
        let modes = props
            .value("modes")
            .map(|modes| {
                modes
                    .iter()
                    .filter_map(|mode| {
                        Some((
                            mode.child_value(0).get::<i32>()?,
                            mode.child_value(1).get::<i32>()?,
                            mode.child_value(2).get::<i32>()?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name: props.string("name"),
            description: props.string("description"),
            builtin: props.bool("builtin"),
            width: props.get("width").unwrap_or(0),
            height: props.get("height").unwrap_or(0),
            refresh: props.get("refresh").unwrap_or(0),
            scale: props.get("scale").unwrap_or(1.0),
            modes,
            scales: props.get::<Vec<f64>>("scales").unwrap_or_default(),
            preferred_scale: props.get("preferred-scale").unwrap_or(1.0),
            x: props.get("x").unwrap_or(0),
            y: props.get("y").unwrap_or(0),
            logical_width: props.get("logical-width").unwrap_or(0),
            logical_height: props.get("logical-height").unwrap_or(0),
            primary: props.bool("primary"),
            mirror_of: props.string("mirror-of"),
            rotation: props.get("rotation"),
        }
    }

    /// 다른 화면의 미러(복제본)다
    fn is_mirror(&self) -> bool {
        !self.mirror_of.is_empty()
    }

    /// 이 화면을 복제하는 화면들
    fn replicas<'a>(&self, outputs: &'a [Output]) -> Vec<&'a Output> {
        outputs
            .iter()
            .filter(|other| other.mirror_of == self.name)
            .collect()
    }

    /// 사람에게 보이는 이름. EDID 이름이 없는 내장 화면(DSI 패널)은 커넥터 이름 대신 「내장 디스플레이」다
    fn label(&self, tr: &Translations) -> String {
        if self.builtin && self.description.is_empty() {
            tr.get("display-builtin")
        } else {
            self.title().to_owned()
        }
    }

    /// 배치 판의 썸네일. 예전 컴포지터라 논리 크기가 없으면 배율로 셈한다
    fn screen(&self, tr: &Translations) -> Screen {
        let (width, height) = if self.logical_width > 0 {
            (self.logical_width, self.logical_height)
        } else {
            self.looks_like(self.scale)
        };
        Screen {
            name: self.name.clone(),
            title: self.label(tr),
            x: self.x,
            y: self.y,
            width,
            height,
            primary: self.primary,
            mirror_of: self.is_mirror().then(|| self.mirror_of.clone()),
        }
    }

    /// 배율로 보이는 논리 해상도 (macOS의 "~처럼 보임")
    fn looks_like(&self, scale: f64) -> (i32, i32) {
        let side = |pixels: i32| (f64::from(pixels) / scale).round() as i32;
        (side(self.width), side(self.height))
    }

    /// 화면 이름 (EDID의 모델, 없으면 커넥터)
    fn title(&self) -> &str {
        if self.description.is_empty() {
            &self.name
        } else {
            &self.description
        }
    }

    /// 해상도 목록 (넓은 것부터, 같은 크기는 하나만)
    fn resolutions(&self) -> Vec<(i32, i32)> {
        let mut sizes: Vec<(i32, i32)> = self
            .modes
            .iter()
            .map(|(width, height, _)| (*width, *height))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        sizes.sort_by_key(|(width, height)| std::cmp::Reverse(width * height));
        sizes
    }

    /// 지금 해상도의 주사율들 (높은 것부터)
    fn refresh_rates(&self, width: i32, height: i32) -> Vec<i32> {
        let mut rates: Vec<i32> = self
            .modes
            .iter()
            .filter(|(w, h, _)| *w == width && *h == height)
            .map(|(_, _, refresh)| *refresh)
            .collect();
        rates.sort_unstable_by(|a, b| b.cmp(a));
        rates.dedup();
        rates
    }
}

/// 회전 목록의 이름: 표준, 90°, 180°, 270° (ROTATIONS의 차례)
fn rotation_labels(tr: &Translations) -> Vec<String> {
    ROTATIONS
        .iter()
        .map(|degrees| rotation_label(tr, *degrees))
        .collect()
}

fn rotation_label(tr: &Translations, degrees: u32) -> String {
    if degrees == 0 {
        return tr.get("display-rotation-standard");
    }
    let mut args = FluentArgs::new();
    args.set("degrees", degrees);
    tr.get_with("display-rotation-degrees", &args)
}

/// 「유지」 확인 창의 첫 줄: 무엇을 어떻게 돌렸는지
fn keep_message(tr: &Translations, name: &str, degrees: u32) -> String {
    let mut args = name_args(name);
    if degrees == 0 {
        return tr.get_with("display-keep-standard", &args);
    }
    args.set("degrees", degrees);
    tr.get_with("display-keep-rotated", &args)
}

/// 「유지」 확인 창의 남은 시간
fn keep_countdown(tr: &Translations, seconds: u32) -> String {
    let mut args = FluentArgs::new();
    args.set("seconds", seconds);
    tr.get_with("display-keep-countdown", &args)
}

/// 처음 고를 화면: 주 디스플레이, 없으면 내장 화면, 그것도 없으면 첫 화면
fn default_selection(outputs: &[Output]) -> Option<String> {
    outputs
        .iter()
        .find(|output| output.primary)
        .or_else(|| outputs.iter().find(|output| output.builtin))
        .or_else(|| outputs.first())
        .map(|output| output.name.clone())
}

fn hz(refresh: i32) -> i32 {
    (refresh + 500) / 1000
}

/// 「다음으로 사용」에 보일 항목. 원본이 될 수 있는 화면(복제본이 아닌 다른 화면)마다 미러 항목이 있다. 다른 화면이
/// 복제하는 원본은 미러가 되지 않고(사슬), 함께 쓸 다른 화면이 없으면 확장 디스플레이도 없다
fn use_as_choices(output: &Output, outputs: &[Output]) -> Vec<UseAs> {
    let sources: Vec<&Output> = outputs
        .iter()
        .filter(|other| other.name != output.name && !other.is_mirror())
        .collect();
    let mut choices = vec![UseAs::Main];
    if output.is_mirror() || !sources.is_empty() {
        choices.push(UseAs::Extended);
    }
    if output.replicas(outputs).is_empty() {
        choices.extend(
            sources
                .iter()
                .map(|source| UseAs::Mirror(source.name.clone())),
        );
    }
    choices
}

/// 지금 고른 항목
fn current_use(output: &Output) -> UseAs {
    if output.is_mirror() {
        UseAs::Mirror(output.mirror_of.clone())
    } else if output.primary {
        UseAs::Main
    } else {
        UseAs::Extended
    }
}

/// `choice`를 고르면 컴포지터에 보낼 요청. 복제본을 주 디스플레이로 쓰면 미러를 먼저 끝낸다. 주 디스플레이를 확장으로
/// 돌리면 다른 화면(내장 화면이 먼저)이 주 디스플레이가 된다
fn changes_for(output: &Output, outputs: &[Output], choice: &UseAs) -> Vec<Change> {
    if *choice == current_use(output) {
        return Vec::new();
    }
    let stop = Change::Mirror {
        name: output.name.clone(),
        source: String::new(),
    };
    match choice {
        UseAs::Mirror(source) => vec![Change::Mirror {
            name: output.name.clone(),
            source: source.clone(),
        }],
        UseAs::Main if output.is_mirror() => vec![stop, Change::Primary(output.name.clone())],
        UseAs::Main => vec![Change::Primary(output.name.clone())],
        UseAs::Extended if output.is_mirror() => vec![stop],
        UseAs::Extended => outputs
            .iter()
            .filter(|other| other.name != output.name && !other.is_mirror())
            .min_by_key(|other| !other.builtin)
            .map(|other| Change::Primary(other.name.clone()))
            .into_iter()
            .collect(),
    }
}

/// 이름의 마지막 글자에 받침이 있는지 (한국어 조사 고르기, i18n의 `$final`). 한글은 음절의 받침을 보고, 숫자와
/// 영문은 읽는 소리로 본다(1 일, 3 삼, 6 육, 7 칠, 8 팔, 0 영; L 엘, M 엠, N 엔, R 알). 그 밖은 받침이 없다고 본다
fn has_final_consonant(text: &str) -> bool {
    let Some(last) = text.chars().rev().find(|c| c.is_alphanumeric()) else {
        return false;
    };
    match last {
        '가'..='힣' => (u32::from(last) - 0xAC00) % 28 != 0,
        '0' | '1' | '3' | '6' | '7' | '8' => true,
        'l' | 'm' | 'n' | 'r' | 'L' | 'M' | 'N' | 'R' => true,
        _ => false,
    }
}

/// i18n의 조사 고르기 값: 받침이 있으면 yes
fn final_of(name: &str) -> &'static str {
    if has_final_consonant(name) {
        "yes"
    } else {
        "no"
    }
}

/// 조사가 붙는 이름 인자: `$name`과 `$final`
fn name_args(name: &str) -> FluentArgs<'static> {
    let mut args = FluentArgs::new();
    args.set("final", final_of(name));
    args.set("name", name.to_owned());
    args
}

/// 내장 화면 밝기 장치 (이름, 지금 값, 최댓값)
fn backlight() -> Option<(String, u32, u32)> {
    let entry = std::fs::read_dir(BACKLIGHT_DIR).ok()?.flatten().next()?;
    let read = |file: &str| -> Option<u32> {
        std::fs::read_to_string(entry.path().join(file))
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    Some((
        entry.file_name().to_string_lossy().into_owned(),
        read("brightness")?,
        read("max_brightness")?,
    ))
}

/// 페이지가 보이는 동안 밝기 막대가 밖에서 바뀐 밝기를 따라간다(자동 밝기가 천천히 바꾸는 것도 보인다). 막대를
/// 옮길 때는 값을 다시 쓰지 않게 신호를 막고, 사람이 방금 움직였으면 기다린다. 막대가 사라지면 멈춘다
fn follow_backlight(
    scale: &gtk::Scale,
    handler: glib::SignalHandlerId,
    touched: Rc<Cell<Option<Instant>>>,
) {
    let weak = scale.downgrade();
    glib::timeout_add_local(BACKLIGHT_POLL, move || {
        let Some(scale) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if !scale.is_mapped()
            || touched
                .get()
                .is_some_and(|at| at.elapsed() < BACKLIGHT_HOLD)
        {
            return glib::ControlFlow::Continue;
        }
        if let Some((_, current, _)) = backlight()
            && (scale.value() - f64::from(current)).abs() >= 1.0
        {
            scale.block_signal(&handler);
            scale.set_value(f64::from(current));
            scale.unblock_signal(&handler);
        }
        glib::ControlFlow::Continue
    });
}

/// 자동 밝기: 조도 센서(tb375fc-als)와 사용자 서비스 buntos-auto-brightness가 있을 때만 보인다
const AUTO_BRIGHTNESS_UNIT: &str = "buntos-auto-brightness.service";

fn auto_brightness_available() -> bool {
    std::path::Path::new("/usr/lib/systemd/user")
        .join(AUTO_BRIGHTNESS_UNIT)
        .exists()
        && std::fs::read_dir("/sys/bus/iio/devices").is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                std::fs::read_to_string(entry.path().join("name"))
                    .is_ok_and(|name| name.trim() == "tb375fc-als")
            })
        })
}

/// 켜져 있다는 표시이자 사용자가 맞춘 밝기 보정값(서비스가 쓴다)
fn auto_brightness_config() -> std::path::PathBuf {
    glib::user_config_dir()
        .join("buntos")
        .join("auto-brightness")
}

fn set_auto_brightness(on: bool) {
    let config = auto_brightness_config();
    if on {
        if !config.exists() {
            if let Some(dir) = config.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&config, "0\n");
        }
    } else {
        let _ = std::fs::remove_file(&config);
    }
    // enable이라야 다음 로그인에도 뜬다. 끄면 표시 파일이 없어 ConditionPathExists로도 뜨지 않는다
    let verb = if on { "enable" } else { "disable" };
    let argv =
        ["systemctl", "--user", verb, "--now", AUTO_BRIGHTNESS_UNIT].map(std::ffi::OsStr::new);
    if let Err(err) = gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
        eprintln!("bunt-settings: auto-brightness {verb}: {err}");
    }
}

struct DisplayPage {
    context: Rc<Context>,
    content: gtk::Box,
    compositor: RefCell<Option<Remote>>,
    outputs: RefCell<Vec<Output>>,
    debounce: Debounce,
    subscription: RefCell<Option<gio::SignalSubscription>>,
    /// 판에서 고른 화면 (커넥터 이름)
    selected: RefCell<Option<String>>,
    /// 열린 정렬 시트의 판
    sheet: RefCell<Option<std::rc::Weak<Canvas>>>,
    /// 클램쉘 모드 (GetClamshell). 예전 컴포지터는 없다
    clamshell: RefCell<Option<Clamshell>>,
    clamshell_subscription: RefCell<Option<gio::SignalSubscription>>,
    /// 터치 화면의 가장자리 스와이프로 뒤로·앞으로 가기 (GetEdgeBackSwipe). 예전 컴포지터는 없다
    edge_back: Cell<Option<bool>>,
}

/// 컴포지터의 클램쉘 모드 (GetClamshell: 켬, 덮개 스위치 있음, 덮개 닫힘, 클램쉘 중)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clamshell {
    enabled: bool,
    /// 덮개 스위치가 있다. 없으면(가상 머신, 데스크톱) 스위치를 숨긴다
    available: bool,
}

pub fn build(context: &Rc<Context>) -> gtk::Widget {
    let (scroller, column) = widgets::page();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(20)
        .build();
    column.append(&content);
    let page = Rc::new(DisplayPage {
        context: context.clone(),
        content,
        compositor: RefCell::new(None),
        outputs: RefCell::default(),
        debounce: Debounce::default(),
        subscription: RefCell::new(None),
        selected: RefCell::new(None),
        sheet: RefCell::new(None),
        clamshell: RefCell::new(None),
        edge_back: Cell::new(None),
        clamshell_subscription: RefCell::new(None),
    });
    // 컴포지터가 나중에 API를 열 수도 있으니 보일 때마다 다시 읽는다
    let weak = Rc::downgrade(&page);
    widgets::while_mapped(
        &scroller,
        move || {
            if let Some(page) = weak.upgrade() {
                page.schedule_refresh();
            }
        },
        || {},
    );
    glib::spawn_future_local(page.clone().start());
    widgets::keep_alive(&scroller, page);
    scroller.upcast()
}

impl DisplayPage {
    async fn start(self: Rc<Self>) {
        let Ok(bus) = dbus::session().await else {
            self.render_unavailable();
            return;
        };
        let weak = Rc::downgrade(&self);
        let subscription = dbus::subscribe(
            &bus,
            Some(COMPOSITOR),
            Some(COMPOSITOR_INTERFACE),
            Some("OutputsChanged"),
            None,
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.schedule_refresh();
                }
            },
        );
        self.subscription.replace(Some(subscription));
        // 덮개를 여닫거나 다른 곳에서 클램쉘을 바꾸면 다시 읽는다
        let weak = Rc::downgrade(&self);
        let clamshell = dbus::subscribe(
            &bus,
            Some(COMPOSITOR),
            Some(COMPOSITOR_INTERFACE),
            Some("ClamshellChanged"),
            None,
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.schedule_refresh();
                }
            },
        );
        self.clamshell_subscription.replace(Some(clamshell));
        self.compositor
            .replace(Some(Remote::new(&bus, COMPOSITOR, COMPOSITOR_PATH)));
        self.refresh().await;
    }

    fn schedule_refresh(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.debounce.run(REFRESH_DELAY, move || {
            if let Some(page) = weak.upgrade() {
                glib::spawn_future_local(async move { page.refresh().await });
            }
        });
    }

    async fn refresh(self: &Rc<Self>) {
        let Some(compositor) = self.compositor.borrow().clone() else {
            return;
        };
        match compositor
            .call(COMPOSITOR_INTERFACE, "GetOutputs", None)
            .await
        {
            Ok(reply) => {
                let outputs: Vec<Output> = reply
                    .child_value(0)
                    .iter()
                    .map(|dict| Output::from_props(&Props::new(dict)))
                    .collect();
                // 예전 컴포지터에는 GetClamshell이 없다: 스위치를 숨긴다
                let clamshell = compositor
                    .call(COMPOSITOR_INTERFACE, "GetClamshell", None)
                    .await
                    .ok()
                    .and_then(|reply| reply.get::<(bool, bool, bool, bool)>())
                    .map(|(enabled, available, _, _)| Clamshell { enabled, available });
                // 예전 컴포지터에는 GetEdgeBackSwipe가 없다: 스위치를 숨긴다
                let edge_back = compositor
                    .call(COMPOSITOR_INTERFACE, "GetEdgeBackSwipe", None)
                    .await
                    .ok()
                    .and_then(|reply| reply.get::<(bool,)>())
                    .map(|(on,)| on);
                if *self.outputs.borrow() == outputs
                    && *self.clamshell.borrow() == clamshell
                    && self.edge_back.get() == edge_back
                    && self.content.first_child().is_some()
                {
                    return;
                }
                self.outputs.replace(outputs);
                self.clamshell.replace(clamshell);
                self.edge_back.set(edge_back);
                self.update_sheet();
                self.render();
            }
            Err(_) => self.render_unavailable(),
        }
    }

    fn clear(&self) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
    }

    fn render_unavailable(&self) {
        let tr = &self.context.tr;
        self.clear();
        self.outputs.borrow_mut().clear();
        self.content.append(&widgets::placeholder(
            ICON,
            Tint::Gray,
            &tr.get("display-unavailable-title"),
            &tr.get("display-unavailable-description"),
        ));
        self.brightness_group();
    }

    fn render(self: &Rc<Self>) {
        let tr = &self.context.tr;
        self.clear();
        let outputs = self.outputs.borrow().clone();
        if outputs.is_empty() {
            self.render_unavailable();
            return;
        }
        let selected = self
            .selected
            .borrow()
            .clone()
            .filter(|name| outputs.iter().any(|output| output.name == *name))
            .or_else(|| default_selection(&outputs));
        self.selected.replace(selected.clone());
        let Some(output) = outputs
            .iter()
            .find(|output| Some(&output.name) == selected.as_ref())
        else {
            return;
        };
        self.arrangement_panel(tr, &outputs, selected);
        self.output_group(tr, output, &outputs);
        if output.builtin {
            self.brightness_group();
            self.clamshell_group(tr);
            self.edge_back_group(tr);
        }
        self.advanced_group(tr, output, &outputs);
    }

    /// 맨 위의 화면 배치 판. 화면을 누르면 아래 항목이 그 화면을 다룬다. 화면이 둘 이상이면 「정렬…」 단추가
    /// 왼쪽 아래에 있다
    fn arrangement_panel(
        self: &Rc<Self>,
        tr: &Translations,
        outputs: &[Output],
        selected: Option<String>,
    ) {
        let panel = gtk::Overlay::builder()
            .css_classes(["arrangement-panel"])
            .build();
        let canvas = Canvas::new(CANVAS_SIZE.0, CANVAS_SIZE.1, false);
        canvas.set_screens(
            outputs.iter().map(|output| output.screen(tr)).collect(),
            selected,
        );
        let weak = Rc::downgrade(self);
        canvas.connect_select(move |name| {
            if let Some(page) = weak.upgrade() {
                page.selected.replace(Some(name.to_owned()));
                page.render();
            }
        });
        panel.set_child(Some(&canvas.fixed));
        widgets::keep_alive(&panel, canvas.clone());
        // 미러 복제본은 원본의 자리를 따르므로 옮길 수 있는 화면이 둘 이상일 때만 정렬한다
        let movable = outputs.iter().filter(|output| !output.is_mirror()).count();
        // 미러링 중이면 판 아래에 누가 누구를 미러링하는지 적는다
        let captions: Vec<String> = outputs
            .iter()
            .filter(|output| output.is_mirror())
            .filter_map(|replica| {
                let source = outputs
                    .iter()
                    .find(|source| source.name == replica.mirror_of)?;
                let (replica, source) = (replica.label(tr), source.label(tr));
                let mut args = FluentArgs::new();
                args.set("replica-final", final_of(&replica));
                args.set("source-final", final_of(&source));
                args.set("replica", replica);
                args.set("source", source);
                Some(tr.get_with("display-mirror-caption", &args))
            })
            .collect();
        if !captions.is_empty() {
            let caption = gtk::Label::builder()
                .label(captions.join("\n"))
                .halign(if movable > 1 {
                    gtk::Align::End
                } else {
                    gtk::Align::Center
                })
                .valign(gtk::Align::End)
                .margin_bottom(10)
                .margin_end(12)
                .css_classes(["row-subtitle"])
                .build();
            panel.add_overlay(&caption);
        }
        if movable > 1 {
            let arrange = gtk::Button::builder()
                .label(tr.get("display-arrange"))
                .halign(gtk::Align::Start)
                .valign(gtk::Align::End)
                .margin_start(12)
                .margin_bottom(12)
                .build();
            let page = self.clone();
            arrange.connect_clicked(move |_| page.open_arrange_sheet());
            panel.add_overlay(&arrange);
        }
        self.content.append(&panel);
    }

    /// 정렬 시트: 화면을 끌어 자리를 바꾸고 메뉴 막대를 끌어 주 디스플레이를 바꾼다. 바꾼 것은 곧바로
    /// 컴포지터에 가고, 컴포지터가 맞춘 자리가 OutputsChanged로 다시 온다 (update_sheet)
    fn open_arrange_sheet(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let sheet = widgets::Sheet::new(
            self.context.window().as_ref(),
            None,
            &tr.get("display-arrange-title"),
            Some(&tr.get("display-arrange-description")),
            None,
            &tr.get("display-arrange-done"),
        );
        sheet.window.set_default_width(SHEET_CANVAS_SIZE.0 + 60);
        let canvas = Canvas::new(SHEET_CANVAS_SIZE.0, SHEET_CANVAS_SIZE.1, true);
        canvas.fixed.add_css_class("arrangement-sheet-canvas");
        let page = Rc::downgrade(self);
        canvas.connect_move(move |name, x, y| {
            if let Some(page) = page.upgrade() {
                page.call_compositor("SetOutputPosition", (name, x, y).to_variant());
            }
        });
        let page = Rc::downgrade(self);
        canvas.connect_primary(move |name| {
            if let Some(page) = page.upgrade() {
                page.call_compositor("SetPrimaryOutput", (name,).to_variant());
            }
        });
        sheet.content.append(&canvas.fixed);
        self.sheet.replace(Some(Rc::downgrade(&canvas)));
        self.update_sheet();
        let window = sheet.window.clone();
        sheet.confirm.connect_clicked(move |_| window.close());
        widgets::keep_alive(&sheet.window, canvas);
        sheet.present();
    }

    fn update_sheet(&self) {
        let canvas = self
            .sheet
            .borrow()
            .as_ref()
            .and_then(std::rc::Weak::upgrade);
        if let Some(canvas) = canvas {
            let tr = &self.context.tr;
            let screens = self
                .outputs
                .borrow()
                .iter()
                .map(|output| output.screen(tr))
                .collect();
            canvas.set_screens(screens, None);
        }
    }

    /// 클램쉘 모드: 덮개를 닫아도 바깥 화면과 바깥 키보드·마우스로 계속 쓴다(컴포지터의 lid.rs). 덮개 스위치가 없는
    /// 기기와 예전 컴포지터에서는 보이지 않는다. 바꾸면 곧바로 쓰이고 다음 로그인에도 남는다
    fn clamshell_group(self: &Rc<Self>, tr: &Translations) {
        let Some(clamshell) = *self.clamshell.borrow() else {
            return;
        };
        if !clamshell.available {
            return;
        }
        let list = widgets::group(&self.content, None, None);
        let (row, switch) = widgets::switch_row(
            &tr.get("display-clamshell"),
            Some(&tr.get("display-clamshell-description")),
        );
        switch.set_active(clamshell.enabled);
        let page = self.clone();
        switch.connect_active_notify(move |switch| {
            page.call_compositor("SetClamshell", (switch.is_active(),).to_variant());
        });
        list.append(&row);
    }

    /// 가장자리 스와이프로 뒤로 가기: 터치 화면에서 창의 왼쪽 가장자리를 안쪽으로 밀면 뒤로, 오른쪽은 앞으로 간다
    /// (컴포지터의 touch.rs). 예전 컴포지터에서는 보이지 않는다. 바꾸면 곧바로 쓰이고 다음 로그인에도 남는다
    fn edge_back_group(self: &Rc<Self>, tr: &Translations) {
        let Some(on) = self.edge_back.get() else {
            return;
        };
        let list = widgets::group(&self.content, None, None);
        let (row, switch) = widgets::switch_row(
            &tr.get("display-edge-back"),
            Some(&tr.get("display-edge-back-description")),
        );
        switch.set_active(on);
        let page = self.clone();
        switch.connect_active_notify(move |switch| {
            page.edge_back.set(Some(switch.is_active()));
            page.call_compositor("SetEdgeBackSwipe", (switch.is_active(),).to_variant());
        });
        list.append(&row);
    }

    /// 고른 화면: 이름과 실제 모드, 화면이 둘 이상이면 「다음으로 사용」(주 디스플레이 / 확장 디스플레이 /
    /// ‹원본› 미러링). 다른 화면이 이 화면을 미러링하면 「미러링 중지」 줄이 있다
    fn output_group(self: &Rc<Self>, tr: &Translations, output: &Output, outputs: &[Output]) {
        let mut args = FluentArgs::new();
        args.set("width", output.width);
        args.set("height", output.height);
        args.set("refresh", hz(output.refresh));
        let mut subtitle = tr.get_with("display-current-mode", &args);
        let kind = if output.builtin {
            tr.get("display-builtin")
        } else {
            tr.get("display-external")
        };
        let source = outputs
            .iter()
            .find(|source| output.is_mirror() && source.name == output.mirror_of);
        if let Some(source) = source {
            let mirroring = tr.get_with("display-mirroring", &name_args(&source.label(tr)));
            subtitle = format!("{subtitle} · {mirroring}");
        }
        let list = widgets::group(&self.content, None, None);
        list.append(&widgets::hero_row(
            &badge(ICON, Tint::Blue, BadgeSize::Medium),
            &output.label(tr),
            &format!("{kind} · {subtitle}"),
            None,
        ));
        if outputs.len() < 2 {
            return;
        }
        let choices = use_as_choices(output, outputs);
        let labels: Vec<String> = choices
            .iter()
            .map(|choice| match choice {
                UseAs::Main => tr.get("display-use-main"),
                UseAs::Extended => tr.get("display-use-extended"),
                UseAs::Mirror(source) => {
                    let label = outputs
                        .iter()
                        .find(|other| other.name == *source)
                        .map_or_else(|| source.clone(), |other| other.label(tr));
                    tr.get_with("display-use-mirror", &name_args(&label))
                }
            })
            .collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let dropdown = gtk::DropDown::from_strings(&refs);
        if let Some(index) = choices
            .iter()
            .position(|choice| *choice == current_use(output))
        {
            dropdown.set_selected(index as u32);
        }
        // 고를 것이 하나뿐이면(다른 화면이 모두 이 화면을 미러링한다) 보이기만 한다
        dropdown.set_sensitive(choices.len() > 1);
        let page = self.clone();
        let (selected, all) = (output.clone(), outputs.to_vec());
        dropdown.connect_selected_notify(move |dropdown| {
            if let Some(choice) = choices.get(dropdown.selected() as usize) {
                page.apply_changes(changes_for(&selected, &all, choice));
            }
        });
        list.append(&widgets::row(&tr.get("display-use-as"), &dropdown));
        let replicas = output.replicas(outputs);
        if !replicas.is_empty() {
            self.stop_mirroring_row(tr, &list, &replicas);
        }
    }

    /// 다른 화면이 이 화면을 미러링하는 동안: 누가 미러링하는지와 「미러링 중지」. 누르면 복제본이 모두 혼자 켜진다
    fn stop_mirroring_row(
        self: &Rc<Self>,
        tr: &Translations,
        list: &gtk::ListBox,
        replicas: &[&Output],
    ) {
        let names: Vec<String> = replicas.iter().map(|replica| replica.label(tr)).collect();
        let mut args = FluentArgs::new();
        args.set("name", names.join(", "));
        let (row, accessories) = widgets::rich_row(
            None,
            &tr.get("display-mirror-title"),
            Some(&tr.get_with("display-mirrored-by", &args)),
        );
        let button = gtk::Button::with_label(&tr.get("display-stop-mirroring"));
        let changes: Vec<Change> = replicas
            .iter()
            .map(|replica| Change::Mirror {
                name: replica.name.clone(),
                source: String::new(),
            })
            .collect();
        let page = self.clone();
        button.connect_clicked(move |_| page.apply_changes(changes.clone()));
        accessories.append(&button);
        list.append(&row);
    }

    /// 고급: 화면에 실제로 보내는 해상도와 주사율, 그리고 화면 크기(배율). 화면 크기는 해상도와 달리 앱이 보는
    /// 공간만 바꾸고 선명함은 그대로 둔다
    fn advanced_group(self: &Rc<Self>, tr: &Translations, output: &Output, outputs: &[Output]) {
        // 미러 복제본은 원본의 장면을 그대로 보이므로 화면 크기는 원본의 것이다
        let source = outputs
            .iter()
            .find(|source| output.is_mirror() && source.name == output.mirror_of)
            .map(|source| source.label(tr));
        let description = match &source {
            Some(source) => tr.get_with("display-mirror-description", &name_args(source)),
            None => tr.get("display-resolution-description"),
        };
        let list = widgets::group(
            &self.content,
            Some(&tr.get("display-advanced")),
            Some(&description),
        );
        if let Some(row) = self.resolution_row(tr, output, &tr.get("display-resolution-title")) {
            list.append(&row);
        }
        let rates = output.refresh_rates(output.width, output.height);
        if rates.len() > 1 {
            let labels: Vec<String> = rates
                .iter()
                .map(|rate| {
                    let mut args = FluentArgs::new();
                    args.set("refresh", hz(*rate));
                    tr.get_with("display-refresh-value", &args)
                })
                .collect();
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            let dropdown = gtk::DropDown::from_strings(&refs);
            if let Some(index) = rates.iter().position(|rate| *rate == output.refresh) {
                dropdown.set_selected(index as u32);
            }
            let page = self.clone();
            let (name, width, height) = (output.name.clone(), output.width, output.height);
            dropdown.connect_selected_notify(move |dropdown| {
                if let Some(rate) = rates.get(dropdown.selected() as usize) {
                    page.set_mode(&name, width, height, *rate);
                }
            });
            list.append(&widgets::row(&tr.get("display-refresh"), &dropdown));
        } else if output.refresh > 0 {
            let mut args = FluentArgs::new();
            args.set("refresh", hz(output.refresh));
            list.append(&widgets::info_row(
                &tr.get("display-refresh"),
                &tr.get_with("display-refresh-value", &args),
            ));
        }
        if let Some(rotation) = output.rotation {
            list.append(&self.rotation_row(tr, output, rotation));
        }
        if let Some(source) = &source {
            list.append(&widgets::info_row(
                &tr.get("display-size"),
                &tr.get_with("display-mirror-size", &name_args(source)),
            ));
        } else if output.scales.len() > 1 {
            list.append(&widgets::info_row(&tr.get("display-size"), ""));
            list.append(&self.scale_row(tr, output));
        }
    }

    /// 회전: 표준 · 90° · 180° · 270°. 고르면 곧바로 돌리고 「유지」를 묻는다
    fn rotation_row(
        self: &Rc<Self>,
        tr: &Translations,
        output: &Output,
        rotation: u32,
    ) -> gtk::ListBoxRow {
        let labels = rotation_labels(tr);
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let dropdown = gtk::DropDown::from_strings(&refs);
        if let Some(index) = ROTATIONS.iter().position(|degrees| *degrees == rotation) {
            dropdown.set_selected(index as u32);
        }
        let page = self.clone();
        let (name, label) = (output.name.clone(), output.label(tr));
        dropdown.connect_selected_notify(move |dropdown| {
            if let Some(degrees) = ROTATIONS.get(dropdown.selected() as usize)
                && *degrees != rotation
            {
                page.rotate(&name, &label, *degrees, rotation);
            }
        });
        widgets::row(&tr.get("display-rotation"), &dropdown)
    }

    /// 화면을 돌리고 「유지」를 묻는다. 「되돌리기」, Esc, 창 닫기, 시간이 다 되면 `previous`로 되돌린다
    fn rotate(self: &Rc<Self>, name: &str, label: &str, degrees: u32, previous: u32) {
        let Some(compositor) = self.compositor.borrow().clone() else {
            return;
        };
        let page = self.clone();
        let (name, label) = (name.to_owned(), label.to_owned());
        glib::spawn_future_local(async move {
            let args = (name.as_str(), degrees).to_variant();
            if let Err(err) = compositor
                .call(COMPOSITOR_INTERFACE, "SetOutputRotation", Some(args))
                .await
            {
                page.context
                    .notify_error("display-error", dbus::message(&err));
                page.schedule_refresh();
                return;
            }
            page.ask_to_keep(&name, &label, degrees, previous);
        });
    }

    fn ask_to_keep(self: &Rc<Self>, name: &str, label: &str, degrees: u32, previous: u32) {
        let tr = &self.context.tr;
        let sheet = widgets::Sheet::new(
            self.context.window().as_ref(),
            Some(&badge(ICON, Tint::Blue, BadgeSize::Large)),
            &tr.get("display-keep-title"),
            Some(&keep_message(tr, label, degrees)),
            Some(&tr.get("display-keep-revert")),
            &tr.get("display-keep"),
        );
        let countdown = gtk::Label::builder()
            .label(keep_countdown(tr, KEEP_SECONDS))
            .xalign(0.0)
            .css_classes(["sheet-description"])
            .build();
        sheet.content.append(&countdown);
        // 「유지」를 누른 것만 남긴다. 「되돌리기」, Esc, 창 닫기는 모두 창을 닫으므로 닫힐 때 되돌린다
        let kept = Rc::new(Cell::new(false));
        let window = sheet.window.clone();
        sheet.confirm.connect_clicked(glib::clone!(
            #[strong]
            kept,
            move |_| {
                kept.set(true);
                window.close();
            }
        ));
        let left = Rc::new(Cell::new(KEEP_SECONDS));
        let timer = glib::timeout_add_seconds_local(
            1,
            glib::clone!(
                #[weak(rename_to = window)]
                sheet.window,
                #[strong]
                left,
                #[strong(rename_to = tr)]
                self.context.tr,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let seconds = left.get().saturating_sub(1);
                    left.set(seconds);
                    if seconds == 0 {
                        window.close();
                        return glib::ControlFlow::Break;
                    }
                    countdown.set_label(&keep_countdown(&tr, seconds));
                    glib::ControlFlow::Continue
                }
            ),
        );
        let timer = Rc::new(RefCell::new(Some(timer)));
        let page = Rc::downgrade(self);
        let name = name.to_owned();
        sheet.window.connect_close_request(move |_| {
            // 시간이 다 되어 닫혔으면 타이머는 이미 끝났다
            if left.get() > 0
                && let Some(timer) = timer.borrow_mut().take()
            {
                timer.remove();
            }
            if !kept.get()
                && let Some(page) = page.upgrade()
            {
                page.call_compositor("SetOutputRotation", (name.as_str(), previous).to_variant());
            }
            glib::Propagation::Proceed
        });
        sheet.present();
    }

    fn resolution_row(
        self: &Rc<Self>,
        tr: &Translations,
        output: &Output,
        title: &str,
    ) -> Option<gtk::ListBoxRow> {
        let resolutions = output.resolutions();
        if resolutions.is_empty() {
            return None;
        }
        let preferred = output.modes.first().map(|(w, h, _)| (*w, *h));
        let labels: Vec<String> = resolutions
            .iter()
            .map(|(width, height)| {
                let mut args = FluentArgs::new();
                args.set("width", *width);
                args.set("height", *height);
                let id = if Some((*width, *height)) == preferred {
                    "display-resolution-preferred"
                } else {
                    "display-resolution"
                };
                tr.get_with(id, &args)
            })
            .collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let dropdown = gtk::DropDown::from_strings(&refs);
        if let Some(index) = resolutions
            .iter()
            .position(|size| *size == (output.width, output.height))
        {
            dropdown.set_selected(index as u32);
        }
        let page = self.clone();
        let output = output.clone();
        dropdown.connect_selected_notify(move |dropdown| {
            let Some((width, height)) = resolutions.get(dropdown.selected() as usize) else {
                return;
            };
            // 같은 해상도의 가장 높은 주사율로 바꾼다
            let refresh = output
                .refresh_rates(*width, *height)
                .first()
                .copied()
                .unwrap_or(0);
            page.set_mode(&output.name, *width, *height, refresh);
        });
        Some(widgets::row(title, &dropdown))
    }

    /// macOS 26의 디스플레이 크기 고르기: 큰 배율(더 큰 텍스트)이 왼쪽, 1배(더 많은 공간)가
    /// 오른쪽이다. 기본 배율 아래에 "기본값"을 달고, 고른 것이 어떤 해상도처럼 보이는지 적는다
    fn scale_row(self: &Rc<Self>, tr: &Translations, output: &Output) -> gtk::ListBoxRow {
        let mut scales = output.scales.clone();
        scales.sort_by(|a, b| b.total_cmp(a));
        let looks_like = |scale: f64| {
            let (width, height) = output.looks_like(scale);
            let mut args = FluentArgs::new();
            args.set("width", width);
            args.set("height", height);
            args.set("percent", (scale * 100.0).round() as i64);
            tr.get_with("display-looks-like", &args)
        };
        let summary = gtk::Label::builder()
            .label(looks_like(output.scale))
            .css_classes(["row-subtitle"])
            .build();
        let choices = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::Center)
            .homogeneous(true)
            .build();
        let mut first: Option<gtk::ToggleButton> = None;
        let count = scales.len();
        for (index, scale) in scales.iter().enumerate() {
            // 배율이 클수록 미리보기 글자가 크다
            let sample = gtk::Label::builder()
                .label("Aa")
                .css_classes([format!("scale-sample-{}", (count - 1 - index).min(4)).as_str()])
                .build();
            let screen = gtk::Box::builder()
                .width_request(64)
                .height_request(42)
                .hexpand(false)
                .css_classes(["scale-screen"])
                .build();
            sample.set_hexpand(true);
            screen.append(&sample);
            let button = gtk::ToggleButton::builder()
                .child(&screen)
                .active((scale - output.scale).abs() < 0.01)
                .tooltip_text(looks_like(*scale))
                .halign(gtk::Align::Center)
                .css_classes(["scale-choice"])
                .build();
            match &first {
                Some(first) => button.set_group(Some(first)),
                None => first = Some(button.clone()),
            }
            let page = self.clone();
            let (name, scale) = (output.name.clone(), *scale);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    page.set_scale(&name, scale);
                }
            });
            // macOS처럼 기본값과 양 끝에만 이름을 단다
            let caption = if (scale - output.preferred_scale).abs() < 0.01 {
                tr.get("display-default")
            } else if index == 0 {
                tr.get("display-larger-text")
            } else if index + 1 == count {
                tr.get("display-more-space")
            } else {
                String::new()
            };
            let choice = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .build();
            choice.append(&button);
            choice.append(
                &gtk::Label::builder()
                    .label(caption)
                    .justify(gtk::Justification::Center)
                    .wrap(true)
                    .css_classes(["choice-label"])
                    .build(),
            );
            choices.append(&choice);
        }
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .css_classes(["scale-row"])
            .build();
        column.append(&choices);
        column.append(&summary);
        gtk::ListBoxRow::builder()
            .child(&column)
            .activatable(false)
            .build()
    }

    /// 내장 화면 밝기. 밝기 장치가 없으면(가상 머신, 데스크톱) 보이지 않는다
    fn brightness_group(&self) {
        let Some((device, current, max)) = backlight() else {
            return;
        };
        let tr = &self.context.tr;
        let list = widgets::group(&self.content, Some(&tr.get("display-brightness")), None);
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1.0, f64::from(max), 1.0);
        scale.set_value(f64::from(current));
        scale.set_draw_value(false);
        scale.set_hexpand(true);
        scale.set_width_request(240);
        let context = self.context.clone();
        let debounce = Debounce::default();
        let touched = Rc::new(Cell::new(None::<Instant>));
        let user = touched.clone();
        let handler = scale.connect_value_changed(move |scale| {
            user.set(Some(Instant::now()));
            let weak = scale.downgrade();
            let (device, context) = (device.clone(), context.clone());
            // 끄는 동안 여러 번 불리므로 잠시 뒤 그때의 값을 쓴다
            debounce.run(Duration::from_millis(60), move || {
                let Some(scale) = weak.upgrade() else {
                    return;
                };
                let value = scale.value().round() as u32;
                glib::spawn_future_local(async move {
                    let Ok(bus) = dbus::system().await else {
                        return;
                    };
                    let session = Remote::new(&bus, LOGIN, SESSION_PATH);
                    let args = ("backlight", device.as_str(), value).to_variant();
                    if let Err(err) = session.call(SESSION, "SetBrightness", Some(args)).await {
                        context.notify_error("display-error", dbus::message(&err));
                    }
                });
            });
        });
        follow_backlight(&scale, handler, touched);
        let low = widgets::symbol("display-brightness-symbolic");
        let (row, accessories) = widgets::rich_row(Some(low.upcast_ref()), "", None);
        accessories.append(&scale);
        list.append(&row);
        if auto_brightness_available() {
            let (row, switch) = widgets::switch_row(
                &tr.get("display-auto-brightness"),
                Some(&tr.get("display-auto-brightness-description")),
            );
            switch.set_active(auto_brightness_config().exists());
            switch.connect_active_notify(|switch| set_auto_brightness(switch.is_active()));
            list.append(&row);
        }
    }

    /// 「다음으로 사용」과 「미러링 중지」의 요청을 차례대로 보낸다. 앞의 것이 실패하면 멈추고 알린 뒤 다시 읽는다.
    /// 컴포지터는 받은 차례대로 처리하므로 미러를 끝낸 뒤 주 디스플레이를 고르는 것도 그 차례대로 된다
    fn apply_changes(self: &Rc<Self>, changes: Vec<Change>) {
        let Some(compositor) = self.compositor.borrow().clone() else {
            return;
        };
        if changes.is_empty() {
            return;
        }
        let page = self.clone();
        glib::spawn_future_local(async move {
            for change in changes {
                let (method, args) = match &change {
                    Change::Mirror { name, source } => (
                        "SetOutputMirror",
                        (name.as_str(), source.as_str()).to_variant(),
                    ),
                    Change::Primary(name) => ("SetPrimaryOutput", (name.as_str(),).to_variant()),
                };
                if let Err(err) = compositor
                    .call(COMPOSITOR_INTERFACE, method, Some(args))
                    .await
                {
                    page.context
                        .notify_error("display-error", dbus::message(&err));
                    page.schedule_refresh();
                    return;
                }
            }
        });
    }

    /// 컴포지터 메서드를 부른다. 실패하면 알리고 다시 읽는다
    fn call_compositor(self: &Rc<Self>, method: &'static str, args: glib::Variant) {
        let Some(compositor) = self.compositor.borrow().clone() else {
            return;
        };
        let page = self.clone();
        glib::spawn_future_local(async move {
            if let Err(err) = compositor
                .call(COMPOSITOR_INTERFACE, method, Some(args))
                .await
            {
                page.context
                    .notify_error("display-error", dbus::message(&err));
                page.schedule_refresh();
            }
        });
    }

    fn set_mode(self: &Rc<Self>, name: &str, width: i32, height: i32, refresh: i32) {
        let Some(compositor) = self.compositor.borrow().clone() else {
            return;
        };
        let page = self.clone();
        let args = (name, width, height, refresh).to_variant();
        glib::spawn_future_local(async move {
            if let Err(err) = compositor
                .call(COMPOSITOR_INTERFACE, "SetOutputMode", Some(args))
                .await
            {
                page.context
                    .notify_error("display-error", dbus::message(&err));
                page.schedule_refresh();
            }
        });
    }

    fn set_scale(self: &Rc<Self>, name: &str, scale: f64) {
        let Some(compositor) = self.compositor.borrow().clone() else {
            return;
        };
        let current = self
            .outputs
            .borrow()
            .iter()
            .find(|output| output.name == name)
            .map(|output| output.scale);
        if current.is_some_and(|current| (current - scale).abs() < 0.01) {
            return;
        }
        let page = self.clone();
        let args = (name, scale).to_variant();
        glib::spawn_future_local(async move {
            if let Err(err) = compositor
                .call(COMPOSITOR_INTERFACE, "SetOutputScale", Some(args))
                .await
            {
                page.context
                    .notify_error("display-error", dbus::message(&err));
                page.schedule_refresh();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output() -> Output {
        Output {
            name: "Virtual-1".into(),
            description: String::new(),
            builtin: false,
            width: 1280,
            height: 800,
            refresh: 60000,
            scale: 1.0,
            modes: vec![
                (1280, 800, 60000),
                (1920, 1080, 60000),
                (1920, 1080, 74973),
                (1024, 768, 60000),
            ],
            scales: vec![1.0, 1.25],
            preferred_scale: 1.0,
            x: 0,
            y: 0,
            logical_width: 1280,
            logical_height: 800,
            primary: false,
            mirror_of: String::new(),
            rotation: Some(0),
        }
    }

    /// 내장 화면(주 디스플레이)과 바깥 화면 하나. `mirror`면 바깥 화면이 내장 화면을 복제한다
    fn tablet_and_monitor(mirror: bool) -> (Output, Output) {
        let builtin = Output {
            name: "DSI-1".into(),
            builtin: true,
            primary: true,
            ..output()
        };
        let monitor = Output {
            name: "DP-1".into(),
            description: "V15FPGL-144".into(),
            mirror_of: if mirror {
                "DSI-1".into()
            } else {
                String::new()
            },
            ..output()
        };
        (builtin, monitor)
    }

    fn mirror(name: &str, source: &str) -> Change {
        Change::Mirror {
            name: name.into(),
            source: source.into(),
        }
    }

    /// 시안 1: 확장 디스플레이인 바깥 화면은 내장 화면을 미러링할 수 있다
    #[test]
    fn an_extended_display_can_mirror_another() {
        let (builtin, monitor) = tablet_and_monitor(false);
        let outputs = [builtin.clone(), monitor.clone()];
        assert_eq!(
            use_as_choices(&monitor, &outputs),
            [UseAs::Main, UseAs::Extended, UseAs::Mirror("DSI-1".into())]
        );
        assert_eq!(current_use(&monitor), UseAs::Extended);
        assert_eq!(
            changes_for(&monitor, &outputs, &UseAs::Mirror("DSI-1".into())),
            [mirror("DP-1", "DSI-1")]
        );
        // 같은 것을 다시 고르면 아무것도 보내지 않는다
        assert_eq!(changes_for(&monitor, &outputs, &UseAs::Extended), []);
        // 주 디스플레이를 확장으로 돌리면 다른 화면이 주 디스플레이가 된다
        assert_eq!(
            changes_for(&builtin, &outputs, &UseAs::Extended),
            [Change::Primary("DP-1".into())]
        );
    }

    /// 시안 2: 복제본을 주 디스플레이나 확장으로 돌리면 먼저 미러를 끝낸다
    #[test]
    fn a_replica_stops_mirroring_before_it_is_used_otherwise() {
        let (builtin, monitor) = tablet_and_monitor(true);
        let outputs = [builtin, monitor.clone()];
        assert_eq!(current_use(&monitor), UseAs::Mirror("DSI-1".into()));
        assert_eq!(
            use_as_choices(&monitor, &outputs),
            [UseAs::Main, UseAs::Extended, UseAs::Mirror("DSI-1".into())]
        );
        assert_eq!(
            changes_for(&monitor, &outputs, &UseAs::Main),
            [mirror("DP-1", ""), Change::Primary("DP-1".into())]
        );
        assert_eq!(
            changes_for(&monitor, &outputs, &UseAs::Extended),
            [mirror("DP-1", "")]
        );
        assert_eq!(
            changes_for(&monitor, &outputs, &UseAs::Mirror("DSI-1".into())),
            []
        );
    }

    /// 시안 3: 미러링되는 원본은 미러가 되지 않고(사슬), 다른 화면이 모두 복제본이면 주 디스플레이뿐이다
    #[test]
    fn a_mirrored_source_cannot_mirror_or_be_extended_alone() {
        let (builtin, monitor) = tablet_and_monitor(true);
        let outputs = [builtin.clone(), monitor.clone()];
        assert_eq!(use_as_choices(&builtin, &outputs), [UseAs::Main]);
        assert_eq!(builtin.replicas(&outputs), [&monitor]);
        // 화면이 셋이면 원본도 확장이 될 수 있지만 미러는 되지 않는다
        let third = Output {
            name: "DP-2".into(),
            ..output()
        };
        let outputs = [builtin.clone(), monitor, third.clone()];
        assert_eq!(
            use_as_choices(&builtin, &outputs),
            [UseAs::Main, UseAs::Extended]
        );
        // 셋째 화면은 원본만 고를 수 있다: 복제본(DP-1)은 원본이 되지 않는다
        assert_eq!(
            use_as_choices(&third, &outputs),
            [UseAs::Main, UseAs::Extended, UseAs::Mirror("DSI-1".into())]
        );
    }

    #[test]
    fn particles_follow_the_last_sound() {
        // 한글은 받침
        assert!(!has_final_consonant("내장 디스플레이"));
        assert!(has_final_consonant("휴대용 화면"));
        assert!(has_final_consonant("삼성"));
        // 숫자와 영문은 읽는 소리: 4(사)·Q(큐)·I(아이)는 받침이 없고, 1(일)·M(엠)은 있다
        assert!(!has_final_consonant("V15FPGL-144"));
        assert!(!has_final_consonant("U2720Q"));
        assert!(!has_final_consonant("HDMI"));
        assert!(has_final_consonant("DP-1"));
        assert!(has_final_consonant("Studio Display M"));
        // 끝의 괄호와 공백은 건너뛴다
        assert!(has_final_consonant("DELL (P2423DL) "));
        assert!(!has_final_consonant(""));
    }

    /// 시안 4·5: 회전 목록과 「유지」 확인 창의 문구
    #[test]
    fn rotation_texts_read_naturally() {
        let ko =
            Translations::from_source("ko", include_str!("../../../i18n/ko/bunt-settings.ftl"));
        assert_eq!(rotation_labels(&ko), ["표준", "90°", "180°", "270°"]);
        assert_eq!(keep_message(&ko, "VG258", 90), "VG258을 90°로 돌렸습니다.");
        assert_eq!(
            keep_message(&ko, "V15FPGL-144", 270),
            "V15FPGL-144를 270°로 돌렸습니다."
        );
        assert_eq!(
            keep_message(&ko, "내장 디스플레이", 0),
            "내장 디스플레이를 표준 방향으로 돌렸습니다."
        );
        assert_eq!(
            keep_countdown(&ko, 15),
            "15초 후에 이전 설정으로 되돌립니다."
        );
        assert_eq!(
            ko.get("display-keep-title"),
            "이 디스플레이 설정을 유지하겠습니까?"
        );
        let en =
            Translations::from_source("en", include_str!("../../../i18n/en/bunt-settings.ftl"));
        assert_eq!(rotation_labels(&en), ["Standard", "90°", "180°", "270°"]);
        assert_eq!(keep_message(&en, "VG258", 90), "VG258 was rotated 90°.");
        assert_eq!(
            keep_countdown(&en, 1),
            "Reverting to the previous settings in 1 second."
        );
        assert_eq!(
            keep_countdown(&en, 15),
            "Reverting to the previous settings in 15 seconds."
        );
        // 고를 수 있는 각도는 컴포지터와 같고, 목록 차례가 각도 차례다
        assert_eq!(ROTATIONS, [0, 90, 180, 270]);
        assert_eq!(KEEP_SECONDS, 15);
    }

    /// 회전을 알리지 않는 예전 컴포지터에서는 회전 줄을 숨긴다(None). 알리면 그 각도다
    #[test]
    fn rotation_comes_from_the_compositor_when_it_knows_it() {
        let props = |rotation: Option<u32>| {
            let dict = glib::VariantDict::new(None);
            dict.insert("name", "DVI-I-1");
            dict.insert("width", 1920i32);
            dict.insert("height", 1080i32);
            if let Some(rotation) = rotation {
                dict.insert("rotation", rotation);
            }
            Props::new(dict.end())
        };
        assert_eq!(Output::from_props(&props(None)).rotation, None);
        assert_eq!(Output::from_props(&props(Some(270))).rotation, Some(270));
        assert_eq!(Output::from_props(&props(Some(0))).rotation, Some(0));
    }

    /// 시안의 문구가 조사까지 맞게 나온다
    #[test]
    fn mirror_texts_read_naturally() {
        let ko =
            Translations::from_source("ko", include_str!("../../../i18n/ko/bunt-settings.ftl"));
        assert_eq!(
            ko.get_with("display-mirroring", &name_args("내장 디스플레이")),
            "내장 디스플레이를 미러링하는 중"
        );
        assert_eq!(
            ko.get_with("display-use-mirror", &name_args("내장 디스플레이")),
            "내장 디스플레이 미러링"
        );
        assert_eq!(
            ko.get_with("display-mirror-size", &name_args("삼성")),
            "미러링하는 동안 화면 크기는 삼성을 따릅니다."
        );
        let mut args = FluentArgs::new();
        args.set("replica", "V15FPGL-144");
        args.set("replica-final", final_of("V15FPGL-144"));
        args.set("source", "내장 디스플레이");
        args.set("source-final", final_of("내장 디스플레이"));
        assert_eq!(
            ko.get_with("display-mirror-caption", &args),
            "V15FPGL-144가 내장 디스플레이를 미러링하는 중"
        );
        let en =
            Translations::from_source("en", include_str!("../../../i18n/en/bunt-settings.ftl"));
        assert_eq!(
            en.get_with("display-mirror-caption", &args),
            "V15FPGL-144 is mirroring 내장 디스플레이"
        );
        // EDID 이름이 없는 내장 화면은 커넥터 이름 대신 「내장 디스플레이」다
        let (builtin, monitor) = tablet_and_monitor(true);
        assert_eq!(builtin.label(&ko), "내장 디스플레이");
        assert_eq!(monitor.label(&ko), "V15FPGL-144");
        assert_eq!(monitor.screen(&ko).mirror_of.as_deref(), Some("DSI-1"));
        assert_eq!(builtin.screen(&ko).mirror_of, None);
    }

    #[test]
    fn the_main_display_is_selected_first() {
        let builtin = Output {
            name: "DSI-1".into(),
            builtin: true,
            ..output()
        };
        let external = Output {
            name: "DP-1".into(),
            ..output()
        };
        assert_eq!(
            default_selection(&[external.clone(), builtin.clone()]).as_deref(),
            Some("DSI-1")
        );
        let primary = Output {
            primary: true,
            ..external
        };
        assert_eq!(
            default_selection(&[builtin, primary]).as_deref(),
            Some("DP-1")
        );
    }

    #[test]
    fn scales_look_like_smaller_resolutions() {
        assert_eq!(output().looks_like(1.0), (1280, 800));
        assert_eq!(output().looks_like(1.25), (1024, 640));
        let tablet = Output {
            width: 1920,
            height: 1200,
            ..output()
        };
        assert_eq!(tablet.looks_like(1.75), (1097, 686));
    }

    #[test]
    fn resolutions_are_unique_and_largest_first() {
        assert_eq!(
            output().resolutions(),
            vec![(1920, 1080), (1280, 800), (1024, 768)]
        );
    }

    #[test]
    fn refresh_rates_for_one_resolution() {
        assert_eq!(output().refresh_rates(1920, 1080), vec![74973, 60000]);
        assert_eq!(hz(74973), 75);
        assert_eq!(hz(59940), 60);
    }
}
