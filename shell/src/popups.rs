// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 팝오버를 겹쳐 띄우지 않게 한다.
//!
//! GTK(4.24.1, `gdk_wayland_surface_present_popup`)는 밖을 누르면 닫히는 팝오버를 띄울 때 먼저 입력을 잡고
//! (`gdk_seat_grab`) 그다음 화면에 올린다. 다른 팝오버가 떠 있으면 올리기를 그만두는데("Tried to map a grabbing
//! popup with a non-top most parent") 잡은 것은 놓지 않는다: 놓는 곳(`gdk_wayland_popup_hide_surface`)은 화면에
//! 올린 팝오버만 놓는다. 남은 잡기는 그 뒤의 모든 누르기를 "팝오버 밖을 눌렀다"로 보고 버린다
//! (`check_autohide`). 그러면 Dock도 메뉴 막대도 눌리지 않고, 포인터 움직임은 그대로라 도움말만 뜬다. 셸을 다시
//! 띄울 때까지 풀리지 않는다 (TB375FC, 2026-11-17).
//!
//! 사람의 누르기로는 겹치지 않는다. 열린 팝오버 밖을 누르면 GTK가 그것을 닫고 그 누르기를 버리기 때문이다.
//! 겹치는 것은 누르기 없이 여는 길이고, 셸에는 하나 있다: 메뉴 막대에서 포인터를 옮겨 메뉴를 넘길 때(menubar.rs의
//! HoverSwitch). 포인터가 항목 여럿을 한꺼번에 지나가면 넘기기가 겹쳐, 방금 연 메뉴가 떠 있는 채로 다음 메뉴를
//! 띄웠다. 에이전트로는 겹치지 않는다: 이 단추들에는 접근성 동작이 없어 포인터로 누르고, 사람이 연 메뉴가 떠 있는
//! 동안에는 컴포지터가 그 누르기를 거절한다. 그래도 누르기 없이 여는 길이 하나라도 더 생기면 같은 일이 나므로,
//! 팝오버를 띄우는 곳마다 그 직전에 떠 있는 다른 팝오버를 닫는다.
//!
//! 같은 잡기가 남는 길이 하나 더 있다: 메뉴가 떠 있는 채로 화면이 붙거나 빠질 때다. 그 길은
//! [`close_on_monitor_changes`]가 막는다.

use gtk4::{self as gtk, gdk, prelude::*};

/// 화면 목록이 바뀌면 셸에 떠 있는 팝오버를 모두 닫는다. 레이어 창을 하나라도 만들기 전에 한 번 부른다.
///
/// gtk4-layer-shell(1.3.0, `monitors_changed`)은 화면 목록이 바뀌면 화면을 정하지 않은 레이어 창(배경, 메뉴
/// 막대, Dock, 데스크탑)을 모두 다시 띄운다: 창을 unrealize하고 바로 map한다. 그 창에 메뉴가 떠 있으면 GTK는 그
/// 메뉴도 다시 띄우는데, 창의 자식을 창보다 먼저 띄운다(`gtk_window_map`이 자식을 map한 뒤에
/// `gtk_window_present_toplevel`을 부른다). 그때 창은 아직 화면에 오르지 않아 메뉴를 올리지 못하고
/// (`gdk_wayland_surface_create_xdg_popup`이 경고 없이 그만둔다) 잡기만 남는다. 위에 적은 것과 같은 잡기다. 메뉴
/// 막대는 메뉴가 떠 있다고 여겨 포인터만 지나가도 메뉴를 넘겨 열고, 그 메뉴들이 모두 닫히면 그 뒤로는 셸의 어느
/// 곳도 눌리지 않는다 (TB375FC, 2026-12-08). 클램쉘 모드에서는 덮개를 닫고 열 때마다 내장 화면이 목록에서
/// 빠졌다가 들어와 자주 일어났다. 바깥 모니터를 꽂거나 뽑을 때도 같다.
///
/// 그래서 gtk4-layer-shell보다 먼저 같은 신호를 받아 메뉴를 닫는다. 창을 다시 띄울 때 닫힌 메뉴는 다시 띄우지
/// 않는다. GObject는 신호를 들은 차례대로 부르고 gtk4-layer-shell은 첫 레이어 창을 만들 때 듣기 시작하므로, 이것을
/// 그보다 먼저 불러야 한다 (main.rs의 activate 맨 앞)
pub fn close_on_monitor_changes(display: &gdk::Display) {
    display
        .monitors()
        .connect_items_changed(|_, _, _, _| close_shown());
}

