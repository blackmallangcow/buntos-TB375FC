// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 키보드(셸의 `bunt-osk` 레이어, shell/src/osk.rs)를 위한 컴포지터 쪽 (ARCHITECTURE 5.1·5.2).
//!
//! - 통로: 셸 전용 Wayland 프로토콜 `bunt_osk_v1`(protocols/bunt-osk-v1.xml, 클라이언트 쪽은
//!   keyboard/src/compositor.rs). 컴포지터가 셸로 띄운 특권 클라이언트만 이 전역을 본다(창 목록 프로토콜과 같다).
//!   앱과 AI 에이전트는 쓰지 못한다(에이전트에는 정책을 보는 `PressKeys`·`TypeText`가 따로 있다). 키와 글 입력
//!   상태가 셸의 Wayland 연결로만 오가므로 다른 프로그램이 엿보지 못한다.
//!   - 바꾼 점: 처음에는 세션 버스의 셸 전용 메서드(`PressOnScreenKeys`, 셸에만 보내는 신호 `TextInputChanged`)였다.
//!     부르는 쪽은 셸의 pid로 막았지만, 세션 버스는 같은 사용자의 프로그램이 모두 엿볼 수 있어(BecomeMonitor,
//!     dbus-monitor) 화면 키보드로 친 암호(Wi-Fi 암호 창, 관리자 인증 창, 앱의 암호 칸)가 그대로 보였다
//! - 글 입력 상태: 키보드 포커스를 가진 앱이 글 입력(text-input-v3)을 켰는지만 알린다(`text_input`, `watch_text_input`을
//!   보낸 객체에만). 글 내용은 알리지 않는다. 에이전트의 `TextInputActive`와 같은 상태다.
//! - 눌린 칸: 키보드는 사람이 글 칸을 눌렀을 때 뜬다(`tapped`). 칸이 저절로 포커스를 받아도 글 입력은 켜지므로 그것만으로는
//!   모른다. text-input-v3는 칸의 자리를 알리지 않아, 컴포지터가 누르기와 앱의 글 입력 요청을 함께 봐서 안다([`TapWatch`]).
//! - 키: 셸이 누른 키(`press`)를 실제 키보드와 같은 길(`KeyboardHandle::input`)로 seat에 넣는다. 입력기(fcitx5)가
//!   키보드를 잡고 있으면 그 잡기로 가서 한글이 조합된다. 가상 키보드 프로토콜(virtual-keyboard-v1)을 셸에 여는 길은
//!   쓰지 않았다: smithay의 가상 키보드는 키를 포커스를 가진 앱에 바로 보내 입력기 잡기를 거치지 않는다(입력기가 쓰지
//!   않은 키를 돌려보내는 길이라서다).
//! - 단축 줄의 명령: 같은 `press`에 이름("Cut", "Copy", "Paste")으로 온다. 단축키 표의 앱 공통 명령(`app.cut`,
//!   `app.copy`, `app.paste`)이 그곳에서 보낼 키를 그대로 보내므로 ⌘X, ⌘C, ⌘V와 결과가 같다(앱에는 Ctrl+C, 터미널에는
//!   Ctrl+Shift+C). 무엇을 내놓을지는 [`offered`]가 정해 셸에 알린다(`edit_commands`). iPadOS는 글자를 고른 동안에만
//!   오려두기와 복사하기를 내놓지만 여기서는 고른 글자가 있는지 믿고 알 길이 없어 늘 내놓는다([`offered`]).
//! - 후보: 키보드가 떠 있는 동안 입력기의 후보(병음, 한자)를 키보드 윗줄에 보인다. 입력기와 잇는 것은 candidates.rs다.
//! - 자리: 키보드는 화면 맨 아래의 overlay 레이어이고 배타 영역을 쓰지 않는다(-1). Dock보다 먼저 놓여야 하는데
//!   smithay는 배타 영역을 놓인 차례대로 쌓아 키보드를 Dock 위에 올리기 때문이다. 대신 창 자리(window_area)를
//!   키보드가 키를 받는 영역(입력 영역)의 위쪽 끝까지로 줄인다. 앱(GTK)은 가려진 글 칸이 보이게 스스로 스크롤하지
//!   않으므로 iPadOS처럼 겹치지 않고 창을 줄인다. 미리 보기 풍선을 그리는 위쪽의 투명한 띠는 입력 영역 밖이라 창
//!   자리를 줄이지 않고, 그 자리의 누르기는 아래 창이 받는다.
//! - 에이전트는 키보드를 누르지 못한다: 레이어 목록(`GetLayers`)에 들지 않고, `ClickLayer`와 화면 좌표 `Click`이
//!   키보드 위면 거절한다(agent.rs). 그러지 않으면 막은 앱에 키보드로 글을 칠 수 있다.

use std::time::{Duration, Instant};

use smithay::{
    backend::input::KeyState,
    backend::renderer::utils::with_renderer_surface_state,
    desktop::layer_map_for_output,
    input::keyboard::{FilterResult, Keycode, Keysym, xkb},
    output::Output,
    reexports::{
        wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{
            ContentHint, ContentPurpose, ZwpTextInputV3,
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
            backend::{ClientId, ObjectId},
            protocol::wl_surface::WlSurface,
        },
    },
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
    wayland::{
        compositor::{RectangleKind, RegionAttributes, SurfaceAttributes, get_parent, with_states},
        text_input::TextInputSeat,
    },
};

use crate::{
    shortcuts::{self, Hit, Place},
    state::{BuntState, ClientState},
};

use protocol::bunt_osk_v1;
pub(crate) use protocol::bunt_osk_v1::BuntOskV1;

/// 셸 전용 프로토콜 bunt_osk_v1의 서버 쪽 (wayland-protocols처럼 XML에서 만든다)
mod protocol {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    use smithay::reexports::wayland_server;
    use smithay::reexports::wayland_server::protocol::*;

    pub mod __interfaces {
        // 만든 코드가 wayland_backend::protocol을 부른다. wayland-server가 그 모듈을 다시 내보낸다
        use smithay::reexports::wayland_server::backend as wayland_backend;
        use smithay::reexports::wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/bunt-osk-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocols/bunt-osk-v1.xml");

    // XML을 고치면 다시 빌드한다. proc macro가 읽은 파일은 cargo가 모른다
    const _: &str = include_str!("../protocols/bunt-osk-v1.xml");
}

/// 셸의 화면 키보드 레이어 이름 (shell/src/osk.rs, agent/src/atspi.rs의 KEYBOARD_WINDOW)
pub const KEYBOARD_NAMESPACE: &str = "bunt-osk";
/// bunt_osk_v1의 판
const VERSION: u32 = 2;
/// evdev 키 코드 + 8 (xkb 키 코드)의 범위 (agent.rs와 같다)
const KEYCODES: std::ops::RangeInclusive<u32> = 8..=255;
/// 손가락이나 포인터가 이보다 덜 움직였으면 누르기다. 더 움직였으면 끌기나 스크롤이다 (touch.rs의 SLOP과 같은 값)
const TAP_SLOP: f64 = 10.0;
/// 앱이 켜진 글 입력을 다시 켜는 것을 뗀 뒤 얼마까지 그 누르기의 결과로 볼지. 앱은 바쁘면 늦는다: 메모리가 빠듯한 시험 VM에서
/// GTK가 3초 걸렸다. 다시 켜기는 초기화나 글 커서로 가리므로 넉넉히 둔다
const TAP_WINDOW: Duration = Duration::from_secs(10);
/// 꺼진 글 입력을 켜는 것이나 초기화 뒤 다시 켜는 것을 뗀 뒤 얼마까지 그 누르기의 결과로 볼지. 이보다 늦으면 누른 뒤 뜬
/// 페이지·앱이 스스로 켠 칸(자동 포커스)이다. 바쁜 시험 VM에서 Firefox가 2~4초 걸려 3초였지만, TB375FC에서는 링크나 앱
/// 아이콘을 누른 뒤 1~2초 안에 뜬 페이지·앱의 자동 포커스 칸이 눌린 칸으로 잡혀 키보드가 먼저 떴다(2026-12-13). 기기는 칸을
/// 누르면 바로 켜므로 짧게 둔다. 넘으면 칸을 다시 누르면 된다
const TURN_ON_WINDOW: Duration = Duration::from_millis(1000);
/// 뗀 뒤 이만큼 안에 꺼진 글 입력을 켜면 글 커서를 보지 않고 누른 칸으로 본다(Firefox만, [`TapWatch::enabled`]). 더
/// 늦으면(TURN_ON_WINDOW까지) 글 커서가 누른 자리에 나올 때만 누른 칸이다. TB375FC에서 즐겨찾기나 링크를 누른 뒤 뜬
/// 페이지(네이버)가 0.47~0.52초 만에 검색 칸을 스스로 켜 키보드가 먼저 떴다(2026-12-13)
const TURN_ON_FAST: Duration = Duration::from_millis(300);
/// 글 칸의 위아래 여백 (논리 픽셀). 글 커서는 줄 하나의 높이이고 칸은 더 크다. 이보다 위는 칸이 아니다: Firefox의 탭 줄과 창
/// 닫기 단추는 글 커서 위 32px다
const CURSOR_MARGIN: i32 = 20;
/// 글 커서의 왼쪽으로 이만큼 안이면 그 칸이다. 글이 없는 칸의 글 커서는 칸의 왼쪽 끝이다. Firefox의 뒤로·다시 읽기 단추는 주소
/// 칸의 글 커서 왼쪽 150px 넘게 떨어져 있다
const CURSOR_LEFT: i32 = 44;
/// 글 커서의 오른쪽으로 이만큼 안이면 그 칸이다. 1280px 화면에서 Firefox의 주소 칸은 글 커서 오른쪽 794px까지이고, 그 옆의
/// 단추(메뉴 단추 993px)는 칸이 아니다
const CURSOR_RIGHT: i32 = 800;

/// 화면 키보드의 키 하나. 글자는 지금 키 배열(us)에 있는 것만 친다. 한글 자모는 셸이 두벌식 자리의 라틴 글자로
/// 보내고(ㅂ은 q, ㅃ은 Q) 입력기가 조합한다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OskKey {
    /// 글자 하나 (공백 포함). 대문자와 Shift 기호(!, @ …)는 Shift를 함께 누른다
    Char(char),
    BackSpace,
    Return,
    /// 단축 줄의 콘솔 키
    Escape,
    Tab,
    Left,
    Down,
    Up,
    Right,
    /// 한자 키(Hangul_Hanja). 한글 입력 소스일 때 단축 줄에 있다. 한글 입력기가 받아 한자 후보를 연다
    Hanja,
    /// Ctrl과 함께 누르는 라틴 소문자 (a-z). 터미널의 Ctrl+C·Ctrl+D 같은 것이다. 그 밖의 Ctrl 조합(세션을 끝내는 것
    /// 같은)은 받지 않는다
    Ctrl(char),
}

