// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 입력기의 후보(병음, 한자)를 셸의 화면 키보드 윗줄로 넘기는 컴포지터 쪽 (ARCHITECTURE 5.1).
//!
//! - 까닭: 입력기의 후보 창(input-method-v2의 팝업)은 터치로 고르기에 작고, 화면 키보드와 글 사이를 가린다. iPadOS처럼 화면
//!   키보드가 떠 있는 동안에는 키보드 윗줄에 후보를 보이고 후보 창은 띄우지 않는다. 키보드가 들어가면 후보 창으로 돌아간다.
//! - 입력기 쪽 통로: `bunt_ime_v1`(protocols/bunt-ime-v1.xml). 컴포지터가 띄운 입력기의 연결에만 연다. 입력기 쪽은 fcitx5의
//!   부품 buntosk(ime/)다. 부품이 없는 입력기는 전처럼 후보 창을 띄운다.
//! - 셸 쪽 통로: `bunt_osk_v1` 판 2의 candidates·select_candidate(osk.rs). 떠 있는 키보드(show_candidates 1)에만 보낸다.
//! - 후보는 사람이 치고 있는 글이라 세션 버스로 보내지 않는다. fcitx5의 kimpanel과 virtualkeyboard는 세션 버스로 보내 같은
//!   사용자의 프로그램이 엿볼 수 있다(BecomeMonitor).
//! - 번호: 셸에는 컴포지터가 매긴 번호를 준다. 입력기가 다시 뜨면 입력기의 번호는 처음부터 매겨져, 앞 입력기의 후보를 고른 것이
//!   새 후보로 갈 수 있기 때문이다.

use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
    backend::{ClientId, ObjectId},
};

use crate::{
    osk::BuntOskV1,
    state::{BuntState, ClientState},
};

use protocol::bunt_ime_v1::{self, BuntImeV1};

/// 입력기 전용 프로토콜 bunt_ime_v1의 서버 쪽 (wayland-protocols처럼 XML에서 만든다)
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
        wayland_scanner::generate_interfaces!("protocols/bunt-ime-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocols/bunt-ime-v1.xml");

    // XML을 고치면 다시 빌드한다. proc macro가 읽은 파일은 cargo가 모른다
    const _: &str = include_str!("../protocols/bunt-ime-v1.xml");
}

/// bunt_ime_v1의 판
const VERSION: u32 = 1;
/// 한 번에 넘기는 후보의 수. 부품은 이보다 적게 보낸다(ime/buntosk.cpp). 넘는 것은 버린다
const MAX_CANDIDATES: usize = 512;
/// 후보 하나의 길이(UTF-8 바이트). Wayland 메시지는 4096바이트를 넘지 못한다. 긴 후보는 자르지 않고 빼면 차례가 어긋나므로
/// 자른다: 고르면 입력기가 온전한 글을 넣는다
const MAX_TEXT: usize = 512;

/// 입력기가 지금 내놓은 후보
#[derive(Debug, Default, PartialEq, Eq)]
struct Candidates {
    texts: Vec<String>,
    highlighted: Option<usize>,
    /// 컴포지터가 셸에 준 번호
    serial: u32,
    /// 입력기가 준 번호
    ime_serial: u32,
}

impl Candidates {
    /// 새 후보로 바꾼다. 셸에 준 앞의 번호는 못 쓰게 된다
    fn replace(&mut self, texts: Vec<String>, highlighted: i32, ime_serial: u32) {
        self.highlighted = usize::try_from(highlighted)
            .ok()
            .filter(|index| *index < texts.len());
        self.texts = texts;
        self.serial = self.serial.wrapping_add(1);
        self.ime_serial = ime_serial;
    }

    /// 셸이 고른 후보를 입력기에 보낼 (번호, 차례)로 바꾼다. 그사이 후보가 바뀌었거나 없는 차례면 None이다
    fn pick(&self, serial: u32, index: u32) -> Option<(u32, u32)> {
        let known = serial == self.serial && (index as usize) < self.texts.len();
        known.then_some((self.ime_serial, index))
    }
}

