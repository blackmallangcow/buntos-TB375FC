// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 키보드의 배열 (iPadOS 키보드, 설계안 5.2절). GTK에 기대지 않는 표다.
//!
//! - 한 줄은 1/4 키 단위로 [`COLUMNS`]칸이다. 글자 키는 4칸(1키)이고, 줄마다 기능 키의 너비를 맞춰 46칸을 채운다.
//! - 글자 키가 보내는 것은 지금 키 배열(us)의 글자다. 한글(두벌식)은 자모 자리의 라틴 글자를 보내고 입력기(fcitx5)가
//!   조합한다(ㅂ은 q, Shift의 ㅃ은 Q). Shift를 눌러도 같은 자모인 키는 소문자를 보낸다.
//! - 지금 키 배열에 없는 글자(€ £ ¥ • ₩)는 키로 칠 수 없어 넣지 않았다. iPadOS의 #+= 둘째 줄과 다르다.
//! - 단축 줄(iPadOS의 shortcuts bar): 키 줄 위의 줄이고 왼쪽 끝에 오려두기, 복사하기, 붙여넣기가 그림으로 놓인다. 키의
//!   바탕이 없고, 내놓지 않는 단추의 자리는 비워 둔다(붙여넣기가 움직이지 않는다).

/// 한 줄의 칸 수 (1/4 키 단위)
pub const COLUMNS: u8 = 46;
/// 단축 줄의 단추 하나의 칸 수. iPadOS 26의 단추는 글자 키보다 좁은 간격으로 놓인다(글자 키의 약 3/4)
const BAR_BUTTON: u8 = 3;

/// 글자 배열. 지금 입력 소스를 따른다(한글이면 두벌식, 나머지는 QWERTY)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Script {
    Hangul,
    #[default]
    Latin,
}

/// 키보드의 쪽 (iPadOS: 글자, .?123, #+=)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Letters,
    Numbers,
    Symbols,
}

/// Shift 상태. 한 번 누르면 다음 글자 하나만, 두 번 누르면 Caps Lock
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    Off,
    Once,
    Locked,
}

/// 단축 줄의 명령. 앱 메뉴의 오려두기, 복사하기, 붙여넣기와 ⌘X, ⌘C, ⌘V와 같은 일을 한다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Cut,
    Copy,
    Paste,
}

/// 단축 줄에 내놓는 명령. 컴포지터가 글 칸마다 정해 알린다(comp/src/osk.rs). 알리기 전에는 모두 내놓는다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Commands {
    pub cut: bool,
    pub copy: bool,
    pub paste: bool,
}

impl Default for Commands {
    fn default() -> Self {
        Self {
            cut: true,
            copy: true,
            paste: true,
        }
    }
}

/// 키가 하는 일
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// 그 글자를 보낸다 (지금 키 배열의 글자)
    Char(char),
    Shift,
    /// 지우기. 누르고 있으면 되풀이한다
    Delete,
    Return,
    Space,
    /// 다음 입력 소스 (지구본)
    NextSource,
    /// 키보드 가리기
    Hide,
    /// 다른 쪽으로 간다 (.?123, #+=, 123, ABC·한글)
    Turn(Page),
    /// 단축 줄의 명령
    Command(Command),
    /// 천지인 키의 획 (cheonjiin.rs)
    Cheonjiin(crate::cheonjiin::Stroke),
    /// 떠 있는 천지인 자판과 전체 키보드를 오간다
    Float,
    /// 단축 줄의 콘솔 키 (Esc, Tab, 방향키)
    Key(Special),
    /// 다음 글자 하나에 Ctrl을 건다
    Ctrl,
}

/// 단축 줄의 콘솔 키. 터미널 같은 콘솔 앱에서 쓴다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Escape,
    Tab,
    Left,
    Down,
    Up,
    Right,
}

impl Special {
    /// 컴포지터가 받는 이름 (comp/src/osk.rs의 parse_key)
    pub fn key_name(self) -> &'static str {
        match self {
            Special::Escape => "Escape",
            Special::Tab => "Tab",
            Special::Left => "Left",
            Special::Down => "Down",
            Special::Up => "Up",
            Special::Right => "Right",
        }
    }
}

/// 기능 키의 접근성 이름 (i18n/<언어>/bunt-keyboard.ftl의 메시지 ID). 글자 키는 그 글자가 이름이다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    Shift,
    CapsLock,
    Delete,
    Return,
    Space,
    NextKeyboard,
    Hide,
    Numbers,
    Symbols,
    Letters,
    Cut,
    Copy,
    Paste,
    Escape,
    Tab,
    Ctrl,
    Left,
    Down,
    Up,
    Right,
    Cheonjiin,
    FullKeyboard,
}