/// 셸이 보낸 키 이름: 인쇄할 수 있는 ASCII 글자 하나(공백 포함)나 "BackSpace", "Return", 단축 줄의 콘솔 키 "Escape",
/// "Tab", "Left", "Down", "Up", "Right", 한자 키 "Hangul_Hanja", 그리고 "Ctrl+a"~"Ctrl+z". 다른 키(Alt, Super, Ctrl과 다른 글자, 가상 터미널
/// 전환 등)는 받지 않는다: 화면 키보드에 없는 키이고, 이 길로 세션을 끝내는 키(Ctrl+Alt+Backspace) 같은 것을 누르지
/// 못하게 한다. Ctrl+라틴 소문자는 실제 키보드의 Ctrl 조합과 같은 키를 앱에 보낼 뿐이고 컴포지터 단축키는 보지 않는다
pub fn parse_key(text: &str) -> Result<OskKey, String> {
    match text {
        "BackSpace" => Ok(OskKey::BackSpace),
        "Return" => Ok(OskKey::Return),
        "Escape" => Ok(OskKey::Escape),
        "Tab" => Ok(OskKey::Tab),
        "Left" => Ok(OskKey::Left),
        "Down" => Ok(OskKey::Down),
        "Up" => Ok(OskKey::Up),
        "Right" => Ok(OskKey::Right),
        "Hangul_Hanja" => Ok(OskKey::Hanja),
        _ if text.starts_with("Ctrl+") => {
            let mut chars = text["Ctrl+".len()..].chars();
            match (chars.next(), chars.next()) {
                (Some(letter), None) if letter.is_ascii_lowercase() => Ok(OskKey::Ctrl(letter)),
                _ => Err(format!("{text:?} is not a key of the on-screen keyboard")),
            }
        }
        _ => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(character), None) if (' '..='~').contains(&character) => {
                    Ok(OskKey::Char(character))
                }
                _ => Err(format!("{text:?} is not a key of the on-screen keyboard")),
            }
        }
    }
}

/// 단축 줄의 명령. 키가 아니라 일이다: 앱 종류마다 맞는 키를 단축키 표에서 찾아 보낸다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Cut,
    Copy,
    Paste,
}

impl EditCommand {
    /// 셸이 보낸 이름 (keyboard/src/board.rs의 Output::key_name)
    fn parse(text: &str) -> Option<Self> {
        match text {
            "Cut" => Some(Self::Cut),
            "Copy" => Some(Self::Copy),
            "Paste" => Some(Self::Paste),
            _ => None,
        }
    }

    /// 이 명령을 정한 단축키 표의 줄 (shortcuts.rs)
    fn shortcut(self) -> &'static str {
        match self {
            Self::Cut => "app.cut",
            Self::Copy => "app.copy",
            Self::Paste => "app.paste",
        }
    }
}

/// 단축 줄에 내놓는 명령 (`edit_commands`로 셸에 알린다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditCommands {
    cut: bool,
    copy: bool,
    paste: bool,
}

impl EditCommands {
    /// 알리기 전의 값. 셸도 처음에 모두 내놓는다 (keyboard/src/layout.rs의 Commands)
    const ALL: Self = Self {
        cut: true,
        copy: true,
        paste: true,
    };

    fn contains(self, command: EditCommand) -> bool {
        match command {
            EditCommand::Cut => self.cut,
            EditCommand::Copy => self.copy,
            EditCommand::Paste => self.paste,
        }
    }
}

/// 그 칸에 내놓을 명령. `secret`은 암호 칸인지다([`is_secret`]). 터미널에는 오려두기가 없다(단축키 표의 그 줄이 보낼 키가
/// 없다).
///
/// iPadOS는 고른 글자가 있을 때만 오려두기와 복사하기를 내놓지만(iPad 사용 설명서의 그림, HIG의 Edit menus) 여기서는 고른
/// 글자가 없다고 믿을 길이 없어 늘 내놓는다. text-input-v3의 surrounding text가 글자를 고른 것을 알리는 유일한 길인데, GTK4는
/// 입력기를 초기화할 때만 그것을 보낸다: 누르는 순간의 글 상태를 보내고 그 누르기로 고른 글자는 알리지 않는다
/// (gtk_text_click_gesture_pressed, GTK 4.18. 시험 VM에서 글자를 고른 동안 앱이 마지막으로 보낸 값이 "고른 것 없음"이었다).
/// GTK3의 입력기 API(gtk_im_context_set_surrounding)에는 고른 끝이 없고, 터미널(foot)은 글 상태를 보내지 않는다. 고른 글자가
/// 있는데 단추가 없으면 복사할 길이 없다. 고른 글자가 없을 때 눌러도 ⌘C처럼 아무 일이 없다.
///
/// 앱이 내용의 종류를 알리지 않으면 보통 칸이다(iPadOS의 기본값도 보통 칸이다). Firefox는 암호 칸에서도 알리지 않아
/// (set_content_type(0, 0)) 단추가 그대로 있지만, 암호를 복사해 주지 않는다(시험 VM에서 확인했다).
fn offered(secret: bool, place: Place) -> EditCommands {
    let sends = |command: EditCommand| {
        matches!(
            shortcuts::action_of(command.shortcut(), place),
            Some(Hit::Send { .. })
        )
    };
    EditCommands {
        cut: !secret && sends(EditCommand::Cut),
        copy: !secret && sends(EditCommand::Copy),
        paste: sends(EditCommand::Paste),
    }
}

/// 암호 칸인지: 내용의 종류가 암호나 PIN이거나 글자를 가리는 칸이다. iPadOS의 isSecureTextEntry처럼 복사를 막는다.
/// sensitive_data 힌트만으로는 아니다: 사생활 보호 창의 보통 칸(GTK의 GTK_INPUT_HINT_PRIVATE)도 그것을 쓴다
fn is_secret(hint: WEnum<ContentHint>, purpose: WEnum<ContentPurpose>) -> bool {
    matches!(
        purpose,
        WEnum::Value(ContentPurpose::Password | ContentPurpose::Pin)
    ) || matches!(hint, WEnum::Value(hint) if hint.contains(ContentHint::HiddenText))
}

impl OskKey {
    /// 칠 수 없다고 알릴 때의 글자
    fn character(self) -> char {
        match self {
            OskKey::Char(character) => character,
            OskKey::BackSpace => '\u{8}',
            OskKey::Return => '\r',
            OskKey::Escape => '\u{1b}',
            OskKey::Tab => '\t',
            OskKey::Left | OskKey::Down | OskKey::Up | OskKey::Right | OskKey::Hanja => '\u{0}',
            OskKey::Ctrl(letter) => letter,
        }
    }
}

/// 셸의 키를 넣지 않은 까닭. 셸에 답하지 않고 기록만 남긴다(사람이 누른 키라 다시 보낼 것이 없다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeysRefused {
    /// 화면이 잠겼다. 잠금 화면은 제 창 안의 키보드를 쓴다 (greeter/src/lock)
    Locked,
    /// 지금 키 배열에 없는 글자
    NotOnLayout(char),
    /// 지금 칸에 내놓지 않은 명령. 셸이 아직 소식을 받지 못했을 수 있다
    NotOffered(EditCommand),
}

/// 화면 키보드 프로토콜의 상태 (BuntState의 osk)
pub struct OskState {
    /// watch_text_input을 보낸 셸의 객체. 글 입력 상태를 이 객체에만 보낸다
    watchers: Vec<BuntOskV1>,
    /// 마지막으로 알린 글 입력 상태
    published: bool,
    tap: TapWatch,
    /// 마지막 누르기가 닿은 표면
    pressed: Option<WlSurface>,
    /// 터미널이라고 알린 글 입력 객체 (set_content_type)
    terminal: Option<ObjectId>,
    /// 암호 칸이라고 알린 글 입력 객체 (set_content_type, [`is_secret`])
    secret: Option<ObjectId>,
    /// 마지막으로 알린 단축 줄의 명령
    commands: EditCommands,
}

impl OskState {
    /// bunt_osk_v1 전역을 만든다. 컴포지터가 셸로 띄운 클라이언트만 본다 ([`may_use`])
    pub fn new(display: &DisplayHandle) -> Self {
        display.create_global::<BuntState, BuntOskV1, ()>(VERSION, ());
        Self {
            watchers: Vec::new(),
            published: false,
            tap: TapWatch::default(),
            pressed: None,
            terminal: None,
            secret: None,
            commands: EditCommands::ALL,
        }
    }

