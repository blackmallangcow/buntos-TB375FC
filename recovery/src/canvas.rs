// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 한 장의 픽셀(XRGB8888)과 그리기 도구. 모양은 모두 거리 함수(SDF)로 그려 가장자리를 1픽셀 폭으로 부드럽게 한다.
//! 좌표는 기기 픽셀이다. 시안 단위에서 바꾸는 일은 `ui.rs`가 한다.

/// 0~1 범위의 RGBA. 알파는 덮는 정도다
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 1.0)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    /// 흰색에 알파를 준 것(시안의 rgba(255,255,255,a))
    pub const fn white(a: f32) -> Self {
        Self::rgba(255, 255, 255, a)
    }
}

/// 덮는 범위를 기기 픽셀로 잡은 직사각형. 바뀐 곳(damage)을 알리는 데도 쓴다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    pub fn clear(&mut self, c: Color) {
        let v = pack(c.r, c.g, c.b);
        self.pixels.fill(v);
    }

    /// (x, y)에 c를 cov만큼 덮는다. 범위 밖은 버린다
    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: Color, cov: f32) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let a = (c.a * cov).clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let i = y as usize * self.width + x as usize;
        let d = self.pixels[i];
        let (dr, dg, db) = unpack(d);
        self.pixels[i] = pack(
            c.r * a + dr * (1.0 - a),
            c.g * a + dg * (1.0 - a),
            c.b * a + db * (1.0 - a),
        );
    }

    pub fn get(&self, x: usize, y: usize) -> u32 {
        self.pixels[y * self.width + x]
    }

    /// 화면 안으로 자른 범위. 비면 None
    fn clip(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<(i32, i32, i32, i32)> {
        let ax = (x0.floor() as i32).max(0);
        let ay = (y0.floor() as i32).max(0);
        let bx = (x1.ceil() as i32).min(self.width as i32);
        let by = (y1.ceil() as i32).min(self.height as i32);
        (ax < bx && ay < by).then_some((ax, ay, bx, by))
    }

    /// 픽셀 중심마다 거리 함수 d(px, py)를 재서 d <= 0 안쪽을 칠한다. 가장자리 1픽셀은 거리로 덮는 정도를 정한다
    fn fill_sdf(&mut self, bounds: (f32, f32, f32, f32), c: Color, d: impl Fn(f32, f32) -> f32) {
        let Some((ax, ay, bx, by)) = self.clip(
            bounds.0 - 1.0,
            bounds.1 - 1.0,
            bounds.2 + 1.0,
            bounds.3 + 1.0,
        ) else {
            return;
        };
        for y in ay..by {
            for x in ax..bx {
                let dist = d(x as f32 + 0.5, y as f32 + 0.5);
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(x, y, c, cov);
                }
            }
        }
    }

    /// 모서리를 둥글린 직사각형(r = 0이면 그냥 직사각형)
    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = r.clamp(0.0, w.min(h) / 2.0);
        let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        self.fill_sdf((x, y, x + w, y + h), c, |px, py| {
            round_rect_sdf(px - cx, py - cy, hw, hh, r)
        });
    }

    /// 둥근 직사각형의 테두리. width는 안쪽으로 그린다(CSS border와 같다)
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        width: f32,
        c: Color,
    ) {
        if w <= 0.0 || h <= 0.0 || width <= 0.0 {
            return;
        }
        let r = r.clamp(0.0, w.min(h) / 2.0);
        let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        self.fill_sdf((x, y, x + w, y + h), c, |px, py| {
            let d = round_rect_sdf(px - cx, py - cy, hw, hh, r);
            // 바깥 가장자리 d <= 0, 안쪽 가장자리 d >= -width
            d.max(-d - width)
        });
    }

    /// 끝이 둥근 선분(SVG stroke-linecap: round)
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
        let hw = width / 2.0;
        let bounds = (
            x0.min(x1) - hw,
            y0.min(y1) - hw,
            x0.max(x1) + hw,
            y0.max(y1) + hw,
        );
        self.fill_sdf(bounds, c, |px, py| {
            segment_distance(px, py, x0, y0, x1, y1) - hw
        });
    }

    /// 꺾은선. 꼭짓점을 둥글게 잇는다(stroke-linejoin: round). 선분을 겹쳐 그리지 않고 한 번에 칠해 알파가 겹치지 않는다
    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, c: Color) {
        if pts.len() < 2 {
            return;
        }
        let hw = width / 2.0;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in pts {
            x0 = x0.min(x - hw);
            y0 = y0.min(y - hw);
            x1 = x1.max(x + hw);
            y1 = y1.max(y + hw);
        }
        self.fill_sdf((x0, y0, x1, y1), c, |px, py| {
            pts.windows(2)
                .map(|s| segment_distance(px, py, s[0].0, s[0].1, s[1].0, s[1].1))
                .fold(f32::MAX, f32::min)
                - hw
        });
    }

    /// 원의 테두리(띠). r은 띠의 가운데 반지름
    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, width: f32, c: Color) {
        let o = r + width / 2.0;
        self.fill_sdf((cx - o, cy - o, cx + o, cy + o), c, |px, py| {
            ((px - cx).hypot(py - cy) - r).abs() - width / 2.0
        });
    }

    /// 끝이 둥근 호. start는 12시 방향에서 시계 방향으로 잰 시작 각(라디안), sweep은 시계 방향으로 잰 길이(음수면 반시계)
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, width: f32, start: f32, sweep: f32, c: Color) {
        let sweep = sweep.clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
        if sweep.abs() < 1e-4 {
            return;
        }
        let o = r + width / 2.0;
        // 반시계 호는 시작과 끝을 바꿔 시계 호로 다룬다
        let (a0, len) = if sweep < 0.0 {
            (start + sweep, -sweep)
        } else {
            (start, sweep)
        };
        let end = |a: f32| (cx + r * a.sin(), cy - r * a.cos());
        let (sx, sy) = end(a0);
        let (ex, ey) = end(a0 + len);
        self.fill_sdf((cx - o, cy - o, cx + o, cy + o), c, |px, py| {
            let (dx, dy) = (px - cx, py - cy);
            // 12시에서 시계 방향 각
            let mut a = dx.atan2(-dy) - a0;
            a = a.rem_euclid(std::f32::consts::TAU);
            if a <= len {
                (dx.hypot(dy) - r).abs() - width / 2.0
            } else {
                (px - sx).hypot(py - sy).min((px - ex).hypot(py - ey)) - width / 2.0
            }
        });
    }

    /// 덮는 정도 비트맵(글리프)을 (x, y)에 놓는다
    pub fn coverage(&mut self, x: i32, y: i32, w: usize, h: usize, cov: &[u8], c: Color) {
        for row in 0..h {
            let py = y + row as i32;
            if py < 0 || py as usize >= self.height {
                continue;
            }
            for col in 0..w {
                let v = cov[row * w + col];
                if v != 0 {
                    self.blend(x + col as i32, py, c, v as f32 / 255.0);
                }
            }
        }
    }
}

