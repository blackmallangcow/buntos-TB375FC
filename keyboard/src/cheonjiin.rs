// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 천지인 자판의 조합. GTK에 기대지 않는다.
//!
//! 한글 조합은 입력기(fcitx5-hangul, libhangul의 두벌식)가 하고 컴포지터는 라틴 글자만 받는다(comp/src/osk.rs의
//! parse_key). 그래서 천지인의 획을 두벌식 자리의 라틴 글자로 바꿔 보내고, 앞 획과 합쳐 바뀌는 자모는 지우기로 앞 자모를
//! 지운 뒤 새 자모를 보낸다(ㅣ 다음 ㆍ: 지우기 + `k`, ㅏ). libhangul의 지우기는 조합 중인 글자에서 자모 하나를 뺀다:
//! 겹모음(ㅘ = `hk`)은 둘을, 다음 글자로 넘어간 받침도 하나를 뺀다(기기에서 확인, 2026-12-13).
//!
//! - 모음: ㅣ ㆍ ㅡ의 획을 이어 모음을 만든다. 홀로 선 ㆍ과 ‥은 두벌식에 자리가 없어 보내지 않고 들고 있는다.
//!   이어지지 않는 획은 새 모음을 시작한다.
//! - 자음: 같은 키를 [`CYCLE`] 안에 다시 누르면 ㄱ → ㅋ → ㄲ → ㄱ처럼 돈다. 그보다 늦으면 새 자음이다(각기).
//! - 다른 키(지우기, 스페이스, 다른 쪽), 키보드가 다시 뜨거나 글 칸이 바뀌면 들고 있던 획을 잊는다. 잊지 않으면 다음 획의
//!   지우기가 이미 들어간 글자를 지운다.

use std::time::{Duration, Instant};

/// 같은 자음 키를 이 안에 다시 누르면 다음 자음이다
pub const CYCLE: Duration = Duration::from_millis(1000);

/// 천지인 키의 획
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// ㅣ (천지인의 인)
    I,
    /// ㆍ (천)
    Dot,
    /// ㅡ (지)
    Eu,
    /// 자음 키 ([`CONSONANTS`]의 차례)
    Consonant(u8),
}

/// 자음 키: 보이는 글자와 누를 때마다 도는 자음의 두벌식 자리
pub const CONSONANTS: [(&str, &[&str]); 7] = [
    ("ㄱㅋ", &["r", "z", "R"]),
    ("ㄴㄹ", &["s", "f"]),
    ("ㄷㅌ", &["e", "x", "E"]),
    ("ㅂㅍ", &["q", "v", "Q"]),
    ("ㅅㅎ", &["t", "g", "T"]),
    ("ㅈㅊ", &["w", "c", "W"]),
    ("ㅇㅁ", &["d", "a"]),
];

/// 획의 이음(`|` ㅣ, `.` ㆍ, `-` ㅡ)과 그 모음의 두벌식 자리. 빈 자리는 아직 모음이 아니다(ㆍ, ‥)
const VOWELS: [(&str, &str); 23] = [
    ("|", "l"),
    (".", ""),
    ("..", ""),
    ("-", "m"),
    ("|.", "k"),
    ("|..", "i"),
    (".|", "j"),
    ("..|", "u"),
    (".-", "h"),
    ("..-", "y"),
    ("-.", "n"),
    ("-..", "b"),
    ("-|", "ml"),
    ("|.|", "o"),
    (".||", "p"),
    ("|..|", "O"),
    ("..||", "P"),
    (".-|", "hl"),
    (".-|.", "hk"),
    (".-|.|", "ho"),
    ("-.|", "nl"),
    ("-..|", "nj"),
    ("-..||", "np"),
];

fn vowel(strokes: &str) -> Option<&'static str> {
    VOWELS
        .iter()
        .find(|(sequence, _)| *sequence == strokes)
        .map(|(_, latin)| *latin)
}

/// 보낼 것: 앞에서 지울 자모 수와 이어 보낼 두벌식 자리
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub back: u8,
    pub text: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Composer {
    /// 지금 모음의 획
    strokes: String,
    /// 지금 모음으로 보낸 두벌식 자리 (지울 자모 수)
    sent: &'static str,
    /// 마지막 자음 키, 그 차례, 누른 때
    consonant: Option<(u8, usize, Instant)>,
}

impl Composer {
    /// 들고 있던 획을 잊는다
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// 홀로 선 ㆍ이나 ‥을 들고 있다. 키에 보인다
    pub fn pending_dots(&self) -> u8 {
        if self.sent.is_empty()
            && !self.strokes.is_empty()
            && self.strokes.chars().all(|c| c == '.')
        {
            self.strokes.len() as u8
        } else {
            0
        }
    }

