//! The trading floor's sideboard and occasional office lunch, all in room pixels.
use super::{Layer, Room};
use crate::aa_text;
use anyhow::{anyhow, Result};
use image::{Rgba, RgbaImage};
use pixtuoid_scene::pixel_painter::TradingEventPhase as Phase;
use std::{borrow::Cow, sync::LazyLock};

// The room plate has a prop baked into this patch. Restore the original
// carpet texture as a background layer, independently of the depth-sorted sideboard.
const ORIGIN: (i32, i32) = (1014, 296);
const SIZE: (u32, u32) = (106, 122);
const FEET: i32 = ORIGIN.1 + 113;
type Ink = [u8; 3];
const INK: Ink = [43, 36, 34];
const MAHOGANY: Ink = [95, 57, 36];
const OAK: Ink = [149, 94, 55];
const BRASS: Ink = [181, 132, 66];
const GLINT: Ink = [232, 194, 127];
const CHALK: Ink = [239, 225, 192];
const TOMATO: Ink = [165, 61, 41];

fn color([r, g, b]: Ink) -> Rgba<u8> {
    Rgba([r, g, b, 255])
}

fn rect(im: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, ink: Ink) {
    let c = color(ink);
    for py in y..y + h {
        for px in x..x + w {
            im.put_pixel(px, py, c);
        }
    }
}

// A receding shelf, box flap or rim uses the same front-on illustrated perspective.
fn plane(im: &mut RgbaImage, (y, h): (u32, u32), top: (u32, u32), bottom: (u32, u32), ink: Ink) {
    let steps = h.saturating_sub(1).max(1);
    let lerp = |i, a, b| (a * (steps - i) + b * i + steps / 2) / steps;
    for i in 0..h {
        let l = lerp(i, top.0, bottom.0);
        let r = lerp(i, top.1, bottom.1);
        rect(im, l, y + i, r - l + 1, 1, ink);
    }
}

fn oval(im: &mut RgbaImage, cx: i32, cy: i32, rx: i32, ry: i32, ink: Ink) {
    for dy in -ry..=ry {
        for dx in -rx..=rx {
            if dx * dx * ry * ry + dy * dy * rx * rx <= rx * rx * ry * ry {
                im.put_pixel((cx + dx) as u32, (cy + dy) as u32, color(ink));
            }
        }
    }
}

fn lettering(im: &mut RgbaImage, label: &str, cx: i32, y: i32, pt: f32, ink: Ink) {
    let x = cx - aa_text::text_width(label, pt) / 2;
    aa_text::draw_text_at(label, x, y, pt, |px, py, a| {
        if let Some(p) = im.get_pixel_mut_checked(px as u32, py as u32) {
            for (d, s) in p.0[..3].iter_mut().zip(ink) {
                *d = aa_text::blend_channel(*d, s, a);
            }
        }
    });
}

fn clean_carpet() -> Result<RgbaImage> {
    let room = Room::Trading.plate()?;
    Ok(RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        // Sample only plain carpet directly below this piece, at the original
        // light level. A feathered perimeter keeps its woven texture continuous.
        let [r, g, b] = room
            .get_pixel(ORIGIN.0 as u32 + x, ORIGIN.1 as u32 + y + SIZE.1)
            .0;
        let edge = x.min(y).min(SIZE.1 - 1 - y);
        Rgba([r, g, b, (edge * 32).min(255) as u8])
    }))
}

fn sideboard() -> RgbaImage {
    let mut im = RgbaImage::new(SIZE.0, SIZE.1);
    // Wood case: feet, recessed walnut panels, brass pulls, then the serving lip.
    for x in [14, 88] {
        rect(&mut im, x, 105, 7, 8, INK);
        rect(&mut im, x + 1, 105, 4, 7, MAHOGANY);
        rect(&mut im, x + 1, 110, 4, 2, BRASS);
    }
    rect(&mut im, 10, 75, 88, 31, INK);
    rect(&mut im, 12, 77, 84, 26, MAHOGANY);
    for x in [15, 55] {
        rect(&mut im, x, 81, 38, 20, OAK);
        rect(&mut im, x + 1, 82, 36, 18, [102, 63, 40]);
        rect(&mut im, x + 3, 84, 32, 14, [123, 76, 44]);
        rect(&mut im, x + 4, 85, 30, 1, [136, 85, 49]);
        rect(&mut im, x + 4, 86, 1, 11, [136, 85, 49]);
        for (dx, dy, w) in [(8, 89, 11), (22, 90, 7), (12, 95, 15)] {
            rect(&mut im, x + dx, dy, w, 1, [118, 71, 41]);
        }
    }
    for x in [46, 60] {
        rect(&mut im, x, 87, 3, 4, INK);
        rect(&mut im, x, 86, 3, 3, BRASS);
        rect(&mut im, x, 86, 2, 1, GLINT);
    }
    rect(&mut im, 11, 103, 86, 3, [74, 47, 34]);
    rect(&mut im, 11, 103, 86, 1, OAK);
    // Dark enamel menu, with the thin gilt pinstripes used on the room's ticker.
    rect(&mut im, 20, 11, 69, 56, INK);
    rect(&mut im, 21, 10, 66, 55, BRASS);
    rect(&mut im, 22, 11, 64, 52, MAHOGANY);
    rect(&mut im, 24, 13, 60, 48, [27, 56, 56]);
    rect(&mut im, 25, 14, 58, 1, [53, 79, 74]);
    rect(&mut im, 31, 32, 46, 1, BRASS);
    lettering(&mut im, "PANTRY", 54, 17, 11., CHALK);
    lettering(&mut im, "Coffee & tea", 54, 36, 7.2, [201, 212, 184]);
    rect(&mut im, 40, 52, 28, 1, [106, 126, 108]);
    for x in [24, 82] {
        rect(&mut im, x, 64, 3, 6, MAHOGANY);
    }
    plane(&mut im, (68, 7), (13, 94), (7, 100), [217, 177, 121]);
    plane(&mut im, (69, 5), (14, 93), (9, 98), [201, 160, 106]);
    rect(&mut im, 7, 75, 94, 4, MAHOGANY);
    rect(&mut im, 7, 75, 94, 1, GLINT);
    // A small regular stack of saucers stays on the far end of the counter.
    for y in [70, 68, 66] {
        oval(&mut im, 90, y, 6, 2, [91, 101, 94]);
        oval(&mut im, 90, y - 1, 6, 2, [222, 217, 192]);
    }
    im
}

