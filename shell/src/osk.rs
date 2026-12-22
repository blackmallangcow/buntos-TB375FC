// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 키보드 창 (bunt-osk, 설계안 5.1·5.2절). iPadOS 키보드를 화면 맨 아래에 띄운다. 키보드는 공유 크레이트
//! (keyboard/)가 그리고, 이 모듈은 창과 뜨고 숨는 규칙을 맡는다.
//!
//! - 창: overlay 레이어로 아래·왼쪽·오른쪽에 붙고, 배타 영역 없이(-1) Dock 위를 덮는다. 키보드 포커스를 받지 않는다
//!   (포커스를 가진 글 칸이 포커스를 지킨다). 판 위에는 글자 미리 보기가 뜰 투명한 띠가 있다. 창의 입력 영역은 판뿐이라
//!   띠를 누르면 아래 창이 받는다. 컴포지터는 입력 영역 위까지만 창 자리로 준다(comp/src/osk.rs).
//! - 뜬다: 입력 모드가 터치이고, 컴포지터가 사람이 키보드 포커스를 가진 앱의 글 칸을 눌렀다고 알릴 때(셸 전용 프로토콜
//!   bunt_osk_v1의 tapped. 켜진 칸을 다시 눌렀을 때도 온다). 칸이 저절로 포커스를 받은 것(text_input 1)만으로는 뜨지
//!   않는다.
//! - 숨는다: 글 입력이 꺼지면 0.25초 뒤(칸을 옮기면 꺼졌다 바로 켜진다), 포인터 모드가 되거나 키보드 가리기 키를 누르면
//!   바로. 숨은 뒤에는 칸을 다시 눌러야 뜬다.
//! - 키: 같은 프로토콜의 press로 컴포지터가 실제 키보드처럼 넣어 입력기(fcitx5)가 한글을 조합한다. 키와 글 입력 상태는
//!   셸의 Wayland 연결로만 오간다(keyboard/src/compositor.rs). 전에는 세션 버스로 오가 같은 사용자의 프로그램이 엿볼 수
//!   있었다.
//! - 단축 줄: 판 맨 위의 오려두기, 복사하기, 붙여넣기(iPadOS 26). 무엇을 내놓을지는 컴포지터가 글 칸마다 알리고(암호 칸에는
//!   붙여넣기만), 누르면 같은 프로토콜의 press로 보내 ⌘X, ⌘C, ⌘V와 같은 키가 앱에 간다(comp/src/osk.rs).
//! - 배열은 메뉴 막대의 입력 소스를 따른다(한글이면 두벌식, 그 밖은 QWERTY). 지구본 키는 다음 입력 소스다.
//! - 셸의 다른 창(관리자 인증 창, Wi-Fi 암호 창, 모든 앱)은 키보드 위로 비킨다([`avoid_keyboard`]).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use bunt_keyboard::{
    CompositorKeyboard, InputMode, Keyboard, Room, TextInputEvent,
    fcitx::{console_keys_of, script_of},
    mode,
    rules::{Decision, Rules},
};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};

use crate::input_source::InputSources;

/// 레이어 이름이자 창의 접근성 이름 (comp/src/osk.rs의 KEYBOARD_NAMESPACE, agent/src/atspi.rs의 KEYBOARD_WINDOW)
const NAMESPACE: &str = "bunt-osk";
/// 컴포지터가 알린 글 입력 상태를 처리하는 간격. GTK가 소켓에서 읽어 둔 이벤트를 이 간격으로 처리한다
/// (toplevels.rs와 같은 방법). 포인터 모드에서는 키보드가 뜨지 않으므로 쌓인 것만 가끔 비운다
const READ_TOUCH: Duration = Duration::from_millis(50);
const READ_POINTER: Duration = Duration::from_secs(1);
/// 글 입력이 꺼진 뒤 숨기까지 기다리는 시간. 다른 칸으로 옮기면 꺼졌다가 바로 켜진다
const HIDE_DELAY: Duration = Duration::from_millis(250);
/// 키보드 위로 비킨 창과 키보드 사이의 틈
const DIALOG_GAP: i32 = 16;
/// 떠 있는 천지인 자판과 화면 모서리 사이
const FLOAT_MARGIN: i32 = 24;

/// 있으면 한글일 때 떠 있는 천지인 자판을 쓴다. 사람이 단축 줄의 「천지인」으로 켜고 끈다. 처음에는 없다(전체 키보드)
fn cheonjiin_path() -> std::path::PathBuf {
    gtk::glib::user_config_dir()
        .join("buntos")
        .join("osk-cheonjiin")
}