impl Name {
    pub fn message_id(self) -> &'static str {
        match self {
            Name::Shift => "keyboard-shift",
            Name::CapsLock => "keyboard-caps-lock",
            Name::Delete => "keyboard-delete",
            Name::Return => "keyboard-return",
            Name::Space => "keyboard-space",
            Name::NextKeyboard => "keyboard-next-keyboard",
            Name::Hide => "keyboard-hide",
            Name::Numbers => "keyboard-numbers",
            Name::Symbols => "keyboard-symbols",
            Name::Letters => "keyboard-letters",
            Name::Cut => "keyboard-cut",
            Name::Copy => "keyboard-copy",
            Name::Paste => "keyboard-paste",
            Name::Escape => "keyboard-escape",
            Name::Tab => "keyboard-tab",
            Name::Ctrl => "keyboard-ctrl",
            Name::Left => "keyboard-left",
            Name::Down => "keyboard-down",
            Name::Up => "keyboard-up",
            Name::Right => "keyboard-right",
            Name::Cheonjiin => "keyboard-cheonjiin",
            Name::FullKeyboard => "keyboard-full",
        }
    }
}

/// 기능 키의 그림 (shell/data/icons의 기호 아이콘). 아이콘이 없으면 글자로 보인다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Shift,
    ShiftOn,
    CapsLock,
    Delete,
    Return,
    Globe,
    Hide,
    Cut,
    Copy,
    Paste,
}

impl Icon {
    pub fn icon_name(self) -> &'static str {
        match self {
            Icon::Shift => "org.buntos.KeyShift-symbolic",
            Icon::ShiftOn => "org.buntos.KeyShiftOn-symbolic",
            Icon::CapsLock => "org.buntos.KeyCapsLock-symbolic",
            Icon::Delete => "org.buntos.KeyDelete-symbolic",
            Icon::Return => "org.buntos.KeyReturn-symbolic",
            Icon::Globe => "org.buntos.KeyGlobe-symbolic",
            Icon::Hide => "org.buntos.KeyboardHide-symbolic",
            Icon::Cut => "org.buntos.KeyCut-symbolic",
            Icon::Copy => "org.buntos.KeyCopy-symbolic",
            Icon::Paste => "org.buntos.KeyPaste-symbolic",
        }
    }

    /// 아이콘을 찾지 못할 때 보이는 글자
    pub fn fallback(self) -> &'static str {
        match self {
            Icon::Shift => "⇧",
            Icon::ShiftOn => "⬆",
            Icon::CapsLock => "⇪",
            Icon::Delete => "⌫",
            Icon::Return => "⏎",
            Icon::Globe => "🌐",
            Icon::Hide => "⌨",
            Icon::Cut => "✂",
            Icon::Copy => "⧉",
            Icon::Paste => "📋",
        }
    }
}

/// 키의 얼굴: 글자나 그림
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// 보이는 글자와, 그 위에 작게 보이는 Shift 글자(",!" 키의 "!")
    Text(String, Option<char>),
    Icon(Icon),
    /// 스페이스 막대 (iPadOS처럼 글자가 없다)
    Blank,
}

/// 키 하나
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub action: Action,
    pub face: Face,
    /// 기능 키의 접근성 이름. None이면 보이는 글자가 이름이다
    pub name: Option<Name>,
    /// 기능 키(어두운 바탕)인지
    pub function: bool,
    /// 켜진 기능 키(Shift)는 글자 키처럼 밝다
    pub on: bool,
    /// 칸 수 (1/4 키 단위)
    pub width: u8,
}

/// 줄의 한 자리: 키나 빈 칸(둘째 줄의 들여쓰기)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    Key(Key),
    Gap(u8),
}

impl Slot {
    pub fn width(&self) -> u8 {
        match self {
            Slot::Key(key) => key.width,
            Slot::Gap(width) => *width,
        }
    }
}

/// 두벌식(KS X 5002): 라틴 글자 자리와 자모. Shift로 바뀌는 자모(ㅃ ㅉ ㄸ ㄲ ㅆ ㅒ ㅖ)는 대문자 자리에 있다.
/// fcitx5-hangul(libhangul)의 두벌식과 같다
const DUBEOLSIK: [(char, char); 33] = [
    ('q', 'ㅂ'),
    ('w', 'ㅈ'),
    ('e', 'ㄷ'),
    ('r', 'ㄱ'),
    ('t', 'ㅅ'),
    ('y', 'ㅛ'),
    ('u', 'ㅕ'),
    ('i', 'ㅑ'),
    ('o', 'ㅐ'),
    ('p', 'ㅔ'),
    ('a', 'ㅁ'),
    ('s', 'ㄴ'),
    ('d', 'ㅇ'),
    ('f', 'ㄹ'),
    ('g', 'ㅎ'),
    ('h', 'ㅗ'),
    ('j', 'ㅓ'),
    ('k', 'ㅏ'),
    ('l', 'ㅣ'),
    ('z', 'ㅋ'),
    ('x', 'ㅌ'),
    ('c', 'ㅊ'),
    ('v', 'ㅍ'),
    ('b', 'ㅠ'),
    ('n', 'ㅜ'),
    ('m', 'ㅡ'),
    ('Q', 'ㅃ'),
    ('W', 'ㅉ'),
    ('E', 'ㄸ'),
    ('R', 'ㄲ'),
    ('T', 'ㅆ'),
    ('O', 'ㅒ'),
    ('P', 'ㅖ'),
];

