// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 입력기 (한글 입력). 앱은 text-input-v3로 글자를 받고, 입력기(fcitx5)는 input-method-v2로
//! 키보드를 잡아 조합한 글자를 보내며, 쓰지 않은 키는 virtual-keyboard-v1로 돌려보낸다.
//! 입력기와 가상 키보드 프로토콜은 키 입력을 엿보거나 대신 보낼 수 있으므로 컴포지터가 직접 띄운
//! 입력기의 연결에만 연다. 입력기가 갑자기 끝나면 잠시 뒤 다시 띄운다.
//!
//! 조합 중에 키보드 포커스가 다른 표면으로 옮겨 가면(다른 창을 누르기 등) 조합하던 글자를 그 칸에
//! 확정한다(macOS와 같다). 앱(GTK)은 text-input-v3의 leave를 받으면 조합 글자를 버리고, fcitx5는
//! input-method-v2에서 확정을 앱 쪽에 맡기므로(ClientUnfocusCommit) 아무도 확정하지 않으면 글자가
//! 사라진다. 그래서 입력기가 보낸 조합 글자를 기억해 두었다가 포커스를 옮기기 직전에 확정한다.

use std::time::{Duration, Instant};

use smithay::{
    delegate_virtual_keyboard_manager,
    desktop::{
        PopupKind, PopupManager, find_popup_root_surface, get_popup_toplevel_coords,
        utils::bbox_from_surface_tree,
    },
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_protocols::wp::text_input::zv3::server::{
            zwp_text_input_manager_v3::ZwpTextInputManagerV3,
            zwp_text_input_v3::{self, ZwpTextInputV3},
        },
        wayland_protocols_misc::zwp_input_method_v2::server::{
            zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
            zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
            zwp_input_method_v2::{self, ZwpInputMethodV2},
            zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, Resource, backend::ClientId,
            delegate_dispatch, delegate_global_dispatch, protocol::wl_surface::WlSurface,
        },
    },
    utils::{Logical, Point, Rectangle, Size},
    wayland::{
        input_method::{
            InputMethodHandler, InputMethodKeyboardUserData, InputMethodManagerGlobalData,
            InputMethodManagerState, InputMethodPopupSurfaceUserData, InputMethodUserData,
            PopupSurface,
        },
        text_input::{TextInputManagerState, TextInputSeat, TextInputUserData},
    },
};

use crate::state::{BuntState, ClientState};

/// 입력기가 끝난 뒤 다시 띄우기까지 기다리는 시간
const RESTART_DELAY: Duration = Duration::from_secs(2);
/// 이보다 짧게 돌다 끝나기를 거듭하면 다시 띄우지 않는다
const STABLE_RUN: Duration = Duration::from_secs(60);
const MAX_RESTARTS: u32 = 5;

/// 입력기 프로세스를 지켜보는 상태
#[derive(Default)]
pub struct InputMethodProcess {
    started: Option<Instant>,
    restarts: u32,
    /// 입력기가 돌고 있거나 곧 다시 뜬다. 설정에 없거나, 띄우지 못했거나, 거듭 끝나 그만 띄우면 거짓이다
    expected: bool,
}

impl InputMethodProcess {
    pub fn is_expected(&self) -> bool {
        self.expected
    }
}

/// 입력기가 앱에 보이고 있는 조합 중인 글자. input-method-v2의 set_preedit_string은 다음 commit에
/// 적용되고, 한 commit 주기에 보내지 않으면 조합 글자가 없어진 것이다
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Preedit {
    /// 이번 commit 주기에 입력기가 보낸 조합 글자
    pending: Option<String>,
    /// 앱에 보이고 있는 조합 글자. 비었으면 조합 중이 아니다
    shown: String,
    /// 포커스를 옮기며 컴포지터가 대신 확정한 글자. 입력기가 바로 뒤에 같은 글자를 확정하면
    /// 두 번 들어가지 않게 버린다 (비활성화될 때 스스로 확정하는 입력기)
    flushed: Option<String>,
}

impl Preedit {
    fn set_preedit(&mut self, text: &str) {
        self.pending = Some(text.to_owned());
        self.flushed = None;
    }