    /// 글 입력 객체가 내용의 종류를 알렸다 (ime.rs)
    pub fn content_type(
        &mut self,
        text_input: &ZwpTextInputV3,
        hint: WEnum<ContentHint>,
        purpose: WEnum<ContentPurpose>,
    ) {
        let remember = |kept: &mut Option<ObjectId>, is: bool| {
            if is {
                *kept = Some(text_input.id());
            } else if kept.as_ref() == Some(&text_input.id()) {
                *kept = None;
            }
        };
        remember(
            &mut self.terminal,
            matches!(purpose, WEnum::Value(ContentPurpose::Terminal)),
        );
        remember(&mut self.secret, is_secret(hint, purpose));
    }
}

/// 진행 중이거나 막 끝난 누르기 하나
#[derive(Debug)]
struct Pressing {
    /// 누른 자리 (전역 좌표)
    start: Point<f64, Logical>,
    /// 뗀 시각. 없으면 아직 누르는 중이다
    released: Option<Instant>,
    /// 이 누르기로 키보드 포커스가 그 앱으로 왔다. 포커스를 받은 앱은 누른 곳과 상관없이 전에 포커스를 가진 칸의 글 입력을
    /// 켜므로, 누르는 동안의 첫 enable은 세지 않는다
    focus_arrived: bool,
    /// 눌린 앱이 글 입력을 켜지 않은 채 글 상태를 보냈다. GTK의 글 칸은 눌리면 입력기를 초기화해 이렇게 보낸다
    reset: bool,
    /// 켜진 글 입력을 초기화 없이 다시 켰다. 글 커서가 누른 자리에 있는지 본다
    enabled_again: bool,
    /// 글 칸을 누른 것으로 알아봤다. 뗀 뒤에 알린다
    on_field: bool,
}

/// 사람이 글 칸을 눌렀는지 안다. 앱은 칸의 자리를 알리지 않으므로(text-input-v3는 글 커서 자리뿐이다) 누르기와 앱의 글
/// 입력 요청을 함께 본다. 끌기와 스크롤은 누르기가 아니다. 아래가 누른 칸이다.
///
/// - 누른 표면이 누르는 동안 꺼진 글 입력을 켠다(GTK), 또는 Firefox가 뗀 뒤 곧([`TURN_ON_FAST`]) 켠다: Firefox는 뗀 뒤에
///   칸에 포커스를 주며 켠다. 이때는 글 커서로 가리지 못한다: Firefox는 칸을 켤 때 전에 쓰던 자리나 0을 알리고, 다시 켤
///   때까지 고치지 않는다. 사람이 누른 결과로 켜진 칸이므로 칸이 아닌 것을 눌렀어도(찾기 단추) 띄운다. 그보다 늦게
///   ([`TURN_ON_WINDOW`]까지) 켰거나 Firefox가 아닌 앱이 뗀 뒤에 켰으면, 누른 것(링크, 탭, 앱 아이콘) 뒤에 페이지·앱이
///   스스로 옮긴 포커스일 수 있어 글 커서가 누른 자리에 나와야 칸이다. 누른 뒤 뜬 새 창이나 팝업의 칸은 누른 표면이 아니고,
///   한참 뒤에 켠 칸은 누른 결과가 아니다.
/// - 입력기를 초기화한 뒤 누르는 동안이나 뗀 뒤 [`TURN_ON_WINDOW`] 안에 켜진 글 입력을 다시 켠다: GTK의 글 칸은 눌리면
///   입력기를 초기화해 enable 없는 commit을 보내고, 떼면 다시 켠다(gtk_text_click_gesture_released. 이 판의 text-input-v3에는
///   show_input_panel이 없어 gtk_im_context_activate_osk가 enable을 보낸다). 글 커서가 먼 곳이어도(문서의 빈 곳) 칸을 누른
///   것이다. 더 늦으면 글 커서가 누른 자리에 나와야 칸이다.
/// - 초기화 없이 켜진 글 입력을 다시 켜고 글 커서가 누른 자리 바로 옆에 있다: GTK3 앱(Firefox)은 칸이 켜진 동안 창의 어디를
///   눌러도 다시 켠다(입력기 모듈의 released_cb). 그래서 칸 위의 창 닫기 단추와 탭 줄, 칸 옆의 단추, 먼 곳은 칸을 누른 것이
///   아니다.
/// - 터미널(foot): 창 전체가 글 칸이고 다시 켜지 않는다. 글 입력이 켜진 창을 누르면 칸을 누른 것이다.
///
/// 한 누르기에 여러 번 알려도 된다. Firefox는 다른 칸을 누르면 먼저 다시 켜고, 칸을 옮기며 끈 뒤 또 켠다(숨으려던 키보드를
/// 돌려놓는다).
#[derive(Debug, Default)]
struct TapWatch {
    press: Option<Pressing>,
    /// 이번 commit 주기에 글 입력을 켰다
    enable_in_cycle: bool,
    /// 사람이 칸을 눌렀다. 다음 알림에서 알린다
    tapped: bool,
}

impl TapWatch {
    /// 누르기가 시작됐다. 이미 누르는 중이면(둘째 손가락, 다른 단추) 여러 손가락의 제스처이므로 그 누르기를 그만둔다
    fn press(&mut self, start: Point<f64, Logical>, focus_arrived: bool) {
        self.press = if self
            .press
            .as_ref()
            .is_some_and(|press| press.released.is_none())
        {
            None
        } else {
            Some(Pressing {
                start,
                released: None,
                focus_arrived,
                reset: false,
                enabled_again: false,
                on_field: false,
            })
        };
    }

    /// 누르기를 그만둔다 (손가락을 거뒀다, 가장자리 스와이프로 잡았다)
    fn cancel(&mut self) {
        self.press = None;
    }

    /// 뗐다. `whole_field`면 누른 표면 전체가 글 칸이다(터미널)
    fn release(&mut self, end: Point<f64, Logical>, whole_field: bool, now: Instant) {
        let Some(press) = self.press.as_mut().filter(|press| press.released.is_none()) else {
            return;
        };
        let (dx, dy) = (end.x - press.start.x, end.y - press.start.y);
        if dx.hypot(dy) >= TAP_SLOP {
            self.press = None;
            return;
        }
        press.released = Some(now);
        press.on_field |= whole_field;
        self.settle(now);
    }

    /// 눌린 앱이 켜진 글 입력을 다시 켰다
    fn enabled_again(&mut self, now: Instant) {
        if let Some(press) = self.press.as_mut() {
            // 초기화 뒤 곧바로(누르는 동안이나 뗀 뒤 TURN_ON_WINDOW 안) 다시 켜면 그 칸을 누른 것이다. 더 늦으면 누른
            // 것(링크, 앱의 다른 단추) 뒤에 앱이 스스로 옮긴 포커스일 수 있다: 글 커서가 누른 자리에 나올 때만 누른 칸이다
            let soon = press
                .released
                .is_none_or(|released| now.duration_since(released) <= TURN_ON_WINDOW);
            if press.reset && soon {
                tracing::debug!("tap: enabled again right after a reset");
                press.on_field = true;
                self.settle(now);
            } else {
                tracing::debug!(
                    reset = press.reset,
                    "tap: enabled again; waiting for the cursor"
                );
                press.enabled_again = true;
            }
        }
    }

    /// 누른 표면이 꺼진 글 입력을 켰다. `trust_fast`면 뗀 뒤 곧(TURN_ON_FAST) 켠 것을 글 커서 없이 누른 칸으로 본다:
    /// Firefox만 그렇다. 칸을 누르면 뗀 뒤에 켜고 글 커서를 옛 자리나 0으로 알리기 때문이다. GTK 앱은 누른 칸을 누르는
    /// 동안 켜므로, 뗀 뒤에 켠 칸은 앱이 스스로 옮긴 포커스일 수 있다(소프트웨어 앱은 탭을 누르면 4~50ms 뒤 검색 칸을
    /// 켰다, TB375FC 2026-12-13): 글 커서가 누른 자리에 나올 때만 누른 칸이다
    fn enabled(&mut self, now: Instant, trust_fast: bool) {
        let Some(press) = self.press.as_mut() else {
            return;
        };
        match press.released {
            None => press.on_field |= !std::mem::take(&mut press.focus_arrived),
            Some(released) => {
                let after = now.duration_since(released);
                tracing::debug!(?after, "tap: field turned on after the release");
                if after <= TURN_ON_FAST && trust_fast {
                    self.tapped = true;
                } else if after <= TURN_ON_WINDOW {
                    // 늦게 켰다: 페이지가 스스로 옮긴 포커스일 수 있다. 글 커서가 누른 자리에 나오는지 본다
                    press.enabled_again = true;
                }
            }
        }
    }

    /// 앱이 글 상태를 보냈다(commit). `pressed_app`이면 눌린 앱이다
    fn committed(&mut self, pressed_app: bool) {
        let enabled = std::mem::take(&mut self.enable_in_cycle);
        if let Some(press) = self.press.as_mut() {
            press.reset |= pressed_app && !enabled;
        }
    }

    /// 앱이 글 커서의 자리를 알렸다 (전역 좌표)
    fn cursor(&mut self, rect: Rectangle<i32, Logical>, now: Instant) {
        let Some(press) = self.press.as_mut().filter(|press| press.enabled_again) else {
            return;
        };
        let within =
            |start: f64, from: i32, to: i32| f64::from(from) <= start && start < f64::from(to);
        press.on_field |= within(
            press.start.y,
            rect.loc.y - CURSOR_MARGIN,
            rect.loc.y + rect.size.h + CURSOR_MARGIN,
        ) && within(
            press.start.x,
            rect.loc.x - CURSOR_LEFT,
            rect.loc.x + CURSOR_RIGHT,
        );
        self.settle(now);
    }

    /// 칸을 누른 것으로 알아봤고 뗐으면 알린다. 뗀 지 오래됐으면 앱이 스스로 한 일이다
    fn settle(&mut self, now: Instant) {
        if let Some(press) = self.press.as_mut()
            && let Some(released) = press.released
            && std::mem::take(&mut press.on_field)
        {
            self.tapped |= now.duration_since(released) <= TAP_WINDOW;
        }
    }
}