/// 그 라틴 글자 자리의 두벌식 자모
pub fn jamo(latin: char) -> Option<char> {
    DUBEOLSIK
        .iter()
        .find(|(key, _)| *key == latin)
        .map(|(_, jamo)| *jamo)
}

/// 그 글자 키와 Ctrl을 함께 누를 때의 라틴 소문자 (comp/src/osk.rs는 Ctrl+a~z만 받는다). ctrl은 xkb 자판에서만
/// 보이므로(fcitx.rs의 console_keys_of) 라틴 글자만 받는다. 그 밖은 None이다
pub fn latin_of(character: char) -> Option<char> {
    character
        .is_ascii_alphabetic()
        .then_some(character.to_ascii_lowercase())
}

/// 글자 쪽의 세 줄 (QWERTY 자리)
const LETTER_ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
/// 숫자 쪽(.?123)의 세 줄
const NUMBER_ROWS: [&str; 3] = ["1234567890", "@#$&*()'\"", "%-+=/;:,."];
/// 기호 쪽(#+=)의 세 줄. iPadOS 둘째 줄의 € £ ¥는 키 배열에 없어 빼고 `를 넣었다
const SYMBOL_ROWS: [&str; 3] = ["[]{}#%^*+=", "_\\|~<>`", ".,?!'\""];

/// 글자 키 하나. Shift를 누르면 대문자(한글은 바뀌는 자모만)를 보낸다
fn letter(script: Script, latin: char, shifted: bool) -> Key {
    let upper = latin.to_ascii_uppercase();
    let send = match script {
        Script::Latin if shifted => upper,
        Script::Hangul if shifted && jamo(upper).is_some() => upper,
        _ => latin,
    };
    let label = match script {
        Script::Latin => send,
        // 두벌식 표에 없는 자리는 없다 (LETTER_ROWS는 모두 표에 있다)
        Script::Hangul => jamo(send).unwrap_or(send),
    };
    char_key(send, label.to_string(), None, 4)
}

fn char_key(send: char, label: String, hint: Option<char>, width: u8) -> Key {
    Key {
        action: Action::Char(send),
        face: Face::Text(label, hint),
        name: None,
        function: false,
        on: false,
        width,
    }
}

fn symbols(text: &str, width: u8) -> impl Iterator<Item = Slot> + '_ {
    text.chars()
        .map(move |character| Slot::Key(char_key(character, character.to_string(), None, width)))
}

fn function(action: Action, face: Face, name: Name, width: u8) -> Slot {
    Slot::Key(Key {
        action,
        face,
        name: Some(name),
        function: true,
        on: false,
        width,
    })
}

fn turn(page: Page, label: &str, name: Name, width: u8) -> Slot {
    function(
        Action::Turn(page),
        Face::Text(label.into(), None),
        name,
        width,
    )
}

/// 맨 아래 줄: 지구본(입력 소스가 둘 이상일 때), 쪽 바꾸기, 스페이스, 쪽 바꾸기, 키보드 가리기
fn bottom_row(script: Script, page: Page, globe: bool) -> Vec<Slot> {
    let (to, label, name) = match page {
        Page::Letters => (Page::Numbers, ".?123", Name::Numbers),
        Page::Numbers | Page::Symbols => (
            Page::Letters,
            match script {
                Script::Hangul => "한글",
                Script::Latin => "ABC",
            },
            Name::Letters,
        ),
    };
    let mut row = Vec::new();
    // 지구본이 없으면 그 자리만큼 스페이스가 넓다
    let space = if globe {
        row.push(function(
            Action::NextSource,
            Face::Icon(Icon::Globe),
            Name::NextKeyboard,
            4,
        ));
        28
    } else {
        32
    };
    row.push(turn(to, label, name, 5));
    row.push(Slot::Key(Key {
        action: Action::Space,
        face: Face::Blank,
        name: Some(Name::Space),
        function: false,
        on: false,
        width: space,
    }));
    row.push(turn(to, label, name, 5));
    row.push(function(
        Action::Hide,
        Face::Icon(Icon::Hide),
        Name::Hide,
        4,
    ));
    row
}

