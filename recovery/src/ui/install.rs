// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 설치 모드의 다섯 화면. 숫자는 시안(디자인 캔버스의 Install-Wait·Confirm·Progress·Paused·Error)의 CSS 값 그대로다.

use super::*;
use crate::install::{Installer, Screen, Step};

/// 안드로이드 자리의 막대. 검은 바탕 위 rgba(255,255,255,0.16)과 같은 색이다(모서리를 겹쳐 그려도 진해지지 않게)
const ANDROID_BAR: Color = Color::rgb(0x29, 0x29, 0x29);
const ROW_H: f32 = 60.0;

pub fn draw_install(c: &mut Canvas, f: &mut Fonts, i: &Installer, anim: Anim) {
    c.clear(BLACK);
    let (s, ox, oy) = fit(c.width, c.height);
    let mut ui = Ui { c, f, s, ox, oy };
    let ui = &mut ui;
    ui.header(t::INSTALL_TITLE, Some(&i.facts.model));
    match &i.screen {
        Screen::Wait => wait(ui, i, anim.link_up),
        Screen::Confirm { .. } => confirm(ui, i, anim.hold),
        Screen::Working { step } => {
            let h = progress_height(ui, None);
            let top = middle(h, DESIGN_H - PAD_BOTTOM);
            progress(ui, i, top, *step, Some(anim.spin), t::INSTALLING, None);
        }
        Screen::Paused => {
            let h = progress_height(ui, Some(t::LINK_LOST_BODY));
            let top = middle(h, FOOTER_TOP - GAP);
            progress(
                ui,
                i,
                top,
                Step::Receive,
                None,
                t::LINK_LOST,
                Some(t::LINK_LOST_BODY),
            );
            android_footer(ui, i);
        }
        Screen::Error {
            step,
            detail,
            changed,
        } => error(ui, i, *step, detail, *changed),
    }
}

/// 높이 h인 덩어리를 내용 칸 가운데에 놓는 위쪽 자리
fn middle(h: f32, bottom: f32) -> f32 {
    BODY_TOP + (bottom - BODY_TOP - h) / 2.0
}

fn title(ui: &mut Ui, y: f32, text: &str, c: Color) {
    ui.text(PAD_X, y, 40.0, Weight::Bold, c, text, -0.5, None);
}

fn paragraph(ui: &mut Ui, mut y: f32, text: &str, width: f32) {
    for l in ui.wrap(20.0, Weight::Regular, text, width) {
        let c = Color::white(0.86);
        ui.text(PAD_X, y, 20.0, Weight::Regular, c, &l, 0.0, Some(1.55));
        y += 20.0 * 1.55;
    }
}

fn paragraph_height(ui: &Ui, text: &str, width: f32) -> f32 {
    ui.wrap(20.0, Weight::Regular, text, width).len() as f32 * 20.0 * 1.55
}

/// 안드로이드로 돌아갈 수 있을 때만 그 키를 적는다
fn android_footer(ui: &mut Ui, i: &Installer) {
    if i.facts.android {
        ui.footer(&[&[Part::Chip(t::KEY_POWER), Part::Label(t::ANDROID)]], "");
    }
}

fn wait(ui: &mut Ui, i: &Installer, link_up: bool) {
    let para_h = paragraph_height(ui, t::INSTALL_START_BODY, CONTENT_W);
    let total = ui.line_h(40.0) + 24.0 + para_h + 24.0 + ui.line_h(17.0);
    let mut y = middle(total, FOOTER_TOP - GAP);
    title(ui, y, t::INSTALL_START, WHITE);
    y += ui.line_h(40.0) + 24.0;
    paragraph(ui, y, t::INSTALL_START_BODY, CONTENT_W);
    y += para_h + 24.0;
    link_status(ui, y, link_up);
    android_footer(ui, i);
}

/// 바이트를 화면의 GB로(제조사가 적는 10의 거듭제곱)
fn gb(bytes: u64) -> u64 {
    (bytes + 500_000_000) / 1_000_000_000
}

fn confirm(ui: &mut Ui, i: &Installer, held: f32) {
    let px = hold_panel(ui, held, &t::INSTALL_HOLD_CAPTION);
    let width = px - 56.0 - PAD_X;
    let lists = [(t::ERASES, t::INSTALL_ERASES), (t::KEEPS, t::INSTALL_KEEPS)];
    let f = &i.facts;
    let bars: Vec<(&str, u64, u64)> = [
        (t::SPACE_NOW, f.android_now, 0),
        (t::SPACE_AFTER, f.android_after, f.root),
    ]
    .into_iter()
    .filter(|&(_, a, b)| f.android_now > 0 && a + b > 0)
    .collect();
    let para_h = paragraph_height(ui, t::INSTALL_WARNING, width);
    let mut total = ui.line_h(40.0) + 20.0 + para_h + 20.0 + 8.0 + lists_height(ui, &lists);
    if !bars.is_empty() {
        total += 20.0 + 8.0 + bars.len() as f32 * 50.0 - 10.0;
    }
    let mut y = middle(total, FOOTER_TOP - GAP);
    let version = i.request.as_ref().map_or("", |r| &r.version);
    title(ui, y, &t::install_version(version), DANGER);
    y += ui.line_h(40.0) + 20.0;
    paragraph(ui, y, t::INSTALL_WARNING, width);
    y += para_h + 20.0 + 8.0;
    erase_keep_lists(ui, y, width, &lists);
    y += lists_height(ui, &lists) + 20.0 + 8.0;
    for (label, android, root) in bars {
        let top = y + (40.0 - ui.line_h(15.0)) / 2.0;
        let dim = Color::white(0.7);
        ui.text(PAD_X, top, 15.0, Weight::Regular, dim, label, 0.0, None);
        space_bar(ui, PAD_X + 76.0, y, width - 76.0, android, root);
        y += 50.0;
    }
    ui.footer(
        &[
            &[Part::Chip(t::KEY_POWER), Part::Label(t::HOLD_TO_INSTALL)],
            &[
                Part::Chip(t::KEY_VOLUME_UP),
                Part::Chip(t::KEY_VOLUME_DOWN),
                Part::Label(t::CANCEL),
            ],
        ],
        "",
    );
}

