use super::super::illustrated_cast::{self as cast, Direction, Look};
use crate::aa_text;
use image::{Rgb, RgbImage};

pub(in crate::floating) type Color = [u8; 3];
pub(in crate::floating) const BG: Color = [19, 32, 42];
pub(in crate::floating) const SURFACE: Color = [31, 48, 59];
pub(in crate::floating) const FRAME: Color = [63, 84, 92];
pub(in crate::floating) const TEXT: Color = [246, 237, 216];
pub(in crate::floating) const MUTED: Color = [177, 193, 194];
pub(in crate::floating) const GOLD: Color = [225, 188, 124];
pub(in crate::floating) const AQUA: Color = [130, 203, 191];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::floating) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub(in crate::floating) fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub(in crate::floating) fn contains(self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && y >= f64::from(self.y)
            && x < f64::from(self.x + self.w)
            && y < f64::from(self.y + self.h)
    }
    pub(in crate::floating) fn clipped(self, top: i32, bottom: i32) -> Option<Self> {
        let y = self.y.max(top);
        let h = (self.y + self.h).min(bottom) - y;
        (h > 0 && self.w > 0).then_some(Self { y, h, ..self })
    }
}

pub(in crate::floating) struct Canvas {
    pub image: RgbImage,
    pub scale: f64,
    pub w: i32,
    pub h: i32,
    pub top: i32,
    pub bottom: i32,
}
impl Canvas {
    pub(in crate::floating) fn new(size: (u32, u32), scale: f64) -> Self {
        let scale = if scale.is_finite() {
            scale.clamp(0.5, 8.)
        } else {
            1.
        };
        let w = (f64::from(size.0) / scale).round() as i32;
        let h = (f64::from(size.1) / scale).round() as i32;
        Self {
            image: RgbImage::from_pixel(size.0, size.1, Rgb(BG)),
            scale,
            w,
            h,
            top: 0,
            bottom: h,
        }
    }
    fn px(&self, x: i32) -> i32 {
        (f64::from(x) * self.scale).round() as i32
    }
    pub(in crate::floating) fn rect(&mut self, r: Rect, color: Color) {
        let Some(r) = r.clipped(self.top, self.bottom) else {
            return;
        };
        let (x0, y0) = (self.px(r.x).max(0) as u32, self.px(r.y).max(0) as u32);
        let (x1, y1) = (
            (self.px(r.x + r.w).max(0) as u32).min(self.image.width()),
            (self.px(r.y + r.h).max(0) as u32).min(self.image.height()),
        );
        for y in y0..y1 {
            if x0 >= x1 {
                break;
            }
            let first = ((y as usize * self.image.width() as usize) + x0 as usize) * 3;
            let len = (x1 - x0) as usize * 3;
            let (pixels, remainder) = self.image.as_mut()[first..first + len].as_chunks_mut::<3>();
            debug_assert!(remainder.is_empty());
            pixels.fill(color);
        }
    }
    pub(in crate::floating) fn panel(&mut self, r: Rect, edge: Color) {
        self.rect(r, edge);
        self.rect(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), SURFACE);
    }
    pub(in crate::floating) fn line(
        &mut self,
        from: (i32, i32),
        to: (i32, i32),
        dotted: bool,
        color: Color,
    ) {
        const DASH: i32 = 4;
        let horizontal = from.1 == to.1;
        let (a, b) = if horizontal {
            (from.0.min(to.0), from.0.max(to.0))
        } else {
            (from.1.min(to.1), from.1.max(to.1))
        };
        let segment = |s: i32, e: i32| {
            if horizontal {
                Rect::new(s, from.1, e - s + 1, 2)
            } else {
                Rect::new(from.0, s, 2, e - s + 1)
            }
        };
        if dotted {
            for i in (a..=b).step_by((DASH * 2) as usize) {
                self.rect(segment(i, (i + DASH - 1).min(b)), color);
            }
        } else {
            self.rect(segment(a, b), color);
        }
    }
    pub(in crate::floating) fn text(&mut self, x: i32, y: i32, s: &str, px: f32, color: Color) {
        if y + px.ceil() as i32 <= self.top || y >= self.bottom {
            return;
        }
        let (min, max) = (self.px(self.top), self.px(self.bottom));
        aa_text::draw_text_at(
            s,
            self.px(x),
            self.px(y),
            px * self.scale as f32,
            |x, y, a| {
                if y < min || y >= max {
                    return;
                }
                if let Some(p) = self.image.get_pixel_mut_checked(x as u32, y as u32) {
                    for (c, v) in p.0.iter_mut().zip(color) {
                        *c = aa_text::blend_channel(*c, v, a);
                    }
                }
            },
        );
    }
    pub(in crate::floating) fn label(
        &mut self,
        x: i32,
        y: i32,
        s: &str,
        px: f32,
        color: Color,
        max: i32,
    ) {
        if max <= 0 {
            return;
        }
        if aa_text::text_width(s, px) <= max {
            self.text(x, y, s, px, color);
            return;
        }
        let mut chars = s.chars();
        let mut line = String::new();
        let mut remaining = max - aa_text::text_width("…", px);
        for c in chars.by_ref() {
            let mut buf = [0; 4];
            remaining -= aa_text::text_width(c.encode_utf8(&mut buf), px);
            if remaining < 0 {
                break;
            }
            line.push(c);
        }
        line.push('…');
        self.text(x, y, &line, px, color);
    }
    pub(super) fn portrait(&mut self, r: Rect, look: Option<Look>, name: &str) {
        self.rect(r, [43, 64, 72]);
        let Some(cel) = look.and_then(|look| cast::standing(look, Direction::Right).ok()) else {
            let initial = name
                .trim()
                .chars()
                .next()
                .unwrap_or('·')
                .to_uppercase()
                .to_string();
            let font = r.h as f32 * 0.65;
            self.text(
                r.x + (r.w - aa_text::text_width(&initial, font)) / 2,
                r.y + (r.h - font as i32) / 2,
                &initial,
                font,
                GOLD,
            );
            return;
        };
        // Walker cells share registration; the upper square frames the face and jacket
        // without taking a desk or stretching a tall walking cel into a wide card.
        let side = cel.width() * 3 / 4;
        let sx = (cel.width() - side) / 2;
        let sy = cel.height() / 16;
        let px = self.px(r.x);
        let py = self.px(r.y);
        let extent = (self.px(r.x + r.w) - px).max(1);
        let y0 = (self.px(self.top) - py).max(0);
        let y1 = (self.px(self.bottom) - py).min(extent);
        for dy in y0..y1 {
            for dx in 0..extent {
                let p = cel.get_pixel(
                    sx + (dx as u32) * side / (extent as u32),
                    sy + (dy as u32) * side / (extent as u32),
                );
                if p[3] == 0 {
                    continue;
                }
                if let Some(dest) = self
                    .image
                    .get_pixel_mut_checked((px + dx) as u32, (py + dy) as u32)
                {
                    for (dst, &src) in dest.0.iter_mut().zip(&p.0[..3]) {
                        *dst = aa_text::blend_channel(*dst, src, f32::from(p[3]) / 255.);
                    }
                }
            }
        }
    }
    pub(super) fn bot(&mut self, x: i32, y: i32) {
        self.rect(Rect::new(x + 8, y, 2, 4), AQUA);
        self.rect(Rect::new(x + 7, y, 4, 2), GOLD);
        self.rect(Rect::new(x, y + 7, 18, 5), AQUA);
        self.rect(Rect::new(x + 2, y + 4, 14, 11), AQUA);
        self.rect(Rect::new(x + 4, y + 7, 10, 5), BG);
        self.rect(Rect::new(x + 5, y + 8, 2, 2), TEXT);
        self.rect(Rect::new(x + 11, y + 8, 2, 2), TEXT);
        self.rect(Rect::new(x + 5, y + 15, 8, 2), FRAME);
    }
}