fn delete() -> Slot {
    function(Action::Delete, Face::Icon(Icon::Delete), Name::Delete, 6)
}

fn enter() -> Slot {
    function(Action::Return, Face::Icon(Icon::Return), Name::Return, 8)
}

fn shift_key(shift: Shift) -> Slot {
    let (icon, name) = match shift {
        Shift::Off => (Icon::Shift, Name::Shift),
        Shift::Once => (Icon::ShiftOn, Name::Shift),
        Shift::Locked => (Icon::CapsLock, Name::CapsLock),
    };
    let Slot::Key(mut key) = function(Action::Shift, Face::Icon(icon), name, 5) else {
        unreachable!()
    };
    key.on = shift != Shift::Off;
    Slot::Key(key)
}

/// 단축 줄: 왼쪽 끝에 오려두기, 복사하기, 붙여넣기, `console`이면 오른쪽 끝에 콘솔 앱의 키(esc, tab, ctrl, 방향키).
/// 콘솔 키는 xkb 자판에서만 둔다: 조합하는 입력기에서는 오른쪽을 후보 자리로 비운다(fcitx.rs의 console_keys_of).
/// 내놓지 않는 단추와 나머지 자리는 빈 칸이다. 빈 칸은 눌러도 아무 일이 없다(키 줄과 다르다. view.rs). `ctrl`이면
/// ctrl 키가 켜져 밝다. `cheonjiin`이 있으면(한글일 때) 붙여넣기 옆에 떠 있는 천지인 자판을 켜고 끄는 「천지인」
/// 단추를 두고, 켜져 있으면(`Some(true)`) 밝다
pub fn bar(commands: Commands, console: bool, ctrl: bool, cheonjiin: Option<bool>) -> Vec<Slot> {
    let button = |offered, command, icon, name| {
        if offered {
            function(Action::Command(command), Face::Icon(icon), name, BAR_BUTTON)
        } else {
            Slot::Gap(BAR_BUTTON)
        }
    };
    let text = |action, label: &str, name| {
        function(action, Face::Text(label.into(), None), name, BAR_BUTTON)
    };
    let mut ctrl_key = text(Action::Ctrl, "ctrl", Name::Ctrl);
    if let Slot::Key(key) = &mut ctrl_key {
        key.on = ctrl;
    }
    let console = if console {
        vec![
            text(Action::Key(Special::Escape), "esc", Name::Escape),
            text(Action::Key(Special::Tab), "tab", Name::Tab),
            ctrl_key,
            text(Action::Key(Special::Left), "←", Name::Left),
            text(Action::Key(Special::Down), "↓", Name::Down),
            text(Action::Key(Special::Up), "↑", Name::Up),
            text(Action::Key(Special::Right), "→", Name::Right),
        ]
    } else {
        Vec::new()
    };
    let toggle = cheonjiin.map(|on| {
        let mut toggle = function(
            Action::Float,
            Face::Text("천지인".into(), None),
            Name::Cheonjiin,
            2 * BAR_BUTTON,
        );
        if let Slot::Key(key) = &mut toggle {
            key.on = on;
        }
        toggle
    });
    let used = (3 + console.len() as u8) * BAR_BUTTON + toggle.as_ref().map_or(0, Slot::width);
    let mut slots = vec![
        button(commands.cut, Command::Cut, Icon::Cut, Name::Cut),
        button(commands.copy, Command::Copy, Icon::Copy, Name::Copy),
        button(commands.paste, Command::Paste, Icon::Paste, Name::Paste),
    ];
    slots.extend(toggle);
    slots.push(Slot::Gap(COLUMNS - used));
    slots.extend(console);
    slots
}

