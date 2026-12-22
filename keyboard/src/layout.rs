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
//! - 병음(간체 중국어)은 QWERTY로 치고 키가 보내는 것도 라틴 글자 그대로다. 구두점은 입력기(fcitx5의 구두점 모듈)가
//!   전각으로 바꾸므로, 구두점 키의 얼굴에는 바뀐 뒤의 글자(，。：…)를 보인다(iPadOS의 간체 키보드와 같다).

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
    /// 병음(fcitx5-chinese-addons의 pinyin, shuangpin). 키는 QWERTY이고, 구두점 키의 얼굴과 글자 쪽으로 가는 키의
    /// 이름("拼音")만 다르다
    Pinyin,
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
    /// 단축 줄의 콘솔 키 (Esc, Tab, 방향키)
    Key(Special),
    /// 다음 글자 하나에 Ctrl을 건다
    Ctrl,
    /// 후보 줄을 글자판 자리에 펼치거나 접는다
    Expand,
}

/// 단축 줄의 키: 콘솔 키(터미널 같은 콘솔 앱에서 쓴다)와 한자 키
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Escape,
    Tab,
    Left,
    Down,
    Up,
    Right,
    /// 한자 키(Hangul_Hanja). 한글 입력기(fcitx5-hangul)가 쓰던 글이나 고른 글의 한자 후보를 연다. 화면 키보드에는
    /// 한자 키도 F9도 없어 한자 후보를 열 길이 없었다
    Hanja,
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
            Special::Hanja => "Hangul_Hanja",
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
    MoreCandidates,
    FewerCandidates,
    Hanja,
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
            Name::MoreCandidates => "keyboard-more-candidates",
            Name::FewerCandidates => "keyboard-fewer-candidates",
            Name::Hanja => "keyboard-hanja",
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
    Expand,
    Collapse,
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
            Icon::Expand => "org.buntos.KeyExpand-symbolic",
            Icon::Collapse => "org.buntos.KeyCollapse-symbolic",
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
            Icon::Expand => "⌄",
            Icon::Collapse => "⌃",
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

/// 줄의 한 자리: 키, 빈 칸(둘째 줄의 들여쓰기), 단축 줄의 후보 자리
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    Key(Key),
    Gap(u8),
    Candidates(u8),
}