/// 보이기로 되어 있는 팝오버를 모두 닫는다. 하위 메뉴부터 닫는다: 바깥 것만 닫으면 GTK는 안쪽 것을 화면에서 내릴
/// 뿐 보이기로 둔 채 남겨, 바깥 것을 다시 열 때 안쪽 것도 다시 띄운다
fn close_shown() {
    for popover in shown_popovers().into_iter().rev() {
        popover.popdown();
    }
}

/// 셸의 모든 창에서 보이기로 되어 있는 팝오버. 화면에 올랐는지는 보지 않는다: 창을 다시 띄울 때 GTK가 다시
/// 띄우는 것은 이것들이다. 바깥 것이 먼저 나온다
fn shown_popovers() -> Vec<gtk::Popover> {
    fn walk(widget: &gtk::Widget, found: &mut Vec<gtk::Popover>) {
        if let Some(popover) = widget
            .downcast_ref::<gtk::Popover>()
            .filter(|popover| popover.is_visible())
        {
            found.push(popover.clone());
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            walk(&widget, found);
            child = widget.next_sibling();
        }
    }
    let mut found = Vec::new();
    for toplevel in gtk::Window::list_toplevels() {
        walk(&toplevel, &mut found);
    }
    found
}

/// `button`의 메뉴가 뜨기 직전에 떠 있는 다른 팝오버를 닫고 `before`를 부른다. 누르기, `popup()`, 접근성 동작이
/// 모두 이 길을 지난다(GtkMenuButton의 create-popup)
pub fn guard_with(button: &gtk::MenuButton, before: impl Fn(&gtk::MenuButton) + 'static) {
    let watched = std::cell::Cell::new(false);
    button.set_create_popup_func(move |button| {
        match button.popover() {
            Some(popover) => {
                close_others(&popover);
                drop_in(&popover, &watched);
            }
            None => close_all(),
        }
        before(button);
    });
}

/// 메뉴가 단추에서 아래로 내려오며 나타난다 (style.css의 menu-drop-in). 닫힐 때 클래스를 떼어 다음에 열 때 다시
/// 움직이게 한다. `watched`는 닫힘을 한 번만 듣게 한다
fn drop_in(popover: &gtk::Popover, watched: &std::cell::Cell<bool>) {
    popover.add_css_class("drop-in");
    if !watched.replace(true) {
        popover.connect_closed(|popover| popover.remove_css_class("drop-in"));
    }
}

/// [`guard_with`]와 같되 더 할 일이 없다
pub fn guard(button: &gtk::MenuButton) {
    guard_with(button, |_| {});
}

/// `popover`를 띄우기 직전에 부른다. 떠 있는 다른 팝오버를 닫는다. `popover`가 들어 있는 팝오버(하위 메뉴의 부모)는
/// 둔다
pub fn close_others(popover: &gtk::Popover) {
    for open in open_popovers() {
        if open != *popover && !popover.is_ancestor(&open) {
            open.popdown();
        }
    }
}

fn close_all() {
    for open in open_popovers() {
        open.popdown();
    }
}

/// 셸의 모든 창에서 떠 있는 팝오버. 바깥 것이 먼저 나온다
fn open_popovers() -> Vec<gtk::Popover> {
    let mut found = Vec::new();
    for toplevel in gtk::Window::list_toplevels() {
        collect(&toplevel, &mut found);
    }
    found
}