/// 떠 있는 천지인 자판의 네 줄. 줄마다 12+12+12+10칸. 셋째 줄 끝은 입력 소스가 둘 이상이면 지구본(한/영), 아니면
/// 전체 키보드로 돌아가는 키다. 숫자 쪽(.?123)과 라틴 글자는 전체 키보드로 보이고, 그 단축 줄의 「천지인」으로 끈다.
/// `dots`는 들고 있는 홀로 선 ㆍ의 수다(1이면 ㆍ 키가 밝고, 2면 ‥으로 보인다)
pub fn cheonjiin_rows(dots: u8, globe: bool) -> [Vec<Slot>; 4] {
    use crate::cheonjiin::{CONSONANTS, Stroke};
    let stroke = |stroke, label: &str, on| {
        Slot::Key(Key {
            action: Action::Cheonjiin(stroke),
            face: Face::Text(label.into(), None),
            name: None,
            function: false,
            on,
            width: 12,
        })
    };
    let consonant = |index: u8| {
        stroke(
            Stroke::Consonant(index),
            CONSONANTS[usize::from(index)].0,
            false,
        )
    };
    let narrow = |slot: Slot| match slot {
        Slot::Key(mut key) => {
            key.width = 10;
            Slot::Key(key)
        }
        gap => gap,
    };
    let dot = match dots {
        0 => stroke(Stroke::Dot, "ㆍ", false),
        1 => stroke(Stroke::Dot, "ㆍ", true),
        _ => stroke(Stroke::Dot, "‥", true),
    };
    [
        vec![
            stroke(Stroke::I, "ㅣ", false),
            dot,
            stroke(Stroke::Eu, "ㅡ", false),
            narrow(delete()),
        ],
        vec![consonant(0), consonant(1), consonant(2), narrow(enter())],
        vec![
            consonant(3),
            consonant(4),
            consonant(5),
            if globe {
                function(
                    Action::NextSource,
                    Face::Icon(Icon::Globe),
                    Name::NextKeyboard,
                    10,
                )
            } else {
                function(
                    Action::Float,
                    Face::Text("⌨".into(), None),
                    Name::FullKeyboard,
                    10,
                )
            },
        ],
        vec![
            turn(Page::Numbers, ".?123", Name::Numbers, 12),
            consonant(6),
            Slot::Key(Key {
                action: Action::Space,
                face: Face::Blank,
                name: Some(Name::Space),
                function: false,
                on: false,
                width: 12,
            }),
            function(Action::Hide, Face::Icon(Icon::Hide), Name::Hide, 10),
        ],
    ]
}

