// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 배치. 숫자는 화면 시안(1472×920, 디자인 캔버스의 Main·Recovery-Confirm·Recovery-States)의 CSS 값 그대로이고,
//! 그리는 화면 크기에 맞춰 같은 비율로 늘린다(2944×1840 패널에서 2배). 비율이 다르면 가운데에 놓는다.

use crate::app::{App, Screen};
use crate::canvas::{Canvas, Color};
use crate::facts::{Facts, Item};
use crate::font::{Fonts, Weight};
use crate::text as t;

mod install;
pub use install::draw_install;

pub const DESIGN_W: f32 = 1472.0;
pub const DESIGN_H: f32 = 920.0;
const PAD_X: f32 = 96.0;
const PAD_TOP: f32 = 56.0;
const PAD_BOTTOM: f32 = 40.0;
const GAP: f32 = 28.0;
const CONTENT_W: f32 = DESIGN_W - 2.0 * PAD_X;

const BLACK: Color = Color::rgb(0, 0, 0);
const WHITE: Color = Color::white(1.0);
const DANGER: Color = Color::rgb(0xFF, 0x69, 0x61);
const DANGER_LABEL: Color = Color::rgb(0xFF, 0x8A, 0x84);
const DANGER_BG: Color = Color::rgba(255, 105, 97, 0.14);
const LINK_UP: Color = Color::rgb(0x4C, 0xD9, 0x64);

/// 움직이는 그림의 지금 값
#[derive(Clone, Copy, Debug, Default)]
pub struct Anim {
    /// 도는 고리의 각(라디안)
    pub spin: f32,
    /// 공장 초기화 누르기(0~1)
    pub hold: f32,
    /// 파일 꺼내기·터미널에서 컴퓨터가 USB를 잡았나
    pub link_up: bool,
}

/// 머리줄 아래부터 아래줄 위까지(내용 칸). 아래줄이 없으면 아래 여백까지
const BODY_TOP: f32 = PAD_TOP + HEADER_H + GAP;
const HEADER_H: f32 = 35.8;
const FOOTER_CONTENT_H: f32 = 25.9;
/// 아래줄 맨 위(1px 줄)
const FOOTER_TOP: f32 = DESIGN_H - PAD_BOTTOM - FOOTER_CONTENT_H - 18.0 - 1.0;

struct Ui<'a> {
    c: &'a mut Canvas,
    f: &'a mut Fonts,
    s: f32,
    ox: f32,
    oy: f32,
}