/// 안드로이드(왼쪽)와 buntOS(오른쪽)가 차지하는 몫. 작은 쪽도 글이 들어갈 만큼은 둔다
fn space_bar(ui: &mut Ui, x: f32, y: f32, w: f32, android: u64, root: u64) {
    const H: f32 = 40.0;
    const R: f32 = 10.0;
    let parts: Vec<(u64, String, Color, Color)> = [
        (android, t::android_space(gb(android)), ANDROID_BAR, WHITE),
        (root, t::buntos_space(gb(root)), WHITE, BLACK),
    ]
    .into_iter()
    .filter(|p| p.0 > 0)
    .collect();
    let gaps = 2.0 * (parts.len() - 1) as f32;
    let sum: u64 = parts.iter().map(|p| p.0).sum();
    let need = |ui: &Ui, s: &str| ui.measure(15.0, Weight::Medium, s, 0.0) + 28.0;
    let mut widths: Vec<f32> = parts
        .iter()
        .map(|p| (w - gaps) * (p.0 as f64 / sum as f64) as f32)
        .collect();
    if let [a, _] = widths[..] {
        let (na, nb) = (need(ui, &parts[0].1), need(ui, &parts[1].1));
        let a = a.clamp(na, (w - gaps - nb).max(na));
        widths = vec![a, w - gaps - a];
    }
    let last = parts.len() - 1;
    let mut px = x;
    for (n, ((_, label, bg, fg), pw)) in parts.iter().zip(&widths).enumerate() {
        ui.rect(px, y, *pw, H, R, *bg);
        // 안쪽 모서리는 둥글지 않다
        if n > 0 {
            ui.rect(px, y, R, H, 0.0, *bg);
        }
        if n < last {
            ui.rect(px + pw - R, y, R, H, 0.0, *bg);
        }
        let top = y + (H - ui.line_h(15.0)) / 2.0;
        ui.text(px + 14.0, top, 15.0, Weight::Medium, *fg, label, 0.0, None);
        px += pw + 2.0;
    }
}

pub fn step_name(s: Step) -> &'static str {
    match s {
        Step::Split => t::STEP_SPLIT,
        Step::Receive => t::STEP_RECEIVE,
        Step::Unpack => t::STEP_UNPACK,
        Step::Firmware => t::STEP_FIRMWARE,
        Step::Finish => t::STEP_FINISH,
    }
}

/// 줄마다 아래에 1px 금이 있다(마지막 줄 말고)
const LIST_H: f32 = 6.0 + 5.0 * ROW_H + 4.0 + 6.0;

fn progress_height(ui: &Ui, body: Option<&str>) -> f32 {
    let para = body.map_or(0.0, |b| paragraph_height(ui, b, CONTENT_W) + 24.0);
    ui.line_h(40.0) + 24.0 + para + 10.0 + 24.0 + LIST_H
}