struct Inner {
    window: gtk::ApplicationWindow,
    keyboard: Keyboard,
    /// 컴포지터의 셸 전용 화면 키보드 프로토콜: 키를 보내고 글 입력 상태를 받는다
    compositor: CompositorKeyboard,
    sources: InputSources,
    rules: Cell<Rules>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    /// 글 입력 상태를 처리하는 타이머 (입력 모드마다 간격이 다르다)
    reader: RefCell<Option<glib::SourceId>>,
}

#[derive(Clone)]
pub struct Osk(Rc<Inner>);

impl Osk {
    /// 컴포지터가 화면 키보드 프로토콜을 주지 않으면(컴포지터가 셸로 띄우지 않았다) 키를 넣을 수 없으므로 띄우지 않는다
    pub fn start(app: &gtk::Application, sources: &InputSources) -> Option<Self> {
        let Some(compositor) =
            gdk::Display::default().and_then(|display| CompositorKeyboard::connect(&display))
        else {
            eprintln!(
                "bunt-shell: the compositor has no on-screen keyboard protocol for this shell"
            );
            return None;
        };
        let keyboard = Keyboard::new(Rc::new(compositor.clone()), Room::Window);
        // layer_window가 키보드를 받지 않게(KeyboardMode::None) 둔다
        let window = crate::layer_window(app, NAMESPACE);
        window.set_layer(Layer::Overlay);
        for edge in [Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
        // 크기를 바꿀 수 없게(set_resizable(false)) 두면 GTK 4.24가 창을 내용의 자연 너비로 두어, 왼쪽과 오른쪽에 붙여도
        // 화면 너비 전체로 늘어나지 않는다(1280×800에서 판이 468px였다). 너비는 컴포지터가 정하게 둔다
        window.set_exclusive_zone(-1);
        window.set_child(Some(keyboard.widget()));
        let osk = Self(Rc::new(Inner {
            window,
            keyboard,
            compositor,
            sources: sources.clone(),
            rules: Cell::default(),
            hide_timer: RefCell::default(),
            reader: RefCell::default(),
        }));
        osk.follow_sources();
        osk.connect_keyboard();
        osk.clip_input();
        osk.0.compositor.watch_text_input();
        osk.read_every(READ_POINTER);
        // 입력 모드 구독이 화면 키보드를 셸이 끝날 때까지 붙든다(main은 Osk를 들고 있지 않는다)
        let on_mode = osk.clone();
        mode::watch(move |mode| on_mode.mode_changed(mode));
        Some(osk)
    }

    pub fn window(&self) -> &gtk::ApplicationWindow {
        &self.0.window
    }

    /// 배열과 단축 줄의 콘솔 키는 지금 입력 소스를, 지구본 키는 입력 소스가 둘 이상인지를 따른다
    fn follow_sources(&self) {
        let weak = Rc::downgrade(&self.0);
        self.0.sources.subscribe(move |sources| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if let Some(current) = sources.current() {
                inner.keyboard.set_script(script_of(&current.id));
                inner
                    .keyboard
                    .set_console_keys(console_keys_of(&current.id));
            }
            inner.keyboard.set_globe(sources.sources().len() > 1);
        });
    }

