// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 제어 항목의 모양 (macOS 26): 큰 판 없이 항목마다 유리 하나다. 소형은 동그라미, 중형은 동그라미 옆에 이름과
//! 상태, 대형은 네모 안에 큰 동그라미와 이름, 막대는 한 줄을 다 쓴다. 켜면 동그라미가 하얘지고 기호에 색이 든다.
//! 제어 센터와 제어 항목 편집이 같은 모양을 쓴다.

use std::rc::Rc;

use bunt_i18n::Translations;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};

use crate::{
    context_menu::{self, OpeningPress},
    control_center::Services,
    control_layout::{COLUMNS, Cell, Size},
    controls::{Control, Kind, State, switch_text},
    menu_names,
};

/// 항목 사이의 틈
const GAP: i32 = 12;
/// 크기의 이름 (메시지 ID)
const SIZE_NAMES: [(Size, &str); 3] = [
    (Size::Small, "cc-size-small"),
    (Size::Medium, "cc-size-medium"),
    (Size::Large, "cc-size-large"),
];
/// 크기 메뉴 동작 이름의 앞부분
const ACTIONS: &str = "control";

/// 항목을 놓는 4칸 격자
pub fn grid() -> gtk::Grid {
    gtk::Grid::builder()
        .column_homogeneous(true)
        .row_homogeneous(true)
        .row_spacing(GAP)
        .column_spacing(GAP)
        .css_classes(["control-center"])
        .build()
}

/// 격자의 그 자리에 놓는다
pub fn attach(grid: &gtk::Grid, child: &impl IsA<gtk::Widget>, cell: Cell, size: Size) {
    let (width, height) = size.span();
    debug_assert!(cell.column + width <= COLUMNS);
    grid.attach(
        child,
        cell.column as i32,
        cell.row as i32,
        width as i32,
        height as i32,
    );
}

/// 그린 항목 하나
pub struct Tile {
    pub widget: gtk::Widget,
    /// 상태를 다시 읽어 보인다 (켜고 끄는 항목만)
    refresh: Option<Box<dyn Fn()>>,
}

impl Tile {
    pub fn refresh(&self) {
        if let Some(refresh) = &self.refresh {
            refresh();
        }
    }
}

/// 켜고 끄거나 누르는 항목의 그림과 글
#[derive(Clone)]
struct Face {
    icon: gtk::Image,
    title: Option<gtk::Label>,
    status: Option<gtk::Label>,
}

impl Face {
    /// 단추에 크기에 맞는 짜임을 넣는다
    fn fill(button: &impl IsA<gtk::Button>, size: Size) -> Self {
        let icon = gtk::Image::builder()
            .css_classes(["cc-glyph"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        if size == Size::Small {
            button.set_child(Some(&icon));
            return Self {
                icon,
                title: None,
                status: None,
            };
        }
        // 글이 길어도 칸이 넓어지지 않게 한 글자 너비만 청하고, 남는 자리를 채운다
        let label = |class: &str, lines: i32| {
            gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .width_chars(1)
                .max_width_chars(1)
                .wrap(lines > 1)
                .lines(lines)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes([class])
                .build()
        };
        let title = label("cc-title", 2);
        let status = label("cc-status", 1);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["cc-text"])
            .build();
        text.append(&title);
        text.append(&status);
        let content = gtk::Box::builder().build();
        if size == Size::Large {
            content.set_orientation(gtk::Orientation::Vertical);
            icon.set_halign(gtk::Align::Start);
            text.set_valign(gtk::Align::End);
            text.set_vexpand(true);
        } else {
            text.set_valign(gtk::Align::Center);
        }
        content.append(&icon);
        content.append(&text);
        button.set_child(Some(&content));
        Self {
            icon,
            title: Some(title),
            status: Some(status),
        }
    }

    fn show(
        &self,
        button: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>),
        icon: &str,
        title: &str,
        status: Option<&str>,
    ) {
        self.icon.set_icon_name(Some(icon));
        match &self.title {
            Some(label) => label.set_text(title),
            // 동그라미뿐인 항목은 이름을 도움말과 접근성 이름으로 보인다
            None => {
                button.set_tooltip_text(Some(title));
                button.update_property(&[gtk::accessible::Property::Label(title)]);
            }
        }
        if let Some(label) = &self.status {
            label.set_text(status.unwrap_or_default());
            label.set_visible(status.is_some());
        }
    }
}

