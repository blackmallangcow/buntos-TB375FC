// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 제어 항목 편집 (macOS 26). 제어 센터 아래의 단추나 항목의 단축 메뉴로 연다. 오른쪽에는 놓은 항목이 제어 센터와 같은
//! 자리에, 왼쪽에는 더할 수 있는 항목의 갤러리가 있다.
//!
//! - 더하기: 갤러리의 항목을 누르면 끝에 놓인다. 이미 놓은 것과 자리가 모자라 들어가지 않는 것은 흐리다
//! - 빼기: 항목 왼쪽 위의 − 단추
//! - 옮기기: 끌면 다른 항목이 비켜난다
//! - 크기: 항목의 오른쪽 아래 모서리에 걸친 손잡이를 끈다(iPadOS 26. macOS에는 없다). 단축 메뉴(오른쪽 단추, 손가락으로
//!   길게 누르기)에서도 고른다
//!
//! 고칠 때마다 바로 설정에 적으므로 취소는 없다. 완료, Esc, 바깥 누르기가 모두 닫기다. 메뉴 막대의 메뉴는 키보드를 받지
//! 못하고 밖을 누르면 닫히므로 제어 센터 안이 아니라 따로 띄운 창에서 고친다.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use bunt_i18n::{FluentArgs, Translations};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::LayerShell;

use crate::{
    control_center::{Services, dark_mode},
    control_layout::{self, COLUMNS, Cell as Slot, Layout, ROWS, Size},
    control_tile::{self, Requests},
    controls::{self, CONTROLS, Control, Group},
    launcher,
};

const WINDOW_NAME: &str = "bunt-control-editor";
/// 놓은 항목 둘레의 여백. 그림자와 − 단추가 스크롤 영역의 경계에서 잘리지 않게 한다
const EDGE: i32 = 16;
/// 갤러리의 너비와 높이. 화면이 작으면 줄인다
const GALLERY_SIZE: (i32, i32) = (716, 620);
/// 갤러리와 화면 가장자리(메뉴 막대), 놓은 항목 사이의 틈
const MARGIN: i32 = 44;
/// 이만큼 움직여야 끌기다
const DRAG_THRESHOLD: f64 = 8.0;

/// 제어 센터의 항목들이 화면에 놓인 자리
pub struct Place {
    monitor: Option<gdk::Monitor>,
    /// 화면 오른쪽 위에서 항목들의 오른쪽 위까지
    top: i32,
    right: i32,
    width: i32,
}

impl Place {
    /// 떠 있는 제어 센터에서 읽는다
    pub fn of(popover: &gtk::Popover, grid: &gtk::Grid) -> Self {
        let monitor = popover
            .native()
            .and_then(|native| native.surface())
            .and_then(|surface| surface.display().monitor_at_surface(&surface));
        let screen = monitor
            .as_ref()
            .map_or(0, |monitor| monitor.geometry().width());
        let popup = popover.surface().and_downcast::<gdk::Popup>();
        let bounds = grid.compute_bounds(popover);
        let (Some(popup), Some(bounds)) = (popup, bounds) else {
            return Self {
                monitor,
                top: MARGIN,
                right: EDGE,
                width: grid.width(),
            };
        };
        let (dx, dy) = popover.surface_transform();
        let left = popup.position_x() + (f64::from(bounds.x()) + dx).round() as i32;
        let width = bounds.width().round() as i32;
        Self {
            monitor,
            top: popup.position_y() + (f64::from(bounds.y()) + dy).round() as i32,
            right: (screen - left - width).max(0),
            width,
        }
    }
}

/// 놓은 항목 하나: 그림과 그 위의 − 단추, 크기 조절 손잡이
struct Placed {
    control: &'static Control,
    size: Size,
    slot: Slot,
    holder: gtk::Overlay,
    /// 크기가 하나뿐인 항목(막대)에는 없다
    corner: Option<gtk::Image>,
}

/// 끌고 있는 항목
struct Drag {
    id: &'static str,
    /// 포인터를 따라다니는 그림과, 누른 곳에서 그림의 왼쪽 위까지
    ghost: gtk::Picture,
    grip: (f64, f64),
    /// 마지막으로 본 칸과, 마지막으로 비켜난 항목. 비켜난 항목이 아직 포인터 아래면 다시 바꾸지 않는다
    slot: Option<Slot>,
    pushed: Option<&'static str>,
}