/// 키 하나를 누르는 법: xkb 키 코드와 Shift를 함께 누를지
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    code: Keycode,
    shift: bool,
}

/// 키 배열(`keymap`의 `layout`)에서 그 기호를 그 단계(0: 수정 없이, 1: Shift)에 내는 키 코드 (agent.rs의 key_for와 같다)
fn find_key(keymap: &xkb::Keymap, layout: u32, keysym: Keysym, level: u32) -> Option<Keycode> {
    KEYCODES.map(Keycode::new).find(|code| {
        keymap
            .key_get_syms_by_level(*code, layout, level)
            .contains(&keysym)
    })
}

/// 셸의 키를 지금 키 배열의 키로 바꾼다. 글자가 배열에 없으면 그 글자
fn resolve(keymap: &xkb::Keymap, layout: u32, key: OskKey) -> Result<Press, char> {
    let keysym = match key {
        OskKey::Char(character) => xkb::utf32_to_keysym(u32::from(character)),
        OskKey::BackSpace => Keysym::BackSpace,
        OskKey::Return => Keysym::Return,
        OskKey::Escape => Keysym::Escape,
        OskKey::Tab => Keysym::Tab,
        OskKey::Left => Keysym::Left,
        OskKey::Down => Keysym::Down,
        OskKey::Up => Keysym::Up,
        OskKey::Right => Keysym::Right,
        OskKey::Hanja => Keysym::Hangul_Hanja,
        OskKey::Ctrl(letter) => xkb::utf32_to_keysym(u32::from(letter)),
    };
    if let Some(code) = find_key(keymap, layout, keysym, 0) {
        return Ok(Press { code, shift: false });
    }
    match key {
        OskKey::Char(_) => find_key(keymap, layout, keysym, 1)
            .map(|code| Press { code, shift: true })
            .ok_or(key.character()),
        _ => Err(key.character()),
    }
}

/// 키를 지금 키 배열의 키 코드로 바꾸고, Shift가 필요하면 함께 누를 Shift 키를 찾는다. 칠 수 없으면 그 글자다.
/// Shift 키가 없는 배열에서 Shift 글자(대문자, !)를 그냥 누르면 다른 글자가 되므로 그것도 칠 수 없다
fn plan(
    keymap: &xkb::Keymap,
    layout: u32,
    key: OskKey,
) -> Result<(Keycode, Option<Keycode>), char> {
    let press = resolve(keymap, layout, key)?;
    if let OskKey::Ctrl(_) = key {
        return find_key(keymap, layout, Keysym::Control_L, 0)
            .map(|ctrl| (press.code, Some(ctrl)))
            .ok_or(key.character());
    }
    if !press.shift {
        return Ok((press.code, None));
    }
    find_key(keymap, layout, Keysym::Shift_L, 0)
        .map(|shift| (press.code, Some(shift)))
        .ok_or(key.character())
}

/// 화면 키보드 프로토콜을 쓸 수 있는 클라이언트: 컴포지터가 셸로 띄운 특권 클라이언트(bunt-shell, 로그인 화면의
/// bunt-greeter). 입력기와 잠금 화면도 컴포지터가 띄우지만 셸이 아니다
fn may_use(client: Option<&ClientState>) -> bool {
    client.is_some_and(|data| data.privileged)
}

impl GlobalDispatch<BuntOskV1, ()> for BuntState {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<BuntOskV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, _global_data: &()) -> bool {
        may_use(client.get_data::<ClientState>())
    }
}

impl Dispatch<BuntOskV1, ()> for BuntState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &BuntOskV1,
        request: bunt_osk_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            bunt_osk_v1::Request::Press { key } => {
                if let Some(command) = EditCommand::parse(&key) {
                    if let Err(refused) = state.on_screen_command(command) {
                        tracing::debug!("on-screen keyboard: dropped {command:?}: {refused:?}");
                    }
                    return;
                }
                match parse_key(&key) {
                    Ok(key) => {
                        if let Err(refused) = state.on_screen_key(key) {
                            tracing::debug!("on-screen keyboard: dropped {key:?}: {refused:?}");
                        }
                    }
                    Err(err) => tracing::warn!("on-screen keyboard: {err}"),
                }
            }
            bunt_osk_v1::Request::WatchTextInput => {
                if !state.osk.watchers.contains(resource) {
                    // 지금 상태를 바로 알린다. 이벤트 루프가 돌 때마다 정하므로 마지막으로 정한 값이 지금 값이다
                    resource.text_input(u32::from(state.osk.published));
                    send_commands(resource, state.osk.commands);
                    state.osk.watchers.push(resource.clone());
                }
            }
            bunt_osk_v1::Request::ShowCandidates { shown } => {
                state.candidates.shown_by(resource, shown != 0);
            }
            bunt_osk_v1::Request::SelectCandidate { serial, index } => {
                if !state.on_screen_candidate(serial, index) {
                    tracing::debug!("on-screen keyboard: dropped a candidate that is gone");
                }
            }
            bunt_osk_v1::Request::Destroy => {}
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, resource: &BuntOskV1, _data: &()) {
        state.osk.watchers.retain(|watcher| watcher != resource);
        state.candidates.forget(resource);
    }
}

fn send_commands(watcher: &BuntOskV1, commands: EditCommands) {
    watcher.edit_commands(
        u32::from(commands.cut),
        u32::from(commands.copy),
        u32::from(commands.paste),
    );
}

/// 같은 표면이거나 부표면까지 같은 뿌리인지. 앱은 창의 내용을 부표면에 그리기도 한다(Firefox). 팝업은 다른 표면이다
fn same_surface(left: &WlSurface, right: &WlSurface) -> bool {
    let root = |surface: &WlSurface| {
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        root
    };
    root(left) == root(right)
}

/// 창이 놓일 영역(`area`, 전역 좌표)의 아래쪽을 화면 키보드의 위쪽 끝(`top`, 전역 y, keyboard_top)까지로 줄인다.
/// 이미 그 위에서 끝나면 그대로 둔다 (state.rs의 window_area)
pub(crate) fn reserve_above(area: &mut Rectangle<i32, Logical>, top: i32) {
    let bottom = area.loc.y + area.size.h;
    if top < bottom {
        area.size.h = (top - area.loc.y).max(0);
    }
}

/// 입력 영역의 위쪽 끝 (표면 좌표). 입력 영역을 정하지 않았으면(표면 전체) 0, 비었으면 None
fn input_top(region: Option<&RegionAttributes>) -> Option<i32> {
    let Some(region) = region else {
        return Some(0);
    };
    region
        .rects
        .iter()
        .filter(|(kind, _)| matches!(kind, RectangleKind::Add))
        .map(|(_, rect)| rect.loc.y)
        .min()
}

