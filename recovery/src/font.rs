// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 글꼴 넷(Regular 400, Medium 500, SemiBold 600, Bold 700)을 바이너리에 넣어 두고 글자를 그린다.
//! 글꼴은 Pretendard에서 이 프로그램의 글자만 덜어 낸 것이다(fonts/mkfont.py, OFL-1.1).
//! 모양 다듬기와 커닝은 하지 않는다. 한글 음절과 라틴 글자는 글자마다 따로 놓아도 된다.

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};

use crate::canvas::{Canvas, Color};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

impl Weight {
    fn index(self) -> usize {
        self as usize
    }
}

const DATA: [&[u8]; 4] = [
    include_bytes!("../fonts/BuntRecoverySans-Regular.otf"),
    include_bytes!("../fonts/BuntRecoverySans-Medium.otf"),
    include_bytes!("../fonts/BuntRecoverySans-SemiBold.otf"),
    include_bytes!("../fonts/BuntRecoverySans-Bold.otf"),
];

/// CSS의 line-height: normal과 같은 줄 높이 비율과 기준선 자리(글꼴의 hhea 값)
#[derive(Clone, Copy, Debug)]
pub struct LineBox {
    /// 줄 높이 / 글자 크기
    pub height: f32,
    /// 위에서 기준선까지 / 글자 크기
    pub ascent: f32,
}

type GlyphKey = (usize, char, u32);

pub struct Fonts {
    fonts: Vec<Font>,
    cache: HashMap<GlyphKey, (Metrics, Vec<u8>)>,
    line: LineBox,
}

impl Fonts {
    pub fn load() -> Result<Self, String> {
        let fonts = DATA
            .iter()
            .map(|d| {
                Font::from_bytes(
                    *d,
                    FontSettings {
                        load_substitutions: false,
                        ..FontSettings::default()
                    },
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("font: {e}"))?;
        let m = fonts[0]
            .horizontal_line_metrics(1.0)
            .ok_or("font: no hhea line metrics")?;
        let line = LineBox {
            height: m.ascent - m.descent + m.line_gap,
            ascent: m.ascent,
        };
        Ok(Self {
            fonts,
            cache: HashMap::new(),
            line,
        })
    }

    pub fn line_box(&self) -> LineBox {
        self.line
    }

    #[cfg(test)]
    pub fn has_glyph(&self, w: Weight, ch: char) -> bool {
        self.fonts[w.index()].lookup_glyph_index(ch) != 0
    }

    fn glyph(&mut self, w: Weight, ch: char, px: f32) -> &(Metrics, Vec<u8>) {
        // 크기는 1/64픽셀로 맞춰 캐시 열쇠로 쓴다
        let key = (w.index(), ch, (px * 64.0).round() as u32);
        let font = &self.fonts[w.index()];
        self.cache
            .entry(key)
            .or_insert_with(|| font.rasterize(ch, px))
    }

    /// 글줄의 너비(픽셀). spacing은 글자마다 더하는 값(CSS letter-spacing, 마지막 글자 뒤에도 붙는다)
    pub fn measure(&self, w: Weight, text: &str, px: f32, spacing: f32) -> f32 {
        let font = &self.fonts[w.index()];
        text.chars()
            .map(|ch| font.metrics(ch, px).advance_width + spacing)
            .sum()
    }

    /// 기준선 (x, baseline)에서 글줄을 그리고 끝의 x를 돌려준다
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        w: Weight,
        text: &str,
        px: f32,
        spacing: f32,
        x: f32,
        baseline: f32,
        color: Color,
    ) -> f32 {
        let mut pen = x;
        for ch in text.chars() {
            let (m, bitmap) = self.glyph(w, ch, px);
            if m.width > 0 && m.height > 0 {
                let gx = (pen + m.xmin as f32).round() as i32;
                let gy = (baseline - m.ymin as f32 - m.height as f32).round() as i32;
                canvas.coverage(gx, gy, m.width, m.height, bitmap, color);
            }
            pen += m.advance_width + spacing;
        }
        pen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 텍스트 파일의 문자열 상수에서 글자를 모은다(mkfont.py와 같은 규칙)
    fn text_rs_chars() -> Vec<char> {
        let src = include_str!("text.rs");
        let mut chars = Vec::new();
        let mut in_str = false;
        let mut escaped = false;
        let mut in_comment = false;
        let mut prev = '\0';
        for ch in src.chars() {
            if in_comment {
                if ch == '\n' {
                    in_comment = false;
                }
            } else if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                } else {
                    chars.push(ch);
                }
            } else if ch == '"' {
                in_str = true;
            } else if ch == '/' && prev == '/' {
                in_comment = true;
            }
            prev = ch;
        }
        chars
    }

    #[test]
    fn every_text_glyph_is_in_the_fonts() {
        let f = Fonts::load().unwrap();
        let mut missing = Vec::new();
        let ascii = (0x20u8..0x7f).map(char::from);
        for ch in text_rs_chars().into_iter().chain(ascii) {
            for w in [
                Weight::Regular,
                Weight::Medium,
                Weight::SemiBold,
                Weight::Bold,
            ] {
                if !f.has_glyph(w, ch) && !ch.is_whitespace() {
                    missing.push((w, ch));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "글꼴에 없는 글자(fonts/mkfont.py를 다시 돌린다): {missing:?}"
        );
    }

    #[test]
    fn line_box_matches_the_css_normal_line_height() {
        let f = Fonts::load().unwrap();
        let lb = f.line_box();
        // Pretendard: (1950 + 494) / 2048
        assert!((lb.height - 1.1934).abs() < 0.002, "{}", lb.height);
        assert!((lb.ascent - 0.9521).abs() < 0.002, "{}", lb.ascent);
    }

    #[test]
    fn hangul_draws_ink_and_measures_wider_than_space() {
        let mut f = Fonts::load().unwrap();
        let mut c = Canvas::new(200, 60);
        let end = f.draw(
            &mut c,
            Weight::Bold,
            "복구",
            40.0,
            0.0,
            10.0,
            45.0,
            Color::white(1.0),
        );
        // 한글 음절의 너비는 글자 크기보다 조금 작다(Pretendard 약 0.86em)
        assert!(end > 10.0 + 2.0 * 30.0 && end < 10.0 + 2.0 * 40.0, "{end}");
        assert!(c.pixels.iter().filter(|&&p| p != 0).count() > 200);
        assert!(
            f.measure(Weight::Regular, "가", 20.0, 0.0)
                > f.measure(Weight::Regular, " ", 20.0, 0.0)
        );
        // 같은 글자는 캐시에서 다시 쓴다
        let n = f.cache.len();
        f.draw(
            &mut c,
            Weight::Bold,
            "복구복구",
            40.0,
            0.0,
            10.0,
            45.0,
            Color::white(1.0),
        );
        assert_eq!(f.cache.len(), n);
    }

    #[test]
    fn letter_spacing_widens_each_glyph() {
        let f = Fonts::load().unwrap();
        let a = f.measure(Weight::Bold, "buntOS", 30.0, 0.0);
        let b = f.measure(Weight::Bold, "buntOS", 30.0, -0.3);
        assert!((a - b - 1.8).abs() < 0.01);
    }
}