    fn connect_keyboard(&self) {
        let sources = self.0.sources.clone();
        self.0.keyboard.connect_next_source(move || {
            if let Some(next) = next_source(&sources) {
                sources.select(&next);
            }
        });
        // 천지인 자판: 고른 것을 기억하고, 떠 있으면 창을 오른쪽 아래 모서리에 둔다
        self.0.keyboard.connect_cheonjiin(|on| {
            let path = cheonjiin_path();
            let result = if on {
                std::fs::create_dir_all(path.parent().unwrap_or(&path))
                    .and_then(|()| std::fs::write(&path, b""))
            } else {
                std::fs::remove_file(&path).or_else(|err| {
                    if err.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(err)
                    }
                })
            };
            if let Err(err) = result {
                eprintln!("bunt-shell: could not remember the Cheonjiin keypad: {err}");
            }
        });
        let weak = Rc::downgrade(&self.0);
        self.0.keyboard.connect_float(move |floating| {
            if let Some(inner) = weak.upgrade() {
                inner.window.set_anchor(Edge::Left, !floating);
                let margin = if floating { FLOAT_MARGIN } else { 0 };
                inner.window.set_margin(Edge::Right, margin);
                inner.window.set_margin(Edge::Bottom, margin);
            }
        });
        self.0.keyboard.set_cheonjiin(cheonjiin_path().exists());
        let weak = Rc::downgrade(&self.0);
        self.0.keyboard.connect_return(move || {
            if let Some(inner) = weak.upgrade() {
                let mut rules = inner.rules.get();
                rules.submitted();
                inner.rules.set(rules);
            }
        });
        let weak = Rc::downgrade(&self.0);
        self.0.keyboard.connect_hide(move || {
            if let Some(inner) = weak.upgrade() {
                Osk(inner).decide(Rules::hide_key);
            }
        });
        // 다 들어간 뒤에 창을 내린다. 그사이 다시 뜨게 됐으면 내리지 않는다
        let weak = Rc::downgrade(&self.0);
        self.0.keyboard.connect_concealed(move || {
            if let Some(inner) = weak.upgrade()
                && !inner.keyboard.is_revealed()
            {
                inner.window.set_visible(false);
            }
        });
    }

    /// 창의 입력 영역을 판으로 줄인다. 키보드가 들어가는 동안은 비워, 컴포지터가 창 자리를 바로 돌려준다
    fn clip_input(&self) {
        let weak = Rc::downgrade(&self.0);
        self.0.window.connect_realize(move |window| {
            let Some(surface) = window.surface() else {
                return;
            };
            let weak = weak.clone();
            // GTK가 크기를 바꾸면 입력 영역을 다시 정한다
            surface.connect_layout(move |_, _, _| {
                if let Some(inner) = weak.upgrade() {
                    Osk(inner).apply_input_region();
                }
            });
        });
    }

    fn apply_input_region(&self) {
        let inner = &self.0;
        let Some(surface) = inner.window.surface() else {
            return;
        };
        let region = if inner.keyboard.is_revealed() {
            let (room, panel) = inner.keyboard.heights();
            let (dx, dy) = inner.window.surface_transform();
            gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(
                dx.floor() as i32,
                dy.floor() as i32 + room,
                inner.window.width(),
                panel,
            ))
        } else {
            gtk::cairo::Region::create()
        };
        surface.set_input_region(Some(&region));
    }

    /// 입력 모드가 바뀌었다. 그사이 쌓인 글 입력 상태를 먼저 처리해 지금 글 칸이 켜졌는지 안 뒤에 정한다
    fn mode_changed(&self, mode: InputMode) {
        self.read_text_input();
        self.decide(|rules| rules.mode(mode));
        self.read_every(match mode {
            InputMode::Touch => READ_TOUCH,
            InputMode::Pointer => READ_POINTER,
        });
    }

    /// 컴포지터가 알린 글 입력 소식을 받은 차례로 규칙에 넣는다 (꺼졌다 바로 켜지면 숨기려던 것을 그만둔다)
    fn read_text_input(&self) {
        for event in self.0.compositor.take_text_input() {
            match event {
                // 글 칸이 바뀌었을 수 있다: 들고 있던 천지인 획을 잊는다
                TextInputEvent::Changed(active) => {
                    self.0.keyboard.forget_strokes();
                    self.decide(|rules| rules.text_input(active));
                }
                TextInputEvent::Tapped => {
                    self.0.keyboard.forget_strokes();
                    self.decide(Rules::tapped);
                }
                TextInputEvent::Commands(commands) => self.0.keyboard.set_commands(commands),
            }
        }
    }

    fn read_every(&self, interval: Duration) {
        let weak = Rc::downgrade(&self.0);
        let timer = glib::timeout_add_local(interval, move || {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            Osk(inner).read_text_input();
            glib::ControlFlow::Continue
        });
        cancel(&self.0.reader);
        self.0.reader.replace(Some(timer));
    }

    /// 규칙에 따라 띄우거나 숨긴다
    fn decide(&self, rule: impl FnOnce(&mut Rules) -> Decision) {
        let mut rules = self.0.rules.get();
        let decision = rule(&mut rules);
        self.0.rules.set(rules);
        match decision {
            Decision::Show => self.show(),
            Decision::HideSoon => self.hide_soon(),
            Decision::Hide => self.hide(),
            Decision::Stay => {}
        }
    }

    fn show(&self) {
        let inner = &self.0;
        cancel(&inner.hide_timer);
        if let Some(height) = screen_height(&inner.window) {
            inner.keyboard.set_screen_height(height);
        }
        // 암호 칸에서는 fcitx5가 영문 배열을 쓴다. 메뉴 막대가 다음에 읽을 때(0.4초)를 기다리지 않는다
        inner.sources.refresh();
        if !inner.window.is_visible() {
            inner.window.present();
        }
        inner.keyboard.reveal();
        self.apply_input_region();
        set_inset(inner.keyboard.heights().1);
    }

    fn hide_soon(&self) {
        let inner = &self.0;
        if inner.hide_timer.borrow().is_some() || !inner.keyboard.is_revealed() {
            return;
        }
        let weak = Rc::downgrade(inner);
        let timer = glib::timeout_add_local_once(HIDE_DELAY, move || {
            if let Some(inner) = weak.upgrade() {
                inner.hide_timer.take();
                Osk(inner).decide(Rules::hide_delay_passed);
            }
        });
        inner.hide_timer.replace(Some(timer));
    }

    fn hide(&self) {
        let inner = &self.0;
        cancel(&inner.hide_timer);
        if !inner.keyboard.is_revealed() {
            return;
        }
        inner.keyboard.conceal();
        self.apply_input_region();
        set_inset(0);
    }
}

