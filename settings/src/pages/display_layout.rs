// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 디스플레이의 화면 배치 판: macOS처럼 화면마다 비율대로 줄인 썸네일을 그 자리에 놓는다. 페이지 맨 위의
//! 판은 누르면 그 화면을 고르고, 「정렬…」 시트의 판은 썸네일을 끌어 자리를 바꾸고 흰 막대(메뉴 막대)를
//! 다른 화면으로 끌어 주 디스플레이를 바꾼다. 자리는 컴포지터가 맞닿게 맞추고, 맞춘 자리가 다시 온다

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk4::{self as gtk, prelude::*};

/// 판에 놓는 화면 하나 (논리 좌표)
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
    /// 이 화면이 복제하는 원본 화면의 이름 (컴포지터의 mirror.rs). 복제본은 원본 뒤에 겹쳐 그리고 끌 수 없다
    pub mirror_of: Option<String>,
}

/// 썸네일 둘레의 여백과 고른 화면 밑 삼각형의 자리 (판 픽셀)
const MARGIN: f64 = 14.0;
const POINTER: f64 = 16.0;
/// 메뉴 막대를 잡는 띠의 높이 (판 픽셀)
const MENU_BAR_GRIP: f64 = 12.0;
/// 미러 복제본을 원본 뒤로 비껴 놓는 거리 (판 픽셀). 원본 밑으로 오른쪽 아래가 보인다
const STACK: f64 = 10.0;
/// 원본 오른쪽 위에 다는 미러 표시의 크기 (판 픽셀)
const BADGE: f64 = 20.0;

type NameHandler = Box<dyn Fn(&str)>;
type MoveHandler = Box<dyn Fn(&str, i32, i32)>;

pub struct Canvas {
    pub fixed: gtk::Fixed,
    width: f64,
    height: f64,
    screens: RefCell<Vec<Screen>>,
    selected: RefCell<Option<String>>,
    /// 끌 수 있는 판 (정렬 시트)
    draggable: bool,
    on_select: RefCell<Option<NameHandler>>,
    on_move: RefCell<Option<MoveHandler>>,
    on_primary: RefCell<Option<NameHandler>>,
}

/// 판에 맞춘 배율과 왼쪽 위 자리
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    scale: f64,
    x: f64,
    y: f64,
}

fn fit(screens: &[Screen], width: f64, height: f64, bottom: f64) -> Fit {
    let left = screens.iter().map(|s| s.x).min().unwrap_or(0);
    let top = screens.iter().map(|s| s.y).min().unwrap_or(0);
    let right = screens.iter().map(|s| s.x + s.width).max().unwrap_or(1);
    let below = screens.iter().map(|s| s.y + s.height).max().unwrap_or(1);
    let (span_w, span_h) = (
        f64::from((right - left).max(1)),
        f64::from((below - top).max(1)),
    );
    let (room_w, room_h) = (width - 2.0 * MARGIN, height - 2.0 * MARGIN - bottom);
    let scale = (room_w / span_w).min(room_h / span_h);
    Fit {
        scale,
        x: MARGIN + (room_w - span_w * scale) / 2.0 - f64::from(left) * scale,
        y: MARGIN + (room_h - span_h * scale) / 2.0 - f64::from(top) * scale,
    }
}

impl Canvas {
    pub fn new(width: i32, height: i32, draggable: bool) -> Rc<Self> {
        let fixed = gtk::Fixed::builder()
            .width_request(width)
            .height_request(height)
            .halign(gtk::Align::Center)
            .css_classes(["arrangement-canvas"])
            .build();
        Rc::new(Self {
            fixed,
            width: f64::from(width),
            height: f64::from(height),
            screens: RefCell::default(),
            selected: RefCell::default(),
            draggable,
            on_select: RefCell::default(),
            on_move: RefCell::default(),
            on_primary: RefCell::default(),
        })
    }

    pub fn connect_select(&self, handler: impl Fn(&str) + 'static) {
        self.on_select.replace(Some(Box::new(handler)));
    }

    pub fn connect_move(&self, handler: impl Fn(&str, i32, i32) + 'static) {
        self.on_move.replace(Some(Box::new(handler)));
    }

    pub fn connect_primary(&self, handler: impl Fn(&str) + 'static) {
        self.on_primary.replace(Some(Box::new(handler)));
    }

    pub fn set_screens(self: &Rc<Self>, screens: Vec<Screen>, selected: Option<String>) {
        self.screens.replace(screens);
        self.selected.replace(selected);
        self.rebuild();
    }

    /// 판에 맞춘 배율. 미러 복제본은 원본 뒤에 겹치므로 셈에서 빼고, 비껴 놓을 자리(STACK)만 남긴다
    fn fit(&self, active: &[Screen], stacked: bool) -> Fit {
        let bottom = if self.draggable { 0.0 } else { POINTER };
        let stack = if stacked { STACK } else { 0.0 };
        fit(active, self.width - stack, self.height - stack, bottom)
    }