impl Slot {
    pub fn width(&self) -> u8 {
        match self {
            Slot::Key(key) => key.width,
            Slot::Gap(width) | Slot::Candidates(width) => *width,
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

/// 병음일 때 구두점이 바뀌는 글자: fcitx5-chinese-addons의 간체 구두점 표(modules/punctuation/punc.mb.zh_CN)에서
/// 키마다 맨 앞의 것이다(구두점 모듈이 그것을 쓴다). 따옴표는 여는 것과 닫는 것을 번갈아 내므로 둘을 함께 보인다.
/// 표에 없거나 그대로인 글자(# $ % { } ` 등)는 그 글자 그대로다
const PINYIN_PUNCTUATION: [(char, &str); 18] = [
    ('.', "。"),
    (',', "，"),
    ('?', "？"),
    ('!', "！"),
    ('"', "“”"),
    (':', "："),
    (';', "；"),
    ('\'', "‘’"),
    ('<', "《"),
    ('>', "》"),
    ('\\', "、"),
    ('^', "……"),
    ('_', "——"),
    ('(', "（"),
    (')', "）"),
    ('[', "【"),
    (']', "】"),
    ('~', "～"),
];

/// 키에 보일 글자: 병음이면 입력기가 바꿔 낼 전각 구두점, 아니면 보내는 글자 그대로
pub fn shown(script: Script, sent: char) -> String {
    match script {
        Script::Pinyin => PINYIN_PUNCTUATION
            .iter()
            .find(|(key, _)| *key == sent)
            .map_or_else(|| sent.to_string(), |(_, shown)| (*shown).to_owned()),
        Script::Hangul | Script::Latin => sent.to_string(),
    }
}

/// 글자 키 하나. Shift를 누르면 대문자(한글은 바뀌는 자모만)를 보낸다
fn letter(script: Script, latin: char, shifted: bool) -> Key {
    let upper = latin.to_ascii_uppercase();
    let send = match script {
        Script::Latin | Script::Pinyin if shifted => upper,
        Script::Hangul if shifted && jamo(upper).is_some() => upper,
        _ => latin,
    };
    let label = match script {
        Script::Latin | Script::Pinyin => send,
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

fn symbols(script: Script, text: &str, width: u8) -> impl Iterator<Item = Slot> + '_ {
    text.chars()
        .map(move |character| Slot::Key(char_key(character, shown(script, character), None, width)))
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
                Script::Pinyin => "拼音",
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

/// 단축 줄의 후보 자리
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strip {
    /// 후보가 없다. 빈 칸이다
    #[default]
    Empty,
    /// 후보가 한 줄로 있다
    Row,
    /// 글자판 자리에도 펼쳤다
    Expanded,
}

/// 단축 줄: 왼쪽 끝에 오려두기, 복사하기, 붙여넣기, `hanja`면 그 옆에 한자 키(한글 입력 소스일 때), `console`이면 오른쪽
/// 끝에 콘솔 앱의 키(esc, tab, ctrl, 방향키). 한자 키는 콘솔 키와 같은 글자 단추이고 이름("한자")은 쪽 바꾸기 키의
/// "한글"처럼 어느 언어에서나 같다. 콘솔 키는 xkb 자판에서만 둔다: 조합하는 입력기에서는 오른쪽을 후보 자리로 비운다
/// (fcitx.rs의 console_keys_of). 내놓지 않는 단추와 나머지 자리는 빈 칸이다. 빈 칸은 눌러도 아무 일이 없다(키 줄과
/// 다르다. view.rs). `ctrl`이면 ctrl 키가 켜져 밝다. 후보가 있으면(`strip`) 그 빈 칸에 후보와 펼치는 단추를 둔다. 단추들은
/// 움직이지 않는다
pub fn bar(commands: Commands, hanja: bool, console: bool, ctrl: bool, strip: Strip) -> Vec<Slot> {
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
    let mut slots = vec![
        button(commands.cut, Command::Cut, Icon::Cut, Name::Cut),
        button(commands.copy, Command::Copy, Icon::Copy, Name::Copy),
        button(commands.paste, Command::Paste, Icon::Paste, Name::Paste),
    ];
    if hanja {
        slots.push(text(Action::Key(Special::Hanja), "한자", Name::Hanja));
    }
    let room = COLUMNS - (slots.len() + console.len()) as u8 * BAR_BUTTON;
    let expand = |icon, name| function(Action::Expand, Face::Icon(icon), name, BAR_BUTTON);
    match strip {
        Strip::Empty => slots.push(Slot::Gap(room)),
        Strip::Row => slots.extend([
            Slot::Candidates(room - BAR_BUTTON),
            expand(Icon::Expand, Name::MoreCandidates),
        ]),
        Strip::Expanded => slots.extend([
            Slot::Candidates(room - BAR_BUTTON),
            expand(Icon::Collapse, Name::FewerCandidates),
        ]),
    }
    slots.extend(console);
    slots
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
            // 쉼표·마침표 키는 Shift를 누르면 느낌표·물음표다. 누르지 않았을 때는 그 글자를 위에 작게 보인다.
            // 병음이면 전각(，。！？)으로 보인다
            for (plain, upper) in [(',', '!'), ('.', '?')] {
                third.push(Slot::Key(if shifted {
                    char_key(upper, shown(script, upper), None, 4)
                } else {
                    char_key(
                        plain,
                        shown(script, plain),
                        shown(script, upper).chars().next(),
                        4,
                    )
                }));
            }
            third.push(shift_key(shift));
            [first, second, third, bottom_row(script, page, globe)]
        }
        Page::Numbers => {
            let mut first: Vec<Slot> = symbols(script, NUMBER_ROWS[0], 4).collect();
            first.push(delete());
            let mut second = vec![Slot::Gap(2)];
            second.extend(symbols(script, NUMBER_ROWS[1], 4));
            second.push(enter());
            let mut third = vec![turn(Page::Symbols, "#+=", Name::Symbols, 5)];
            third.extend(symbols(script, NUMBER_ROWS[2], 4));
            third.push(turn(Page::Symbols, "#+=", Name::Symbols, 5));
            [first, second, third, bottom_row(script, page, globe)]
        }
        Page::Symbols => {
            let mut first: Vec<Slot> = symbols(script, SYMBOL_ROWS[0], 4).collect();
            first.push(delete());
            let mut second = vec![Slot::Gap(3)];
            second.extend(symbols(script, SYMBOL_ROWS[1], 5));
            second.push(enter());
            let mut third = vec![turn(Page::Numbers, "123", Name::Numbers, 5)];
            third.extend(symbols(script, SYMBOL_ROWS[2], 6));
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
        for script in [Script::Hangul, Script::Latin, Script::Pinyin] {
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
        for slot in bar(commands, false, true, false, Strip::Empty) {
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
                let width: u32 = bar(commands, false, console, false, Strip::Empty)
                    .iter()
                    .map(|slot| u32::from(slot.width()))
                    .sum();
                assert_eq!(width, u32::from(COLUMNS));
            }
        }
        // 그림(명령)이나 글자(콘솔 키)와 접근성 이름이 있다
        for slot in bar(all, false, true, false, Strip::Empty) {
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

    /// 후보는 붙여넣기(한글이면 한자 키)와 오른쪽 끝 사이에 들고, 단추와 콘솔 키는 움직이지 않는다
    #[test]
    fn candidates_use_only_the_empty_part_of_the_bar() {
        let columns = |slots: &[Slot]| {
            let mut column = 0;
            slots
                .iter()
                .map(|slot| {
                    column += slot.width();
                    (column - slot.width(), slot.clone())
                })
                .collect::<Vec<_>>()
        };
        let is_candidate_part =
            |slot: &Slot| !matches!(slot, Slot::Key(key) if key.action != Action::Expand);
        for (hanja, console) in [(false, false), (false, true), (true, false)] {
            let bar = |strip| columns(&bar(Commands::default(), hanja, console, false, strip));
            let mut empty = bar(Strip::Empty);
            empty.retain(|(_, slot)| !is_candidate_part(slot));
            for (strip, icon) in [
                (Strip::Row, Icon::Expand),
                (Strip::Expanded, Icon::Collapse),
            ] {
                let mut slots = bar(strip);
                let width: u8 = slots.iter().map(|(_, slot)| slot.width()).sum();
                assert_eq!(width, COLUMNS);
                let right = if console { 7 * BAR_BUTTON } else { 0 };
                let buttons = 3 + usize::from(hanja);
                let left = buttons as u8 * BAR_BUTTON;
                let room = COLUMNS - left - right;
                assert_eq!(slots[buttons], (left, Slot::Candidates(room - BAR_BUTTON)));
                let (at, Slot::Key(key)) = &slots[buttons + 1] else {
                    panic!("no expand button: {slots:?}");
                };
                assert_eq!(
                    (*at, key.action),
                    (COLUMNS - right - BAR_BUTTON, Action::Expand)
                );
                assert_eq!(key.face, Face::Icon(icon));
                slots.retain(|(_, slot)| !is_candidate_part(slot));
                assert_eq!(slots, empty);
            }
        }
    }

    #[test]
    fn the_console_keys_sit_at_the_right_end_of_the_bar() {
        let mut column = 0;
        let mut console = Vec::new();
        for slot in bar(Commands::default(), false, true, false, Strip::Empty) {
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
            bar(Commands::default(), false, true, ctrl, Strip::Empty)
                .iter()
                .any(|slot| matches!(slot, Slot::Key(key) if key.action == Action::Ctrl && key.on))
        };
        assert!(ctrl_on(true));
        assert!(!ctrl_on(false));
        // 조합하는 입력기에서는 오른쪽이 빈다: 명령 단추 셋 뒤는 모두 빈 칸
        let keys: Vec<Action> = bar(Commands::default(), false, false, false, Strip::Empty)
            .iter()
            .filter_map(|slot| match slot {
                Slot::Key(key) => Some(key.action),
                Slot::Gap(_) | Slot::Candidates(_) => None,
            })
            .collect();
        assert!(
            keys.iter()
                .all(|action| matches!(action, Action::Command(_))),
            "{keys:?}"
        );
    }

    #[test]
    fn the_hanja_key_sits_right_after_paste() {
        let mut column = 0;
        let mut found = None;
        for slot in bar(Commands::default(), true, false, false, Strip::Empty) {
            if let Slot::Key(key) = &slot
                && key.action == Action::Key(Special::Hanja)
            {
                found = Some((column, key.clone()));
            }
            column += slot.width();
        }
        let (at, key) = found.expect("a hanja key");
        assert_eq!(at, 3 * BAR_BUTTON);
        // 콘솔 키(esc, tab)와 같은 글자 단추이고, 이름은 언어와 상관없이 "한자"다
        assert_eq!(key.face, Face::Text("한자".into(), None));
        assert_eq!(key.name, Some(Name::Hanja));
        assert_eq!(key.width, BAR_BUTTON);
        assert_eq!(Special::Hanja.key_name(), "Hangul_Hanja");
        for console in [true, false] {
            let width: u32 = bar(Commands::default(), true, console, false, Strip::Empty)
                .iter()
                .map(|slot| u32::from(slot.width()))
                .sum();
            assert_eq!(width, u32::from(COLUMNS));
        }
        // 한글이 아니면 없다
        assert!(!bar(Commands::default(), false, false, false, Strip::Empty).iter().any(
            |slot| matches!(slot, Slot::Key(key) if key.action == Action::Key(Special::Hanja))
        ));
    }

    /// 병음은 QWERTY와 같은 글자를 보내고, 구두점 키에는 입력기가 바꿔 낼 전각 글자를 보인다
    #[test]
    fn pinyin_types_like_qwerty_and_shows_chinese_punctuation() {
        for page in [Page::Letters, Page::Numbers, Page::Symbols] {
            for shift in [Shift::Off, Shift::Once] {
                let latin = rows(Script::Latin, page, shift, true);
                let pinyin = rows(Script::Pinyin, page, shift, true);
                for (latin, pinyin) in latin.iter().zip(&pinyin) {
                    assert_eq!(sent(latin), sent(pinyin), "{page:?} {shift:?}");
                }
            }
        }
        let [first, _, third, bottom] = rows(Script::Pinyin, Page::Letters, Shift::Off, true);
        assert_eq!(labels(&first), "qwertyuiop");
        assert_eq!(labels(&third), "zxcvbnm，。");
        let hints: Vec<Option<char>> = third
            .iter()
            .filter_map(|slot| match slot {
                Slot::Key(Key {
                    face: Face::Text(_, hint),
                    action: Action::Char(_),
                    ..
                }) => Some(*hint),
                _ => None,
            })
            .collect();
        assert_eq!(hints[7..], [Some('！'), Some('？')]);
        let [_, _, third, _] = rows(Script::Pinyin, Page::Letters, Shift::Once, true);
        assert_eq!(labels(&third), "ZXCVBNM！？");
        // 숫자 쪽으로 가는 키는 그대로, 글자 쪽으로 돌아오는 키는 "拼音"
        assert!(bottom.iter().any(|slot| matches!(slot,
            Slot::Key(Key { action: Action::Turn(Page::Numbers), face: Face::Text(label, _), .. })
                if label == ".?123")));
        let [_, second, third, bottom] = rows(Script::Pinyin, Page::Numbers, Shift::Off, true);
        assert_eq!(labels(&second), "@#$&*（）‘’“”");
        assert_eq!(labels(&third), "%-+=/；：，。");
        assert!(bottom.iter().any(|slot| matches!(slot,
            Slot::Key(Key { action: Action::Turn(Page::Letters), face: Face::Text(label, _), .. })
                if label == "拼音")));
        let [first, second, third, _] = rows(Script::Pinyin, Page::Symbols, Shift::Off, true);
        assert_eq!(labels(&first), "【】{}#%……*+=");
        assert_eq!(labels(&second), "——、|～《》`");
        assert_eq!(labels(&third), "。，？！‘’“”");
        // 한글과 영문의 구두점은 그대로다
        for script in [Script::Hangul, Script::Latin] {
            let [_, _, third, _] = rows(script, Page::Letters, Shift::Off, true);
            assert!(labels(&third).ends_with(",."), "{script:?}");
        }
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
        for script in [Script::Hangul, Script::Latin, Script::Pinyin] {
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
}
