// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 처음 켜기의 마지막 단계, 얼굴 인식 카드 (설치기·복구 설계안 6.6절 ④, 시안 캔버스 "처음 켜기"의 Setup-Face).
//!
//! 계정을 만들고 처음 로그인하면 세션이 한 번 띄운다(/usr/libexec/buntos/first-run → `bunt-settings
//! --first-run-face`). 로그인 화면이 아니라 여기서 하는 까닭: 얼굴 서비스(org.buntos.Face1)의 StartEnroll은 부른
//! 사람 자신의 얼굴만 그 사람의 암호를 확인하고 등록한다. 로그인 화면 사용자(_greetd)에게 남의 얼굴을 등록하는
//! 길을 새로 열지 않는다.
//!
//! - 서비스에 닿지 못하거나 카메라·엔진이 없으면, 또는 이미 등록했으면 아무것도 띄우지 않고 끝난다
//! - [얼굴 등록…]은 사용자 및 그룹 페이지의 등록 시트를 그대로 연다(암호를 한 번 더 받는다). 등록을 마치면 끝난다
//! - [나중에 하기]나 창 닫기로 끝난다. 다시 띄우지 않는다(사용자 및 그룹에서 언제든 등록한다)

use std::rc::Rc;

use bunt_i18n::Translations;
use gtk4::{self as gtk, glib, prelude::*};

use crate::pages::{
    Context,
    face::{self, FaceState},
};
use crate::widgets::{Notice, description_label};

/// 카드의 너비 (시안 580px)
const WIDTH: i32 = 580;

/// 카드 창을 만든다. 얼굴 서비스의 첫 상태를 받은 뒤에야 보이거나(등록하지 않았을 때) 닫힌다
pub fn show(app: &gtk::Application, tr: &Rc<Translations>) {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(tr.get("face-heading"))
        .default_width(WIDTH)
        .resizable(false)
        .css_classes(["sheet", "first-run-face"])
        .build();
    let titlebar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    titlebar.set_visible(false);
    window.set_titlebar(Some(&titlebar));
    crate::window::follow_color_scheme(&window);

    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .css_classes(["first-run-face-page"])
        .build();
    page.append(&face::centered_glyph(132));
    page.append(&face::centered_label(
        "first-run-face-title",
        &tr.get("face-heading"),
    ));
    page.append(&face::centered_label(
        "face-sheet-text",
        &tr.get("face-not-enrolled-description"),
    ));
    let footnote = gtk::Box::builder()
        .spacing(12)
        .css_classes(["first-run-face-footnote"])
        .build();
    let shield = gtk::Image::from_icon_name("security-high-symbolic");
    shield.set_valign(gtk::Align::Start);
    footnote.append(&shield);
    let text = description_label(&tr.get("face-footnote"));
    text.set_hexpand(true);
    footnote.append(&text);
    page.append(&footnote);

    let buttons = face::buttons_row();
    buttons.add_css_class("first-run-face-buttons");
    let later = gtk::Button::with_label(&tr.get("face-first-run-later"));
    let enroll = gtk::Button::builder()
        .label(tr.get("face-enroll"))
        .css_classes(["suggested-action"])
        .build();
    buttons.append(&later);
    buttons.append(&enroll);
    page.append(&buttons);
    window.set_child(Some(&page));
    window.set_default_widget(Some(&enroll));

    let context = Rc::new(Context::new(tr.clone(), Notice::new(), window.upcast_ref()));
    // 묶음은 화면에 붙이지 않는다. 상태를 읽고 등록 시트를 여는 데만 쓴다
    let hidden = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let section = face::build(&context, &hidden);
    let weak = window.downgrade();
    section.on_state(move |state| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        match card_action(state) {
            CardAction::Show => window.present(),
            // 바뀐 곳(2026-12-12 맥 VM 시험): close()는 한 번도 띄우지 않은 창이면 아무것도 하지 않아(GTK4
            // gtk_window_close), 카메라가 없을 때 프로그램이 창 없이 남았다. 그 뒤 Dock의 시스템 설정은 이 숨은
            // 프로그램에 가서 늦게 열렸다. destroy()는 띄운 창도 안 띄운 창도 닫고, 창이 없으면 프로그램이 끝난다
            CardAction::Close => window.destroy(),
        }
    });

    let weak = window.downgrade();
    later.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    let opener = Rc::downgrade(&section);
    enroll.connect_clicked(move |_| {
        if let Some(section) = opener.upgrade() {
            section.open_enroll(false);
        }
    });
    // 창이 사는 동안 묶음과 그 처리기도 산다
    window.connect_destroy(move |_| {
        let _ = (&section, &hidden);
    });
    // Esc는 [나중에 하기]와 같다
    let escape = gtk::ShortcutController::new();
    escape.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::CallbackAction::new(|widget, _| {
            if let Some(window) = widget.downcast_ref::<gtk::Window>() {
                window.close();
            }
            glib::Propagation::Stop
        })),
    ));
    window.add_controller(escape);
}

#[derive(Debug, PartialEq, Eq)]
enum CardAction {
    Show,
    Close,
}

/// 얼굴 서비스의 상태에 따른 카드의 할 일. 등록하지 않았을 때만 보이고, 등록을 마치면(시트를 닫은 뒤 다시 읽은
/// 상태) 닫힌다. 등록 시트를 취소하면 다시 읽어도 등록하지 않은 채라 카드가 남는다
fn card_action(state: FaceState) -> CardAction {
    match state {
        FaceState::NotEnrolled => CardAction::Show,
        FaceState::Unavailable | FaceState::Enrolled => CardAction::Close,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_shows_only_while_no_face_is_set_up() {
        assert_eq!(card_action(FaceState::NotEnrolled), CardAction::Show);
        assert_eq!(card_action(FaceState::Enrolled), CardAction::Close);
        assert_eq!(card_action(FaceState::Unavailable), CardAction::Close);
    }
}