/// 너무 긴 후보를 글자 사이에서 자른다
fn shorten(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        let end = (0..=MAX_TEXT)
            .rev()
            .find(|at| text.is_char_boundary(*at))
            .unwrap_or(0);
        text.truncate(end);
    }
    text
}

/// 후보를 넘기는 상태 (BuntState의 candidates)
pub struct CandidateState {
    /// 입력기의 객체. 입력기는 하나뿐이다. 다시 뜨면 새 것이 앞의 것을 대신한다
    ime: Option<BuntImeV1>,
    /// 다음 candidates에 들 후보
    pending: Vec<String>,
    current: Candidates,
    /// 후보를 보일 수 있다고 알린(show_candidates 1) 셸의 객체
    showing: Vec<BuntOskV1>,
    /// 입력기에 알린 상태
    told: bool,
}

impl CandidateState {
    /// bunt_ime_v1 전역을 만든다. 컴포지터가 띄운 입력기만 본다
    pub fn new(display: &DisplayHandle) -> Self {
        display.create_global::<BuntState, BuntImeV1, ()>(VERSION, ());
        Self {
            ime: None,
            pending: Vec::new(),
            current: Candidates::default(),
            showing: Vec::new(),
            told: false,
        }
    }

    fn send_to(&self, osk: &BuntOskV1) {
        for text in &self.current.texts {
            osk.candidate(text.clone());
        }
        let highlighted = self
            .current
            .highlighted
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1);
        osk.candidates(self.current.serial, highlighted);
    }

    /// 후보를 바꾸고 떠 있는 키보드에 보낸다. 없던 것이 그대로 없으면 보내지 않는다
    fn replace(&mut self, texts: Vec<String>, highlighted: i32, ime_serial: u32) {
        if texts.is_empty() && self.current.texts.is_empty() {
            return;
        }
        self.current.replace(texts, highlighted, ime_serial);
        for osk in &self.showing {
            self.send_to(osk);
        }
    }

    /// 셸이 키보드를 띄웠거나 내렸다
    pub fn shown_by(&mut self, osk: &BuntOskV1, shown: bool) {
        let known = self.showing.contains(osk);
        if shown && !known {
            self.showing.push(osk.clone());
            if !self.current.texts.is_empty() {
                self.send_to(osk);
            }
        } else if !shown {
            self.forget(osk);
        }
    }

    /// 셸의 객체가 없어졌거나 키보드가 들어갔다
    pub fn forget(&mut self, osk: &BuntOskV1) {
        self.showing.retain(|showing| showing != osk);
    }

    /// 화면 키보드가 후보를 보이는지를 입력기에 알린다. 이벤트 루프가 돌 때마다 부른다(osk.rs의 publish_text_input). 잠긴
    /// 동안에는 셸의 키보드를 그리지 않으므로 보이지 않는 것이다
    pub fn publish(&mut self, locked: bool) {
        let shown = !locked && !self.showing.is_empty();
        if shown == self.told {
            return;
        }
        self.told = shown;
        tracing::debug!(
            "candidates go to the {}",
            if shown {
                "on-screen keyboard"
            } else {
                "candidate window"
            }
        );
        if let Some(ime) = &self.ime {
            ime.shown(u32::from(shown));
        }
        if !shown {
            self.pending.clear();
            self.replace(Vec::new(), -1, 0);
        }
    }

    /// 셸이 고른 후보를 입력기에 돌려준다. 후보가 그사이 바뀌었으면 거짓이다
    pub fn select(&self, serial: u32, index: u32) -> bool {
        let (Some(ime), Some((serial, index))) = (&self.ime, self.current.pick(serial, index))
        else {
            return false;
        };
        ime.select(serial, index);
        true
    }

    fn is_ime(&self, id: &ObjectId) -> bool {
        self.ime.as_ref().is_some_and(|ime| ime.id() == *id)
    }
}