    /// 입력기가 확정한 글자를 앱에 보낼지. 컴포지터가 이미 확정한 글자면 버린다
    fn should_forward_commit(&mut self, text: &str) -> bool {
        if self.flushed.as_deref() == Some(text) {
            self.flushed = None;
            return false;
        }
        true
    }

    fn commit(&mut self) {
        self.shown = self.pending.take().unwrap_or_default();
        self.flushed = None;
    }

    /// 앱이 글 입력을 켜거나 껐다. 그 칸의 조합은 끝났다 (GTK는 끌 때 조합 글자를 버린다)
    fn reset(&mut self) {
        self.pending = None;
        self.shown.clear();
    }

    /// 포커스를 옮기기 전에 확정할 조합 글자를 꺼낸다
    fn take_for_flush(&mut self) -> Option<String> {
        self.pending = None;
        let text = std::mem::take(&mut self.shown);
        (!text.is_empty()).then_some(text)
    }
}

impl BuntState {
    /// 설정의 입력기를 입력기 프로토콜을 쓸 수 있는 클라이언트로 띄운다
    pub fn spawn_input_method(&mut self) {
        let command = self.config.session.input_method.clone();
        if command.is_empty() {
            return;
        }
        let client = ClientState {
            input_method: true,
            ..ClientState::default()
        };
        let child = self.spawn_trusted(&command, client);
        self.input_method_process.expected = child.is_some();
        let Some(mut child) = child else {
            return;
        };
        self.input_method_process.started = Some(Instant::now());
        let exited = self.input_method_exited.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            let _ = exited.send(());
        });
    }

    /// 키 반복 설정(지연, 속도)이 바뀐 것을 입력기가 잡은 키보드에 알린다. 글 칸에 치는 키는 입력기가 받아
    /// 되풀이하는데(fcitx5), smithay는 입력기가 키보드를 잡을 때에만 반복 설정을 보내고 바뀐 것은 앱의
    /// 키보드에만 알린다. 그래서 시스템 설정에서 바꿔도 다시 로그인하기 전에는 글 칸에서 옛 값으로 되풀이했다
    pub fn tell_input_method_key_repeat(&self, rate: i32, delay: i32) {
        let Some(client) = self.input_method_client.clone() else {
            return;
        };
        // 이 닫힘 안에서는 백엔드의 다른 함수를 부를 수 없다(잠금). ID만 모은다
        let mut grabs = Vec::new();
        let listed = self
            .display_handle
            .backend_handle()
            .with_all_objects_for(client, |id| {
                if id.interface().name == ZwpInputMethodKeyboardGrabV2::interface().name {
                    grabs.push(id);
                }
            });
        if listed.is_err() {
            // 입력기가 끝났다. 다시 뜨면 키보드를 잡으며 새 값을 받는다
            return;
        }
        for id in grabs {
            if let Ok(grab) = ZwpInputMethodKeyboardGrabV2::from_id(&self.display_handle, id) {
                grab.repeat_info(rate, delay);
            }
        }
    }

    pub fn input_method_exited(&mut self) {
        let process = &mut self.input_method_process;
        if process
            .started
            .is_some_and(|started| started.elapsed() >= STABLE_RUN)
        {
            process.restarts = 0;
        }
        process.restarts += 1;
        if process.restarts > MAX_RESTARTS {
            tracing::warn!("the input method keeps exiting; not restarting it again");
            process.expected = false;
            return;
        }
        tracing::warn!("the input method exited; restarting it");
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(RESTART_DELAY), |_, _, state| {
                    state.spawn_input_method();
                    TimeoutAction::Drop
                });
        if let Err(err) = timer {
            tracing::warn!("failed to schedule the input method restart: {}", err.error);
        }
    }

    /// 키보드 포커스가 `next`로 옮겨 가기 직전에 부른다. 다른 표면으로 옮겨 가는데 조합 중인 글자가
    /// 있으면 지금 켜진 글 입력에 확정한다. 확정이 leave보다 먼저 가야 앱이 받는다(leave를 받은 앱은
    /// 조합 글자를 버린다). 입력기는 뒤이은 비활성화로 조합을 끝낸다
    pub fn commit_preedit_before_focus(&mut self, next: Option<&WlSurface>) {
        let unchanged = self
            .seat
            .get_keyboard()
            .is_some_and(|keyboard| keyboard.current_focus().as_ref() == next);
        if unchanged {
            return;
        }
        let Some(text) = self.preedit.take_for_flush() else {
            return;
        };
        let text_input = self.seat.text_input();
        let mut committed = false;
        text_input.with_active_text_input(|text_input, _| {
            text_input.commit_string(Some(text.clone()));
            committed = true;
        });
        if committed {
            text_input.done(false);
            tracing::debug!("committed the preedit before moving the keyboard focus");
            self.preedit.flushed = Some(text);
        }
    }

    /// 입력기 팝업(한자·병음 후보 창)을 글자 커서 곁에 둔다. 자리는 [`popup_location`]이 정하고, 위치는 부모 표면
    /// 기준이다. 부모가 어디 있는지 모르면 커서 바로 아래에 둔다
    pub fn place_input_method_popup(&self, popup: &PopupSurface) {
        let cursor = popup.text_input_rectangle();
        let size = bbox_from_surface_tree(popup.wl_surface(), (0, 0)).size;
        let location = match self.input_method_popup_frame(popup) {
            Some((origin, bounds)) => popup_location(cursor, size, origin, bounds),
            None => Point::from((cursor.loc.x, cursor.loc.y + cursor.size.h)),
        };
        popup.set_location(location);
    }

    /// 떠 있는 입력기 팝업을 다시 놓는다. 화면 키보드가 뜨거나 지거나 막대가 바뀌어 팝업이 들 수 있는 영역이
    /// 달라졌을 때 부른다(state.rs의 watch_window_areas). smithay는 입력기의 팝업을 밖에 내주지 않으므로 글 입력
    /// 포커스를 가진 표면의 팝업 나무에서 찾는다. 하나라도 옮겼으면 true
    pub(crate) fn place_input_method_popups(&self) -> bool {
        let Some(focus) = self.seat.text_input().focus() else {
            return false;
        };
        // 팝업 나무는 최상위 표면(창, 레이어)에 달린다. 포커스가 팝오버 안의 칸이면 그 팝업의 최상위 표면이다
        let root = self
            .popups
            .find_popup(&focus)
            .and_then(|popup| find_popup_root_surface(&popup).ok())
            .unwrap_or(focus);
        let mut moved = false;
        for (popup, _) in PopupManager::popups_for_surface(&root) {
            if let PopupKind::InputMethod(popup) = popup {
                let before = popup.location();
                self.place_input_method_popup(&popup);
                moved |= popup.location() != before;
            }
        }
        moved
    }

    /// 입력기 팝업의 부모 표면 왼쪽 위의 전역 위치와, 팝업이 가려지지 않고 들 수 있는 전역 영역. 부모는 창이나
    /// 레이어 표면, 또는 그 안의 xdg 팝업(팝오버 안의 글 칸)이다
    fn input_method_popup_frame(
        &self,
        popup: &PopupSurface,
    ) -> Option<(Point<i32, Logical>, Rectangle<i32, Logical>)> {
        let parent = popup.get_parent()?;
        let kind = PopupKind::InputMethod(popup.clone());
        let root = find_popup_root_surface(&kind).ok()?;
        let (bounds, root_location) = self.input_method_popup_area(&root)?;
        // smithay는 팝업을 (최상위 부모의 창 영역 위치 + 그 안에서 부모 팝업까지의 거리 + 팝업 위치 - 부모의 창 영역
        // 위치(parent_geometry))에 그린다. 앞의 셋에서 마지막을 뺀 곳이 팝업 위치의 기준인 부모 표면의 원점이다.
        // 부모가 최상위 표면이면 가운데 거리는 0이다
        let origin = root_location + get_popup_toplevel_coords(&kind) - parent.location.loc;
        Some((origin, bounds))
    }

    /// 표면 왼쪽 위의 전역 위치. 창과 레이어 표면만 안다
    pub(crate) fn surface_origin(&self, surface: &WlSurface) -> Option<Point<i32, Logical>> {
        if let Some(window) = self.window_for_surface(surface) {
            let location = self.space.element_location(&window)?;
            return Some(location - window.geometry().loc);
        }
        self.layer_origin(surface)
    }
}

