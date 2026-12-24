// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 제어 센터 (macOS 26). 메뉴 막대의 제어 센터 아이콘을 누르면 제어 항목이 판 없이 하나씩 유리로 떠 있다. 놓은 항목과
//! 차례, 크기는 사용자가 정한다: 아래의 제어 항목 편집(control_editor.rs)이나 항목의 단축 메뉴로 바꾼다. 항목의 목록은
//! controls.rs, 모양은 control_tile.rs에 있다. 장치나 서비스가 없는 항목은 빠진다. 방해 금지 중에는 메뉴 막대에 달
//! 아이콘이 보인다.

use std::{cell::RefCell, rc::Rc};

use bunt_i18n::Translations;
use gtk4::{self as gtk, gio, prelude::*};

use crate::{
    bluetooth::Bluetooth,
    control_editor::{self, Place},
    control_layout::{self, Cell, Layout, Size},
    control_tile::{self, Requests, Tile},
    controls::{self, Control},
    extras::{self, Menu},
    interface_settings,
    network::Network,
    power::Power,
    sound::Sound,
    stay_awake::StayAwake,
};

const ICON: &str = "org.buntos.ControlCenter-symbolic";
const FOCUS_ICON: &str = "org.buntos.Focus-symbolic";
/// 알림 배너를 보일지 (끄면 방해 금지). GNOME 공용 설정이라 다른 데스크톱 도구와 같은 값이다
const NOTIFICATIONS_SCHEMA: &str = "org.gnome.desktop.notifications";

/// 제어 센터가 다루는 상태들
#[derive(Clone)]
pub struct Services {
    pub network: Network,
    pub bluetooth: Bluetooth,
    pub power: Power,
    pub sound: Sound,
    pub stay_awake: StayAwake,
}

pub fn notification_settings() -> Option<gio::Settings> {
    gio::SettingsSchemaSource::default()?.lookup(NOTIFICATIONS_SCHEMA, true)?;
    Some(gio::Settings::new(NOTIFICATIONS_SCHEMA))
}

/// 방해 금지 중인지
pub fn do_not_disturb() -> bool {
    notification_settings().is_some_and(|settings| !settings.boolean("show-banners"))
}

pub fn set_do_not_disturb(on: bool) {
    if let Some(settings) = notification_settings()
        && let Err(err) = settings.set_boolean("show-banners", !on)
    {
        eprintln!("bunt-shell: failed to change Do Not Disturb: {err}");
    }
}

pub fn dark_mode() -> bool {
    interface_settings().is_some_and(|settings| settings.string("color-scheme") == "prefer-dark")
}

pub fn set_dark_mode(on: bool) {
    let scheme = if on { "prefer-dark" } else { "default" };
    if let Some(settings) = interface_settings()
        && let Err(err) = settings.set_string("color-scheme", scheme)
    {
        eprintln!("bunt-shell: failed to change the appearance: {err}");
    }
}

/// 메뉴 막대 단추 하나의 제어 센터
struct Center {
    app: gtk::Application,
    tr: Rc<Translations>,
    services: Services,
    menu: Menu,
    /// 지금 그려 둔 항목들. 상태가 밖에서 바뀌면 다시 읽는다
    tiles: RefCell<Vec<Tile>>,
}

impl Center {
    fn fill(self: &Rc<Self>) {
        let grid = control_tile::grid();
        // 항목이 왼쪽 칸에만 있어도 네 칸 너비를 지킨다. 칸이 모자라면 항목이 남는 너비로 늘어난다
        let row = gtk::Box::builder().can_target(false).build();
        control_tile::attach(&grid, &row, Cell { column: 0, row: 0 }, Size::Wide);
        let shown = controls::shown(&controls::load_layout(), &self.services);
        let sizes: Vec<Size> = shown.iter().map(|(_, size)| *size).collect();
        let (cells, _) = control_layout::place(&sizes);
        let mut tiles = Vec::new();
        for ((control, size), cell) in shown.into_iter().zip(cells) {
            let popover = self.menu.popover().clone();
            let tile = control_tile::build(control, size, &self.services, &self.tr, move || {
                popover.popdown();
            });
            let (weak, weak_grid) = (Rc::downgrade(self), grid.downgrade());
            control_tile::add_menu(
                &tile.widget,
                self.menu.content(),
                control,
                size,
                &self.tr,
                move || Some(weak.upgrade()?.requests(control, &weak_grid.upgrade()?)),
            );
            // 격자는 같은 줄 단추들의 글 기준선을 맞춰, 소형과 중형이 섞인 줄이 64px보다 커진다. 겹침 위젯은 기준선을
            // 알리지 않는다
            let holder = gtk::Overlay::builder().child(&tile.widget).build();
            control_tile::attach(&grid, &holder, cell, size);
            tiles.push(tile);
        }
        self.menu.append(&grid);
        self.tiles.replace(tiles);

        let edit = gtk::Button::builder()
            .label(self.tr.get("cc-edit"))
            .halign(gtk::Align::Center)
            .css_classes(["cc-edit"])
            .build();
        let weak = Rc::downgrade(self);
        edit.connect_clicked(move |_| {
            if let Some(center) = weak.upgrade() {
                center.edit(&grid);
            }
        });
        self.menu.append(&edit);
    }