/// 그 쪽의 네 줄. `globe`는 입력 소스를 바꾸는 지구본 키를 둘지(입력 소스가 둘 이상일 때)
pub fn rows(script: Script, page: Page, shift: Shift, globe: bool) -> [Vec<Slot>; 4] {
    let shifted = shift != Shift::Off;
    match page {
        Page::Letters => {
            let letters = |row: &str| {
                row.chars()
                    .map(|latin| Slot::Key(letter(script, latin, shifted)))
                    .collect::<Vec<_>>()
            };
            let mut first = letters(LETTER_ROWS[0]);
            first.push(delete());
            let mut second = vec![Slot::Gap(2)];
            second.extend(letters(LETTER_ROWS[1]));
            second.push(enter());
            let mut third = vec![shift_key(shift)];
            third.extend(letters(LETTER_ROWS[2]));
            // 쉼표·마침표 키는 Shift를 누르면 느낌표·물음표다. 누르지 않았을 때는 그 글자를 위에 작게 보인다
            for (plain, upper) in [(',', '!'), ('.', '?')] {
                third.push(Slot::Key(if shifted {
                    char_key(upper, upper.to_string(), None, 4)
                } else {
                    char_key(plain, plain.to_string(), Some(upper), 4)
                }));
            }
            third.push(shift_key(shift));
            [first, second, third, bottom_row(script, page, globe)]
        }
        Page::Numbers => {
            let mut first: Vec<Slot> = symbols(NUMBER_ROWS[0], 4).collect();
            first.push(delete());
            let mut second = vec![Slot::Gap(2)];
            second.extend(symbols(NUMBER_ROWS[1], 4));
            second.push(enter());
            let mut third = vec![turn(Page::Symbols, "#+=", Name::Symbols, 5)];
            third.extend(symbols(NUMBER_ROWS[2], 4));
            third.push(turn(Page::Symbols, "#+=", Name::Symbols, 5));
            [first, second, third, bottom_row(script, page, globe)]
        }
        Page::Symbols => {
            let mut first: Vec<Slot> = symbols(SYMBOL_ROWS[0], 4).collect();
            first.push(delete());
            let mut second = vec![Slot::Gap(3)];
            second.extend(symbols(SYMBOL_ROWS[1], 5));
            second.push(enter());
            let mut third = vec![turn(Page::Numbers, "123", Name::Numbers, 5)];
            third.extend(symbols(SYMBOL_ROWS[2], 6));
            third.push(turn(Page::Numbers, "123", Name::Numbers, 5));
            [first, second, third, bottom_row(script, page, globe)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 줄의 글자 키가 보내는 것
    fn sent(row: &[Slot]) -> String {
        row.iter()
            .filter_map(|slot| match slot {
                Slot::Key(Key {
                    action: Action::Char(character),
                    ..
                }) => Some(*character),
                _ => None,
            })
            .collect()
    }

    /// 줄의 글자 키에 보이는 것
    fn labels(row: &[Slot]) -> String {
        row.iter()
            .filter_map(|slot| match slot {
                Slot::Key(Key {
                    action: Action::Char(_),
                    face: Face::Text(label, _),
                    ..
                }) => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    /// us 배열에서 그 글자를 내는 evdev 키 코드와 Shift (linux/input-event-codes.h). 컴포지터가 같은 표를
    /// xkb 키 배열로 찾는다(comp/src/osk.rs의 시험)
    fn us_key(character: char) -> (u32, bool) {
        let rows: [(&str, &str, u32); 4] = [
            ("1234567890-=", "!@#$%^&*()_+", 2),
            ("qwertyuiop[]", "QWERTYUIOP{}", 16),
            ("asdfghjkl;'`", "ASDFGHJKL:\"~", 30),
            ("\\zxcvbnm,./", "|ZXCVBNM<>?", 43),
        ];
        if character == ' ' {
            return (57, false);
        }
        for (plain, shifted, first) in rows {
            if let Some(index) = plain.chars().position(|c| c == character) {
                return (first + index as u32, false);
            }
            if let Some(index) = shifted.chars().position(|c| c == character) {
                return (first + index as u32, true);
            }
        }
        panic!("{character:?} is not on the us layout");
    }

    #[test]
    fn every_row_fills_the_keyboard_width() {
        for script in [Script::Hangul, Script::Latin] {
            for page in [Page::Letters, Page::Numbers, Page::Symbols] {
                for shift in [Shift::Off, Shift::Once, Shift::Locked] {
                    for globe in [true, false] {
                        for (index, row) in rows(script, page, shift, globe).iter().enumerate() {
                            let width: u32 = row.iter().map(|slot| u32::from(slot.width())).sum();
                            assert_eq!(
                                width,
                                u32::from(COLUMNS),
                                "{script:?} {page:?} {shift:?} globe={globe} row {index}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// 단축 줄의 명령 단추가 앞에서부터 차례로 놓인 자리 (칸 수) 와 하는 일
    fn bar_buttons(commands: Commands) -> Vec<(u8, Action)> {
        let mut column = 0;
        let mut buttons = Vec::new();
        for slot in bar(commands, true, false, None) {
            if let Slot::Key(key) = &slot
                && matches!(key.action, Action::Command(_))
            {
                buttons.push((column, key.action));
            }
            column += slot.width();
        }
        buttons
    }

    #[test]
    fn the_bar_fills_the_keyboard_width_and_keeps_paste_in_place() {
        let cut = Action::Command(Command::Cut);
        let copy = Action::Command(Command::Copy);
        let paste = Action::Command(Command::Paste);
        let all = Commands::default();
        assert_eq!(
            bar_buttons(all),
            [(0, cut), (BAR_BUTTON, copy), (2 * BAR_BUTTON, paste)]
        );
        // 암호 칸: 붙여넣기만, 자리는 그대로다
        let password = Commands {
            cut: false,
            copy: false,
            paste: true,
        };
        assert_eq!(bar_buttons(password), [(2 * BAR_BUTTON, paste)]);
        // 터미널: 오려두기가 없다
        let terminal = Commands { cut: false, ..all };
        assert_eq!(
            bar_buttons(terminal),
            [(BAR_BUTTON, copy), (2 * BAR_BUTTON, paste)]
        );
        for commands in [all, password, terminal] {
            for console in [true, false] {
                for cheonjiin in [None, Some(false), Some(true)] {
                    let width: u32 = bar(commands, console, false, cheonjiin)
                        .iter()
                        .map(|slot| u32::from(slot.width()))
                        .sum();
                    assert_eq!(width, u32::from(COLUMNS));
                }
            }
        }
        // 그림(명령)이나 글자(콘솔 키)와 접근성 이름이 있다
        for slot in bar(all, true, false, None) {
            if let Slot::Key(key) = slot {
                assert!(key.name.is_some(), "{key:?}");
                if matches!(key.action, Action::Command(_)) {
                    assert!(matches!(key.face, Face::Icon(_)), "{key:?}");
                } else {
                    assert!(matches!(key.face, Face::Text(..)), "{key:?}");
                }
            }
        }
    }

    #[test]
    fn the_console_keys_sit_at_the_right_end_of_the_bar() {
        let mut column = 0;
        let mut console = Vec::new();
        for slot in bar(Commands::default(), true, false, None) {
            column += slot.width();
            if let Slot::Key(key) = &slot
                && !matches!(key.action, Action::Command(_))
            {
                console.push((column, key.action));
            }
        }
        let special = |special| Action::Key(special);
        assert_eq!(
            console,
            [
                (COLUMNS - 6 * BAR_BUTTON, special(Special::Escape)),
                (COLUMNS - 5 * BAR_BUTTON, special(Special::Tab)),
                (COLUMNS - 4 * BAR_BUTTON, Action::Ctrl),
                (COLUMNS - 3 * BAR_BUTTON, special(Special::Left)),
                (COLUMNS - 2 * BAR_BUTTON, special(Special::Down)),
                (COLUMNS - BAR_BUTTON, special(Special::Up)),
                (COLUMNS, special(Special::Right)),
            ]
        );
        // 켜진 ctrl은 밝다
        let ctrl_on = |ctrl| {
            bar(Commands::default(), true, ctrl, None)
                .iter()
                .any(|slot| matches!(slot, Slot::Key(key) if key.action == Action::Ctrl && key.on))
        };
        assert!(ctrl_on(true));
        assert!(!ctrl_on(false));
        // 조합하는 입력기에서는 오른쪽이 빈다: 명령 단추 셋 뒤는 모두 빈 칸
        let keys: Vec<Action> = bar(Commands::default(), false, false, None)
            .iter()
            .filter_map(|slot| match slot {
                Slot::Key(key) => Some(key.action),
                Slot::Gap(_) => None,
            })
            .collect();
        assert!(
            keys.iter()
                .all(|action| matches!(action, Action::Command(_))),
            "{keys:?}"
        );
    }

    #[test]
    fn ctrl_takes_only_latin_letters() {
        assert_eq!(latin_of('c'), Some('c'));
        assert_eq!(latin_of('C'), Some('c'));
        assert_eq!(latin_of('ㅊ'), None);
        assert_eq!(latin_of('1'), None);
        assert_eq!(latin_of('!'), None);
    }

    #[test]
    fn dubeolsik_keys_send_the_latin_key_of_each_jamo() {
        let [first, second, third, _] = rows(Script::Hangul, Page::Letters, Shift::Off, true);
        assert_eq!(labels(&first), "ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔ");
        assert_eq!(sent(&first), "qwertyuiop");
        assert_eq!(labels(&second), "ㅁㄴㅇㄹㅎㅗㅓㅏㅣ");
        assert_eq!(sent(&second), "asdfghjkl");
        assert_eq!(labels(&third), "ㅋㅌㅊㅍㅠㅜㅡ,.");
        assert_eq!(sent(&third), "zxcvbnm,.");
        // Shift: 바뀌는 자모만 대문자로 보낸다
        let [first, second, third, _] = rows(Script::Hangul, Page::Letters, Shift::Once, true);
        assert_eq!(labels(&first), "ㅃㅉㄸㄲㅆㅛㅕㅑㅒㅖ");
        assert_eq!(sent(&first), "QWERTyuiOP");
        assert_eq!(sent(&second), "asdfghjkl");
        assert_eq!(labels(&third), "ㅋㅌㅊㅍㅠㅜㅡ!?");
        assert_eq!(sent(&third), "zxcvbnm!?");
    }

    #[test]
    fn qwerty_keys_send_what_they_show() {
        let [first, second, third, _] = rows(Script::Latin, Page::Letters, Shift::Off, false);
        assert_eq!(sent(&first), "qwertyuiop");
        assert_eq!(sent(&second), "asdfghjkl");
        assert_eq!(sent(&third), "zxcvbnm,.");
        let [first, _, third, _] = rows(Script::Latin, Page::Letters, Shift::Locked, false);
        assert_eq!(labels(&first), "QWERTYUIOP");
        assert_eq!(sent(&first), "QWERTYUIOP");
        assert_eq!(sent(&third), "ZXCVBNM!?");
    }

    /// 모든 쪽의 글자 키가 us 배열의 맞는 키(키 코드와 Shift)를 낸다. 한글 자모는 두벌식 자리의 키다
    #[test]
    fn every_key_is_on_the_us_layout() {
        // 두벌식 자모 → 키 코드: ㅂ은 Q 키(16), ㅃ은 Shift+Q, ㅁ은 A 키(30), ㅡ는 M 키(50)
        let key_of = |jamo_char: char| {
            DUBEOLSIK
                .iter()
                .find(|(_, jamo)| *jamo == jamo_char)
                .map(|(latin, _)| us_key(*latin))
                .unwrap()
        };
        assert_eq!(key_of('ㅂ'), (16, false));
        assert_eq!(key_of('ㅃ'), (16, true));
        assert_eq!(key_of('ㅔ'), (25, false));
        assert_eq!(key_of('ㅖ'), (25, true));
        assert_eq!(key_of('ㅁ'), (30, false));
        assert_eq!(key_of('ㅣ'), (38, false));
        assert_eq!(key_of('ㅋ'), (44, false));
        assert_eq!(key_of('ㅡ'), (50, false));
        let mut seen = std::collections::BTreeSet::new();
        for script in [Script::Hangul, Script::Latin] {
            for page in [Page::Letters, Page::Numbers, Page::Symbols] {
                for shift in [Shift::Off, Shift::Once] {
                    for row in rows(script, page, shift, true) {
                        for character in sent(&row).chars() {
                            us_key(character);
                            seen.insert(character);
                        }
                    }
                }
            }
        }
        // 인쇄할 수 있는 ASCII 글자는 모두 어느 쪽에든 있다 (스페이스는 막대)
        let missing: String = ('!'..='~').filter(|c| !seen.contains(c)).collect();
        assert_eq!(missing, "");
    }

    #[test]
    fn number_and_symbol_pages_follow_ipados() {
        let [first, second, third, bottom] = rows(Script::Hangul, Page::Numbers, Shift::Off, true);
        assert_eq!(sent(&first), "1234567890");
        assert_eq!(sent(&second), "@#$&*()'\"");
        assert_eq!(sent(&third), "%-+=/;:,.");
        // 숫자 쪽의 셋째 줄 양 끝은 #+=, 맨 아래 줄의 쪽 바꾸기는 글자 쪽(한글)이다
        assert!(matches!(&third[0], Slot::Key(key) if key.action == Action::Turn(Page::Symbols)));
        assert!(bottom.iter().any(|slot| matches!(slot,
            Slot::Key(Key { action: Action::Turn(Page::Letters), face: Face::Text(label, _), .. })
                if label == "한글")));
        let [first, second, third, bottom] = rows(Script::Latin, Page::Symbols, Shift::Off, true);
        assert_eq!(sent(&first), "[]{}#%^*+=");
        assert_eq!(sent(&second), "_\\|~<>`");
        assert_eq!(sent(&third), ".,?!'\"");
        assert!(bottom.iter().any(|slot| matches!(slot,
            Slot::Key(Key { action: Action::Turn(Page::Letters), face: Face::Text(label, _), .. })
                if label == "ABC")));
    }

    #[test]
    fn function_keys_have_names_and_the_globe_is_optional() {
        for page in [Page::Letters, Page::Numbers, Page::Symbols] {
            for row in rows(Script::Hangul, page, Shift::Off, true) {
                for slot in row {
                    if let Slot::Key(key) = slot
                        && !matches!(key.action, Action::Char(_))
                    {
                        assert!(key.name.is_some(), "{key:?}");
                    }
                }
            }
        }
        let has_globe = |globe| {
            rows(Script::Latin, Page::Letters, Shift::Off, globe)[3]
                .iter()
                .any(|slot| matches!(slot, Slot::Key(key) if key.action == Action::NextSource))
        };
        assert!(has_globe(true));
        assert!(!has_globe(false));
        // Caps Lock은 이름과 그림이 따로다
        let [_, _, third, _] = rows(Script::Latin, Page::Letters, Shift::Locked, false);
        assert!(matches!(&third[0], Slot::Key(key)
            if key.name == Some(Name::CapsLock) && key.face == Face::Icon(Icon::CapsLock) && key.on));
    }

    #[test]
    fn the_cheonjiin_rows_fill_every_column() {
        for (dots, globe) in [(0, false), (1, true), (2, false)] {
            for row in cheonjiin_rows(dots, globe) {
                let width: u32 = row.iter().map(|slot| u32::from(slot.width())).sum();
                assert_eq!(width, u32::from(COLUMNS));
            }
        }
        // 셋째 줄 끝: 입력 소스가 둘 이상이면 지구본(한/영), 아니면 전체 키보드로 돌아가는 키
        let end = |globe| match cheonjiin_rows(0, globe)[2].last() {
            Some(Slot::Key(key)) => key.action,
            other => panic!("{other:?}"),
        };
        assert_eq!(end(true), Action::NextSource);
        assert_eq!(end(false), Action::Float);
    }

    #[test]
    fn the_cheonjiin_button_sits_next_to_paste_only_for_hangul() {
        let toggle = |cheonjiin| {
            let mut column = 0;
            let mut found = None;
            let slots = bar(Commands::default(), false, false, cheonjiin);
            let width: u32 = slots.iter().map(|slot| u32::from(slot.width())).sum();
            assert_eq!(width, u32::from(COLUMNS));
            for slot in slots {
                if let Slot::Key(key) = &slot
                    && key.action == Action::Float
                {
                    found = Some((column, key.on));
                }
                column += slot.width();
            }
            found
        };
        assert_eq!(toggle(None), None);
        assert_eq!(toggle(Some(false)), Some((3 * BAR_BUTTON, false)));
        assert_eq!(toggle(Some(true)), Some((3 * BAR_BUTTON, true)));
    }
}