/// 입력기 팝업의 자리 (부모 표면 기준). `cursor`는 부모 표면 안의 글자 커서, `size`는 팝업 크기, `origin`은 부모
/// 표면 왼쪽 위의 전역 위치, `bounds`는 팝업이 가려지지 않고 들 수 있는 전역 영역이다(화면 키보드, 메뉴 막대, Dock을 뺀
/// 곳).
///
/// 커서 바로 아래에 두고, 아래에 자리가 없으면 커서 바로 위에 둔다. 커서가 영역 아래로 내려가 있으면(화면 키보드에 가린
/// 칸) 위에 둘 때 팝업 아래 끝을 영역 아래 끝에 맞춘다. 어느 쪽에도 들지 않으면 넓은 쪽에 두되 영역 끝에 맞춰 팝업이 다
/// 보이게 한다: 후보는 누르거나 보고 골라야 하고, 가린 후보는 터치로 누를 수도 없다(이슈 #28). 그때는 커서 둘레의 글을
/// 덮는다. 영역보다 크면 위 끝에 맞춘다. 가로는 커서에서 시작하되 영역 안으로 민다
fn popup_location(
    cursor: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
    origin: Point<i32, Logical>,
    bounds: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let (top, bottom) = (bounds.loc.y, bounds.loc.y + bounds.size.h);
    let cursor_top = origin.y + cursor.loc.y;
    let cursor_bottom = cursor_top + cursor.size.h;
    let below = bottom - cursor_bottom.max(top);
    let above_end = cursor_top.min(bottom);
    let above = above_end - top;
    let y = if size.h <= below {
        cursor_bottom
    } else if size.h <= above {
        above_end - size.h
    } else if below >= above {
        bottom - size.h
    } else {
        top
    };
    let y = y.min(bottom - size.h).max(top);
    let (left, right) = (bounds.loc.x, bounds.loc.x + bounds.size.w);
    let x = (origin.x + cursor.loc.x).min(right - size.w).max(left);
    Point::from((x - origin.x, y - origin.y))
}

