// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 키보드의 상태: 글자 배열, 쪽, Shift (iPadOS 키보드의 규칙). GTK에 기대지 않는다.
//!
//! - Shift: 한 번 누르면 다음 글자 하나만 대문자(한글은 ㅃ ㅉ ㄸ ㄲ ㅆ ㅒ ㅖ)이고, 그 글자를 치면 풀린다. 두 번
//!   빨리([`DOUBLE_TAP`] 안에) 누르면 Caps Lock이고, 한 번 더 누르면 풀린다.
//! - 숫자·기호 쪽에서 스페이스를 치면 글자 쪽으로 돌아간다(iPadOS). 쪽을 바꾸면 한 번 누른 Shift는 풀린다.
//! - 키보드가 다시 뜨면 글자 쪽, Shift 끔으로 시작한다. 앞 글을 모르므로 문장 첫 글자의 자동 대문자는 없다.

use std::time::{Duration, Instant};

use crate::layout::{self, Action, Command, Page, Script, Shift, Slot, Special};

/// Shift를 이 안에 두 번 누르면 Caps Lock이다
pub const DOUBLE_TAP: Duration = Duration::from_millis(350);

/// 누른 키의 결과: 보낼 것과 배열이 바뀌었는지
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub output: Option<Output>,
    /// 보이는 키가 바뀌어 다시 그려야 한다
    pub redraw: bool,
}

/// 키보드가 보내는 것
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// 글자 하나 (스페이스 포함. 지금 키 배열의 글자)
    Char(char),
    Delete,
    Return,
    /// 단축 줄의 명령
    Command(Command),
    /// 단축 줄의 콘솔 키
    Key(Special),
    /// Ctrl과 함께 누른 라틴 소문자
    Ctrl(char),
    /// 천지인: 앞의 자모 `back`개를 지우고 `text`(두벌식 자리)를 보낸다 (cheonjiin.rs)
    Replace {
        back: u8,
        text: &'static str,
    },
}

impl Output {
    /// 컴포지터의 화면 키보드 프로토콜(bunt_osk_v1의 press)이 받는 이름 (comp/src/osk.rs의 parse_key, EditCommand::parse)
    pub fn key_name(self) -> String {
        match self {
            Output::Char(character) => character.to_string(),
            Output::Delete => "BackSpace".into(),
            Output::Return => "Return".into(),
            Output::Command(Command::Cut) => "Cut".into(),
            Output::Command(Command::Copy) => "Copy".into(),
            Output::Command(Command::Paste) => "Paste".into(),
            Output::Key(special) => special.key_name().into(),
            Output::Ctrl(latin) => format!("Ctrl+{latin}"),
            // 하나씩 보낸다 (expand)
            Output::Replace { text, .. } => text.into(),
        }
    }