    /// 상태가 밖에서 바뀌었다. 열려 있으면 항목들이 다시 읽는다 (닫혀 있으면 열 때 새로 그린다)
    fn refresh(&self) {
        if self.menu.popover().is_mapped() {
            for tile in self.tiles.borrow().iter() {
                tile.refresh();
            }
        }
    }

    /// 놓은 항목을 고쳐 설정에 적고, 열린 채로 다시 그린다
    fn change(&self, change: impl FnOnce(&mut Layout)) {
        let mut layout = controls::load_layout();
        change(&mut layout);
        controls::save_layout(&layout);
        self.menu.refill();
    }

    /// 항목의 단축 메뉴가 하는 일
    fn requests(self: &Rc<Self>, control: &'static Control, grid: &gtk::Grid) -> Requests {
        let id = control.id;
        let (fitting, resizing, removing) = (self.clone(), self.clone(), self.clone());
        let (editing, grid) = (self.clone(), grid.clone());
        Requests {
            fits: Box::new(move |size| {
                let mut layout = controls::load_layout();
                layout.resize(id, size);
                controls::fits(&layout, &fitting.services)
            }),
            resize: Box::new(move |size| resizing.change(|layout| layout.resize(id, size))),
            remove: Box::new(move || removing.change(|layout| layout.remove(id))),
            edit: Some(Box::new(move || editing.edit(&grid))),
        }
    }

    /// 제어 항목 편집을 연다. 항목들은 지금 보이던 자리에 그대로 있다
    fn edit(&self, grid: &gtk::Grid) {
        let popover = self.menu.popover();
        let place = Place::of(popover, grid);
        popover.popdown();
        control_editor::open(&self.app, &self.tr, &self.services, place);
    }
}

pub fn extra(
    app: &gtk::Application,
    tr: &Rc<Translations>,
    services: &Services,
) -> gtk::MenuButton {
    let image = gtk::Image::from_icon_name(ICON);
    let menu = Menu::new();
    menu.popover().add_css_class("control-center-popover");
    let button = extras::button(&image, &menu, &tr.get("cc-title"));
    let center = Rc::new(Center {
        app: app.clone(),
        tr: tr.clone(),
        services: services.clone(),
        menu: menu.clone(),
        tiles: RefCell::default(),
    });
    let weak = Rc::downgrade(&center);
    controls::subscribe(services, move || {
        if let Some(center) = weak.upgrade() {
            center.refresh();
        }
    });
    menu.on_show(move |_| {
        center.services.sound.refresh();
        center.fill();
    });
    button
}

/// 방해 금지 중에만 보이는 달 아이콘. 누르면 끌 수 있다
pub fn focus_extra(tr: &Rc<Translations>) -> gtk::MenuButton {
    let image = gtk::Image::from_icon_name(FOCUS_ICON);
    let menu = Menu::new();
    let button = extras::button(&image, &menu, &tr.get("cc-focus"));
    let title = tr.get("cc-focus");
    menu.on_show(move |menu| {
        menu.title_switch(&title, do_not_disturb(), set_do_not_disturb);
    });
    let Some(settings) = notification_settings() else {
        button.set_visible(false);
        return button;
    };
    button.set_visible(!settings.boolean("show-banners"));
    let shown = button.clone();
    let keep = settings.clone();
    settings.connect_changed(Some("show-banners"), move |settings, _| {
        let _ = &keep;
        shown.set_visible(!settings.boolean("show-banners"));
    });
    button
}