/// 제목, 전체 막대, 다섯 단계. spin이 없으면 멈춘 모습이다
fn progress(
    ui: &mut Ui,
    i: &Installer,
    mut y: f32,
    now: Step,
    spin: Option<f32>,
    head: &str,
    body: Option<&str>,
) {
    title(ui, y, head, WHITE);
    y += ui.line_h(40.0) + 24.0;
    if let Some(b) = body {
        paragraph(ui, y, b, CONTENT_W);
        y += paragraph_height(ui, b, CONTENT_W) + 24.0;
    }
    ui.rect(PAD_X, y, CONTENT_W, 10.0, 5.0, Color::white(0.16));
    let done = CONTENT_W * i.overall().clamp(0.0, 1.0);
    let fill = Color::white(if spin.is_some() { 1.0 } else { 0.45 });
    if done >= 1.0 {
        // 둥근 끝이 막대보다 넓어지지 않게 한다
        ui.rect(PAD_X, y, done, 10.0, (done / 2.0).min(5.0), fill);
    }
    y += 10.0 + 24.0;
    ui.rect(PAD_X, y, CONTENT_W, LIST_H, 20.0, Color::white(0.06));
    y += 6.0;
    let (left, right) = (PAD_X + 28.0, DESIGN_W - PAD_X - 28.0);
    for (n, s) in Step::ALL.into_iter().enumerate() {
        step_icon(ui, left, y + (ROW_H - 26.0) / 2.0, s, now, spin);
        let (weight, color) = match s.cmp(&now) {
            std::cmp::Ordering::Less => (Weight::Medium, WHITE),
            std::cmp::Ordering::Equal => (Weight::SemiBold, WHITE),
            std::cmp::Ordering::Greater => (Weight::Medium, Color::white(0.62)),
        };
        let top = y + (ROW_H - ui.line_h(20.0)) / 2.0;
        ui.text(
            left + 26.0 + 18.0,
            top,
            20.0,
            weight,
            color,
            step_name(s),
            0.0,
            None,
        );
        if s == Step::Receive
            && now == s
            && let Some(r) = &i.request
        {
            let label = t::received(i.received, r.size);
            let w = ui.measure(17.0, Weight::Regular, &label, 0.0);
            let top = y + (ROW_H - ui.line_h(17.0)) / 2.0;
            let c = Color::white(0.85);
            ui.text(right - w, top, 17.0, Weight::Regular, c, &label, 0.0, None);
        }
        y += ROW_H;
        if n + 1 < Step::ALL.len() {
            ui.rect(left, y, right - left, 1.0, 0.0, Color::white(0.1));
            y += 1.0;
        }
    }
}

fn step_icon(ui: &mut Ui, x: f32, y: f32, s: Step, now: Step, spin: Option<f32>) {
    let (cx, cy, k) = (ui.x(x + 13.0), ui.y(y + 13.0), ui.s);
    let at = |a: f32, b: f32| (cx + (a - 13.0) * k, cy + (b - 13.0) * k);
    match (s.cmp(&now), spin) {
        (std::cmp::Ordering::Less, _) => {
            ui.rect(x + 1.0, y + 1.0, 24.0, 24.0, 12.0, LINK_UP);
            let mark = [at(7.5, 13.5), at(11.0, 17.0), at(18.5, 9.0)];
            ui.c.polyline(&mark, 2.4 * k, BLACK);
        }
        (std::cmp::Ordering::Equal, Some(spin)) => {
            ui.c.ring(cx, cy, 11.0 * k, 3.0 * k, Color::white(0.22));
            let quarter = std::f32::consts::FRAC_PI_2;
            ui.c.arc(cx, cy, 11.0 * k, 3.0 * k, spin, quarter, WHITE);
        }
        (std::cmp::Ordering::Equal, None) => {
            for x in [10.0, 16.0] {
                ui.c.polyline(&[at(x, 9.0), at(x, 17.0)], 2.4 * k, WHITE);
            }
            ui.c.ring(cx, cy, 11.0 * k, 2.0 * k, WHITE);
        }
        (std::cmp::Ordering::Greater, _) => {
            ui.c.ring(cx, cy, 11.0 * k, 2.0 * k, Color::white(0.3));
        }
    }
}

fn error(ui: &mut Ui, i: &Installer, step: Option<Step>, detail: &str, changed: bool) {
    let mut lines = ui.wrap(17.0, Weight::Regular, detail, CONTENT_W - 48.0);
    lines.truncate(4);
    let detail_lh = 17.0 * 1.6;
    let box_h = 20.0 + lines.len().max(1) as f32 * detail_lh + 20.0;
    let label_h = step.map_or(0.0, |_| ui.line_h(20.0) + 20.0);
    let total = label_h + ui.line_h(40.0) + 20.0 + box_h + 20.0 + ui.line_h(17.0);
    let mut y = middle(total, FOOTER_TOP - GAP);
    let dim = Color::white(0.7);
    if let Some(s) = step {
        let name = step_name(s);
        ui.text(PAD_X, y, 20.0, Weight::Regular, dim, name, 0.0, None);
        y += label_h;
    }
    title(ui, y, t::INSTALL_FAILED, DANGER);
    y += ui.line_h(40.0) + 20.0;
    ui.rect(PAD_X, y, CONTENT_W, box_h, 14.0, Color::white(0.08));
    let mut ly = y + 20.0;
    for l in &lines {
        let c = Color::white(0.86);
        ui.text(
            PAD_X + 24.0,
            ly,
            17.0,
            Weight::Regular,
            c,
            l,
            0.0,
            Some(1.6),
        );
        ly += detail_lh;
    }
    let note = if changed {
        t::RETRY_SKIPS_DONE
    } else {
        t::NOTHING_CHANGED
    };
    y += box_h + 20.0;
    ui.text(PAD_X, y, 17.0, Weight::Regular, dim, note, 0.0, None);
    let retry: &[Part] = &[Part::Chip(t::KEY_POWER), Part::Label(t::TRY_AGAIN)];
    let android: &[Part] = &[
        Part::Chip(t::KEY_VOLUME_UP),
        Part::Chip(t::KEY_VOLUME_DOWN),
        Part::Label(t::ANDROID),
    ];
    let n = if i.facts.android { 2 } else { 1 };
    ui.footer(&[retry, android][..n], "");
}