/// 이름과 아이콘. 켜고 끄는 항목은 상태에 따라 다르다
fn look(control: &Control, state: Option<&State>, tr: &Translations) -> (String, &'static str) {
    if let Some((name, icon)) = state.and_then(|state| state.instead) {
        return (tr.get(name), icon);
    }
    let icon = match state {
        Some(state) if state.on => control.on_icon.unwrap_or(control.icon),
        _ => control.icon,
    };
    (tr.get(control.name), icon)
}

/// 항목의 이름과 끈 모양의 아이콘 (편집 화면의 갤러리)
pub fn gallery_look(
    control: &Control,
    services: &Services,
    tr: &Translations,
) -> (String, &'static str) {
    let instead = match &control.kind {
        Kind::Switch { read, .. } => read(services, tr).instead,
        _ => None,
    };
    match instead {
        Some((name, icon)) => (tr.get(name), icon),
        None => (tr.get(control.name), control.icon),
    }
}

/// 항목을 그린다. `leave`는 한 번 눌러 하는 항목(스크린샷, 화면 잠금)이 일을 하기 전에 부른다: 제어 센터를 닫는다
pub fn build(
    control: &'static Control,
    size: Size,
    services: &Services,
    tr: &Rc<Translations>,
    leave: impl Fn() + 'static,
) -> Tile {
    let mut classes = vec!["cc-control", size.name()];
    classes.extend(control.tint);
    match &control.kind {
        Kind::Switch { read, set } => {
            let button = gtk::ToggleButton::builder().css_classes(classes).build();
            let face = Face::fill(&button, size);
            let show = {
                let tr = tr.clone();
                move |button: &gtk::ToggleButton, state: &State| {
                    let (title, icon) = look(control, Some(state), &tr);
                    face.show(button, icon, &title, Some(&state.status));
                    button.set_active(state.on);
                    button.set_sensitive(state.usable);
                }
            };
            show(&button, &read(services, tr));
            let show = Rc::new(show);
            let (read, set) = (*read, *set);
            // 눌러 바뀐 모습을 먼저 보이고, 실제로 바뀌면 그 상태를 다시 읽는다(refresh)
            let (shown, setter, texts) = (show.clone(), services.clone(), tr.clone());
            button.connect_clicked(move |button| {
                let on = button.is_active();
                shown(
                    button,
                    &State {
                        on,
                        status: switch_text(&texts, on),
                        ..read(&setter, &texts)
                    },
                );
                set(&setter, on);
            });
            let (weak, services, tr) = (button.downgrade(), services.clone(), tr.clone());
            Tile {
                widget: button.upcast(),
                refresh: Some(Box::new(move || {
                    if let Some(button) = weak.upgrade() {
                        show(&button, &read(&services, &tr));
                    }
                })),
            }
        }
        Kind::Button(press) => {
            let button = gtk::Button::builder()
                .css_classes(classes)
                .sensitive(press.usable())
                .build();
            let (title, icon) = look(control, None, tr);
            Face::fill(&button, size).show(&button, icon, &title, None);
            button.connect_clicked(move |_| {
                leave();
                press.run();
            });
            Tile {
                widget: button.upcast(),
                refresh: None,
            }
        }
        Kind::Slider(build) => {
            let module = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(classes)
                .build();
            module.append(
                &gtk::Label::builder()
                    .label(tr.get(control.name))
                    .xalign(0.0)
                    .css_classes(["cc-title"])
                    .build(),
            );
            if let Some(slider) = build(services, tr) {
                module.append(&slider);
            }
            Tile {
                widget: module.upcast(),
                refresh: None,
            }
        }
    }
}

/// 항목의 단축 메뉴가 부탁하는 일
pub struct Requests {
    /// 이 크기로 바꿔도 제어 센터에 다 들어가는지
    pub fits: Box<dyn Fn(Size) -> bool>,
    pub resize: Box<dyn Fn(Size)>,
    pub remove: Box<dyn Fn()>,
    /// 제어 항목 편집을 연다. 편집 화면 안에서는 없다
    pub edit: Option<Box<dyn Fn()>>,
}