fn collect(widget: &gtk::Widget, found: &mut Vec<gtk::Popover>) {
    if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
        if !popover.is_mapped() {
            return;
        }
        found.push(popover.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        collect(&widget, found);
        child = widget.next_sibling();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk4::glib;

    fn wait(done: &dyn Fn() -> bool) -> bool {
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !done() && std::time::Instant::now() < deadline {
            context.iteration(false);
        }
        done()
    }

    /// 누르기 없이 연 팝업의 잡기는 컴포지터가 바로 닫으므로, 시험에서는 잡지 않는 팝오버로 본다
    fn popover(child: &impl IsA<gtk::Widget>) -> gtk::Popover {
        let popover = gtk::Popover::builder().child(child).build();
        popover.set_autohide(false);
        popover
    }

    /// GTK는 처음 초기화한 스레드에서만 쓸 수 있어(menu_names의 시험) GTK 시험은 저마다 따로 띄운 프로세스에서
    /// 돈다. 그 프로세스 안이면 참을 돌려준다. 밖이면 `test`만 도는 프로세스를 띄워 기다리고 그 결과를 확인한다
    fn in_own_process(test: &str) -> bool {
        const INSIDE: &str = "BUNT_SHELL_TEST_POPUPS_PROCESS";
        if std::env::var_os(INSIDE).is_some() {
            return true;
        }
        // 출력은 파이프가 아니라 파일로 받는다 (input_mode의 시험과 같은 까닭). 시험들이 한 프로세스의 스레드로 같이
        // 돌므로 파일 이름에 시험 이름을 넣는다
        let name = test.rsplit("::").next().unwrap_or(test);
        let log = std::env::temp_dir().join(format!(
            "bunt-shell-popups-test-{}-{name}.log",
            std::process::id()
        ));
        let file = std::fs::File::create(&log).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(INSIDE, "1")
            .env("GSK_RENDERER", "cairo")
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .status()
            .unwrap();
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        assert!(status.success(), "{output}");
        false
    }

    /// 화면이 없으면 건너뛴다
    #[test]
    fn opening_a_menu_closes_the_other_ones_but_not_its_parent() {
        if !in_own_process("popups::tests::opening_a_menu_closes_the_other_ones_but_not_its_parent")
        {
            return;
        }
        if gtk::init().is_err() {
            eprintln!("no display: skipping the popover test");
            return;
        }
        let window = gtk::Window::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        window.set_child(Some(&row));
        // 메뉴 단추 둘과, 첫 메뉴 안의 단추(하위 메뉴)
        let inner = gtk::MenuButton::builder().label("inner").build();
        let inner_menu = popover(&gtk::Label::new(Some("inner menu")));
        inner.set_popover(Some(&inner_menu));
        let first_menu = popover(&inner);
        let second_menu = popover(&gtk::Label::new(Some("second menu")));
        let first = gtk::MenuButton::builder()
            .label("first")
            .popover(&first_menu)
            .build();
        let second = gtk::MenuButton::builder()
            .label("second")
            .popover(&second_menu)
            .build();
        for button in [&first, &second, &inner] {
            guard(button);
        }
        row.append(&first);
        row.append(&second);
        window.present();
        assert!(wait(&|| first.is_mapped()), "the window did not open");

        first.popup();
        assert!(
            wait(&|| first_menu.is_mapped()),
            "the first menu did not open"
        );
        // 하위 메뉴를 열어도 부모 메뉴는 남는다
        inner.popup();
        assert!(
            wait(&|| inner_menu.is_mapped()),
            "the inner menu did not open"
        );
        assert!(first_menu.is_mapped());
        assert_eq!(open_popovers(), [first_menu.clone(), inner_menu.clone()]);
        // 누르기 없이 다른 메뉴를 열면(포인터로 넘기기, 접근성 동작) 떠 있던 것들이 먼저 닫힌다
        second.popup();
        assert!(
            wait(&|| second_menu.is_mapped()),
            "the second menu did not open"
        );
        assert!(wait(&|| !first_menu.is_mapped() && !inner_menu.is_mapped()));
        assert!(!first.is_active());
        assert_eq!(open_popovers(), std::slice::from_ref(&second_menu));
        // 직접 띄우는 팝오버도 같다
        let loose = popover(&gtk::Label::new(Some("loose")));
        loose.set_parent(&row);
        close_others(&loose);
        loose.popup();
        assert!(wait(&|| loose.is_mapped() && !second_menu.is_mapped()));
        assert_eq!(open_popovers(), std::slice::from_ref(&loose));
        loose.popdown();
        loose.unparent();
        window.destroy();
    }

    /// 메뉴와 하위 메뉴가 떠 있는 채로 화면 목록이 바뀌면, gtk4-layer-shell이 창을 다시 띄우기 전에 둘 다 닫히고
    /// 다시 띄운 뒤에도 닫혀 있다. 화면이 없으면 건너뛴다
    #[test]
    fn menus_close_before_a_monitor_change_maps_the_windows_again() {
        if !in_own_process(
            "popups::tests::menus_close_before_a_monitor_change_maps_the_windows_again",
        ) {
            return;
        }
        if gtk::init().is_err() {
            eprintln!("no display: skipping the monitor change test");
            return;
        }
        let display = gdk::Display::default().unwrap();
        // 셸처럼 gtk4-layer-shell보다 먼저 듣는다
        close_on_monitor_changes(&display);
        let window = gtk::Window::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        window.set_child(Some(&row));
        let inner = gtk::MenuButton::builder().label("inner").build();
        let inner_menu = popover(&gtk::Label::new(Some("inner menu")));
        inner.set_popover(Some(&inner_menu));
        let menu = popover(&inner);
        let button = gtk::MenuButton::builder()
            .label("menu")
            .popover(&menu)
            .build();
        row.append(&button);
        window.present();
        assert!(wait(&|| button.is_mapped()), "the window did not open");
        button.popup();
        assert!(wait(&|| menu.is_mapped()), "the menu did not open");
        inner.popup();
        assert!(
            wait(&|| inner_menu.is_mapped()),
            "the inner menu did not open"
        );
        assert_eq!(shown_popovers(), [menu.clone(), inner_menu.clone()]);

        // gtk4-layer-shell이 하는 것(gtk_layer_surface_remap): 창을 unrealize하고, 떠 있었으면 다시 map한다.
        // 그때 메뉴가 어땠는지 적는다
        let seen = std::rc::Rc::new(std::cell::Cell::new(None));
        let remap = {
            let (window, menu, inner_menu, seen) = (
                window.clone(),
                menu.clone(),
                inner_menu.clone(),
                seen.clone(),
            );
            display.monitors().connect_items_changed(move |_, _, _, _| {
                seen.set(Some((menu.is_visible(), inner_menu.is_visible())));
                let was_mapped = window.is_mapped();
                WidgetExt::unrealize(&window);
                if was_mapped {
                    WidgetExt::map(&window);
                }
            })
        };
        // 화면이 붙거나 빠진 것처럼 목록의 바뀜을 알린다
        display.monitors().items_changed(0, 0, 0);
        assert_eq!(
            seen.get(),
            Some((false, false)),
            "a menu was still open when the window was mapped again"
        );
        assert!(window.is_mapped());
        assert!(!menu.is_visible() && !menu.is_mapped());
        assert!(!inner_menu.is_visible() && !inner_menu.is_mapped());
        assert!(shown_popovers().is_empty());
        display.monitors().disconnect(remap);

        // 다시 띄운 창에서 메뉴를 다시 열 수 있고, 하위 메뉴는 따라 열리지 않는다
        button.popup();
        assert!(
            wait(&|| menu.is_mapped() && menu.surface().is_some_and(|surface| surface.is_mapped())),
            "the menu did not open again"
        );
        assert!(!inner_menu.is_visible());
        menu.popdown();
        window.destroy();
    }
}