/// 모서리를 끌고 있는 항목
struct Resize {
    id: &'static str,
    /// 처음 크기, 지금 고른 크기, 자리가 있어 고를 수 있는 크기들
    from: Size,
    size: Size,
    sizes: Vec<Size>,
    /// 처음에 놓여 있던 자리와 격자의 오른쪽 끝 (float의 좌표), 한 칸의 너비와 높이(틈까지)
    bounds: gtk::graphene::Rect,
    right: f64,
    pitch: (f64, f64),
    /// 오른쪽으로 끈 만큼에 곱한다. 격자의 오른쪽 끝에서는 화면 끝이 가까워 한 칸을 다 끌지 못하므로, 화면 끝까지 끌면 한
    /// 칸이 되게 한다. 자리가 넉넉하면 1이다
    reach: f64,
    /// 포인터를 따라 늘고 주는 그림과, 그 안에서 고른 크기의 항목이 들어가는 곳
    ghost: gtk::Overlay,
    clip: gtk::ScrolledWindow,
}

/// 갤러리의 항목 하나
struct Entry {
    control: &'static Control,
    name: String,
    button: gtk::Button,
    cell: gtk::FlowBoxChild,
}

struct Editor {
    window: gtk::ApplicationWindow,
    tr: Rc<Translations>,
    services: Services,
    layout: RefCell<Layout>,
    grid: gtk::Grid,
    placed: RefCell<Vec<Placed>>,
    /// 끄는 그림이 떠다니는 층
    float: gtk::Fixed,
    drag: RefCell<Option<Drag>>,
    resize: RefCell<Option<Resize>>,
    entries: RefCell<Vec<Entry>>,
    /// 분류마다의 묶음 (제목과 항목)
    sections: RefCell<Vec<(Group, gtk::Box)>>,
    empty: gtk::Label,
    /// 고른 분류 (None이면 모두)와 소문자 검색어
    group: Cell<Option<Group>>,
    query: RefCell<String>,
}

/// 편집 화면을 띄운다
pub fn open(app: &gtk::Application, tr: &Rc<Translations>, services: &Services, place: Place) {
    let window = launcher::overlay_window(app, WINDOW_NAME);
    window.set_monitor(place.monitor.as_ref());
    if dark_mode() {
        window.add_css_class("dark");
    }
    let editor = Rc::new(Editor {
        window: window.clone(),
        tr: tr.clone(),
        services: services.clone(),
        layout: RefCell::new(controls::load_layout()),
        grid: control_tile::grid(),
        placed: RefCell::default(),
        float: gtk::Fixed::builder().can_target(false).build(),
        drag: RefCell::default(),
        resize: RefCell::default(),
        entries: RefCell::default(),
        sections: RefCell::default(),
        empty: gtk::Label::builder()
            .label(tr.get("cc-no-results"))
            .vexpand(true)
            .visible(false)
            .css_classes(["launcher-empty"])
            .build(),
        group: Cell::new(None),
        query: RefCell::default(),
    });

    let search = editor.search();
    let gallery = editor.gallery(&search);
    let (width, margin) = gallery_size(&place);
    gallery.set_size_request(width, -1);
    gallery.set_margin_top(margin);
    gallery.set_margin_bottom(margin);
    gallery.set_halign(gtk::Align::Center);
    gallery.set_hexpand(true);

    let board = editor.board();
    // 글이 남는 자리를 채우려 해도 제어 센터와 같은 너비로 둔다
    board.set_size_request(place.width + 2 * EDGE, -1);
    board.set_hexpand(false);
    board.set_margin_top((place.top - EDGE).max(0));
    board.set_margin_end((place.right - EDGE).max(0));
    let content = gtk::Box::builder().build();
    content.append(&gallery);
    content.append(&board);
    let root = gtk::Overlay::builder().child(&content).build();
    root.add_overlay(&editor.float);
    window.set_child(Some(&root));
    editor.redraw();
    editor.filter();

    // 바깥을 누르면 닫는다. 갤러리와 놓은 항목이 아닌 곳은 모두 바깥이다
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (weak, inside) = (Rc::downgrade(&editor), [gallery.clone(), board.clone()]);
    click.connect_pressed(move |gesture, _, x, y| {
        let picked = gesture
            .widget()
            .and_then(|root| root.pick(x, y, gtk::PickFlags::DEFAULT));
        let inside = picked.is_some_and(|picked| {
            inside
                .iter()
                .any(|area| &picked == area || picked.is_ancestor(area))
        });
        if !inside && let Some(editor) = weak.upgrade() {
            editor.close();
        }
    });
    window.add_controller(click);
    // Esc는 검색 칸의 글을 먼저 지우고, 비었으면 닫는다
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (weak, field) = (Rc::downgrade(&editor), search.clone());
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(editor) = weak.upgrade().filter(|_| key == gdk::Key::Escape) else {
            return glib::Propagation::Proceed;
        };
        if field.text().is_empty() {
            editor.close();
        } else {
            field.set_text("");
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);

    launcher::prepare_search(&window, &search);
    window.present();
    launcher::focus_search(&window, &search);
    // 처리기는 약한 참조만 든다. 창이 사는 동안 함께 산다
    window.connect_destroy(move |_| {
        let _ = &editor;
    });
}