    fn rebuild(self: &Rc<Self>) {
        while let Some(child) = self.fixed.first_child() {
            self.fixed.remove(&child);
        }
        let screens = self.screens.borrow().clone();
        let (replicas, active): (Vec<Screen>, Vec<Screen>) = screens
            .into_iter()
            .partition(|screen| screen.mirror_of.is_some());
        let fit = self.fit(&active, !replicas.is_empty());
        let selected = self.selected.borrow().clone();
        let place = |screen: &Screen| {
            (
                fit.x + f64::from(screen.x) * fit.scale,
                fit.y + f64::from(screen.y) * fit.scale,
                f64::from(screen.width) * fit.scale,
                f64::from(screen.height) * fit.scale,
            )
        };
        // 복제본을 먼저 넣어 원본 뒤에 그린다 (Fixed는 나중에 넣은 것을 위에 그린다). 원본 썸네일 안에 비율대로
        // 줄여 오른쪽 아래로 비껴 놓는다
        let mut mirrored = Vec::new();
        for screen in &replicas {
            let Some(source) = active
                .iter()
                .find(|source| screen.mirror_of.as_deref() == Some(source.name.as_str()))
            else {
                continue;
            };
            let (sx, sy, sw, sh) = place(source);
            let (w, h) = within(
                (f64::from(screen.width), f64::from(screen.height)),
                (sw, sh),
            );
            let (x, y) = (sx + STACK, sy + STACK);
            self.put_thumbnail(screen, (x, y, w, h), selected.as_deref(), fit);
            if !mirrored.contains(&source.name) {
                mirrored.push(source.name.clone());
            }
        }
        for screen in &active {
            self.put_thumbnail(screen, place(screen), selected.as_deref(), fit);
        }
        // 미러링되는 원본의 오른쪽 위에 표시를 단다
        for screen in active
            .iter()
            .filter(|screen| mirrored.contains(&screen.name))
        {
            let (x, y, w, _) = place(screen);
            let badge = gtk::Box::builder()
                .width_request(BADGE as i32)
                .height_request(BADGE as i32)
                .css_classes(["arrangement-mirror-badge"])
                .build();
            let icon = gtk::Image::from_icon_name("insert-link-symbolic");
            icon.set_hexpand(true);
            icon.set_halign(gtk::Align::Center);
            badge.append(&icon);
            self.fixed.put(
                &badge,
                (x + w - BADGE * 0.75).round(),
                (y - BADGE * 0.25).round(),
            );
        }
    }

    /// 썸네일 하나를 놓고, 고른 화면이면 밑에 삼각형을 단다
    fn put_thumbnail(
        self: &Rc<Self>,
        screen: &Screen,
        (x, y, w, h): (f64, f64, f64, f64),
        selected: Option<&str>,
        fit: Fit,
    ) {
        let is_selected = selected == Some(screen.name.as_str());
        let thumb = self.thumbnail(screen, w, h, is_selected);
        self.fixed.put(&thumb, x.round(), y.round());
        if is_selected && !self.draggable {
            let pointer = gtk::Label::builder()
                .label("▲")
                .css_classes(["arrangement-pointer"])
                .build();
            self.fixed
                .put(&pointer, (x + w / 2.0 - 6.0).round(), (y + h + 2.0).round());
        }
        self.connect_thumbnail(&thumb, screen, (x, y), fit);
    }

    fn thumbnail(&self, screen: &Screen, w: f64, h: f64, selected: bool) -> gtk::Box {
        let mut classes = vec!["arrangement-screen"];
        if selected {
            classes.push("selected");
        }
        let mirror = screen.mirror_of.is_some();
        let thumb = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(w.round().max(8.0) as i32)
            .height_request(h.round().max(8.0) as i32)
            .css_classes(classes)
            .tooltip_text(&screen.title)
            .build();
        if screen.primary {
            thumb.append(
                &gtk::Box::builder()
                    .height_request(4)
                    .css_classes(["arrangement-menu-bar"])
                    .build(),
            );
        }
        // 복제본의 이름은 원본에 가리지 않는 오른쪽 아래에 둔다
        thumb.append(
            &gtk::Label::builder()
                .label(&screen.title)
                .vexpand(true)
                .valign(if mirror {
                    gtk::Align::End
                } else {
                    gtk::Align::Center
                })
                .xalign(if mirror { 1.0 } else { 0.5 })
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(1)
                .hexpand(true)
                .css_classes(["arrangement-name"])
                .build(),
        );
        thumb
    }