impl GlobalDispatch<BuntImeV1, ()> for BuntState {
    fn bind(
        state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<BuntImeV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let ime = data_init.init(resource, ());
        let candidates = &mut state.candidates;
        ime.shown(u32::from(candidates.told));
        candidates.pending.clear();
        candidates.replace(Vec::new(), -1, 0);
        candidates.ime = Some(ime);
    }

    fn can_view(client: Client, _global_data: &()) -> bool {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| data.input_method)
    }
}

impl Dispatch<BuntImeV1, ()> for BuntState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &BuntImeV1,
        request: bunt_ime_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let candidates = &mut state.candidates;
        // 새 입력기가 대신한 앞의 객체에서 늦게 온 것은 버린다
        if !candidates.is_ime(&resource.id()) {
            return;
        }
        match request {
            bunt_ime_v1::Request::Candidate { text } => {
                if candidates.pending.len() < MAX_CANDIDATES {
                    candidates.pending.push(shorten(text));
                }
            }
            bunt_ime_v1::Request::Candidates {
                serial,
                highlighted,
            } => {
                let texts = std::mem::take(&mut candidates.pending);
                // 키보드가 들어간 뒤에 늦게 온 것은 보이지 않는다. 입력기가 후보 창에 다시 그린다
                if candidates.told || texts.is_empty() {
                    candidates.replace(texts, highlighted, serial);
                }
            }
            bunt_ime_v1::Request::Destroy => {}
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, resource: &BuntImeV1, _data: &()) {
        let candidates = &mut state.candidates;
        if candidates.is_ime(&resource.id()) {
            candidates.ime = None;
            candidates.pending.clear();
            candidates.replace(Vec::new(), -1, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    /// 사람이 본 후보만 고른다: 그사이 후보가 바뀌면 앞의 번호는 버린다
    #[test]
    fn only_the_candidates_on_screen_can_be_picked() {
        let mut candidates = Candidates::default();
        candidates.replace(texts(&["你", "尼"]), 0, 7);
        let first = candidates.serial;
        assert_eq!(candidates.pick(first, 1), Some((7, 1)));
        assert_eq!(candidates.pick(first, 2), None);
        candidates.replace(texts(&["你好", "你", "尼"]), 0, 8);
        assert_eq!(candidates.pick(first, 1), None);
        assert_eq!(candidates.pick(candidates.serial, 2), Some((8, 2)));
        candidates.replace(Vec::new(), -1, 9);
        assert_eq!(candidates.pick(candidates.serial, 0), None);
    }

    /// 입력기가 다시 떠 번호를 처음부터 매겨도 셸이 가진 앞의 번호와 겹치지 않는다
    #[test]
    fn a_restarted_input_method_does_not_reuse_serials() {
        let mut candidates = Candidates::default();
        candidates.replace(texts(&["你"]), 0, 1);
        let before = candidates.serial;
        candidates.replace(Vec::new(), -1, 0);
        candidates.replace(texts(&["韓", "漢"]), 0, 1);
        assert_eq!(candidates.pick(before, 0), None);
        assert_eq!(candidates.pick(candidates.serial, 0), Some((1, 0)));
    }

    #[test]
    fn the_highlight_is_one_of_the_candidates() {
        let mut candidates = Candidates::default();
        candidates.replace(texts(&["你", "尼"]), 1, 1);
        assert_eq!(candidates.highlighted, Some(1));
        candidates.replace(texts(&["你", "尼"]), -1, 2);
        assert_eq!(candidates.highlighted, None);
        candidates.replace(texts(&["你", "尼"]), 2, 3);
        assert_eq!(candidates.highlighted, None);
    }

    #[test]
    fn long_candidates_are_cut_between_characters() {
        assert_eq!(shorten("你好".into()), "你好");
        let long = shorten("你".repeat(400));
        assert_eq!(long, "你".repeat(MAX_TEXT / 3));
    }
}