/// 갤러리의 너비와 위아래 여백
fn gallery_size(place: &Place) -> (i32, i32) {
    let (width, height) = GALLERY_SIZE;
    let Some(screen) = place.monitor.as_ref().map(|monitor| monitor.geometry()) else {
        return (width, MARGIN);
    };
    let room = screen.width() - place.width - place.right - 2 * MARGIN;
    let margin = ((screen.height() - height) / 2).max(MARGIN);
    (width.min(room).max(0), margin)
}

impl Editor {
    /// 창이 열려 있는 채로 처리기가 도는 중일 수 있어 다음 차례에 없앤다
    fn close(&self) {
        let window = self.window.clone();
        glib::idle_add_local_once(move || window.destroy());
    }

    /// 놓은 항목을 고쳐 설정에 적고 다시 그린다
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Layout)) {
        change(&mut self.layout.borrow_mut());
        self.commit();
    }

    fn commit(self: &Rc<Self>) {
        controls::save_layout(&self.layout.borrow());
        self.redraw();
        self.update_room();
    }

    /// 그 항목을 이 크기로 바꿔도 제어 센터에 다 들어가는지
    fn fits_as(&self, id: &str, size: Size) -> bool {
        let mut layout = self.layout.borrow().clone();
        layout.resize(id, size);
        controls::fits(&layout, &self.services)
    }

    /// 지금 크기와, 자리가 있어 바꿀 수 있는 크기들
    fn choices(&self, control: &Control, size: Size) -> Vec<Size> {
        control
            .sizes
            .iter()
            .copied()
            .filter(|choice| *choice == size || self.fits_as(control.id, *choice))
            .collect()
    }

    // 놓은 항목

    /// 놓은 항목들이 든 스크롤 영역. 화면 키보드가 뜨거나 화면이 작아 다 들어가지 않으면 휠로 넘긴다
    fn board(self: &Rc<Self>) -> gtk::Widget {
        self.grid.set_margin_top(EDGE);
        self.grid.set_margin_bottom(EDGE);
        self.grid.set_margin_start(EDGE);
        self.grid.set_margin_end(EDGE);
        self.grid.set_valign(gtk::Align::Start);
        self.add_drag();
        gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .propagate_natural_height(true)
            .kinetic_scrolling(false)
            .valign(gtk::Align::Start)
            .child(&self.grid)
            .build()
            .upcast()
    }

    /// 놓은 항목을 모두 새로 그린다
    fn redraw(self: &Rc<Self>) {
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        let shown = controls::shown(&self.layout.borrow(), &self.services);
        let slots = place(&shown);
        let placed: Vec<Placed> = shown
            .into_iter()
            .zip(slots)
            .map(|((control, size), slot)| {
                let holder = self.holder(control, size);
                let corner = (control.sizes.len() > 1).then(corner);
                if let Some(corner) = &corner {
                    corner.set_cursor_from_name(Some("nwse-resize"));
                    holder.add_overlay(corner);
                }
                Placed {
                    control,
                    size,
                    slot,
                    holder,
                    corner,
                }
            })
            .collect();
        for item in &placed {
            control_tile::attach(&self.grid, &item.holder, item.slot, item.size);
        }
        self.placed.replace(placed);
        self.fill_empty();
    }

    /// 항목 하나. 그림은 누를 수 없고, 왼쪽 위의 − 단추와 오른쪽 아래의 손잡이만 눌린다
    fn holder(self: &Rc<Self>, control: &'static Control, size: Size) -> gtk::Overlay {
        let tile = control_tile::build(control, size, &self.services, &self.tr, || {});
        tile.widget.set_can_target(false);
        tile.widget.set_can_focus(false);
        let holder = gtk::Overlay::builder().child(&tile.widget).build();
        let (name, _) = control_tile::gallery_look(control, &self.services, &self.tr);
        let mut args = FluentArgs::new();
        args.set("name", name);
        let label = self.tr.get_with("cc-remove-item", &args);
        let remove = gtk::Button::builder()
            .child(&badge("list-remove-symbolic"))
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .css_classes(["cc-remove"])
            .build();
        remove.update_property(&[gtk::accessible::Property::Label(&label)]);
        let weak = Rc::downgrade(self);
        remove.connect_clicked(move |_| {
            // 이 단추가 사라지므로 처리기가 끝난 뒤에 고친다
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(editor) = weak.upgrade() {
                    editor.change(|layout| layout.remove(control.id));
                }
            });
        });
        holder.add_overlay(&remove);

        let weak = Rc::downgrade(self);
        control_tile::add_menu(
            holder.upcast_ref(),
            &self.float,
            control,
            size,
            &self.tr,
            move || Some(weak.upgrade()?.requests(control)),
        );
        holder
    }

    /// 항목의 단축 메뉴가 하는 일
    fn requests(self: &Rc<Self>, control: &'static Control) -> Requests {
        let id = control.id;
        let (fitting, resizing, removing) = (self.clone(), self.clone(), self.clone());
        Requests {
            fits: Box::new(move |size| fitting.fits_as(id, size)),
            resize: Box::new(move |size| resizing.change(|layout| layout.resize(id, size))),
            remove: Box::new(move || removing.change(|layout| layout.remove(id))),
            edit: None,
        }
    }

    /// 빈 자리를 옅은 동그라미로 보인다: 마지막 줄의 남은 칸과 그 아래 한 줄
    fn fill_empty(&self) {
        let mut child = self.grid.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.has_css_class("cc-slot") {
                self.grid.remove(&widget);
            }
        }
        let placed = self.placed.borrow();
        let taken = |slot: Slot| {
            placed.iter().any(|item| {
                let (width, height) = item.size.span();
                (item.slot.column..item.slot.column + width).contains(&slot.column)
                    && (item.slot.row..item.slot.row + height).contains(&slot.row)
            })
        };
        let rows = placed
            .iter()
            .map(|item| item.slot.row + item.size.span().1)
            .max()
            .unwrap_or(0);
        for row in 0..(rows + 1).min(ROWS) {
            for column in 0..COLUMNS {
                let slot = Slot { column, row };
                if !taken(slot) {
                    let empty = gtk::Box::builder().css_classes(["cc-slot"]).build();
                    control_tile::attach(&self.grid, &empty, slot, Size::Small);
                }
            }
        }
    }

    // 끌어 옮기기와 크기 바꾸기

    /// 항목을 끌면 그림이 포인터를 따라가고, 지나가는 자리의 항목이 비켜난다. 포인터 모드와 터치 모드가 같다.
    /// GTK의 끌어 놓기(DND)는 쓰지 않는다: 이 창 밖으로 나갈 일이 없고, 놓기 전에 다른 항목이 움직여야 한다.
    /// 손잡이에서 시작하면 크기를 바꾼다
    fn add_drag(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |gesture, x, y| {
            // 손잡이는 누르자마자 잡는다. 손가락을 대고 잠시 있어도 단축 메뉴가 뜨지 않는다
            if weak.upgrade().is_some_and(|editor| editor.grab(x, y)) {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |gesture, dx, dy| {
            let (Some(editor), Some((x, y))) = (weak.upgrade(), gesture.start_point()) else {
                return;
            };
            if editor.resize.borrow().is_some() {
                editor.stretch(dx, dy);
                return;
            }
            if editor.drag.borrow().is_none() {
                if dx.hypot(dy) < DRAG_THRESHOLD || !editor.lift(x, y) {
                    return;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
            editor.drag_to(x + dx, y + dy);
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(editor) = weak.upgrade() {
                editor.drop();
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_cancel(move |_, _| {
            if let Some(editor) = weak.upgrade() {
                editor.drop();
            }
        });
        self.grid.add_controller(drag);
    }

    /// 한 칸의 너비와 높이. 틈까지 센다
    fn pitch(&self) -> Option<(f64, f64)> {
        let placed = self.placed.borrow();
        let item = placed.first()?;
        let bounds = item.holder.compute_bounds(&self.grid)?;
        let (width, height) = item.size.span();
        let gap = f64::from(self.grid.column_spacing());
        Some((
            (f64::from(bounds.width()) + gap) / width as f64,
            (f64::from(bounds.height()) + gap) / height as f64,
        ))
    }

    /// 격자의 그 자리에 있는 칸
    fn slot_at(&self, x: f64, y: f64) -> Option<Slot> {
        let (column, row) = self.pitch()?;
        (x >= 0.0 && y >= 0.0).then(|| Slot {
            column: ((x / column) as usize).min(COLUMNS - 1),
            row: (y / row) as usize,
        })
    }

    /// 누른 자리의 항목을 든다
    fn lift(&self, x: f64, y: f64) -> bool {
        let placed = self.placed.borrow();
        let Some(item) = self
            .slot_at(x, y)
            .and_then(|slot| placed.get(index_at(&placed, slot)?))
        else {
            return false;
        };
        let (Some(tile), Some(bounds)) =
            (item.holder.child(), item.holder.compute_bounds(&self.grid))
        else {
            return false;
        };
        let ghost =
            gtk::Picture::for_paintable(&gtk::WidgetPaintable::new(Some(&tile)).current_image());
        ghost.set_can_shrink(false);
        ghost.add_css_class("cc-ghost");
        self.float.put(&ghost, 0.0, 0.0);
        item.holder.add_css_class("lifted");
        self.drag.replace(Some(Drag {
            id: item.control.id,
            ghost,
            grip: (x - f64::from(bounds.x()), y - f64::from(bounds.y())),
            slot: None,
            pushed: None,
        }));
        true
    }

    fn drag_to(&self, x: f64, y: f64) {
        let mut drag = self.drag.borrow_mut();
        let Some(drag) = drag.as_mut() else {
            return;
        };
        let corner = gtk::graphene::Point::new((x - drag.grip.0) as f32, (y - drag.grip.1) as f32);
        if let Some(corner) = self.grid.compute_point(&self.float, &corner) {
            self.float
                .move_(&drag.ghost, f64::from(corner.x()), f64::from(corner.y()));
        }
        let slot = self.slot_at(x, y);
        if slot == drag.slot {
            return;
        }
        drag.slot = slot;
        let Some(slot) = slot else {
            return;
        };
        let target = {
            let placed = self.placed.borrow();
            match index_at(&placed, slot) {
                Some(index) => Some(placed[index].control.id),
                // 마지막 항목 뒤의 빈 자리에서는 맨 뒤로 간다
                None => {
                    let after_all = placed.iter().all(|item| {
                        (item.slot.row, item.slot.column) < (slot.row, slot.column)
                            || item.control.id == drag.id
                    });
                    if !after_all {
                        return;
                    }
                    None
                }
            }
        };
        if target == Some(drag.id) {
            drag.pushed = None;
            return;
        }
        if target.is_some() && target == drag.pushed {
            return;
        }
        drag.pushed = target;
        let mut layout = self.layout.borrow_mut();
        match target {
            Some(target) => layout.move_onto(drag.id, target),
            None => layout.move_to_end(drag.id),
        }
        drop(layout);
        self.rearrange();
    }

    /// 누른 자리가 손잡이면 그 항목의 모서리를 잡는다
    fn grab(&self, x: f64, y: f64) -> bool {
        let Some(picked) = self.grid.pick(x, y, gtk::PickFlags::DEFAULT) else {
            return false;
        };
        let placed = self.placed.borrow();
        let Some(item) = placed.iter().find(|item| {
            item.corner
                .as_ref()
                .is_some_and(|corner| corner.upcast_ref::<gtk::Widget>() == &picked)
        }) else {
            return false;
        };
        let (Some(tile), Some(bounds), Some(board), Some(pitch)) = (
            item.holder.child(),
            item.holder.compute_bounds(&self.float),
            self.grid.compute_bounds(&self.float),
            self.pitch(),
        ) else {
            return false;
        };
        let (id, size) = (item.control.id, item.size);
        let room = self
            .grid
            .compute_point(&self.float, &gtk::graphene::Point::new(x as f32, y as f32))
            .map_or(pitch.0, |start| {
                f64::from(self.float.width()) - f64::from(start.x())
            });
        let clip = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::External)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["cc-stretch"])
            .build();
        let ghost = gtk::Overlay::builder().child(&clip).build();
        let sizes = self.choices(item.control, size);
        let corner = corner();
        show_room(&corner, &sizes);
        ghost.add_overlay(&corner);
        self.float
            .put(&ghost, f64::from(bounds.x()), f64::from(bounds.y()));
        // 놓일 자리만 옅게 남긴다
        tile.set_visible(false);
        item.holder.add_css_class("resizing");
        let resize = Resize {
            id,
            from: size,
            size,
            sizes,
            bounds,
            right: f64::from(board.x() + board.width()),
            pitch,
            reach: (pitch.0 / room.max(1.0)).max(1.0),
            ghost,
            clip,
        };
        self.show_in(&resize.clip, item.control, size);
        self.resize.replace(Some(resize));
        self.stretch(0.0, 0.0);
        true
    }

    /// 크기를 바꾸는 동안의 그림에 그 크기의 항목을 넣는다. 그림이 항목보다 작으면 항목의 오른쪽과 아래가 잘린다
    fn show_in(&self, clip: &gtk::ScrolledWindow, control: &'static Control, size: Size) {
        let tile = control_tile::build(control, size, &self.services, &self.tr, || {});
        clip.set_child(Some(&tile.widget));
    }

    /// 잡은 모서리를 처음 자리에서 그만큼 옮긴다. 그림은 포인터를 따라 늘고 줄고, 가장 가까운 크기의 자리를 비운다
    fn stretch(&self, dx: f64, dy: f64) {
        let mut resize = self.resize.borrow_mut();
        let Some(resize) = resize.as_mut() else {
            return;
        };
        let dx = if dx > 0.0 { dx * resize.reach } else { dx };
        let (column, row) = resize.pitch;
        let size = control_layout::dragged(resize.from, &resize.sizes, dx / column, dy / row);
        if size != resize.size {
            resize.size = size;
            if let Some(control) = controls::find(resize.id) {
                self.show_in(&resize.clip, control, size);
            }
            self.layout.borrow_mut().resize(resize.id, size);
            self.rearrange();
        }

        // 고를 수 있는 가장 작은 크기와 가장 큰 크기 사이에서만 늘고 준다
        let gap = f64::from(self.grid.column_spacing());
        let spans = || resize.sizes.iter().map(|size| size.span());
        let limit = |cells: Option<usize>, pitch: f64| cells.unwrap_or(1) as f64 * pitch - gap;
        let width = (f64::from(resize.bounds.width()) + dx).clamp(
            limit(spans().map(|span| span.0).min(), column),
            limit(spans().map(|span| span.0).max(), column),
        );
        let height = (f64::from(resize.bounds.height()) + dy).clamp(
            limit(spans().map(|span| span.1).min(), row),
            limit(spans().map(|span| span.1).max(), row),
        );
        resize
            .ghost
            .set_size_request(width.round() as i32, height.round() as i32);
        // 오른쪽에 자리가 없으면 왼쪽으로 늘어난다
        let left = f64::from(resize.bounds.x()).min(resize.right - width);
        self.float
            .move_(&resize.ghost, left, f64::from(resize.bounds.y()));
    }

    /// 다시 그리지 않고 자리와 차지하는 칸만 바꾼다 (끄는 동안)
    fn rearrange(&self) {
        let mut shown = controls::shown(&self.layout.borrow(), &self.services);
        let slots = place(&shown);
        let mut placed = self.placed.borrow_mut();
        for item in placed.iter_mut() {
            let Some(index) = shown
                .iter()
                .position(|(control, _)| control.id == item.control.id)
            else {
                continue;
            };
            item.slot = slots[index];
            item.size = shown[index].1;
            if let Some(child) = self
                .grid
                .layout_manager()
                .map(|manager| manager.layout_child(&item.holder))
                .and_downcast::<gtk::GridLayoutChild>()
            {
                child.set_column(item.slot.column as i32);
                child.set_row(item.slot.row as i32);
                let (width, height) = item.size.span();
                child.set_column_span(width as i32);
                child.set_row_span(height as i32);
            }
        }
        // 놓은 차례로 둔다
        placed.sort_by_key(|item| {
            shown
                .iter()
                .position(|(control, _)| control.id == item.control.id)
        });
        shown.clear();
        drop(placed);
        self.fill_empty();
    }

    /// 놓는다. 비켜난 자리가 그대로 새 자리고, 고른 크기가 새 크기다
    fn drop(self: &Rc<Self>) {
        if let Some(resize) = self.resize.take() {
            // 손잡이가 사라지므로 처리기가 끝난 뒤에 다시 그린다
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(editor) = weak.upgrade() {
                    editor.float.remove(&resize.ghost);
                    editor.commit();
                }
            });
            return;
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.float.remove(&drag.ghost);
        for item in self.placed.borrow().iter() {
            item.holder.remove_css_class("lifted");
        }
        controls::save_layout(&self.layout.borrow());
        self.update_room();
    }

    // 갤러리

    fn search(self: &Rc<Self>) -> gtk::SearchEntry {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(self.tr.get("cc-search"))
            .css_classes(["cc-search"])
            .build();
        search.update_property(&[gtk::accessible::Property::Label(
            &self.tr.get("cc-search-label"),
        )]);
        let weak = Rc::downgrade(self);
        search.connect_search_changed(move |search| {
            if let Some(editor) = weak.upgrade() {
                editor.query.replace(search.text().trim().to_lowercase());
                editor.filter();
            }
        });
        search
    }

    /// 왼쪽 판: 검색 칸과 분류, 분류마다의 항목, 완료
    fn gallery(self: &Rc<Self>, search: &gtk::SearchEntry) -> gtk::Widget {
        let sidebar = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["cc-sidebar"])
            .build();
        sidebar.append(search);
        let present: Vec<&'static Control> = CONTROLS
            .iter()
            .filter(|control| (control.present)(&self.services))
            .collect();
        let groups: Vec<Group> = Group::ALL
            .into_iter()
            .filter(|group| present.iter().any(|control| control.group == *group))
            .collect();
        let all = (
            self.tr.get("cc-all"),
            "org.buntos.ControlCenter-symbolic",
            "gray",
        );
        let rows = std::iter::once((None, all)).chain(groups.iter().map(|group| {
            let (name, icon, color) = group.look();
            (Some(*group), (self.tr.get(name), icon, color))
        }));
        let mut first: Option<gtk::ToggleButton> = None;
        for (group, (name, icon, color)) in rows {
            let row = gtk::Box::builder().build();
            row.append(
                &gtk::Image::builder()
                    .icon_name(icon)
                    .valign(gtk::Align::Center)
                    .css_classes(["cc-group-icon", color])
                    .build(),
            );
            row.append(&gtk::Label::builder().label(name).xalign(0.0).build());
            let button = gtk::ToggleButton::builder()
                .child(&row)
                .active(group.is_none())
                .css_classes(["cc-group"])
                .build();
            button.set_group(first.as_ref());
            let weak = Rc::downgrade(self);
            button.connect_toggled(move |button| {
                if let Some(editor) = weak.upgrade().filter(|_| button.is_active()) {
                    editor.group.set(group);
                    editor.filter();
                }
            });
            sidebar.append(&button);
            first.get_or_insert(button);
        }

        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["cc-gallery-list"])
            .build();
        for group in groups {
            let section = self.section(group, &present);
            list.append(&section);
            self.sections.borrow_mut().push((group, section));
        }
        list.append(&self.empty);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&list)
            .build();
        let done = gtk::Button::builder()
            .label(self.tr.get("cc-done"))
            .halign(gtk::Align::End)
            .css_classes(["cc-done"])
            .build();
        let weak = Rc::downgrade(self);
        done.connect_clicked(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.close();
            }
        });
        let footer = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["cc-gallery-footer"])
            .build();
        footer.append(&done);
        let main = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        main.append(&scroller);
        main.append(&footer);
        // 목록 끝을 넘겨 끌 때 GTK가 그리는 빛도 둥근 모서리에서 잘리게 한다
        let gallery = gtk::Box::builder()
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["cc-gallery"])
            .build();
        gallery.append(&sidebar);
        gallery.append(&main);
        gallery.upcast()
    }

    /// 분류 하나: 제목과 그 분류의 항목
    fn section(self: &Rc<Self>, group: Group, present: &[&'static Control]) -> gtk::Box {
        let section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["cc-gallery-section"])
            .build();
        section.append(
            &gtk::Label::builder()
                .label(self.tr.get(group.look().0))
                .xalign(0.0)
                .css_classes(["cc-gallery-title"])
                .build(),
        );
        let grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .min_children_per_line(COLUMNS as u32)
            .max_children_per_line(COLUMNS as u32)
            .build();
        for control in present.iter().filter(|control| control.group == group) {
            let entry = self.entry(control);
            grid.append(&entry.cell);
            self.entries.borrow_mut().push(entry);
        }
        section.append(&grid);
        section
    }

    fn entry(self: &Rc<Self>, control: &'static Control) -> Entry {
        let (name, icon) = control_tile::gallery_look(control, &self.services, &self.tr);
        let circle = gtk::Overlay::builder()
            .halign(gtk::Align::Center)
            .child(
                &gtk::Image::builder()
                    .icon_name(icon)
                    .css_classes(["cc-gallery-icon"])
                    .build(),
            )
            .build();
        let plus = badge("list-add-symbolic");
        plus.set_halign(gtk::Align::Start);
        plus.set_valign(gtk::Align::Start);
        plus.add_css_class("add");
        circle.add_overlay(&plus);
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&circle);
        content.append(
            &gtk::Label::builder()
                .label(&name)
                .justify(gtk::Justification::Center)
                .wrap(true)
                .lines(2)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(12)
                .build(),
        );
        let button = gtk::Button::builder()
            .child(&content)
            .css_classes(["cc-gallery-item"])
            .build();
        let mut args = FluentArgs::new();
        args.set("name", name.clone());
        let label = self.tr.get_with("cc-add-item", &args);
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.change(|layout| layout.add(control.id, control.sizes[0]));
            }
        });
        let cell = gtk::FlowBoxChild::builder()
            .child(&button)
            .focusable(false)
            .css_classes(["cc-gallery-cell"])
            .build();
        Entry {
            control,
            name,
            button,
            cell,
        }
    }

    /// 자리가 모자라 할 수 없는 일을 흐리게 둔다: 갤러리에서 더하기(이미 놓은 항목도), 손잡이로 크기 바꾸기
    fn update_room(&self) {
        let layout = self.layout.borrow();
        for entry in self.entries.borrow().iter() {
            let mut added = layout.clone();
            added.add(entry.control.id, entry.control.sizes[0]);
            let open = added != *layout && controls::fits(&added, &self.services);
            entry.button.set_sensitive(open);
        }
        for item in self.placed.borrow().iter() {
            if let Some(corner) = &item.corner {
                show_room(corner, &self.choices(item.control, item.size));
            }
        }
    }

    /// 고른 분류와 검색어에 맞는 항목만 보인다. 검색은 모든 분류에서 한다
    fn filter(&self) {
        let query = self.query.borrow();
        let group = self.group.get().filter(|_| query.is_empty());
        let mut found = false;
        for (section_group, section) in self.sections.borrow().iter() {
            let mut any = false;
            for entry in self.entries.borrow().iter() {
                if entry.control.group == *section_group {
                    let matches = entry.name.to_lowercase().contains(query.as_str());
                    entry.cell.set_visible(matches);
                    any |= matches;
                }
            }
            let shown = any && group.is_none_or(|group| group == *section_group);
            section.set_visible(shown);
            found |= shown;
        }
        self.empty.set_visible(!found);
        self.update_room();
    }
}