fn cancel(timer: &RefCell<Option<glib::SourceId>>) {
    if let Some(timer) = timer.take() {
        timer.remove();
    }
}

/// 지금 입력 소스 다음의 입력 소스 (지구본 키)
fn next_source(sources: &InputSources) -> Option<String> {
    let list = sources.sources();
    let current = sources.current()?;
    let index = list.iter().position(|source| source.id == current.id)?;
    list.get((index + 1) % list.len())
        .map(|source| source.id.clone())
}

/// 키보드가 뜰 화면의 높이 (논리 픽셀)
fn screen_height(window: &gtk::ApplicationWindow) -> Option<i32> {
    let display = WidgetExt::display(window);
    window
        .surface()
        .and_then(|surface| display.monitor_at_surface(&surface))
        .or_else(|| display.monitors().item(0).and_downcast::<gdk::Monitor>())
        .map(|monitor| monitor.geometry().height())
}

/// 셸의 창이 키보드를 피하는 법
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Avoid {
    /// 화면 가운데의 창(관리자 인증 창, Wi-Fi 암호 창): 키보드가 뜨면 키보드 바로 위로 올라간다
    Centered,
    /// 화면을 채우는 창(모든 앱): 키보드 위까지만 채운다
    Fill,
}

/// 키보드가 차지한 높이와 키보드를 피하는 셸 창
#[derive(Default)]
struct Inset {
    height: i32,
    windows: Vec<(glib::WeakRef<gtk::ApplicationWindow>, Avoid)>,
}

thread_local! {
    static INSET: RefCell<Inset> = RefCell::default();
}

/// 이 창이 키보드를 피하게 한다. 컴포지터는 앱 창의 자리만 줄이고, 셸의 레이어 창은 셸이 옮긴다. 가운데의 창은
/// 키보드를 덮지도 키보드에 가리지도 않아야 사람이 암호를 칠 수 있다
pub fn avoid_keyboard(window: &gtk::ApplicationWindow, how: Avoid) {
    let height = INSET.with(|inset| {
        let mut inset = inset.borrow_mut();
        inset
            .windows
            .retain(|(window, _)| window.upgrade().is_some());
        inset.windows.push((window.downgrade(), how));
        inset.height
    });
    place(window, how, height);
}

fn set_inset(height: i32) {
    let windows: Vec<(gtk::ApplicationWindow, Avoid)> = INSET.with(|inset| {
        let mut inset = inset.borrow_mut();
        if inset.height == height {
            return Vec::new();
        }
        inset.height = height;
        inset
            .windows
            .retain(|(window, _)| window.upgrade().is_some());
        inset
            .windows
            .iter()
            .filter_map(|(window, how)| window.upgrade().map(|window| (window, *how)))
            .collect()
    });
    for (window, how) in windows {
        place(&window, how, height);
    }
}

/// 레이어 창의 자리. 키보드가 뜨면 가운데의 창은 아래에 붙여 키보드 위로 올리고(배타 영역을 보지 않아야 Dock 자리를
/// 덮은 키보드 바로 위다), 들어가면 다시 가운데에 둔다
fn place(window: &gtk::ApplicationWindow, how: Avoid, height: i32) {
    match placement(how, height) {
        Placement::Fill { bottom } => window.set_margin(Edge::Bottom, bottom),
        Placement::Raised { bottom } => {
            window.set_anchor(Edge::Bottom, true);
            window.set_exclusive_zone(-1);
            window.set_margin(Edge::Bottom, bottom);
        }
        Placement::Centered => {
            window.set_anchor(Edge::Bottom, false);
            window.set_exclusive_zone(0);
            window.set_margin(Edge::Bottom, 0);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Placement {
    Fill { bottom: i32 },
    Raised { bottom: i32 },
    Centered,
}

fn placement(how: Avoid, keyboard: i32) -> Placement {
    match how {
        Avoid::Fill => Placement::Fill { bottom: keyboard },
        Avoid::Centered if keyboard > 0 => Placement::Raised {
            bottom: keyboard + DIALOG_GAP,
        },
        Avoid::Centered => Placement::Centered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_windows_move_above_the_keyboard_and_back() {
        // 키보드(단축 줄이 있는 판 328px)가 뜨면 가운데의 창은 키보드 위 16px에, 모든 앱은 키보드 위까지
        assert_eq!(
            placement(Avoid::Centered, 328),
            Placement::Raised { bottom: 344 }
        );
        assert_eq!(placement(Avoid::Fill, 328), Placement::Fill { bottom: 328 });
        // 들어가면 다시 가운데, 화면 끝까지
        assert_eq!(placement(Avoid::Centered, 0), Placement::Centered);
        assert_eq!(placement(Avoid::Fill, 0), Placement::Fill { bottom: 0 });
    }
}