impl BuntState {
    /// 셸이 누른 키 하나를 실제 키보드처럼 넣는다: Shift가 필요하면 Shift를 누른 채 눌렀다 뗀다. 컴포지터 단축키는
    /// 거치지 않는다(에이전트의 PressKeys와 같다). 입력기가 키보드를 잡고 있으면 그 잡기로 간다. 요청은 셸이 보낸
    /// 차례로 오므로 키도 누른 차례로 들어간다
    fn on_screen_key(&mut self, key: OskKey) -> Result<(), KeysRefused> {
        // 잠긴 동안 키는 잠금 화면으로 간다. 셸의 키보드는 그리지도 않으므로 받지 않는다
        if self.session_lock.is_locked() {
            return Err(KeysRefused::Locked);
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return Ok(());
        };
        let planned = keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().unwrap();
            let layout = xkb.active_layout().0;
            // 안전: 키맵의 참조를 이 닫힘 밖으로 내보내지 않는다
            let keymap = unsafe { xkb.keymap() };
            plan(keymap, layout, key)
        });
        let (code, shift) = planned.map_err(KeysRefused::NotOnLayout)?;
        // 사람이 화면 키보드로 친 키다: 에이전트는 사람이 치는 동안 기다린다 (agent_guard.rs)
        self.note_on_screen_typing();
        // 앱에 옮겨 보내며 되풀이하던 단축키는 다른 키를 누르면 멈춘다 (input.rs의 on_keyboard와 같다)
        self.stop_key_repeat();
        let time = self.start_time.elapsed().as_millis() as u32;
        let send = |state: &mut BuntState, code: Keycode, key_state: KeyState| {
            keyboard.input::<(), _>(
                state,
                code,
                key_state,
                SERIAL_COUNTER.next_serial(),
                time,
                |_, _, _| FilterResult::Forward,
            );
        };
        if let Some(shift) = shift {
            send(self, shift, KeyState::Pressed);
        }
        send(self, code, KeyState::Pressed);
        send(self, code, KeyState::Released);
        if let Some(shift) = shift {
            send(self, shift, KeyState::Released);
        }
        Ok(())
    }

    /// 셸의 단축 줄 단추 하나를 ⌘X, ⌘C, ⌘V와 같은 키로 앱에 보낸다. 키는 단축키 표의 앱 공통 명령에서 찾고, 사람이 그
    /// 단축키를 바꾸거나 꺼도 그대로다([`shortcuts::action_of`]). 셸이 내놓은 단추여도 다시 본다: 칸을 옮긴 소식이 셸에 닿기
    /// 전에 누를 수 있다. 잠긴 동안에는 받지 않는다. 앱이 단축키를 막아 둔 때(shortcuts_inhibited)도 보낸다: 막는 것은 키
    /// 조합이고 이 단추는 사람이 일을 고른 것이다
    fn on_screen_command(&mut self, command: EditCommand) -> Result<(), KeysRefused> {
        if self.session_lock.is_locked() {
            return Err(KeysRefused::Locked);
        }
        let place = self.key_place();
        if !self.text_input_active() || !offered(self.secret_field(), place).contains(command) {
            return Err(KeysRefused::NotOffered(command));
        }
        if let Some(Hit::Send { keys, .. }) = shortcuts::action_of(command.shortcut(), place) {
            self.note_on_screen_typing();
            // 앱에 옮겨 보내며 되풀이하던 단축키는 다른 키를 누르면 멈춘다 (input.rs의 on_keyboard와 같다)
            self.stop_key_repeat();
            self.send_keys(&keys);
        }
        Ok(())
    }

    /// 셸의 후보 줄에서 고른 후보를 입력기에 보낸다. 입력기가 그 글을 앱에 넣는다. 후보가 그사이 바뀌었거나 화면이 잠겼으면
    /// 거짓이다 (candidates.rs)
    fn on_screen_candidate(&mut self, serial: u32, index: u32) -> bool {
        if self.session_lock.is_locked() || !self.candidates.select(serial, index) {
            return false;
        }
        self.note_on_screen_typing();
        true
    }

    /// 사람이 화면 키보드로 키나 단축 줄 단추를 눌렀거나 후보를 골랐다. 실제 키보드의 키처럼 적는다. 셸 표면(모든 앱 패널의 검색 칸)에
    /// 친 것은 앱에 친 글이 아니다
    fn note_on_screen_typing(&mut self) {
        let to_app = self
            .keyboard_focus()
            .and_then(|surface| self.display_handle.get_client(surface.id()).ok())
            .is_some_and(|client| !may_use(client.get_data::<ClientState>()));
        self.agent_guard
            .human
            .tapped(to_app, std::time::Instant::now());
    }

    /// 지금 켜진 글 입력이 암호 칸이라고 알렸는지
    fn secret_field(&self) -> bool {
        let Some(secret) = &self.osk.secret else {
            return false;
        };
        let mut found = false;
        self.seat
            .text_input()
            .with_active_text_input(|text_input, _| found = text_input.id() == *secret);
        found
    }

    /// 이벤트 루프가 한 바퀴 돌 때마다 부른다(udev.rs, 클라이언트에 보내기 전): 글 입력 상태나 단축 줄에 내놓을 명령이
    /// 바뀌었거나 사람이 칸을 눌렀으면 셸에 알린다. 잠긴 동안에는 끈 것으로 알린다. 잠금 화면의 암호 칸에 셸의 키보드를 띄우지
    /// 않는다
    pub fn publish_text_input(&mut self) {
        let locked = self.session_lock.is_locked();
        self.candidates.publish(locked);
        let active = !locked && self.text_input_active();
        if active != self.osk.published {
            self.osk.published = active;
            tracing::debug!("text input {}", if active { "on" } else { "off" });
            for watcher in &self.osk.watchers {
                watcher.text_input(u32::from(active));
            }
        }
        // 글 입력이 꺼진 동안에는 그대로 둔다: 칸을 옮기는 동안 단추가 깜빡이지 않는다
        if active {
            let commands = offered(self.secret_field(), self.key_place());
            if commands != self.osk.commands {
                self.osk.commands = commands;
                tracing::debug!("edit commands {commands:?}");
                for watcher in &self.osk.watchers {
                    send_commands(watcher, commands);
                }
            }
        }
        if std::mem::take(&mut self.osk.tap.tapped) && active {
            tracing::debug!("text field tapped");
            for watcher in &self.osk.watchers {
                watcher.tapped();
            }
        }
    }

    /// 지금 키보드 포커스를 가진 표면
    pub(crate) fn keyboard_focus(&self) -> Option<WlSurface> {
        self.seat.get_keyboard()?.current_focus()
    }

    /// 손가락이나 단추가 `surface`의 `start`(전역 좌표)를 눌렀다. `focus_before`는 누르기 전에 키보드 포커스를 가졌던
    /// 표면이다
    pub(crate) fn note_press(
        &mut self,
        start: Point<f64, Logical>,
        surface: Option<&WlSurface>,
        focus_before: Option<&WlSurface>,
    ) {
        let focus_arrived = self.keyboard_focus().as_ref() != focus_before;
        self.osk.tap.press(start, focus_arrived);
        self.osk.pressed = surface.cloned();
    }

    /// 누르기를 뗐다 (`end`는 뗀 자리, 전역 좌표)
    pub(crate) fn note_release(&mut self, end: Point<f64, Logical>) {
        let whole_field = self.pressed_terminal();
        self.osk.tap.release(end, whole_field, Instant::now());
    }

    /// 누르기를 그만뒀다
    pub(crate) fn note_press_cancelled(&mut self) {
        self.osk.tap.cancel();
    }

    /// 누른 표면이 켜진 터미널의 글 입력을 가졌는지
    fn pressed_terminal(&self) -> bool {
        let Some(terminal) = &self.osk.terminal else {
            return false;
        };
        let Some(pressed) = self.osk.pressed.as_ref() else {
            return false;
        };
        let mut found = false;
        self.seat
            .text_input()
            .with_active_text_input(|text_input, focus| {
                found = text_input.id() == *terminal && same_surface(pressed, focus);
            });
        found
    }

    /// 포커스를 가진 앱이 글 입력을 켜는 요청(enable)을 보냈다 (ime.rs)
    pub(crate) fn enable_requested(&mut self, text_input: &ZwpTextInputV3) {
        // enable은 앞의 상태를 지운다(text-input-v3). 앱이 내용의 종류를 다시 알리지 않으면 보통 칸이다
        if self.osk.secret.as_ref() == Some(&text_input.id()) {
            self.osk.secret = None;
        }
        self.osk.tap.enable_in_cycle = true;
        let handle = self.seat.text_input();
        let mut again = false;
        handle.with_active_text_input(|active, _| again = active == text_input);
        let Some(pressed) = self.osk.pressed.as_ref() else {
            return;
        };
        if again {
            // 키보드 포커스가 앱의 다른 표면에 있어도(팝업의 칸) 다시 켜는 것은 그 칸을 누른 것일 수 있다
            if pressed.id().same_client_as(&text_input.id()) {
                self.osk.tap.enabled_again(Instant::now());
            }
        } else if handle
            .focus()
            .is_some_and(|focus| same_surface(pressed, &focus))
        {
            let trust_fast = self
                .window_for_surface(&self.root_surface(pressed))
                .is_some_and(|window| {
                    let (_, app_id) = crate::toplevels::title_and_app_id(&window);
                    app_id.starts_with("firefox")
                });
            self.osk.tap.enabled(Instant::now(), trust_fast);
        }
    }

    /// 포커스를 가진 앱이 글 상태를 보냈다(commit, ime.rs)
    pub(crate) fn commit_requested(&mut self, text_input: &ZwpTextInputV3) {
        let pressed_app = self
            .osk
            .pressed
            .as_ref()
            .is_some_and(|pressed| pressed.id().same_client_as(&text_input.id()));
        self.osk.tap.committed(pressed_app);
    }

    /// 포커스를 가진 앱이 글 커서의 자리를 알렸다 (그 표면 안, ime.rs). GTK는 칸을 그리기 전에 높이 0으로 먼저 알린다
    pub(crate) fn cursor_rectangle_requested(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if height <= 0 {
            return;
        }
        let origin = self
            .seat
            .text_input()
            .focus()
            .and_then(|focus| self.surface_origin(&focus));
        if let Some(origin) = origin {
            let rect = Rectangle::new((origin.x + x, origin.y + y).into(), (width, height).into());
            self.osk.tap.cursor(rect, Instant::now());
        }
    }

    /// 화면 키보드가 보이면 그 키가 놓인 영역의 위쪽 끝 (전역 y). 미끄러져 나오는 동안은 보이는 만큼이다.
    /// 레이어 맵을 잠그므로 맵을 잠근 채 부르지 않는다
    pub(crate) fn keyboard_top(&self, output: &Output) -> Option<i32> {
        let output_geo = self.space.output_geometry(output)?;
        let map = layer_map_for_output(output);
        let layer = map
            .layers()
            .find(|layer| self.is_keyboard(layer.namespace(), layer.wl_surface()))?;
        let geo = map.layer_geometry(layer)?;
        let top = with_states(layer.wl_surface(), |states| {
            input_top(
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .input_region
                    .as_ref(),
            )
        })?;
        Some(output_geo.loc.y + geo.loc.y + top.clamp(0, geo.size.h))
    }

    /// 그 점에서 포인터가 화면 키보드에 가는지. 에이전트의 화면 좌표 누르기를 거절할 때 쓴다 (agent.rs)
    pub(crate) fn over_keyboard(&self, pos: Point<f64, Logical>) -> bool {
        let Some((surface, _)) = self.surface_under(pos) else {
            return false;
        };
        let root = self.root_surface(&surface);
        self.space.outputs().any(|output| {
            layer_map_for_output(output)
                .layers()
                .any(|layer| layer.wl_surface() == &root && layer.namespace() == KEYBOARD_NAMESPACE)
        })
    }

    /// 컴포지터가 띄운 셸이 그린, 보이는 화면 키보드 레이어인지. 다른 프로그램이 같은 이름의 레이어를 내도
    /// 창 자리를 줄이지 못한다
    fn is_keyboard(&self, namespace: &str, surface: &WlSurface) -> bool {
        if namespace != KEYBOARD_NAMESPACE {
            return false;
        }
        // state.rs의 is_privileged, has_buffer와 같은 확인이다 (그 함수들은 state.rs 밖에 열려 있지 않다)
        let from_shell = self
            .display_handle
            .get_client(surface.id())
            .ok()
            .and_then(|client| client.get_data::<ClientState>().map(|data| data.privileged))
            .unwrap_or(false);
        from_shell
            && with_renderer_surface_state(surface, |state| state.buffer().is_some())
                .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// us 키 배열 (xkeyboard-config). 없는 기계에서는 None
    fn us_keymap() -> Option<xkb::Keymap> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
    }

    /// evdev 키 코드 (linux/input-event-codes.h)
    const KEY_ESC: u32 = 1;
    const KEY_HANJA: u32 = 123;
    const KEY_1: u32 = 2;
    const KEY_2: u32 = 3;
    const KEY_0: u32 = 11;
    const KEY_BACKSPACE: u32 = 14;
    const KEY_TAB: u32 = 15;
    const KEY_Q: u32 = 16;
    const KEY_P: u32 = 25;
    const KEY_ENTER: u32 = 28;
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_A: u32 = 30;
    const KEY_APOSTROPHE: u32 = 40;
    const KEY_GRAVE: u32 = 41;
    const KEY_BACKSLASH: u32 = 43;
    const KEY_C: u32 = 46;
    const KEY_M: u32 = 50;
    const KEY_COMMA: u32 = 51;
    const KEY_DOT: u32 = 52;
    const KEY_SLASH: u32 = 53;
    const KEY_SPACE: u32 = 57;
    const KEY_UP: u32 = 103;
    const KEY_LEFT: u32 = 105;
    const KEY_RIGHT: u32 = 106;
    const KEY_DOWN: u32 = 108;

    fn press(code: u32, shift: bool) -> Press {
        Press {
            code: Keycode::new(code + 8),
            shift,
        }
    }

    #[test]
    fn only_printable_ascii_console_keys_and_ctrl_letters_are_keys() {
        assert_eq!(parse_key("q"), Ok(OskKey::Char('q')));
        assert_eq!(parse_key("Q"), Ok(OskKey::Char('Q')));
        assert_eq!(parse_key(" "), Ok(OskKey::Char(' ')));
        assert_eq!(parse_key("~"), Ok(OskKey::Char('~')));
        assert_eq!(parse_key("BackSpace"), Ok(OskKey::BackSpace));
        assert_eq!(parse_key("Return"), Ok(OskKey::Return));
        // 한글은 셸이 두벌식 자리의 라틴 글자로 보낸다. 조합은 입력기가 한다
        for refused in [
            "ㅂ",
            "€",
            "",
            "ab",
            "\t",
            "\n",
            "\u{7f}",
            "ctrl+c",
            "Ctrl+C",
            "Ctrl+1",
            "Ctrl+Alt+Delete",
            "Ctrl+",
            "escape",
            "XF86Switch_VT_2",
        ] {
            assert!(parse_key(refused).is_err(), "{refused:?}");
        }
        // 단축 줄의 콘솔 키와 Ctrl+라틴 소문자
        assert_eq!(parse_key("Escape"), Ok(OskKey::Escape));
        assert_eq!(parse_key("Hangul_Hanja"), Ok(OskKey::Hanja));
        assert_eq!(parse_key("Tab"), Ok(OskKey::Tab));
        assert_eq!(parse_key("Left"), Ok(OskKey::Left));
        assert_eq!(parse_key("Ctrl+c"), Ok(OskKey::Ctrl('c')));
    }

    #[test]
    fn keys_map_to_the_us_layout_with_shift_when_needed() {
        let Some(keymap) = us_keymap() else {
            eprintln!("xkeyboard-config is not installed; skipping the key map test");
            return;
        };
        let cases = [
            (OskKey::Char('q'), press(KEY_Q, false)),
            (OskKey::Char('Q'), press(KEY_Q, true)),
            (OskKey::Char('p'), press(KEY_P, false)),
            (OskKey::Char('P'), press(KEY_P, true)),
            (OskKey::Char('a'), press(KEY_A, false)),
            (OskKey::Char('m'), press(KEY_M, false)),
            (OskKey::Char('1'), press(KEY_1, false)),
            (OskKey::Char('0'), press(KEY_0, false)),
            (OskKey::Char('!'), press(KEY_1, true)),
            (OskKey::Char('@'), press(KEY_2, true)),
            (OskKey::Char(','), press(KEY_COMMA, false)),
            (OskKey::Char('.'), press(KEY_DOT, false)),
            (OskKey::Char('?'), press(KEY_SLASH, true)),
            (OskKey::Char('\''), press(KEY_APOSTROPHE, false)),
            (OskKey::Char('"'), press(KEY_APOSTROPHE, true)),
            (OskKey::Char('`'), press(KEY_GRAVE, false)),
            (OskKey::Char('~'), press(KEY_GRAVE, true)),
            (OskKey::Char('\\'), press(KEY_BACKSLASH, false)),
            (OskKey::Char('|'), press(KEY_BACKSLASH, true)),
            (OskKey::Char(' '), press(KEY_SPACE, false)),
            (OskKey::BackSpace, press(KEY_BACKSPACE, false)),
            (OskKey::Return, press(KEY_ENTER, false)),
        ];
        for (key, expected) in cases {
            assert_eq!(resolve(&keymap, 0, key), Ok(expected), "{key:?}");
        }
        // 인쇄할 수 있는 ASCII는 모두 us 배열에 있다
        for character in ' '..='~' {
            assert!(
                resolve(&keymap, 0, OskKey::Char(character)).is_ok(),
                "{character:?}"
            );
        }
        // 배열에 없는 글자는 그 글자로 알린다
        assert_eq!(resolve(&keymap, 0, OskKey::Char('€')), Err('€'));
        assert!(find_key(&keymap, 0, Keysym::Shift_L, 0).is_some());
    }

    #[test]
    fn shifted_keys_are_pressed_with_the_shift_key() {
        let Some(keymap) = us_keymap() else {
            eprintln!("xkeyboard-config is not installed; skipping the key plan test");
            return;
        };
        let shift = find_key(&keymap, 0, Keysym::Shift_L, 0);
        assert!(shift.is_some());
        let code = |evdev: u32| Keycode::new(evdev + 8);
        assert_eq!(plan(&keymap, 0, OskKey::Char('a')), Ok((code(KEY_A), None)));
        assert_eq!(
            plan(&keymap, 0, OskKey::Char('Q')),
            Ok((code(KEY_Q), shift))
        );
        assert_eq!(
            plan(&keymap, 0, OskKey::Char('!')),
            Ok((code(KEY_1), shift))
        );
        assert_eq!(
            plan(&keymap, 0, OskKey::BackSpace),
            Ok((code(KEY_BACKSPACE), None))
        );
        assert_eq!(plan(&keymap, 0, OskKey::Char('€')), Err('€'));
    }

    /// 단축 줄의 콘솔 키는 그 키 하나, Ctrl+글자는 왼쪽 Ctrl과 함께 누른다
    #[test]
    fn console_keys_and_ctrl_letters_are_planned() {
        let Some(keymap) = us_keymap() else {
            eprintln!("xkeyboard-config is not installed; skipping the console key test");
            return;
        };
        let code = |evdev: u32| Keycode::new(evdev + 8);
        for (key, evdev) in [
            (OskKey::Escape, KEY_ESC),
            (OskKey::Tab, KEY_TAB),
            (OskKey::Left, KEY_LEFT),
            (OskKey::Down, KEY_DOWN),
            (OskKey::Up, KEY_UP),
            (OskKey::Right, KEY_RIGHT),
            // xkeyboard-config의 pc 기호(us 배열이 들인다)가 <HJCV>(KEY_HANJA)에 둔다
            (OskKey::Hanja, KEY_HANJA),
        ] {
            assert_eq!(plan(&keymap, 0, key), Ok((code(evdev), None)), "{key:?}");
        }
        assert_eq!(
            plan(&keymap, 0, OskKey::Ctrl('c')),
            Ok((code(KEY_C), Some(code(KEY_LEFTCTRL))))
        );
    }

    /// Shift 키가 없는 배열에서는 Shift 글자를 치지 않는다. 그냥 누르면 다른 글자(q)가 되기 때문이다
    #[test]
    fn shifted_keys_are_refused_without_a_shift_key() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let Some(keymap) = xkb::Keymap::new_from_string(
            &context,
            "xkb_keymap {
                xkb_keycodes { minimum = 8; maximum = 255; <AD01> = 24; };
                xkb_types { include \"complete\" };
                xkb_compat { include \"complete\" };
                xkb_symbols { key <AD01> { [ q, Q ] }; };
            };"
            .to_owned(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        ) else {
            eprintln!("xkeyboard-config is not installed; skipping the no-shift test");
            return;
        };
        assert_eq!(
            plan(&keymap, 0, OskKey::Char('q')),
            Ok((Keycode::new(KEY_Q + 8), None))
        );
        assert_eq!(plan(&keymap, 0, OskKey::Char('Q')), Err('Q'));
        assert_eq!(plan(&keymap, 0, OskKey::Return), Err('\r'));
    }

    /// 단축 줄의 이름만 명령이다. 다른 키 이름과 Ctrl 같은 수정 키로 이 길을 넓히지 않는다
    #[test]
    fn only_the_three_names_are_edit_commands() {
        assert_eq!(EditCommand::parse("Cut"), Some(EditCommand::Cut));
        assert_eq!(EditCommand::parse("Copy"), Some(EditCommand::Copy));
        assert_eq!(EditCommand::parse("Paste"), Some(EditCommand::Paste));
        for refused in ["cut", "COPY", "", "c", "ctrl+c", "Undo", "SelectAll"] {
            assert_eq!(EditCommand::parse(refused), None, "{refused:?}");
        }
        // 명령이 아닌 이름은 전처럼 키로 읽어 거절한다. 한 글자 키와 겹치지 않는다
        assert!(parse_key("Copy").is_err());
        assert_eq!(EditCommand::parse("c"), None);
        assert_eq!(parse_key("c"), Ok(OskKey::Char('c')));
    }

    fn commands_key(place: Place, command: EditCommand) -> Option<Hit> {
        shortcuts::action_of(command.shortcut(), place)
    }

    /// ⌘X, ⌘C, ⌘V와 같은 키가 앱 종류마다 간다: 앱에는 Ctrl, 터미널에는 Ctrl+Shift. 터미널에는 오려두기가 없다
    #[test]
    fn commands_send_what_the_app_shortcuts_send() {
        use crate::shortcuts::{Accel, Shortcuts};
        let app = Place {
            typing: true,
            terminal: false,
        };
        let terminal = Place {
            typing: true,
            terminal: true,
        };
        let shortcuts = Shortcuts::new(&Default::default());
        let pressed = |text: &str| Accel::parse(text).unwrap();
        for (accel, command) in [
            ("<Super>x", EditCommand::Cut),
            ("<Super>c", EditCommand::Copy),
            ("<Super>v", EditCommand::Paste),
        ] {
            for place in [app, terminal] {
                assert_eq!(
                    commands_key(place, command),
                    shortcuts.lookup(pressed(accel), place),
                    "{command:?} {place:?}"
                );
            }
        }
        let keys = |hit: Option<Hit>| match hit {
            Some(Hit::Send { keys, repeat }) => {
                assert!(!repeat);
                keys.iter()
                    .map(|key| Accel {
                        mods: key.mods,
                        key: key.sym,
                    })
                    .map(|accel| accel.name())
                    .collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(keys(commands_key(app, EditCommand::Copy)), ["<Control>c"]);
        assert_eq!(
            keys(commands_key(terminal, EditCommand::Copy)),
            ["<Control><Shift>c"]
        );
        assert_eq!(
            keys(commands_key(terminal, EditCommand::Paste)),
            ["<Control><Shift>v"]
        );
        assert_eq!(commands_key(terminal, EditCommand::Cut), Some(Hit::Swallow));
    }

    /// 사람이 ⌘C를 바꾸거나 꺼도 단추는 복사 키를 보낸다
    #[test]
    fn commands_do_not_depend_on_the_keys_a_person_chose() {
        use crate::{prefs::ShortcutPref, shortcuts::Shortcuts};
        let place = Place::default();
        let before = commands_key(place, EditCommand::Copy);
        let prefs = [(
            "app.copy".to_owned(),
            ShortcutPref {
                key: "<Super>F2".into(),
                enabled: false,
            },
        )]
        .into_iter()
        .collect();
        let shortcuts = Shortcuts::new(&prefs);
        assert_eq!(
            shortcuts.lookup(crate::shortcuts::Accel::parse("<Super>c").unwrap(), place),
            Some(Hit::Send {
                keys: vec![crate::shortcuts::Key {
                    mods: crate::shortcuts::Mods {
                        ctrl: true,
                        ..Default::default()
                    },
                    sym: Keysym::c,
                }],
                repeat: false,
            }),
            "표에 없는 ⌘ 단축키로 앱의 Ctrl 단축키에 간다"
        );
        assert_eq!(commands_key(place, EditCommand::Copy), before);
    }

    #[test]
    fn password_fields_only_offer_paste() {
        let app = Place::default();
        let terminal = Place {
            typing: true,
            terminal: true,
        };
        assert_eq!(offered(false, app), EditCommands::ALL);
        let password = EditCommands {
            cut: false,
            copy: false,
            paste: true,
        };
        assert_eq!(offered(true, app), password);
        assert!(!password.contains(EditCommand::Cut));
        assert!(!password.contains(EditCommand::Copy));
        assert!(password.contains(EditCommand::Paste));
        // 터미널에는 오려두기가 없다. 터미널의 암호 칸은 없지만 알려도 붙여넣기만이다
        assert_eq!(
            offered(false, terminal),
            EditCommands {
                cut: false,
                copy: true,
                paste: true,
            }
        );
        assert_eq!(offered(true, terminal), password);
    }

    /// 앱이 알린 내용의 종류로 암호 칸을 안다. 알리지 않으면 보통 칸이다
    #[test]
    fn secret_fields_are_passwords_pins_and_hidden_text() {
        let normal = WEnum::Value(ContentPurpose::Normal);
        let none = WEnum::Value(ContentHint::None);
        assert!(!is_secret(none, normal));
        assert!(is_secret(none, WEnum::Value(ContentPurpose::Password)));
        assert!(is_secret(none, WEnum::Value(ContentPurpose::Pin)));
        assert!(is_secret(WEnum::Value(ContentHint::HiddenText), normal));
        // GTK의 암호 칸은 둘 다 알린다
        assert!(is_secret(
            WEnum::Value(ContentHint::HiddenText | ContentHint::SensitiveData),
            WEnum::Value(ContentPurpose::Password)
        ));
        // 사생활 보호 창의 보통 칸은 고른 글자를 복사할 수 있다
        assert!(!is_secret(WEnum::Value(ContentHint::SensitiveData), normal));
        assert!(!is_secret(none, WEnum::Value(ContentPurpose::Terminal)));
        assert!(!is_secret(none, WEnum::Value(ContentPurpose::Email)));
        // 이 컴포지터가 모르는 값은 알리지 않은 것과 같다
        assert!(!is_secret(WEnum::Unknown(0x1000_0000), WEnum::Unknown(99)));
    }

    /// 화면 키보드 프로토콜은 컴포지터가 셸로 띄운 클라이언트만 쓴다. 앱(컴포지터가 띄우지 않았다), 입력기, 잠금
    /// 화면은 전역을 보지 못한다
    #[test]
    fn only_the_shell_may_use_the_keyboard_protocol() {
        let shell = ClientState {
            privileged: true,
            ..ClientState::default()
        };
        let input_method = ClientState {
            input_method: true,
            ..ClientState::default()
        };
        let lock_screen = ClientState {
            lock_screen: true,
            ..ClientState::default()
        };
        assert!(may_use(Some(&shell)));
        assert!(!may_use(Some(&ClientState::default())));
        assert!(!may_use(Some(&input_method)));
        assert!(!may_use(Some(&lock_screen)));
        // 컴포지터가 모르는 클라이언트 데이터 (붙지 않은 클라이언트)
        assert!(!may_use(None));
    }

    /// 누르기와 글 입력 요청을 차례로 넣고 칸을 눌렀다고 봤는지 돌려준다
    struct Tap {
        watch: TapWatch,
        now: Instant,
        /// 눌린 앱이 Firefox다 (뗀 뒤 곧 켠 칸을 믿는다)
        firefox: bool,
    }

    impl Tap {
        fn new() -> Self {
            Self {
                watch: TapWatch::default(),
                now: Instant::now(),
                firefox: true,
            }
        }

        /// 눌린 앱이 GTK 앱이다
        fn gtk() -> Self {
            Self {
                firefox: false,
                ..Self::new()
            }
        }

        /// y 300을 누른다
        fn press(&mut self) -> &mut Self {
            self.watch.press(Point::from((100.0, 300.0)), false);
            self
        }

        /// y 300을 눌러 키보드 포커스를 그 앱으로 가져온다
        fn press_bringing_focus(&mut self) -> &mut Self {
            self.watch.press(Point::from((100.0, 300.0)), true);
            self
        }

        fn release(&mut self) -> &mut Self {
            self.watch
                .release(Point::from((103.0, 301.0)), false, self.now);
            self
        }

        fn wait(&mut self, time: Duration) -> &mut Self {
            self.now += time;
            self
        }

        /// 꺼진 글 입력을 켠다
        fn enable(&mut self) -> &mut Self {
            self.watch.enable_in_cycle = true;
            self.watch.enabled(self.now, self.firefox);
            self
        }

        /// 켜진 글 입력을 다시 켠다
        fn enable_again(&mut self) -> &mut Self {
            self.watch.enable_in_cycle = true;
            self.watch.enabled_again(self.now);
            self
        }

        /// 글 커서가 그 y에 나온다 (x는 누른 자리와 같다)
        fn cursor(&mut self, y: i32) -> &mut Self {
            self.cursor_at(100, y)
        }

        fn cursor_at(&mut self, x: i32, y: i32) -> &mut Self {
            self.watch
                .cursor(Rectangle::new((x, y).into(), (0, 20).into()), self.now);
            self
        }

        fn commit(&mut self) -> &mut Self {
            self.watch.committed(true);
            self
        }

        fn tapped(&mut self) -> bool {
            std::mem::take(&mut self.watch.tapped)
        }
    }

    /// GTK: 칸을 누르면 입력기를 초기화하고(enable 없는 commit) 뗀 뒤에 다시 켠다. 글 커서가 먼 곳이어도(문서의 빈 곳) 칸을
    /// 누른 것이다
    #[test]
    fn enabling_again_after_a_reset_is_a_tapped_field() {
        let mut tap = Tap::new();
        assert!(!tap.press().commit().release().tapped());
        // 한참 뒤에 다시 켠 것은 앱이 스스로 옮긴 포커스일 수 있다: 글 커서가 누른 자리에 나와야 누른 칸이다
        assert!(!tap.wait(Duration::from_secs(3)).enable_again().tapped());
        assert!(tap.cursor(295).tapped());
        tap.commit();
        // 앱이 바쁘면 손가락을 뗀 뒤에야 초기화와 다시 켜기를 차례로 보낸다
        assert!(tap.press().release().commit().enable_again().tapped());
        // 너무 늦으면 누른 것과 상관없다
        assert!(!tap.wait(TAP_WINDOW * 2).enable_again().tapped());
    }

    /// GTK: 포커스가 없는 칸을 누르면 누르는 동안 켜고 초기화한 뒤, 뗀 뒤에 다시 켠다. 뗄 때까지는 끌기일 수 있다
    #[test]
    fn a_field_turned_on_during_a_tap_counts_when_released() {
        let mut tap = Tap::new();
        tap.press().enable().commit().commit();
        assert!(!tap.tapped());
        assert!(tap.release().tapped());
        assert!(tap.enable_again().tapped());
        // 칸에서 시작한 스크롤은 누른 것이 아니다
        tap.press().enable().commit();
        tap.watch
            .release(Point::from((100.0, 360.0)), false, tap.now);
        assert!(!tap.tapped());
        assert!(!tap.commit().enable_again().tapped());
    }

    /// Firefox: 뗀 뒤에 칸에 포커스를 주며 켠다. 글 커서는 전에 쓰던 자리나 0이어서 보지 않는다
    #[test]
    fn a_field_turned_on_soon_after_a_tap_is_a_tapped_field() {
        let mut tap = Tap::new();
        assert!(!tap.press().release().tapped());
        assert!(tap.wait(TURN_ON_FAST / 2).enable().tapped());
        // 칸을 옮기며 끈 뒤 또 켜도 그 누르기의 결과다
        assert!(tap.wait(TURN_ON_FAST / 4).enable().tapped());
        // 앱이 한참 뒤에 켠 칸(누른 뒤 뜬 페이지의 자동 포커스 칸)은 상관없다
        tap.press().release().wait(TURN_ON_WINDOW * 2);
        assert!(!tap.enable().tapped());
    }

    /// GTK 앱(소프트웨어)은 탭을 누르고 떼자 곧 검색 칸을 켰다. 뗀 뒤 켠 칸은 글 커서가 누른 자리에 나올 때만 누른
    /// 칸이다
    #[test]
    fn a_gtk_app_turning_on_its_search_field_after_a_tab_tap_is_not_a_tap() {
        // 소프트웨어 앱: 탭(y 300)을 누르고 떼자 5ms 뒤 검색 칸(y 400)을 켰다
        let mut tap = Tap::gtk();
        tap.press()
            .release()
            .wait(Duration::from_millis(5))
            .enable();
        assert!(!tap.tapped());
        tap.cursor(400);
        assert!(!tap.tapped());
        // 뗀 뒤 곧 켰어도 글 커서가 누른 자리에 나오면 누른 칸이다
        let mut tap = Tap::gtk();
        tap.press()
            .release()
            .wait(Duration::from_millis(5))
            .enable();
        tap.cursor(295);
        assert!(tap.tapped());
    }

    /// 링크를 누른 뒤 0.5초 만에 뜬 페이지가 검색 칸을 스스로 켰다(네이버). 글 커서가 누른 자리에 나올 때만 누른 칸이다
    #[test]
    fn a_field_turned_on_late_needs_the_cursor_where_the_finger_was() {
        let mut tap = Tap::new();
        tap.press().release().wait(Duration::from_millis(500));
        assert!(!tap.enable().tapped());
        // 페이지 위쪽의 검색 칸
        assert!(!tap.cursor(120).tapped());
        // 누른 자리의 칸이면 띄운다
        tap.press().release().wait(Duration::from_millis(500));
        assert!(!tap.enable().tapped());
        assert!(tap.cursor(295).tapped());
    }

    /// GTK3(Firefox)는 칸이 켜진 동안 창의 어디를 눌러도 초기화 없이 다시 켠다. 글 커서로 가린다
    #[test]
    fn enabling_again_without_a_reset_needs_the_cursor_nearby() {
        let mut tap = Tap::new();
        // 칸 위의 창 닫기 단추와 탭 줄 (Firefox에서 글 커서 위 32px)
        assert!(!tap.press().release().enable_again().cursor(332).tapped());
        assert!(
            !tap.press()
                .release()
                .enable_again()
                .cursor(300 + CURSOR_MARGIN + 1)
                .tapped()
        );
        // 칸 아래
        assert!(
            !tap.press()
                .release()
                .enable_again()
                .cursor(300 - CURSOR_MARGIN - 20)
                .tapped()
        );
        assert!(!tap.press().release().enable_again().cursor(100).tapped());
        // 같은 줄의 옆 단추: 왼쪽의 다시 읽기, 오른쪽의 메뉴 단추
        assert!(
            !tap.press()
                .release()
                .enable_again()
                .cursor_at(100 + CURSOR_LEFT + 1, 290)
                .tapped()
        );
        assert!(
            !tap.press()
                .release()
                .enable_again()
                .cursor_at(100 - CURSOR_RIGHT, 290)
                .tapped()
        );
        // 그 칸을 눌렀다: 글 커서 줄이고, 글 커서 오른쪽의 빈 곳이어도 그 칸이다
        assert!(tap.press().release().enable_again().cursor(290).tapped());
        assert!(
            tap.press()
                .release()
                .enable_again()
                .cursor(300 + CURSOR_MARGIN)
                .tapped()
        );
        assert!(
            tap.press()
                .release()
                .enable_again()
                .cursor_at(100 - CURSOR_RIGHT + 1, 290)
                .tapped()
        );
        // 다시 켠 뒤에 글 커서가 그리로 옮겨 온다
        tap.press().release().enable_again().cursor(600);
        assert!(!tap.tapped());
        assert!(tap.wait(Duration::from_secs(1)).cursor(295).tapped());
    }

    /// 글 입력을 켜는 commit은 초기화가 아니다. 다른 앱의 commit도 아니다
    #[test]
    fn only_a_commit_without_enabling_from_the_pressed_app_is_a_reset() {
        let mut tap = Tap::new();
        tap.press().release().wait(TURN_ON_WINDOW * 2);
        assert!(!tap.enable().commit().enable_again().cursor(600).tapped());
        tap.press().release();
        tap.watch.committed(false);
        assert!(!tap.enable_again().cursor(600).tapped());
    }

    /// 다른 창을 눌러 포커스가 왔다: 앱은 전에 포커스를 가진 칸의 글 입력을 켠다. 그 칸을 누른 것이 아니다
    #[test]
    fn enabling_because_the_tap_brought_the_focus_is_not_a_tapped_field() {
        let mut tap = Tap::new();
        tap.press_bringing_focus().enable().commit().cursor(290);
        assert!(!tap.release().tapped());
        // 누르는 동안 칸을 옮겼으면(끄고 켰다) 칸을 누른 것이다
        tap.press_bringing_focus().enable().commit();
        tap.enable().commit();
        assert!(tap.release().tapped());
        // Firefox: 포커스를 받은 창의 칸을 누르면 뗀 뒤에 켠다
        assert!(tap.press_bringing_focus().release().enable().tapped());
        // GTK: 뗀 뒤에 다시 켠다
        tap.commit();
        tap.press_bringing_focus().enable().commit().commit();
        assert!(tap.release().enable_again().tapped());
    }

    /// 켜지 않았으면 글 커서가 움직여도(친 글) 누른 것이 아니다
    #[test]
    fn a_cursor_moving_without_enabling_is_not_a_tapped_field() {
        let mut tap = Tap::new();
        assert!(!tap.press().release().commit().cursor(290).tapped());
    }

    /// 누르기 없이 창이 열리며 칸이 포커스를 받거나 앱이 스스로 다시 켠 것은 누른 것이 아니다
    #[test]
    fn enabling_without_a_tap_is_not_a_tapped_field() {
        let mut tap = Tap::new();
        assert!(!tap.enable().commit().enable_again().cursor(290).tapped());
    }

    #[test]
    fn several_fingers_and_cancelled_presses_are_not_a_tap() {
        let mut tap = Tap::new();
        // 둘째 손가락
        tap.press().press().commit().enable().commit().release();
        assert!(!tap.enable_again().tapped());
        tap.commit();
        // 앱에서 거둔 손가락
        tap.press().commit().enable().commit();
        tap.watch.cancel();
        assert!(!tap.release().enable_again().tapped());
    }

    /// 터미널은 창 전체가 글 칸이고 글 입력을 다시 켜지 않는다
    #[test]
    fn tapping_a_terminal_is_a_tapped_field() {
        let mut tap = Tap::new();
        tap.press();
        tap.watch
            .release(Point::from((100.0, 300.0)), true, tap.now);
        assert!(tap.tapped());
        // 끌면 (선택, 스크롤) 아니다
        tap.press();
        tap.watch
            .release(Point::from((100.0, 400.0)), true, tap.now);
        assert!(!tap.tapped());
    }

    #[test]
    fn windows_end_above_the_keyboard() {
        let mut area = Rectangle::new((0, 28).into(), (1280, 692).into());
        reserve_above(&mut area, 516);
        assert_eq!(area, Rectangle::new((0, 28).into(), (1280, 488).into()));
        // 이미 키보드 위에서 끝나는 영역(Dock이 더 높은 경우 등)은 그대로
        let mut area = Rectangle::new((0, 28).into(), (1280, 400).into());
        reserve_above(&mut area, 516);
        assert_eq!(area.size.h, 400);
        // 키보드가 영역 위쪽까지 덮어도 높이는 음수가 되지 않는다
        let mut area = Rectangle::new((0, 28).into(), (1280, 692).into());
        reserve_above(&mut area, 10);
        assert_eq!(area.size.h, 0);
    }

    #[test]
    fn the_keyboard_area_is_its_input_region() {
        // 입력 영역을 정하지 않은 표면은 전체가 키보드다
        assert_eq!(input_top(None), Some(0));
        // 미리 보기 풍선의 띠(위 70px)를 뺀 입력 영역
        let region = RegionAttributes {
            rects: vec![(
                RectangleKind::Add,
                Rectangle::new((0, 70).into(), (1280, 284).into()),
            )],
        };
        assert_eq!(input_top(Some(&region)), Some(70));
        // 비운 입력 영역(키보드가 다 들어갔다)은 자리를 차지하지 않는다
        assert_eq!(input_top(Some(&RegionAttributes::default())), None);
        let subtract_only = RegionAttributes {
            rects: vec![(
                RectangleKind::Subtract,
                Rectangle::new((0, 0).into(), (10, 10).into()),
            )],
        };
        assert_eq!(input_top(Some(&subtract_only)), None);
    }
}