/// 항목의 오른쪽 아래 모서리를 따라가는 크기 조절 손잡이
fn corner() -> gtk::Image {
    gtk::Image::builder()
        .icon_name("org.buntos.ResizeCorner-symbolic")
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .css_classes(["cc-corner"])
        .build()
}

/// 바꿀 크기가 없으면 손잡이를 흐리게 둔다
fn show_room(corner: &gtk::Image, sizes: &[Size]) {
    if sizes.len() > 1 {
        corner.remove_css_class("full");
    } else {
        corner.add_css_class("full");
    }
}

/// − 와 + 의 작은 동그라미
fn badge(icon: &str) -> gtk::Image {
    gtk::Image::builder()
        .icon_name(icon)
        .css_classes(["cc-badge"])
        .build()
}

fn place(shown: &[(&'static Control, Size)]) -> Vec<Slot> {
    let sizes: Vec<Size> = shown.iter().map(|(_, size)| *size).collect();
    control_layout::place(&sizes).0
}

fn index_at(placed: &[Placed], at: Slot) -> Option<usize> {
    let sizes: Vec<Size> = placed.iter().map(|item| item.size).collect();
    let slots: Vec<Slot> = placed.iter().map(|item| item.slot).collect();
    control_layout::index_at(&sizes, &slots, at)
}