#[derive(Clone, Copy)]
enum Serving {
    First,
    Half,
    Last,
}

fn lunch(when: Serving) -> RgbaImage {
    let mut im = sideboard();
    // Hinged ivory box: back flap with a printed pizzeria stamp, lower tray
    // and a dark crease at its hinge; the front lip casts a shadow on the oak.
    plane(&mut im, (46, 16), (17, 72), (20, 73), [118, 81, 55]);
    plane(&mut im, (46, 14), (18, 71), (21, 72), [239, 220, 179]);
    plane(&mut im, (48, 10), (21, 69), (23, 70), [224, 204, 159]);
    for x in [25, 62] {
        rect(&mut im, x, 52, 6, 1, [182, 103, 72]);
    }
    lettering(&mut im, "PIZZA", 46, 48, 8., TOMATO);
    plane(&mut im, (60, 17), (21, 72), (13, 80), [138, 94, 66]);
    plane(&mut im, (61, 14), (22, 71), (15, 78), [249, 227, 183]);
    plane(&mut im, (62, 12), (23, 70), (18, 75), [199, 160, 113]);
    rect(&mut im, 13, 76, 68, 3, [223, 193, 151]);
    for x in [16, 24, 67, 75] {
        rect(&mut im, x, 77, 3, 2, TOMATO);
    }
    // Vegetables, blistered cheese, and a darker crust form individual sectors;
    // a triangular slice at the right stays visibly separate from the pie.
    let (cx, cy) = (40, 67);
    let (rx, ry): (i32, i32) = (18, 7);
    for dy in -ry..=ry {
        for dx in -rx..=rx {
            let (u, v) = (dx as f32 / rx as f32, dy as f32 / ry as f32);
            let r = u * u + v * v;
            if r > 1.
                || (u > 0. && v.abs() < u * 0.7)
                || (matches!(when, Serving::Half) && u > 0.)
                || (matches!(when, Serving::Last) && (v < 0. || u < 0.))
            {
                continue;
            }
            let seed = (dx * 13 + dy * 19).rem_euclid(23);
            let ink = if r > 0.82 {
                [156, 88, 43]
            } else if r > 0.63 {
                if seed < 7 {
                    [238, 168, 82]
                } else {
                    [206, 132, 57]
                }
            } else if dx.abs() <= 1 || (v.abs() - u.abs() * 0.76).abs() < 0.08 {
                [179, 106, 46]
            } else if seed < 3 {
                [233, 148, 59]
            } else {
                [248, 188, 81]
            };
            im.put_pixel((cx + dx) as u32, (cy + dy) as u32, color(ink));
        }
    }
    if !matches!(when, Serving::Last) {
        for (x, y) in [(29, 64), (35, 68), (41, 62)] {
            oval(&mut im, x, y, 2, 1, TOMATO);
        }
    }
    for dy in -5_i32..=5 {
        let y = (67 + dy) as u32;
        let tip = 55 + (dy.unsigned_abs() * 13) / 5;
        rect(&mut im, tip, y, 72 - tip, 1, [172, 98, 47]);
        if dy.abs() < 5 {
            rect(&mut im, tip + 1, y, 69 - tip, 1, [252, 190, 81]);
        }
        rect(&mut im, 70, y, 2, 1, [234, 157, 67]);
    }
    oval(&mut im, 65, 67, 2, 1, TOMATO);
    im
}

pub(super) fn add_refreshments(layers: &mut Vec<Layer<'static>>, phase: Phase) -> Result<()> {
    static CARPET: LazyLock<Result<RgbaImage, String>> =
        LazyLock::new(|| clean_carpet().map_err(|e| e.to_string()));
    static COUNTER: LazyLock<RgbaImage> = LazyLock::new(sideboard);
    static FIRST: LazyLock<RgbaImage> = LazyLock::new(|| lunch(Serving::First));
    static HALF: LazyLock<RgbaImage> = LazyLock::new(|| lunch(Serving::Half));
    static LAST: LazyLock<RgbaImage> = LazyLock::new(|| lunch(Serving::Last));
    let counter = match phase {
        Phase::Inactive => &*COUNTER,
        Phase::Gathering | Phase::Flight(_) => &*FIRST,
        Phase::Impact | Phase::Bow => &*HALF,
        Phase::Dispersal => &*LAST,
    };
    let carpet = CARPET.as_ref().map_err(|e| anyhow!("{e}"))?;
    for (art, depth, contact) in [(carpet, i32::MIN, false), (counter, FEET, true)] {
        layers.push(Layer {
            art: Cow::Borrowed(art),
            x: ORIGIN.0,
            y: ORIGIN.1,
            w: SIZE.0,
            h: SIZE.1,
            depth,
            contact,
        });
    }
    Ok(())
}