#[inline]
fn pack(r: f32, g: f32, b: f32) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    (q(r) << 16) | (q(g) << 8) | q(b)
}

#[inline]
fn unpack(v: u32) -> (f32, f32, f32) {
    (
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
    )
}

/// 가운데가 원점이고 반폭 hw, 반높이 hh, 모서리 반지름 r인 둥근 직사각형까지의 부호 있는 거리
fn round_rect_sdf(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = px.abs() - (hw - r);
    let qy = py.abs() - (hh - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn segment_distance(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - (x0 + t * dx)).hypot(py - (y0 + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Color = Color::white(1.0);

    fn red(c: &Canvas, x: usize, y: usize) -> u32 {
        (c.get(x, y) >> 16) & 0xff
    }

    #[test]
    fn blend_mixes_with_alpha_and_ignores_outside() {
        let mut c = Canvas::new(4, 4);
        c.blend(1, 1, Color::white(0.5), 1.0);
        assert_eq!(c.get(1, 1), 0x808080);
        // 경계: 음수와 너비 바깥은 버린다(패닉 없음)
        c.blend(-1, 0, WHITE, 1.0);
        c.blend(4, 0, WHITE, 1.0);
        c.blend(0, 4, WHITE, 1.0);
        assert!(c.pixels.iter().filter(|&&p| p != 0).count() == 1);
    }

    #[test]
    fn rect_covers_inside_and_softens_edges() {
        let mut c = Canvas::new(20, 20);
        c.fill_round_rect(5.0, 5.0, 10.0, 10.0, 0.0, WHITE);
        assert_eq!(red(&c, 10, 10), 255);
        assert_eq!(red(&c, 5, 5), 255, "모서리 픽셀 중심은 안쪽이다");
        assert_eq!(red(&c, 4, 10), 0);
        assert_eq!(red(&c, 15, 10), 0);
        // 반 픽셀에 걸친 가장자리는 반쯤 덮인다
        let mut c = Canvas::new(20, 20);
        c.fill_round_rect(5.5, 5.0, 10.0, 10.0, 0.0, WHITE);
        assert!((120..=135).contains(&red(&c, 5, 10)), "{}", red(&c, 5, 10));
    }

    #[test]
    fn rounded_corner_is_cut() {
        let mut c = Canvas::new(40, 40);
        c.fill_round_rect(0.0, 0.0, 40.0, 40.0, 14.0, WHITE);
        assert_eq!(red(&c, 0, 0), 0, "둥근 모서리의 맨 끝은 비어 있다");
        assert_eq!(red(&c, 20, 0), 255);
        assert_eq!(red(&c, 20, 20), 255);
    }

    #[test]
    fn degenerate_shapes_draw_nothing() {
        let mut c = Canvas::new(10, 10);
        c.fill_round_rect(2.0, 2.0, 0.0, 5.0, 1.0, WHITE);
        c.fill_round_rect(2.0, 2.0, -3.0, 5.0, 1.0, WHITE);
        c.stroke_round_rect(2.0, 2.0, 5.0, 5.0, 1.0, 0.0, WHITE);
        c.arc(5.0, 5.0, 3.0, 1.0, 0.0, 0.0, WHITE);
        c.polyline(&[(1.0, 1.0)], 2.0, WHITE);
        assert!(c.pixels.iter().all(|&p| p == 0));
        // 화면 밖에 통째로 있는 모양
        c.fill_round_rect(100.0, 100.0, 5.0, 5.0, 1.0, WHITE);
        c.line(-50.0, -50.0, -40.0, -40.0, 3.0, WHITE);
        assert!(c.pixels.iter().all(|&p| p == 0));
    }

    #[test]
    fn stroke_leaves_the_middle_empty() {
        let mut c = Canvas::new(30, 30);
        c.stroke_round_rect(0.0, 0.0, 30.0, 30.0, 6.0, 1.0, WHITE);
        assert_eq!(red(&c, 15, 15), 0);
        assert_eq!(red(&c, 15, 0), 255);
        assert_eq!(red(&c, 15, 1), 0);
    }

    #[test]
    fn arc_covers_only_its_sweep() {
        let mut c = Canvas::new(100, 100);
        // 12시에서 시계 방향으로 4분의 1(3시까지)
        c.arc(
            50.0,
            50.0,
            40.0,
            6.0,
            0.0,
            std::f32::consts::FRAC_PI_2,
            WHITE,
        );
        assert_eq!(red(&c, 78, 22), 255, "1시 반 방향은 칠한다");
        assert_eq!(red(&c, 22, 78), 0, "7시 반 방향은 비어 있다");
        assert_eq!(red(&c, 50, 50), 0);
        // 반시계 호는 왼쪽 위
        let mut c = Canvas::new(100, 100);
        c.arc(
            50.0,
            50.0,
            40.0,
            6.0,
            0.0,
            -std::f32::consts::FRAC_PI_2,
            WHITE,
        );
        assert_eq!(red(&c, 22, 22), 255);
        assert_eq!(red(&c, 78, 22), 0);
    }

    #[test]
    fn full_ring_and_overlong_sweep_are_the_same() {
        let mut a = Canvas::new(60, 60);
        a.ring(30.0, 30.0, 20.0, 4.0, WHITE);
        let mut b = Canvas::new(60, 60);
        b.arc(30.0, 30.0, 20.0, 4.0, 1.0, 100.0, WHITE);
        let diff = a
            .pixels
            .iter()
            .zip(&b.pixels)
            .filter(|(x, y)| x != y)
            .count();
        assert!(diff < 8, "{diff}");
    }

    #[test]
    fn coverage_clips_at_the_edges() {
        let mut c = Canvas::new(4, 4);
        c.coverage(-1, -1, 3, 3, &[255; 9], WHITE);
        assert_eq!(c.pixels.iter().filter(|&&p| p != 0).count(), 4);
        c.coverage(3, 3, 3, 3, &[255; 9], WHITE);
        assert_eq!(c.pixels.iter().filter(|&&p| p != 0).count(), 5);
    }
}