/// 항목의 단축 메뉴를 띄운다: 크기(소형, 중형, 대형), 제거, 제어 항목 편집. `host`는 메뉴가 닫힐 때까지 남아 있는
/// 위젯이다: 크기를 바꾸면 항목을 다시 그려, 항목에 달면 메뉴가 부모를 잃는다
fn open_menu(
    host: &gtk::Widget,
    tile: &gtk::Widget,
    control: &Control,
    size: Size,
    tr: &Translations,
    requests: Requests,
) -> Option<OpeningPress> {
    let bounds = tile.compute_bounds(host)?;
    let group = gio::SimpleActionGroup::new();
    let menu = gio::Menu::new();
    let requests = Rc::new(requests);
    if control.sizes.len() > 1 {
        let sizes = gio::Menu::new();
        for (choice, name) in SIZE_NAMES {
            if !control.sizes.contains(&choice) {
                continue;
            }
            let action = gio::SimpleAction::new_stateful(
                choice.name(),
                None,
                &(choice == size).to_variant(),
            );
            action.set_enabled(choice == size || (requests.fits)(choice));
            let requests = requests.clone();
            action.connect_activate(move |_, _| {
                if choice != size {
                    (requests.resize)(choice);
                }
            });
            group.add_action(&action);
            sizes.append(
                Some(&tr.get(name)),
                Some(&format!("{ACTIONS}.{}", choice.name())),
            );
        }
        menu.append_section(None, &sizes);
    }
    let last = gio::Menu::new();
    let add = |id: &str, name: &str, run: Box<dyn Fn()>| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| run());
        group.add_action(&action);
        last.append(Some(&tr.get(id)), Some(&format!("{ACTIONS}.{name}")));
    };
    let remove = requests.clone();
    add("cc-remove", "remove", Box::new(move || (remove.remove)()));
    if requests.edit.is_some() {
        let requests = requests.clone();
        let edit = move || {
            if let Some(edit) = &requests.edit {
                edit();
            }
        };
        add("cc-edit", "edit", Box::new(edit));
    }
    menu.append_section(None, &last);

    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.insert_action_group(ACTIONS, Some(&group));
    popover.set_parent(host);
    popover.set_has_arrow(false);
    popover.set_position(gtk::PositionType::Bottom);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(
        bounds.x() as i32,
        bounds.y() as i32,
        bounds.width() as i32,
        bounds.height() as i32,
    )));
    menu_names::follow(&popover);
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        // 고른 항목의 동작은 닫힌 뒤에 온다
        glib::idle_add_local_once(move || {
            if popover.parent().is_some() {
                popover.unparent();
            }
        });
    });
    Some(context_menu::popup(&popover))
}

/// 오른쪽 단추와 손가락으로 길게 누르기에 단축 메뉴를 단다. `target`은 누르기를 받는 위젯, `requests`는 메뉴를 열
/// 때마다 부른다
pub fn add_menu(
    target: &gtk::Widget,
    host: &impl IsA<gtk::Widget>,
    control: &'static Control,
    size: Size,
    tr: &Rc<Translations>,
    requests: impl Fn() -> Option<Requests> + 'static,
) {
    let press: Rc<std::cell::RefCell<Option<OpeningPress>>> = Rc::default();
    let open = {
        let (host, tr, press) = (host.as_ref().downgrade(), tr.clone(), press.clone());
        Rc::new(move |tile: &gtk::Widget| {
            if let (Some(host), Some(requests)) = (host.upgrade(), requests()) {
                press.replace(open_menu(&host, tile, control, size, &tr, requests));
            }
        })
    };
    // 메뉴를 연 누르기를 메뉴 밖에서 뗐다. 메뉴가 입력을 잡으면 짝을 잃은 떼기로 온다 (context_menu.rs)
    let ended = move || {
        if let Some(press) = press.borrow().as_ref() {
            press.ended();
        }
    };

    let secondary = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let opener = open.clone();
    secondary.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(tile) = gesture.widget() {
            opener(&tile);
        }
    });
    let release = ended.clone();
    secondary.connect_released(move |_, _, _, _| release());
    let release = ended.clone();
    secondary.connect_unpaired_release(move |_, _, _, _, _| release());
    target.add_controller(secondary);

    // 항목의 누르기보다 먼저 받아, 메뉴를 연 손가락을 떼도 항목이 켜지거나 꺼지지 않게 한다
    let long_press = gtk::GestureLongPress::builder()
        .touch_only(true)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    long_press.connect_pressed(move |gesture, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(tile) = gesture.widget() {
            open(&tile);
        }
    });
    long_press.connect_end(move |_, _| ended());
    target.add_controller(long_press);
}