/// 아래줄의 조각
enum Part<'a> {
    Chip(&'a str),
    Up,
    Down,
    Label(&'a str),
}

impl Ui<'_> {
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.s
    }

    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.s
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        let (x, y, s) = (self.x(x), self.y(y), self.s);
        self.c.fill_round_rect(x, y, w * s, h * s, r * s, c);
    }

    fn measure(&self, size: f32, w: Weight, text: &str, spacing: f32) -> f32 {
        self.f.measure(w, text, size * self.s, spacing * self.s) / self.s
    }

    /// 줄 상자 위(top)에서 글줄을 그린다. lh는 CSS line-height(None이면 normal). 너비를 시안 단위로 돌려준다
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f32,
        top: f32,
        size: f32,
        w: Weight,
        c: Color,
        text: &str,
        spacing: f32,
        lh: Option<f32>,
    ) -> f32 {
        let lb = self.f.line_box();
        let lead = lh.map_or(0.0, |l| (l - lb.height) * size / 2.0);
        let baseline = self.y(top + lead + lb.ascent * size);
        let (px, sp, xx) = (size * self.s, spacing * self.s, self.x(x));
        let end = self.f.draw(self.c, w, text, px, sp, xx, baseline, c);
        (end - xx) / self.s
    }

    fn line_h(&self, size: f32) -> f32 {
        self.f.line_box().height * size
    }

    /// buntOS 로고(시안의 SVG, viewBox 16.5×16을 34×33으로)
    fn logo(&mut self, x: f32, y: f32, c: Color) {
        let k = 34.0 / 16.5;
        self.rect(x + 2.5 * k, y + 1.0 * k, 2.5 * k, 14.0 * k, 1.25 * k, c);
        let (cx, cy, s) = (self.x(x + 9.0 * k), self.y(y + 10.0 * k), self.s);
        self.c.ring(cx, cy, 3.75 * k * s, 2.5 * k * s, c);
    }

    /// 24×24 상자의 SVG 선을 size 크기로
    fn icon(&mut self, x: f32, y: f32, size: f32, width: f32, lines: &[&[(f32, f32)]], c: Color) {
        let k = size / 24.0;
        for pts in lines {
            let p: Vec<(f32, f32)> = pts
                .iter()
                .map(|&(a, b)| (self.x(x + a * k), self.y(y + b * k)))
                .collect();
            self.c.polyline(&p, width * k * self.s, c);
        }
    }

    fn header(&mut self, title: &str, right: Option<&str>) {
        self.logo(PAD_X, PAD_TOP + (HEADER_H - 33.0) / 2.0, WHITE);
        self.text(
            PAD_X + 34.0 + 16.0,
            PAD_TOP,
            30.0,
            Weight::Bold,
            WHITE,
            title,
            -0.3,
            None,
        );
        if let Some(r) = right {
            let w = self.measure(15.0, Weight::Regular, r, 0.0);
            let top = PAD_TOP + (HEADER_H - self.line_h(15.0)) / 2.0;
            self.text(
                DESIGN_W - PAD_X - w,
                top,
                15.0,
                Weight::Regular,
                Color::white(0.62),
                r,
                0.0,
                None,
            );
        }
    }

    fn chip(&mut self, x: f32, top: f32, label: &str) -> f32 {
        let tw = self.measure(15.0, Weight::Regular, label, 0.0);
        let w = tw + 22.0;
        let (px, py, s) = (self.x(x), self.y(top), self.s);
        self.c.stroke_round_rect(
            px,
            py,
            w * s,
            FOOTER_CONTENT_H * s,
            6.0 * s,
            s.max(1.0),
            Color::white(0.5),
        );
        self.text(
            x + 11.0,
            top + 4.0,
            15.0,
            Weight::Regular,
            WHITE,
            label,
            0.0,
            None,
        );
        w
    }

    /// 아래줄: 위에 1px 줄, 왼쪽에 키 안내, 오른쪽에 글
    fn footer(&mut self, groups: &[&[Part]], right: &str) {
        let s = self.s;
        let (lx, ly) = (self.x(PAD_X), self.y(FOOTER_TOP));
        self.c
            .fill_round_rect(lx, ly, CONTENT_W * s, s.max(1.0), 0.0, Color::white(0.14));
        let top = FOOTER_TOP + 1.0 + 18.0;
        let label_top = top + (FOOTER_CONTENT_H - self.line_h(15.0)) / 2.0;
        let dim = Color::white(0.7);
        let mut x = PAD_X;
        for (gi, g) in groups.iter().enumerate() {
            if gi > 0 {
                x += 22.0;
            }
            for (pi, p) in g.iter().enumerate() {
                if pi > 0 {
                    x += 8.0;
                }
                x += match p {
                    Part::Chip(l) => self.chip(x, top, l),
                    Part::Label(l) => {
                        self.text(x, label_top, 15.0, Weight::Regular, dim, l, 0.0, None)
                    }
                    Part::Up => {
                        let y = top + (FOOTER_CONTENT_H - 16.0) / 2.0;
                        self.icon(
                            x,
                            y,
                            16.0,
                            2.2,
                            &[
                                &[(12.0, 19.0), (12.0, 5.0)],
                                &[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)],
                            ],
                            WHITE,
                        );
                        16.0
                    }
                    Part::Down => {
                        let y = top + (FOOTER_CONTENT_H - 16.0) / 2.0;
                        self.icon(
                            x,
                            y,
                            16.0,
                            2.2,
                            &[
                                &[(12.0, 5.0), (12.0, 19.0)],
                                &[(6.0, 13.0), (12.0, 19.0), (18.0, 13.0)],
                            ],
                            WHITE,
                        );
                        16.0
                    }
                };
            }
        }
        if !right.is_empty() {
            let w = self.measure(15.0, Weight::Regular, right, 0.0);
            self.text(
                DESIGN_W - PAD_X - w,
                label_top,
                15.0,
                Weight::Regular,
                dim,
                right,
                0.0,
                None,
            );
        }
    }

    /// 글을 낱말 사이에서 나눠 width 안에 맞춘다. 한 낱말이 너무 길면 글자 사이에서 나눈다
    fn wrap(&self, size: f32, w: Weight, text: &str, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut cur = String::new();
        for word in text.split(' ') {
            let cand = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            if self.measure(size, w, &cand, 0.0) <= width {
                cur = cand;
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            for ch in word.chars() {
                let mut next = cur.clone();
                next.push(ch);
                if !cur.is_empty() && self.measure(size, w, &next, 0.0) > width {
                    lines.push(std::mem::take(&mut cur));
                    cur.push(ch);
                } else {
                    cur = next;
                }
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        lines
    }
}

/// 항목의 제목과 설명 줄
pub fn item_text(item: Item, f: &Facts) -> (&'static str, Option<String>) {
    match item {
        Item::Retry => (t::RETRY, None),
        Item::PrevSystem => {
            let home = if f.prev_system_keeps_home {
                t::PREV_SYSTEM_KEEPS_HOME
            } else {
                t::PREV_SYSTEM_REVERTS_HOME
            };
            let sub = match &f.prev_system {
                Some(d) => format!("{d} · {home}"),
                None => home.to_string(),
            };
            (t::PREV_SYSTEM, Some(sub))
        }
        Item::PrevKernel => (t::PREV_KERNEL, f.prev_kernel.as_deref().map(t::kernel_no)),
        Item::Export => (t::EXPORT, Some(t::EXPORT_SUB.into())),
        Item::Android => (t::ANDROID, Some(t::ANDROID_SUB.into())),
        Item::Factory => (t::FACTORY, Some(t::FACTORY_SUB.into())),
        Item::Terminal => (t::TERMINAL, Some(t::TERMINAL_SUB.into())),
    }
}

/// 그리는 화면 크기에 맞춘 배율과 왼쪽 위 자리
pub fn fit(width: usize, height: usize) -> (f32, f32, f32) {
    let s = (width as f32 / DESIGN_W).min(height as f32 / DESIGN_H);
    (
        s,
        (width as f32 - DESIGN_W * s) / 2.0,
        (height as f32 - DESIGN_H * s) / 2.0,
    )
}

pub fn draw(c: &mut Canvas, f: &mut Fonts, app: &App, anim: Anim) {
    c.clear(BLACK);
    let (s, ox, oy) = fit(c.width, c.height);
    let mut ui = Ui { c, f, s, ox, oy };
    let facts = &app.facts;
    let header = t::header(&facts.model, &facts.slot);
    let system = t::system_line(facts.system_date.as_deref(), facts.kernel.as_deref());
    match &app.screen {
        Screen::Menu { selected } => menu(&mut ui, app, *selected, &header, &system),
        Screen::Confirm { .. } => confirm(&mut ui, anim.hold),
        Screen::Working { item } => working(&mut ui, *item, anim.spin, &header),
        Screen::Hold { item } => hold(&mut ui, *item, anim.link_up, &header, &system),
        Screen::Error {
            item,
            detail,
            changed,
        } => error(&mut ui, *item, detail, *changed, &header, &system),
    }
}

fn menu(ui: &mut Ui, app: &App, selected: usize, header: &str, system: &str) {
    ui.header(t::TITLE, Some(header));
    let mut y = BODY_TOP;
    if app.waiting_for_choice {
        let h = 16.0 + ui.line_h(17.0) + 16.0;
        ui.rect(PAD_X, y, CONTENT_W, h, 14.0, Color::white(0.08));
        ui.text(
            PAD_X + 20.0,
            y + 16.0,
            17.0,
            Weight::Regular,
            Color::white(0.78),
            t::MANUAL_BANNER,
            0.0,
            None,
        );
        y += h + GAP;
    }
    for (i, &item) in app.items.iter().enumerate() {
        let sel = i == selected;
        let (title, sub) = item_text(item, &app.facts);
        let row_h = 64.0;
        if sel {
            ui.rect(PAD_X, y, CONTENT_W, row_h, 14.0, Color::white(0.16));
        }
        let content_h = ui.line_h(20.0) + sub.as_ref().map_or(0.0, |_| 3.0 + ui.line_h(14.0));
        let top = y + (row_h - content_h) / 2.0;
        let title_color = if item == Item::Factory {
            DANGER
        } else if sel {
            WHITE
        } else {
            Color::white(0.86)
        };
        let weight = if sel {
            Weight::SemiBold
        } else {
            Weight::Medium
        };
        ui.text(
            PAD_X + 22.0,
            top,
            20.0,
            weight,
            title_color,
            title,
            0.0,
            None,
        );
        if let Some(sub) = &sub {
            let c = Color::white(if sel { 0.78 } else { 0.6 });
            ui.text(
                PAD_X + 22.0,
                top + ui.line_h(20.0) + 3.0,
                14.0,
                Weight::Regular,
                c,
                sub,
                0.0,
                None,
            );
        }
        if sel {
            // 오른쪽: "전원 키로 실행" + 갈매기표(18px)
            let right = DESIGN_W - PAD_X - 22.0;
            let ix = right - 18.0;
            ui.icon(
                ix,
                y + (row_h - 18.0) / 2.0,
                18.0,
                2.0,
                &[&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]],
                WHITE,
            );
            let w = ui.measure(15.0, Weight::Regular, t::RUN_HINT, 0.0);
            let top = y + (row_h - ui.line_h(15.0)) / 2.0;
            ui.text(
                ix - 8.0 - w,
                top,
                15.0,
                Weight::Regular,
                Color::white(0.85),
                t::RUN_HINT,
                0.0,
                None,
            );
        }
        y += row_h + 6.0;
    }
    ui.footer(
        &[
            &[Part::Chip(t::KEY_VOLUME_UP), Part::Up, Part::Label(t::UP)],
            &[
                Part::Chip(t::KEY_VOLUME_DOWN),
                Part::Down,
                Part::Label(t::DOWN),
            ],
            &[Part::Chip(t::KEY_POWER), Part::Label(t::RUN)],
        ],
        system,
    );
}

/// 오른쪽 판: 전원 키를 누른 만큼 차는 고리와 두 줄 글. 380 너비, 안쪽 여백 36·28, 고리 148 + 22 + 두 줄.
/// 판의 왼쪽 끝을 돌려준다
fn hold_panel(ui: &mut Ui, progress: f32, caption: &[&str; 2]) -> f32 {
    let area_top = BODY_TOP;
    let area_h = FOOTER_TOP - GAP - area_top;
    let panel_w = 380.0;
    let cap_lh = ui.line_h(22.0);
    let panel_h = 36.0 + 148.0 + 22.0 + 2.0 * cap_lh + 36.0;
    let px = DESIGN_W - PAD_X - panel_w;
    let py = area_top + (area_h - panel_h) / 2.0;
    ui.rect(px, py, panel_w, panel_h, 20.0, Color::white(0.06));
    let (rx, ry) = (px + (panel_w - 148.0) / 2.0, py + 36.0);
    let (cx, cy, s) = (ui.x(rx + 74.0), ui.y(ry + 74.0), ui.s);
    ui.c.ring(cx, cy, 64.0 * s, 10.0 * s, Color::white(0.16));
    if progress > 0.0 {
        ui.c.arc(
            cx,
            cy,
            64.0 * s,
            10.0 * s,
            0.0,
            progress * std::f32::consts::TAU,
            DANGER,
        );
    }
    // 전원 기호: 세로선(74,50)-(74,72), 아래로 도는 호(시안의 "M60 58a22 22 0 1 0 28 0")
    let (lx, l0, l1) = (ui.x(rx + 74.0), ui.y(ry + 50.0), ui.y(ry + 72.0));
    ui.c.line(lx, l0, lx, l1, 6.0 * s, WHITE);
    let (acx, acy) = (ui.x(rx + 74.0), ui.y(ry + 58.0 + 288f32.sqrt()));
    let a = 14f32.atan2(288f32.sqrt());
    ui.c.arc(
        acx,
        acy,
        22.0 * s,
        6.0 * s,
        a,
        std::f32::consts::TAU - 2.0 * a,
        WHITE,
    );
    let mut cap_top = ry + 148.0 + 22.0;
    for line in caption {
        let w = ui.measure(22.0, Weight::SemiBold, line, 0.0);
        ui.text(
            px + (panel_w - w) / 2.0,
            cap_top,
            22.0,
            Weight::SemiBold,
            WHITE,
            line,
            0.0,
            None,
        );
        cap_top += cap_lh;
    }
    px
}

type Lists = [(&'static str, &'static [&'static str]); 2];
const LIST_LH: f32 = 17.0 * 1.7;

/// 지우는 것과 남기는 것 두 칸의 높이. 줄 수가 다르면 긴 쪽에 맞춘다
fn lists_height(ui: &Ui, lists: &Lists) -> f32 {
    let rows = lists[0].1.len().max(lists[1].1.len()) as f32;
    20.0 + ui.line_h(15.0) + 10.0 + rows * LIST_LH + 20.0
}

fn erase_keep_lists(ui: &mut Ui, y: f32, width: f32, lists: &Lists) {
    let box_h = lists_height(ui, lists);
    let bw = (width - 16.0) / 2.0;
    let colors = [
        (DANGER_BG, DANGER_LABEL),
        (Color::white(0.08), Color::white(0.75)),
    ];
    for (i, ((label, items), (bg, lc))) in lists.iter().zip(colors).enumerate() {
        let bx = PAD_X + i as f32 * (bw + 16.0);
        ui.rect(bx, y, bw, box_h, 14.0, bg);
        ui.text(
            bx + 22.0,
            y + 20.0,
            15.0,
            Weight::SemiBold,
            lc,
            label,
            0.0,
            None,
        );
        let mut ly = y + 20.0 + ui.line_h(15.0) + 10.0;
        for it in *items {
            ui.text(
                bx + 22.0,
                ly,
                17.0,
                Weight::Regular,
                Color::white(0.88),
                it,
                0.0,
                Some(1.7),
            );
            ly += LIST_LH;
        }
    }
}

fn confirm(ui: &mut Ui, progress: f32) {
    ui.header(t::TITLE, None);
    let area_top = BODY_TOP;
    let area_h = FOOTER_TOP - GAP - area_top;
    let px = hold_panel(ui, progress, &t::HOLD_CAPTION);

    // 왼쪽 칸: 제목, 문단(굵은 "파일 꺼내기"를 끼운다), 지우는 것·남기는 것
    let left_w = px - 56.0 - PAD_X;
    let h1 = ui.line_h(40.0);
    let para_lh = 20.0 * 1.55;
    let para = format!(
        "{}{}{}",
        t::FACTORY_BODY_1,
        t::FACTORY_BODY_BOLD,
        t::FACTORY_BODY_2
    );
    let lines = ui.wrap(20.0, Weight::Regular, &para, left_w);
    let lists = [(t::ERASES, t::ERASES_LIST), (t::KEEPS, t::KEEPS_LIST)];
    let box_h = lists_height(ui, &lists);
    let total = h1 + 20.0 + lines.len() as f32 * para_lh + 20.0 + 8.0 + box_h;
    let mut y = area_top + (area_h - total) / 2.0;
    ui.text(PAD_X, y, 40.0, Weight::Bold, DANGER, t::FACTORY, -0.5, None);
    y += h1 + 20.0;
    for line in &lines {
        para_line(ui, PAD_X, y, line, para_lh);
        y += para_lh;
    }
    y += 20.0 + 8.0;
    erase_keep_lists(ui, y, left_w, &lists);
    ui.footer(
        &[
            &[Part::Chip(t::KEY_POWER), Part::Label(t::HOLD_TO_ERASE)],
            &[
                Part::Chip(t::KEY_VOLUME_UP),
                Part::Chip(t::KEY_VOLUME_DOWN),
                Part::Label(t::CANCEL),
            ],
        ],
        "",
    );
}

/// 문단 한 줄. 굵게 할 낱말("파일 꺼내기")이 들어 있으면 그 부분만 흰색 굵게 그린다
fn para_line(ui: &mut Ui, x: f32, top: f32, line: &str, lh: f32) {
    let normal = Color::white(0.86);
    match line.find(t::FACTORY_BODY_BOLD) {
        Some(at) => {
            let (a, rest) = line.split_at(at);
            let (b, c) = rest.split_at(t::FACTORY_BODY_BOLD.len());
            let mut cx = x;
            cx += ui.text(
                cx,
                top,
                20.0,
                Weight::Regular,
                normal,
                a,
                0.0,
                Some(lh / 20.0),
            );
            cx += ui.text(cx, top, 20.0, Weight::Bold, WHITE, b, 0.0, Some(lh / 20.0));
            ui.text(
                cx,
                top,
                20.0,
                Weight::Regular,
                normal,
                c,
                0.0,
                Some(lh / 20.0),
            );
        }
        None => {
            ui.text(
                x,
                top,
                20.0,
                Weight::Regular,
                normal,
                line,
                0.0,
                Some(lh / 20.0),
            );
        }
    }
}

fn working(ui: &mut Ui, item: Item, spin: f32, header: &str) {
    ui.header(t::TITLE, Some(header));
    let (title, _) = item_text(item, &Facts::default());
    let title_h = ui.line_h(34.0);
    let total = 96.0 + 32.0 + title_h;
    let top = BODY_TOP + (DESIGN_H - PAD_BOTTOM - BODY_TOP - total) / 2.0;
    let (cx, cy, s) = (ui.x(DESIGN_W / 2.0), ui.y(top + 48.0), ui.s);
    ui.c.ring(cx, cy, 40.0 * s, 8.0 * s, Color::white(0.16));
    ui.c.arc(
        cx,
        cy,
        40.0 * s,
        8.0 * s,
        spin,
        std::f32::consts::FRAC_PI_2,
        WHITE,
    );
    let w = ui.measure(34.0, Weight::Bold, title, -0.4);
    ui.text(
        (DESIGN_W - w) / 2.0,
        top + 96.0 + 32.0,
        34.0,
        Weight::Bold,
        WHITE,
        title,
        -0.4,
        None,
    );
}

fn hold(ui: &mut Ui, item: Item, link_up: bool, header: &str, system: &str) {
    ui.header(t::TITLE, Some(header));
    let (title, body, code, code_size, code_weight, power) = match item {
        Item::Terminal => (
            t::TERMINAL,
            t::TERMINAL_BODY,
            t::TERMINAL_COMMAND,
            36.0,
            Weight::Medium,
            t::CLOSE,
        ),
        _ => (
            t::EXPORT,
            t::EXPORT_BODY,
            t::EXPORT_URL,
            48.0,
            Weight::SemiBold,
            t::FINISH,
        ),
    };
    let area_top = BODY_TOP;
    let area_h = FOOTER_TOP - GAP - area_top;
    let lines = ui.wrap(20.0, Weight::Regular, body, CONTENT_W);
    let para_lh = 20.0 * 1.55;
    let code_box_h = 22.0 + ui.line_h(code_size) + 22.0;
    let status_h = ui.line_h(17.0).max(12.0);
    let total =
        ui.line_h(40.0) + 24.0 + lines.len() as f32 * para_lh + 24.0 + code_box_h + 24.0 + status_h;
    let mut y = area_top + (area_h - total) / 2.0;
    ui.text(PAD_X, y, 40.0, Weight::Bold, WHITE, title, -0.5, None);
    y += ui.line_h(40.0) + 24.0;
    for l in &lines {
        ui.text(
            PAD_X,
            y,
            20.0,
            Weight::Regular,
            Color::white(0.86),
            l,
            0.0,
            Some(1.55),
        );
        y += para_lh;
    }
    y += 24.0;
    let spacing = if item == Item::Terminal { 0.0 } else { -0.3 };
    let cw = ui.measure(code_size, code_weight, code, spacing);
    ui.rect(PAD_X, y, cw + 64.0, code_box_h, 16.0, Color::white(0.1));
    ui.text(
        PAD_X + 32.0,
        y + 22.0,
        code_size,
        code_weight,
        WHITE,
        code,
        spacing,
        None,
    );
    y += code_box_h + 24.0;
    link_status(ui, y, link_up);
    ui.footer(&[&[Part::Chip(t::KEY_POWER), Part::Label(power)]], system);
}

/// 컴퓨터가 USB를 잡았는지 점과 글로
fn link_status(ui: &mut Ui, y: f32, link_up: bool) {
    let h = ui.line_h(17.0).max(12.0);
    let dot = if link_up { LINK_UP } else { Color::white(0.4) };
    ui.rect(PAD_X, y + h / 2.0 - 6.0, 12.0, 12.0, 6.0, dot);
    let label = if link_up { t::LINK_UP } else { t::LINK_WAITING };
    ui.text(
        PAD_X + 24.0,
        y + (h - ui.line_h(17.0)) / 2.0,
        17.0,
        Weight::Regular,
        Color::white(0.78),
        label,
        0.0,
        None,
    );
}

fn error(ui: &mut Ui, item: Item, detail: &str, changed: bool, header: &str, system: &str) {
    ui.header(t::TITLE, Some(header));
    let (title, _) = item_text(item, &Facts::default());
    let area_top = BODY_TOP;
    let area_h = FOOTER_TOP - GAP - area_top;
    let detail_lh = 17.0 * 1.6;
    let mut lines = ui.wrap(17.0, Weight::Regular, detail, CONTENT_W - 48.0);
    lines.truncate(4);
    let box_h = 20.0 + lines.len().max(1) as f32 * detail_lh + 20.0;
    let note_h = if changed { 0.0 } else { 20.0 + ui.line_h(17.0) };
    let total = ui.line_h(20.0) + 20.0 + ui.line_h(40.0) + 20.0 + box_h + note_h;
    let mut y = area_top + (area_h - total) / 2.0;
    ui.text(
        PAD_X,
        y,
        20.0,
        Weight::Regular,
        Color::white(0.7),
        title,
        0.0,
        None,
    );
    y += ui.line_h(20.0) + 20.0;
    ui.text(PAD_X, y, 40.0, Weight::Bold, DANGER, t::FAILED, -0.5, None);
    y += ui.line_h(40.0) + 20.0;
    ui.rect(PAD_X, y, CONTENT_W, box_h, 14.0, Color::white(0.08));
    let mut ly = y + 20.0;
    for l in &lines {
        ui.text(
            PAD_X + 24.0,
            ly,
            17.0,
            Weight::Regular,
            Color::white(0.86),
            l,
            0.0,
            Some(1.6),
        );
        ly += detail_lh;
    }
    y += box_h;
    if !changed {
        ui.text(
            PAD_X,
            y + 20.0,
            17.0,
            Weight::Regular,
            Color::white(0.7),
            t::NOTHING_CHANGED,
            0.0,
            None,
        );
    }
    ui.footer(
        &[&[Part::Chip(t::KEY_POWER), Part::Label(t::TO_MENU)]],
        system,
    );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::app::{Entry, Input, Key, Outcome};

    fn facts() -> Facts {
        Facts::parse(
            "system_date=2026-12-08\nkernel=372\nprev_system=2026-12-01\nprev_kernel=371\nexport=1\n\
             android=1\nfactory=1\nterminal=1\n",
        )
    }

    fn render(app: &App, w: usize, h: usize, anim: Anim) -> Canvas {
        let mut c = Canvas::new(w, h);
        let mut f = Fonts::load().unwrap();
        draw(&mut c, &mut f, app, anim);
        c
    }

    fn lit(c: &Canvas, x0: usize, y0: usize, x1: usize, y1: usize) -> usize {
        let mut n = 0;
        for y in y0..y1.min(c.height) {
            for x in x0..x1.min(c.width) {
                if c.get(x, y) != 0 {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn fit_scales_to_the_panel_and_centres_other_shapes() {
        assert_eq!(fit(2944, 1840), (2.0, 0.0, 0.0));
        let (s, ox, oy) = fit(1024, 768);
        assert!((s - 1024.0 / 1472.0).abs() < 1e-6);
        assert_eq!(ox, 0.0);
        assert!(oy > 0.0, "4:3 화면은 위아래가 빈다");
    }

    #[test]
    fn menu_highlights_the_selected_row() {
        let app = App::new(facts(), Entry::Auto, Duration::ZERO);
        let c = render(&app, 1472, 920, Anim::default());
        // 미리 고른 줄은 두 번째(이전 시스템): 위 119.8 + 70 = 189.8에서 64 높이. 오른쪽 빈 곳에 회색 배경이 있다
        let sel = c.get(1000, 220);
        assert_eq!(sel, 0x292929, "rgba(255,255,255,0.16) 위의 검정");
        assert_eq!(c.get(1000, 150), 0, "고르지 않은 줄은 바탕이 없다");
        // 머리줄 글자와 아래줄 글자가 있다
        assert!(lit(&c, 150, 56, 330, 92) > 300);
        assert!(lit(&c, 900, 850, 1376, 880) > 300);
    }

    #[test]
    fn manual_banner_only_while_waiting() {
        let mut app = App::new(facts(), Entry::Manual, Duration::ZERO);
        let c = render(&app, 1472, 920, Anim::default());
        assert_eq!(c.get(1300, 125), 0x141414, "띠 배경 rgba(255,255,255,0.08)");
        app.handle(Input::Press(Key::Down), Duration::from_secs(1));
        let c = render(&app, 1472, 920, Anim::default());
        assert_ne!(c.get(1300, 125), 0x141414);
    }

    #[test]
    fn every_screen_draws_inside_the_panel_without_panicking() {
        // 여러 화면 크기(패널, 4:3, 아주 작은 것)와 모든 화면 상태
        for (w, h) in [(2944, 1840), (1024, 768), (320, 200), (1, 1)] {
            let mut app = App::new(facts(), Entry::Manual, Duration::ZERO);
            render(&app, w, h, Anim::default());
            app.screen = Screen::Confirm { held_since: None };
            render(
                &app,
                w,
                h,
                Anim {
                    hold: 0.4,
                    ..Anim::default()
                },
            );
            render(
                &app,
                w,
                h,
                Anim {
                    hold: 1.0,
                    ..Anim::default()
                },
            );
            for item in [Item::PrevSystem, Item::Export, Item::Terminal] {
                app.screen = Screen::Working { item };
                render(
                    &app,
                    w,
                    h,
                    Anim {
                        spin: 7.0,
                        ..Anim::default()
                    },
                );
            }
            app.screen = Screen::Hold { item: Item::Export };
            render(
                &app,
                w,
                h,
                Anim {
                    link_up: true,
                    ..Anim::default()
                },
            );
            app.screen = Screen::Hold {
                item: Item::Terminal,
            };
            render(&app, w, h, Anim::default());
            app.screen = Screen::Error {
                item: Item::PrevKernel,
                detail: "x".repeat(2000),
                changed: false,
            };
            render(&app, w, h, Anim::default());
            app.screen = Screen::Error {
                item: Item::PrevKernel,
                detail: String::new(),
                changed: true,
            };
            render(&app, w, h, Anim::default());
        }
    }

    #[test]
    fn hold_ring_grows_with_the_press() {
        let mut app = App::new(facts(), Entry::Auto, Duration::ZERO);
        app.screen = Screen::Confirm { held_since: None };
        let red = |c: &Canvas| {
            c.pixels
                .iter()
                .filter(|&&p| (p >> 16) & 0xff > 200 && p & 0xff < 120)
                .count()
        };
        let none = render(&app, 1472, 920, Anim::default());
        let half = render(
            &app,
            1472,
            920,
            Anim {
                hold: 0.5,
                ..Anim::default()
            },
        );
        let full = render(
            &app,
            1472,
            920,
            Anim {
                hold: 1.0,
                ..Anim::default()
            },
        );
        // 제목 "공장 초기화"도 붉어서 바탕값을 뺀다
        let (a, b, c) = (red(&none), red(&half) - red(&none), red(&full) - red(&none));
        assert!(a > 0);
        assert!(b > 500 && c > b + 500, "{a} {b} {c}");
    }

    #[test]
    fn export_status_dot_follows_the_link() {
        let mut app = App::new(facts(), Entry::Auto, Duration::ZERO);
        app.finished(Item::Export, false, Outcome::Hold, Duration::ZERO);
        let green = |c: &Canvas| c.pixels.iter().filter(|&&p| p == 0x4CD964).count();
        assert!(
            green(&render(
                &app,
                1472,
                920,
                Anim {
                    link_up: true,
                    ..Anim::default()
                }
            )) > 50
        );
        assert_eq!(green(&render(&app, 1472, 920, Anim::default())), 0);
    }

    #[test]
    fn wrap_breaks_at_spaces_and_inside_long_words() {
        let mut c = Canvas::new(10, 10);
        let mut f = Fonts::load().unwrap();
        let ui = Ui {
            c: &mut c,
            f: &mut f,
            s: 1.0,
            ox: 0.0,
            oy: 0.0,
        };
        let lines = ui.wrap(20.0, Weight::Regular, "가나다 라마바 사아자", 80.0);
        assert!(lines.len() >= 2, "{lines:?}");
        assert!(
            lines
                .iter()
                .all(|l| ui.measure(20.0, Weight::Regular, l, 0.0) <= 80.0)
        );
        let long = ui.wrap(17.0, Weight::Regular, &"a".repeat(300), 100.0);
        assert!(long.len() > 3);
        assert!(long.iter().all(|l| !l.is_empty()));
        assert!(ui.wrap(17.0, Weight::Regular, "", 100.0).is_empty());
    }

    #[test]
    fn prev_system_text_tells_whether_home_goes_back() {
        let (_, sub) = item_text(Item::PrevSystem, &facts());
        assert_eq!(
            sub.as_deref(),
            Some("2026-12-01 · 내 파일과 계정도 그날로 돌아갑니다")
        );
        let (_, sub) = item_text(
            Item::PrevSystem,
            &Facts::parse("prev_system=2026-12-01\nprev_system_home=keep"),
        );
        assert_eq!(
            sub.as_deref(),
            Some("2026-12-01 · 내 파일과 계정은 그대로입니다")
        );
    }

    /// 기기 화면 크기에서 한 장 그리는 시간. `cargo test --release -p buntos-recovery -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn draw_speed_at_device_size() {
        let mut f = Fonts::load().unwrap();
        let mut c = Canvas::new(2944, 1840);
        for (name, screen) in [
            ("menu", Screen::Menu { selected: 1 }),
            (
                "working",
                Screen::Working {
                    item: Item::PrevSystem,
                },
            ),
            ("confirm", Screen::Confirm { held_since: None }),
        ] {
            let mut app = App::new(facts(), Entry::Auto, Duration::ZERO);
            app.screen = screen;
            draw(&mut c, &mut f, &app, Anim::default());
            let t = std::time::Instant::now();
            for i in 0..10 {
                draw(
                    &mut c,
                    &mut f,
                    &app,
                    Anim {
                        spin: i as f32 * 0.3,
                        hold: i as f32 / 10.0,
                        link_up: false,
                    },
                );
            }
            eprintln!("{name}: {:?} per frame", t.elapsed() / 10);
        }
    }
}