    pub fn press(&mut self, stroke: Stroke, now: Instant) -> Option<Edit> {
        let mark = match stroke {
            Stroke::I => '|',
            Stroke::Dot => '.',
            Stroke::Eu => '-',
            Stroke::Consonant(key) => return self.consonant(key, now),
        };
        self.consonant = None;
        let mut strokes = self.strokes.clone();
        strokes.push(mark);
        let (back, text) = match vowel(&strokes) {
            Some(text) => (self.sent.chars().count() as u8, text),
            None => {
                strokes = mark.to_string();
                (0, vowel(&strokes).unwrap_or(""))
            }
        };
        self.strokes = strokes;
        self.sent = text;
        (back > 0 || !text.is_empty()).then_some(Edit { back, text })
    }

    fn consonant(&mut self, key: u8, now: Instant) -> Option<Edit> {
        self.strokes.clear();
        self.sent = "";
        let (_, cycle) = CONSONANTS.get(usize::from(key))?;
        let edit = match self.consonant {
            Some((last, index, at)) if last == key && now.saturating_duration_since(at) < CYCLE => {
                let next = (index + 1) % cycle.len();
                self.consonant = Some((key, next, now));
                Edit {
                    back: 1,
                    text: cycle[next],
                }
            }
            _ => {
                self.consonant = Some((key, 0, now));
                Edit {
                    back: 0,
                    text: cycle[0],
                }
            }
        };
        Some(edit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 획들을 쳐서 입력기에 들어가는 두벌식 키 (`<`는 지우기)
    fn keys(strokes: &[Stroke]) -> String {
        let mut composer = Composer::default();
        let now = Instant::now();
        let mut out = String::new();
        for &stroke in strokes {
            if let Some(edit) = composer.press(stroke, now) {
                out.extend(std::iter::repeat_n('<', usize::from(edit.back)));
                out.push_str(edit.text);
            }
        }
        out
    }

    use Stroke::{Consonant as C, Dot as D, Eu as E, I};

    #[test]
    fn strokes_build_vowels_by_replacing_the_last_jamo() {
        // 가: ㄱ ㅣ ㆍ
        assert_eq!(keys(&[C(0), I, D]), "rl<k");
        // 개: ㄱ ㅣ ㆍ ㅣ
        assert_eq!(keys(&[C(0), I, D, I]), "rl<k<o");
        // 거: ㄱ ㆍ ㅣ (홀로 선 ㆍ은 보내지 않는다)
        assert_eq!(keys(&[C(0), D, I]), "rj");
        // 과: ㄱ ㆍ ㅡ ㅣ ㆍ
        assert_eq!(keys(&[C(0), D, E, I, D]), "rh<hl<<hk");
        // 궈: ㄱ ㅡ ㆍ ㆍ ㅣ
        assert_eq!(keys(&[C(0), E, D, D, I]), "rm<n<b<nj");
        // 의: ㅇ ㅡ ㅣ
        assert_eq!(keys(&[C(6), E, I]), "dm<ml");
        // 요: ㅇ ㆍ ㆍ ㅡ
        assert_eq!(keys(&[C(6), D, D, E]), "dy");
    }

    #[test]
    fn a_stroke_that_does_not_join_starts_a_new_vowel() {
        // 이이: ㅇ ㅣ ㅇ ㅣ, 그리고 ㅣ ㅣ는 두 모음이다
        assert_eq!(keys(&[C(6), I, I]), "dll");
    }

    #[test]
    fn the_same_consonant_key_cycles_within_the_cycle_time() {
        // ㄱ → ㅋ → ㄲ → ㄱ
        assert_eq!(keys(&[C(0), C(0), C(0), C(0)]), "r<z<R<r");
        // ㅇ → ㅁ
        assert_eq!(keys(&[C(6), C(6)]), "d<a");
        let mut composer = Composer::default();
        let now = Instant::now();
        composer.press(C(0), now);
        // 늦게 누르면 새 자음이다
        assert_eq!(
            composer.press(C(0), now + CYCLE),
            Some(Edit { back: 0, text: "r" })
        );
    }

    #[test]
    fn a_lone_dot_is_held_and_forgetting_drops_it() {
        let mut composer = Composer::default();
        let now = Instant::now();
        assert_eq!(composer.press(D, now), None);
        assert_eq!(composer.pending_dots(), 1);
        assert_eq!(composer.press(D, now), None);
        assert_eq!(composer.pending_dots(), 2);
        composer.forget();
        assert_eq!(composer.pending_dots(), 0);
        // 잊은 뒤의 ㅣ는 지우지 않는다
        assert_eq!(composer.press(I, now), Some(Edit { back: 0, text: "l" }));
    }
}