impl InputMethodHandler for BuntState {
    fn new_popup(&mut self, surface: PopupSurface) {
        self.place_input_method_popup(&surface);
        if let Err(err) = self.popups.track_popup(PopupKind::from(surface)) {
            tracing::warn!("failed to track the input method popup: {err}");
        }
    }

    fn popup_repositioned(&mut self, surface: PopupSurface) {
        self.place_input_method_popup(&surface);
    }

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if let Some(parent) = surface.get_parent().map(|parent| parent.surface.clone()) {
            let _ = PopupManager::dismiss_popup(&parent, &PopupKind::from(surface));
        }
    }

    /// 팝업 위치의 기준. smithay는 팝업 위치에서 이 사각형의 위치를 빼서 그리므로, 부모가 창이나
    /// xdg 팝업이면 그 표면 안의 창 영역(그림자를 뺀 부분)을, 레이어 표면이면 원점을 돌려준다
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        if let Some(window) = self.window_for_surface(parent) {
            return window.geometry();
        }
        if let Some(popup) = self.popups.find_popup(parent) {
            return popup.geometry();
        }
        Rectangle::default()
    }
}

// 앱 쪽(text-input-v3)과 입력기 쪽(input-method-v2)은 smithay에 맡기되, 조합 글자를 기억하고 입력기의
// commit을 앱에 그대로 적용하려고 입력기와 글 입력 객체의 요청은 먼저 본다 (smithay의 delegate 매크로가
// 하는 일을 나눠 적었다)
delegate_global_dispatch!(BuntState: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
delegate_dispatch!(BuntState: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
delegate_global_dispatch!(BuntState: [ZwpInputMethodManagerV2: InputMethodManagerGlobalData] => InputMethodManagerState);
delegate_dispatch!(BuntState: [ZwpInputMethodManagerV2: ()] => InputMethodManagerState);
delegate_dispatch!(BuntState: [ZwpInputMethodKeyboardGrabV2: InputMethodKeyboardUserData<BuntState>] => InputMethodManagerState);
delegate_dispatch!(BuntState: [ZwpInputPopupSurfaceV2: InputMethodPopupSurfaceUserData] => InputMethodManagerState);
delegate_virtual_keyboard_manager!(BuntState);

impl Dispatch<ZwpInputMethodV2, InputMethodUserData<BuntState>> for BuntState {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        data: &InputMethodUserData<Self>,
        dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match &request {
            // 키 반복 설정이 바뀌면 이 입력기가 잡은 키보드에도 알리려고 적어 둔다 (tell_input_method_key_repeat)
            zwp_input_method_v2::Request::GrabKeyboard { .. } => {
                state.input_method_client = Some(client.id());
            }
            zwp_input_method_v2::Request::SetPreeditString { text, .. } => {
                state.preedit.set_preedit(text);
            }
            zwp_input_method_v2::Request::CommitString { text } => {
                if !state.preedit.should_forward_commit(text) {
                    tracing::debug!("dropped a commit the compositor already made");
                    return;
                }
            }
            zwp_input_method_v2::Request::Commit { .. } => {
                // 입력기의 serial이 그사이 보낸 done 수와 다르면 smithay는 앱에 done(0)을 보내 상태를
                // 버리게 한다. foot은 serial이 다른 done을 버리고 확정 글자를 다음 done까지 미뤄, 조합 중
                // Enter에서 "요"가 줄바꿈 뒤에 들어갔다. 명세(input-method-v2 commit)대로 serial이 달라도
                // 바뀐 것을 그대로 적용하도록 앱에는 늘 그 글 입력의 serial로 done을 보낸다
                state.preedit.commit();
                state.seat.text_input().done(false);
                return;
            }
            _ => {}
        }
        <InputMethodManagerState as Dispatch<ZwpInputMethodV2, InputMethodUserData<Self>, Self>>::request(
            state, client, resource, request, data, dhandle, data_init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpInputMethodV2,
        data: &InputMethodUserData<Self>,
    ) {
        state.preedit = Preedit::default();
        <InputMethodManagerState as Dispatch<ZwpInputMethodV2, InputMethodUserData<Self>, Self>>::destroyed(
            state, client, resource, data,
        );
    }
}

impl Dispatch<ZwpTextInputV3, TextInputUserData> for BuntState {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        data: &TextInputUserData,
        dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        // 포커스가 없는 앱의 요청은 smithay가 버리므로 세지 않는다
        if state
            .seat
            .text_input()
            .focus()
            .is_some_and(|focus| focus.id().same_client_as(&resource.id()))
        {
            match &request {
                // 키보드 포커스를 가진 앱이 글 입력을 켜거나 끄면 입력기는 그 칸과의 조합을 새로 시작한다.
                // 사람이 글 칸을 눌렀는지는 누르기와 함께 본다 (osk.rs)
                zwp_text_input_v3::Request::Enable => {
                    state.preedit.reset();
                    state.enable_requested(resource);
                }
                zwp_text_input_v3::Request::Disable => state.preedit.reset(),
                zwp_text_input_v3::Request::SetCursorRectangle {
                    x,
                    y,
                    width,
                    height,
                } => {
                    state.cursor_rectangle_requested(*x, *y, *width, *height);
                }
                zwp_text_input_v3::Request::Commit => state.commit_requested(resource),
                _ => {}
            }
        }
        if let zwp_text_input_v3::Request::SetContentType { hint, purpose } = &request {
            state.osk.content_type(resource, *hint, *purpose);
        }
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, Self>>::request(
            state, client, resource, request, data, dhandle, data_init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpTextInputV3,
        data: &TextInputUserData,
    ) {
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, Self>>::destroyed(
            state, client, resource, data,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(preedit: &Preedit) -> &str {
        &preedit.shown
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// 팝업이 놓이는 전역 사각형. 커서는 전역 좌표로 주고, 부모 표면은 (100, 100)에 둔다
    fn placed(
        cursor: Rectangle<i32, Logical>,
        (w, h): (i32, i32),
        bounds: Rectangle<i32, Logical>,
    ) -> Rectangle<i32, Logical> {
        placed_from((100, 100), cursor, (w, h), bounds)
    }

    fn placed_from(
        (ox, oy): (i32, i32),
        cursor: Rectangle<i32, Logical>,
        (w, h): (i32, i32),
        bounds: Rectangle<i32, Logical>,
    ) -> Rectangle<i32, Logical> {
        let origin = Point::from((ox, oy));
        let local = Rectangle::new(cursor.loc - origin, cursor.size);
        let location = popup_location(local, (w, h).into(), origin, bounds);
        Rectangle::new(origin + location, (w, h).into())
    }

    fn bottom(rect: Rectangle<i32, Logical>) -> i32 {
        rect.loc.y + rect.size.h
    }

    /// 1280×800 화면에서 메뉴 막대(30) 아래
    fn screen() -> Rectangle<i32, Logical> {
        rect(0, 30, 1280, 770)
    }

    /// 화면 키보드가 위끝 500까지 덮은 화면
    fn above_keyboard() -> Rectangle<i32, Logical> {
        rect(0, 30, 1280, 470)
    }

    #[test]
    fn the_popup_sits_right_below_the_cursor_when_there_is_room() {
        let popup = placed(rect(150, 300, 2, 20), (200, 150), screen());
        assert_eq!(popup.loc, (150, 320).into());
    }

    #[test]
    fn the_popup_goes_above_the_cursor_just_over_the_keyboard() {
        // 이슈 #28: 커서가 키보드 위끝 바로 위에 있어 아래 자리가 10뿐이다
        let popup = placed(rect(150, 470, 2, 20), (200, 150), above_keyboard());
        assert_eq!(popup.loc, (150, 320).into());
        assert_eq!(bottom(popup), 470, "후보 창 아래 끝이 커서 위끝에 붙는다");
    }

    #[test]
    fn a_cursor_on_the_keyboard_top_has_no_room_below() {
        let popup = placed(rect(150, 480, 2, 20), (200, 150), above_keyboard());
        assert_eq!(bottom(popup), 480);
    }

    #[test]
    fn a_cursor_hidden_under_the_keyboard_puts_the_popup_on_the_keyboard_top() {
        // 칸이 키보드에 가린 채로 남은 창(개선 2): 커서 위끝에 붙이면 후보가 다시 키보드 밑으로 간다
        let popup = placed(rect(150, 560, 2, 20), (200, 150), above_keyboard());
        assert_eq!(bottom(popup), 500);
        assert_eq!(popup.loc.y, 350);
    }

    #[test]
    fn the_keyboard_changes_nothing_when_the_popup_fits_below() {
        let cursor = rect(150, 200, 2, 20);
        assert_eq!(
            placed(cursor, (200, 150), above_keyboard()),
            placed(cursor, (200, 150), screen())
        );
    }

    #[test]
    fn a_popup_fitting_neither_side_stays_whole_on_the_wider_side() {
        let bounds = above_keyboard();
        // 아래가 넓다 (280 대 170): 아래 끝에 맞추고 커서를 덮는다
        let popup = placed(rect(150, 200, 2, 20), (200, 300), bounds);
        assert_eq!(bottom(popup), 500);
        assert!(popup.loc.y < 220, "커서를 덮는다");
        // 위가 넓다 (150 대 300): 위 끝에 맞춘다
        let popup = placed(rect(150, 330, 2, 20), (200, 320), bounds);
        assert_eq!(popup.loc.y, 30);
        assert!(bottom(popup) <= 500);
    }

    #[test]
    fn a_popup_taller_than_the_area_starts_at_its_top() {
        let popup = placed(rect(150, 300, 2, 20), (200, 600), above_keyboard());
        assert_eq!(popup.loc.y, 30);
    }

    #[test]
    fn a_popup_never_goes_above_the_area_top() {
        // 창이 메뉴 막대 밑까지 올라가 커서가 영역 위에 있다
        let popup = placed(rect(150, 5, 2, 20), (200, 150), screen());
        assert_eq!(popup.loc.y, 30);
        // 위로 올리려 해도 메뉴 막대 밑으로 들어가지 않는다
        let popup = placed(rect(150, 100, 2, 20), (200, 150), rect(0, 30, 1280, 140));
        assert_eq!(popup.loc.y, 30);
    }

    #[test]
    fn the_popup_is_pushed_inside_the_area_sideways() {
        let popup = placed(rect(1200, 300, 2, 20), (200, 150), screen());
        assert_eq!(popup.loc.x, 1080, "오른쪽 끝에 맞춘다");
        let popup = placed(rect(-50, 300, 2, 20), (200, 150), screen());
        assert_eq!(popup.loc.x, 0, "왼쪽 끝에 맞춘다");
        // 영역보다 넓으면 왼쪽 끝에서 시작한다
        let popup = placed(rect(600, 300, 2, 20), (1500, 150), screen());
        assert_eq!(popup.loc.x, 0);
    }

    #[test]
    fn the_popup_stays_on_the_screen_of_its_window() {
        // 주 디스플레이 왼쪽에 둔 1920×1080 화면(음수 원점)의 창. 전에는 주 디스플레이의 영역으로 잘라 그쪽으로 끌려갔다
        let left = rect(-1920, 0, 1920, 1080);
        let popup = placed_from((-1000, 100), rect(-100, 150, 2, 20), (300, 150), left);
        assert_eq!(popup.loc, (-300, 170).into());
        // 주 디스플레이 오른쪽 화면의 아래쪽
        let right = rect(1280, 0, 1920, 1080);
        let popup = placed_from((1400, 100), rect(1500, 1000, 2, 20), (300, 150), right);
        assert_eq!(popup.loc, (1500, 850).into());
    }

    #[test]
    fn a_cursor_without_height_and_a_popup_without_a_buffer_are_placed() {
        // GTK는 칸을 그리기 전에 높이 0으로 알리고, 팝업은 첫 버퍼 전에 크기가 0이다
        let popup = placed(rect(150, 300, 0, 0), (200, 150), screen());
        assert_eq!(popup.loc, (150, 300).into());
        let popup = placed(rect(150, 300, 2, 20), (0, 0), screen());
        assert_eq!(popup.loc, (150, 320).into());
        let popup = placed(rect(150, 560, 2, 20), (0, 0), above_keyboard());
        assert_eq!(popup.loc, (150, 500).into());
    }

    #[test]
    fn preedit_follows_input_method_commits() {
        let mut preedit = Preedit::default();
        preedit.set_preedit("하");
        assert_eq!(
            shown(&preedit),
            "",
            "set_preedit_string는 commit에서 적용된다"
        );
        preedit.commit();
        assert_eq!(shown(&preedit), "하");
        preedit.set_preedit("한");
        preedit.commit();
        assert_eq!(shown(&preedit), "한");
        // 조합 글자 없이 commit하면 조합이 끝난 것이다 (글자를 확정했거나 지웠다)
        preedit.commit();
        assert_eq!(shown(&preedit), "");
        assert_eq!(preedit.take_for_flush(), None);
    }

    #[test]
    fn flushing_takes_the_shown_preedit_once() {
        let mut preedit = Preedit::default();
        preedit.set_preedit("한");
        preedit.commit();
        assert_eq!(preedit.take_for_flush().as_deref(), Some("한"));
        assert_eq!(preedit.take_for_flush(), None);
    }

    #[test]
    fn a_late_commit_of_the_flushed_preedit_is_dropped_once() {
        let mut preedit = Preedit {
            flushed: Some("한".into()),
            ..Preedit::default()
        };
        assert!(!preedit.should_forward_commit("한"));
        assert!(preedit.should_forward_commit("한"));
    }

    #[test]
    fn new_input_after_a_flush_is_kept() {
        let mut preedit = Preedit {
            flushed: Some("한".into()),
            ..Preedit::default()
        };
        // 입력기가 새 조합을 시작했으면 그 뒤의 확정은 새 글자다
        preedit.set_preedit("ㅎ");
        assert!(preedit.should_forward_commit("한"));
        let mut preedit = Preedit {
            flushed: Some("한".into()),
            ..Preedit::default()
        };
        // 다른 글자의 확정은 그대로 보내고, commit 주기가 끝나면 기억을 지운다
        assert!(preedit.should_forward_commit("."));
        preedit.commit();
        assert!(preedit.should_forward_commit("한"));
    }

    #[test]
    fn enabling_or_disabling_ends_the_composition() {
        let mut preedit = Preedit::default();
        preedit.set_preedit("한");
        preedit.commit();
        preedit.set_preedit("하");
        preedit.reset();
        assert_eq!(preedit, Preedit::default());
    }
}