    /// 하나씩 보낼 것으로 풀어 쓴다 (Replace는 지우기들과 글자들)
    pub fn expand(self) -> Vec<Output> {
        match self {
            Output::Replace { back, text } => {
                std::iter::repeat_n(Output::Delete, usize::from(back))
                    .chain(text.chars().map(Output::Char))
                    .collect()
            }
            output => vec![output],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    script: Script,
    page: Page,
    shift: Shift,
    /// Shift를 한 번 누른 때 (두 번 누르기를 알아본다)
    shift_tapped: Option<Instant>,
    /// 단축 줄의 ctrl을 눌러 두었다: 다음 글자 하나에 건다
    ctrl: bool,
    /// 한글이면 떠 있는 천지인 자판을 쓴다 (사람이 고른 것. 셸이 기억한다. 처음에는 꺼져 있다)
    cheonjiin: bool,
    composer: crate::cheonjiin::Composer,
}

impl Board {
    pub fn script(&self) -> Script {
        self.script
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn ctrl(&self) -> bool {
        self.ctrl
    }

    /// 단축 줄에서 ctrl이 사라진다(조합하는 입력기로 바뀌었다): 켜 둔 ctrl을 끈다. 바뀌었으면 true
    pub fn drop_ctrl(&mut self) -> bool {
        std::mem::replace(&mut self.ctrl, false)
    }

    pub fn shift(&self) -> Shift {
        self.shift
    }

    /// 사람이 천지인을 골랐다
    pub fn cheonjiin(&self) -> bool {
        self.cheonjiin
    }

    /// 천지인을 쓸지 정한다 (셸이 기억한 것). 바뀌었으면 true
    pub fn set_cheonjiin(&mut self, on: bool) -> bool {
        self.composer.forget();
        std::mem::replace(&mut self.cheonjiin, on) != on
    }

    /// 지금 떠 있는 천지인 자판이다: 천지인을 골랐고, 한글이고, 글자 쪽이다. 숫자·기호 쪽과 라틴 글자는 전체 키보드다
    pub fn floating(&self) -> bool {
        self.cheonjiin && self.script == Script::Hangul && self.page == Page::Letters
    }

    /// 들고 있던 천지인 획을 잊는다 (글 칸이 바뀌었다). 키에 보이던 것이 바뀌었으면 true
    pub fn forget_strokes(&mut self) -> bool {
        let had = self.composer.pending_dots() > 0;
        self.composer.forget();
        had
    }

    /// 지금 보일 네 줄
    pub fn rows(&self, globe: bool) -> [Vec<Slot>; 4] {
        if self.floating() {
            return layout::cheonjiin_rows(self.composer.pending_dots(), globe);
        }
        layout::rows(self.script, self.page, self.shift, globe)
    }

    /// 입력 소스가 바뀌었다. 바뀌었으면 true
    pub fn set_script(&mut self, script: Script) -> bool {
        self.composer.forget();
        std::mem::replace(&mut self.script, script) != script
    }

    /// 키보드가 다시 뜬다: 글자 쪽, Shift와 ctrl 끔
    pub fn reset(&mut self) -> bool {
        let changed = self.page != Page::Letters || self.shift != Shift::Off || self.ctrl;
        self.page = Page::Letters;
        self.shift = Shift::Off;
        self.shift_tapped = None;
        self.ctrl = false;
        let dots = self.forget_strokes();
        changed || dots
    }

    /// 키를 눌렀다. 지우기와 Shift는 누를 때, 나머지는 뗄 때 부른다(view.rs). 지구본과 키보드 가리기는 보낼 것이
    /// 없고 부른 쪽이 따로 한다
    pub fn press(&mut self, action: Action, now: Instant) -> Outcome {
        if let Action::Cheonjiin(stroke) = action {
            let before = self.composer.pending_dots();
            let edit = self.composer.press(stroke, now);
            return Outcome {
                output: edit.map(|edit| Output::Replace {
                    back: edit.back,
                    text: edit.text,
                }),
                redraw: before != self.composer.pending_dots(),
            };
        }
        // 다른 키는 천지인 획을 끊는다
        let dots = self.forget_strokes();
        let mut outcome = self.press_key(action, now);
        outcome.redraw |= dots;
        outcome
    }

    fn press_key(&mut self, action: Action, now: Instant) -> Outcome {
        match action {
            // ctrl을 건 글자는 그 라틴 소문자로 보낸다. Shift는 그대로 둔다. Ctrl을 걸 수 없는 글자(숫자, 기호)는
            // 보내지 않고 ctrl만 끈다
            Action::Char(character) if self.ctrl => {
                self.ctrl = false;
                Outcome {
                    output: layout::latin_of(character).map(Output::Ctrl),
                    redraw: true,
                }
            }
            Action::Cheonjiin(_) => unreachable!("handled in press"),
            Action::Float => {
                self.cheonjiin = !self.cheonjiin;
                if self.cheonjiin {
                    self.page = Page::Letters;
                }
                Outcome {
                    output: None,
                    redraw: true,
                }
            }
            Action::Char(character) => {
                let release = self.shift == Shift::Once;
                if release {
                    self.shift = Shift::Off;
                }
                Outcome {
                    output: Some(Output::Char(character)),
                    redraw: release,
                }
            }
            Action::Space => {
                let back = self.page != Page::Letters;
                if back {
                    self.page = Page::Letters;
                }
                Outcome {
                    output: Some(Output::Char(' ')),
                    redraw: back,
                }
            }
            Action::Delete => Outcome {
                output: Some(Output::Delete),
                redraw: false,
            },
            Action::Return => Outcome {
                output: Some(Output::Return),
                redraw: false,
            },
            // 글자를 친 것이 아니므로 한 번 누른 Shift와 쪽은 그대로다
            Action::Command(command) => Outcome {
                output: Some(Output::Command(command)),
                redraw: false,
            },
            // 콘솔 키도 글자가 아니므로 Shift, ctrl과 쪽은 그대로다
            Action::Key(special) => Outcome {
                output: Some(Output::Key(special)),
                redraw: false,
            },
            Action::Ctrl => {
                self.ctrl = !self.ctrl;
                Outcome {
                    output: None,
                    redraw: true,
                }
            }
            Action::Shift => {
                self.tap_shift(now);
                Outcome {
                    output: None,
                    redraw: true,
                }
            }
            Action::Turn(page) => {
                self.page = page;
                if self.shift == Shift::Once {
                    self.shift = Shift::Off;
                }
                Outcome {
                    output: None,
                    redraw: true,
                }
            }
            Action::NextSource | Action::Hide => Outcome {
                output: None,
                redraw: false,
            },
        }
    }

    fn tap_shift(&mut self, now: Instant) {
        let double = self
            .shift_tapped
            .is_some_and(|tapped| now.saturating_duration_since(tapped) < DOUBLE_TAP);
        (self.shift, self.shift_tapped) = match self.shift {
            Shift::Off => (Shift::Once, Some(now)),
            Shift::Once if double => (Shift::Locked, None),
            Shift::Once | Shift::Locked => (Shift::Off, None),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(board: &mut Board, action: Action, now: Instant) -> Option<Output> {
        board.press(action, now).output
    }

    #[test]
    fn one_shift_is_for_one_letter() {
        let now = Instant::now();
        let mut board = Board::default();
        board.press(Action::Shift, now);
        assert_eq!(board.shift(), Shift::Once);
        // 다음 글자 하나를 치면 풀리고 배열을 다시 그린다
        let outcome = board.press(Action::Char('Q'), now + Duration::from_secs(1));
        assert_eq!(outcome.output, Some(Output::Char('Q')));
        assert!(outcome.redraw);
        assert_eq!(board.shift(), Shift::Off);
        assert!(
            !board
                .press(Action::Char('q'), now + Duration::from_secs(2))
                .redraw
        );
    }

    #[test]
    fn two_quick_shifts_lock_the_capitals() {
        let now = Instant::now();
        let mut board = Board::default();
        board.press(Action::Shift, now);
        board.press(Action::Shift, now + Duration::from_millis(200));
        assert_eq!(board.shift(), Shift::Locked);
        // Caps Lock은 글자를 쳐도 남는다
        typed(&mut board, Action::Char('A'), now + Duration::from_secs(1));
        typed(&mut board, Action::Char('B'), now + Duration::from_secs(1));
        assert_eq!(board.shift(), Shift::Locked);
        // 한 번 더 누르면 풀린다. 그 뒤 빨리 누른 것은 다시 한 번 누른 것이다
        let later = now + Duration::from_secs(2);
        board.press(Action::Shift, later);
        assert_eq!(board.shift(), Shift::Off);
        board.press(Action::Shift, later + Duration::from_millis(100));
        assert_eq!(board.shift(), Shift::Once);
    }

    #[test]
    fn slow_shifts_toggle() {
        let now = Instant::now();
        let mut board = Board::default();
        board.press(Action::Shift, now);
        board.press(Action::Shift, now + DOUBLE_TAP);
        assert_eq!(board.shift(), Shift::Off);
    }

    #[test]
    fn space_on_the_number_page_goes_back_to_letters() {
        let now = Instant::now();
        let mut board = Board::default();
        board.press(Action::Turn(Page::Numbers), now);
        assert_eq!(board.page(), Page::Numbers);
        typed(&mut board, Action::Char('1'), now);
        assert_eq!(board.page(), Page::Numbers);
        let outcome = board.press(Action::Space, now);
        assert_eq!(outcome.output, Some(Output::Char(' ')));
        assert!(outcome.redraw);
        assert_eq!(board.page(), Page::Letters);
        // 글자 쪽의 스페이스는 다시 그리지 않는다
        assert!(!board.press(Action::Space, now).redraw);
    }

    #[test]
    fn turning_the_page_drops_a_single_shift_but_keeps_caps_lock() {
        let now = Instant::now();
        let mut board = Board::default();
        board.press(Action::Shift, now);
        board.press(Action::Turn(Page::Numbers), now);
        assert_eq!(board.shift(), Shift::Off);
        board.press(Action::Turn(Page::Letters), now);
        board.press(Action::Shift, now);
        board.press(Action::Shift, now);
        board.press(Action::Turn(Page::Symbols), now);
        assert_eq!(board.shift(), Shift::Locked);
        // 다시 뜨면 글자 쪽, Shift 끔
        assert!(board.reset());
        assert_eq!((board.page(), board.shift()), (Page::Letters, Shift::Off));
        assert!(!board.reset());
    }

    /// 단축 줄의 명령은 글자를 친 것이 아니다: 한 번 누른 Shift와 쪽이 그대로이고 배열을 다시 그리지 않는다
    #[test]
    fn commands_leave_the_shift_and_the_page_alone() {
        let now = Instant::now();
        let mut board = Board::default();
        board.press(Action::Turn(Page::Numbers), now);
        board.press(Action::Shift, now);
        for command in [Command::Cut, Command::Copy, Command::Paste] {
            let outcome = board.press(Action::Command(command), now);
            assert_eq!(outcome.output, Some(Output::Command(command)));
            assert!(!outcome.redraw);
        }
        assert_eq!((board.page(), board.shift()), (Page::Numbers, Shift::Once));
    }

    #[test]
    fn keys_name_what_the_compositor_presses() {
        assert_eq!(Output::Char('q').key_name(), "q");
        assert_eq!(Output::Char(' ').key_name(), " ");
        assert_eq!(Output::Delete.key_name(), "BackSpace");
        assert_eq!(Output::Return.key_name(), "Return");
        assert_eq!(Output::Command(Command::Cut).key_name(), "Cut");
        assert_eq!(Output::Command(Command::Copy).key_name(), "Copy");
        assert_eq!(Output::Command(Command::Paste).key_name(), "Paste");
        // 지우기와 Return은 누를 때 보낸다(되풀이는 view.rs). 지구본·가리기는 보낼 것이 없다
        let mut board = Board::default();
        let now = Instant::now();
        assert_eq!(typed(&mut board, Action::Delete, now), Some(Output::Delete));
        assert_eq!(typed(&mut board, Action::Return, now), Some(Output::Return));
        assert_eq!(typed(&mut board, Action::NextSource, now), None);
        assert_eq!(typed(&mut board, Action::Hide, now), None);
        assert!(board.set_script(Script::Hangul));
        assert!(!board.set_script(Script::Hangul));
        assert_eq!(Output::Key(Special::Escape).key_name(), "Escape");
        assert_eq!(Output::Key(Special::Left).key_name(), "Left");
        assert_eq!(Output::Ctrl('c').key_name(), "Ctrl+c");
    }

    #[test]
    fn ctrl_is_for_the_next_letter() {
        let mut board = Board::default();
        let now = Instant::now();
        assert_eq!(typed(&mut board, Action::Ctrl, now), None);
        assert!(board.ctrl());
        // 콘솔 키는 ctrl을 쓰지 않는다
        assert_eq!(
            typed(&mut board, Action::Key(Special::Up), now),
            Some(Output::Key(Special::Up))
        );
        assert!(board.ctrl());
        assert_eq!(
            typed(&mut board, Action::Char('c'), now),
            Some(Output::Ctrl('c'))
        );
        assert!(!board.ctrl());
        assert_eq!(
            typed(&mut board, Action::Char('c'), now),
            Some(Output::Char('c'))
        );
        // 조합하는 입력기로 바뀌어 단축 줄에서 ctrl이 사라지면 꺼진다
        typed(&mut board, Action::Ctrl, now);
        assert!(board.drop_ctrl());
        assert!(!board.ctrl());
        assert!(!board.drop_ctrl());
        // 숫자에는 걸지 않고 끈다
        typed(&mut board, Action::Ctrl, now);
        assert_eq!(typed(&mut board, Action::Char('1'), now), None);
        assert!(!board.ctrl());
        // 다시 누르면 끈다. 키보드가 다시 뜨면 꺼져 있다
        typed(&mut board, Action::Ctrl, now);
        typed(&mut board, Action::Ctrl, now);
        assert!(!board.ctrl());
        typed(&mut board, Action::Ctrl, now);
        assert!(board.reset());
        assert!(!board.ctrl());
    }

    #[test]
    fn the_cheonjiin_pad_is_off_until_chosen() {
        let mut board = Board::default();
        board.set_script(Script::Hangul);
        assert!(!board.cheonjiin());
        assert!(!board.floating());
        assert!(board.set_cheonjiin(true));
        assert!(board.floating());
        assert!(!board.set_cheonjiin(true));
    }

    #[test]
    fn the_floating_cheonjiin_pad_is_only_for_hangul_letters() {
        let now = Instant::now();
        let mut board = Board::default();
        board.set_script(Script::Hangul);
        board.press(Action::Float, now);
        assert!(board.floating());
        // 숫자 쪽은 전체 키보드다
        board.press(Action::Turn(Page::Numbers), now);
        assert!(!board.floating());
        board.press(Action::Turn(Page::Letters), now);
        assert!(board.floating());
        board.set_script(Script::Latin);
        assert!(!board.floating());
        // 다시 누르면 끈다
        board.set_script(Script::Hangul);
        board.press(Action::Float, now);
        assert!(!board.floating());
    }

    #[test]
    fn another_key_breaks_the_cheonjiin_strokes() {
        use crate::cheonjiin::Stroke;
        let now = Instant::now();
        let mut board = Board::default();
        board.set_script(Script::Hangul);
        board.press(Action::Float, now);
        assert_eq!(
            typed(&mut board, Action::Cheonjiin(Stroke::I), now),
            Some(Output::Replace { back: 0, text: "l" })
        );
        // 스페이스 뒤의 ㆍ은 앞의 ㅣ를 지우지 않는다
        typed(&mut board, Action::Space, now);
        assert_eq!(typed(&mut board, Action::Cheonjiin(Stroke::Dot), now), None);
        // 들고 있는 ㆍ은 키에 보이고, 글 칸이 바뀌면 잊는다
        assert!(board.forget_strokes());
        assert!(!board.forget_strokes());
        assert_eq!(
            Output::Replace {
                back: 2,
                text: "hk"
            }
            .expand(),
            [
                Output::Delete,
                Output::Delete,
                Output::Char('h'),
                Output::Char('k')
            ]
        );
    }
}