    fn connect_thumbnail(
        self: &Rc<Self>,
        thumb: &gtk::Box,
        screen: &Screen,
        at: (f64, f64),
        fit: Fit,
    ) {
        // 미러 복제본은 원본의 자리를 따르므로 정렬 시트에서 끌지 않는다
        if self.draggable && screen.mirror_of.is_some() {
            return;
        }
        if !self.draggable {
            let click = gtk::GestureClick::new();
            let weak = Rc::downgrade(self);
            let name = screen.name.clone();
            click.connect_released(move |_, _, _, _| {
                if let Some(canvas) = weak.upgrade()
                    && let Some(handler) = canvas.on_select.borrow().as_ref()
                {
                    handler(&name);
                }
            });
            thumb.add_controller(click);
            return;
        }
        let drag = gtk::GestureDrag::new();
        // 메뉴 막대를 잡았는지 (주 디스플레이 썸네일의 위쪽 띠)
        let menu_bar = Rc::new(Cell::new(false));
        {
            let menu_bar = menu_bar.clone();
            let primary = screen.primary;
            drag.connect_drag_begin(move |_, _, y| menu_bar.set(primary && y < MENU_BAR_GRIP));
        }
        {
            let weak_thumb = thumb.downgrade();
            let weak = Rc::downgrade(self);
            let menu_bar = menu_bar.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                let (Some(canvas), Some(thumb)) = (weak.upgrade(), weak_thumb.upgrade()) else {
                    return;
                };
                if !menu_bar.get() {
                    canvas
                        .fixed
                        .move_(&thumb, (at.0 + dx).round(), (at.1 + dy).round());
                }
            });
        }
        let weak = Rc::downgrade(self);
        let name = screen.name.clone();
        drag.connect_drag_end(move |gesture, dx, dy| {
            let Some(canvas) = weak.upgrade() else {
                return;
            };
            if menu_bar.get() {
                // 놓은 곳의 화면이 새 주 디스플레이다
                let (sx, sy) = gesture.start_point().unwrap_or((0.0, 0.0));
                let (px, py) = (at.0 + sx + dx, at.1 + sy + dy);
                let target = canvas.screen_at(px, py, fit);
                if let Some(target) = target.filter(|target| *target != name)
                    && let Some(handler) = canvas.on_primary.borrow().as_ref()
                {
                    handler(&target);
                }
                return;
            }
            if dx.abs() < 1.0 && dy.abs() < 1.0 {
                return;
            }
            let x = ((at.0 + dx - fit.x) / fit.scale).round() as i32;
            let y = ((at.1 + dy - fit.y) / fit.scale).round() as i32;
            if let Some(handler) = canvas.on_move.borrow().as_ref() {
                handler(&name, x, y);
            }
        });
        thumb.add_controller(drag);
    }

    fn screen_at(&self, px: f64, py: f64, fit: Fit) -> Option<String> {
        let x = (px - fit.x) / fit.scale;
        let y = (py - fit.y) / fit.scale;
        self.screens
            .borrow()
            .iter()
            .filter(|s| s.mirror_of.is_none())
            .find(|s| {
                x >= f64::from(s.x)
                    && x < f64::from(s.x + s.width)
                    && y >= f64::from(s.y)
                    && y < f64::from(s.y + s.height)
            })
            .map(|s| s.name.clone())
    }
}

/// `size`를 비율을 지켜 `room` 안에 들어가게 줄이거나 늘인 크기
fn within(size: (f64, f64), room: (f64, f64)) -> (f64, f64) {
    if size.0 <= 0.0 || size.1 <= 0.0 {
        return room;
    }
    let scale = (room.0 / size.0).min(room.1 / size.1);
    (size.0 * scale, size.1 * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, x: i32, y: i32, width: i32, height: i32) -> Screen {
        Screen {
            name: name.into(),
            title: name.into(),
            x,
            y,
            width,
            height,
            primary: false,
            mirror_of: None,
        }
    }

    /// 미러 복제본(16:9)은 원본(16:10) 썸네일 안에 비율대로 들어간다. 크기를 모르면 원본만큼 그린다
    #[test]
    fn a_replica_fits_inside_its_source() {
        let (w, h) = within((1920.0, 1080.0), (160.0, 100.0));
        assert!(
            (w - 160.0).abs() < 0.01 && (h - 90.0).abs() < 0.01,
            "{w}x{h}"
        );
        let (w, h) = within((1309.0, 818.0), (192.0, 108.0));
        assert!(w <= 192.0 + 0.01 && (h - 108.0).abs() < 0.5, "{w}x{h}");
        assert_eq!(within((0.0, 0.0), (160.0, 100.0)), (160.0, 100.0));
    }

    #[test]
    fn screens_fit_the_canvas_and_keep_their_proportions() {
        let screens = [
            screen("DSI-1", 0, 0, 1472, 920),
            screen("DP-1", 1472, 0, 1920, 1080),
        ];
        let fit = fit(&screens, 460.0, 170.0, 16.0);
        // 높이가 판을 채우고(삼각형 자리는 남긴다) 가로는 가운데에 온다
        let room_h = 170.0 - 2.0 * MARGIN - 16.0;
        assert!((1080.0 * fit.scale - room_h).abs() < 0.01);
        let width = f64::from(1472 + 1920) * fit.scale;
        assert!(width <= 460.0 - 2.0 * MARGIN);
        assert!((fit.x + width / 2.0 - 230.0).abs() < 0.01);
        assert!((fit.y - MARGIN).abs() < 0.01);
    }

    #[test]
    fn a_single_screen_is_centered() {
        let fit = fit(&[screen("DSI-1", 0, 0, 1600, 1000)], 460.0, 170.0, 0.0);
        let width = 1600.0 * fit.scale;
        assert!((fit.x + width / 2.0 - 230.0).abs() < 0.01);
    }
}
