//! Fixed wardrobe assignments, separate from session identity or behavior.
use super::{NAMES, TORSO, TORSO_LEFT, WALK};
use crate::runtime::RECURRING_AGENT_NAMES;
use image::RgbaImage;

const CLOTH: [[u8; 3]; 7] = [
    [66, 111, 104],
    [134, 78, 99],
    [85, 112, 149],
    [154, 124, 75],
    [121, 100, 144],
    [142, 91, 72],
    [104, 118, 77],
];
const BASES: usize = NAMES.len() - 1;
pub(super) const COUNT: usize = BASES * CLOTH.len();
// The first three regular roster entries already have named originals.
// Subsequent entries, in roster order, each receive a unique body/outfit pair.
const ROSTER_LOOKS: [(usize, usize); 21] = [
    (1, 0),
    (4, 1),
    (2, 2),
    (6, 3),
    (3, 4),
    (7, 1),
    (3, 5),
    (5, 4),
    (2, 0),
    (6, 2),
    (1, 5),
    (4, 3),
    (3, 2),
    (5, 0),
    (1, 4),
    (7, 2),
    (2, 5),
    (6, 0),
    (3, 6),
    (4, 4),
    (1, 6),
];

pub(super) fn extra(name: &str) -> usize {
    if let Some((base, tone)) = RECURRING_AGENT_NAMES
        .iter()
        .skip(3)
        .position(|n| n.eq_ignore_ascii_case(name.trim()))
        .and_then(|i| ROSTER_LOOKS.get(i))
        .copied()
    {
        return tone * BASES + base - 1;
    }
    let hash = name.trim().as_bytes().iter().fold(0x811c9dc5_u32, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x01000193)
    });
    hash as usize % COUNT
}

pub(super) fn base(extra: usize) -> usize {
    1 + extra % BASES
}

// Contrasting woven bands on the EXISTING garment mask. Colors follow the
// office palette; undyed skin, hair, hands, shadows and furniture are untouched.
const THREADS: [[u8; 3]; 8] = [
    [224, 181, 110],
    [109, 183, 177],
    [184, 131, 168],
    [140, 166, 202],
    [187, 103, 84],
    [145, 172, 110],
    [215, 200, 172],
    [99, 116, 157],
];
pub(super) const TREATMENTS: usize = THREADS.len();

pub(super) fn weave(cel: &RgbaImage, undyed: &RgbaImage, treatment: usize) -> RgbaImage {
    let thread = THREADS[treatment % TREATMENTS];
    const BAND: u32 = 12;
    let mut out = cel.clone();
    for (x, y, p) in out.enumerate_pixels_mut() {
        if p == undyed.get_pixel(x, y) {
            continue;
        }
        if y % BAND >= BAND / 2 {
            continue;
        }
        let shade = (u32::from(p[0]) + 2 * u32::from(p[1]) + u32::from(p[2])) / 4;
        for (channel, tint) in thread.iter().enumerate() {
            p[channel] = ((shade + 2 * u32::from(*tint)) / 3) as u8;
        }
    }
    out
}

pub(super) fn dye(src: &RgbaImage, furniture: Option<&RgbaImage>, extra: usize) -> RgbaImage {
    let index = base(extra);
    let tone = CLOTH[extra / BASES];
    // The hue gates follow the costume in each source drawing. Exclude face,
    // hands, outlines and the regular desk: recoloring the entire finished cel
    // would change both skin tone and the waterfront monitor wallpaper.
    let mut out = src.clone();
    for (x, y, p) in out.enumerate_pixels_mut() {
        if p[3] < 16 {
            continue;
        }
        let seated = furniture.is_some();
        if let Some(desk) = furniture {
            if desk.get_pixel(x, y) == p
                || !(TORSO_LEFT as u32..TORSO_LEFT as u32 + TORSO.0).contains(&x)
                || y >= TORSO.1
            {
                continue;
            }
        }
        let (nx, ny) = if seated {
            ((x - TORSO_LEFT as u32) * 100 / TORSO.0, y * 100 / TORSO.1)
        } else {
            (x * 100 / WALK.0, y * 100 / WALK.1)
        };
        if seated
            && (ny < 32
                || (ny < 51 && (30..77).contains(&nx))
                || (ny > 83 && (25..81).contains(&nx)))
        {
            continue;
        }
        if !seated && ny < 26 {
            continue;
        }
        let [r, g, b, _] = p.0.map(u32::from);
        let l = (r * 3 + g * 5 + b * 2) / 10;
        if !(22..222).contains(&l) {
            continue;
        }
        let match_cloth = match index {
            1 => b > r && b > g,
            2 => r * 100 > g * 117 && g * 100 > b * 121 && l < 156 && (g - b) * 100 > (r - g) * 54,
            3 => g > r + 2 && b + 5 > g && b < g + 24,
            4 => b > r && b >= g,
            5 => r * 100 > g * 122 && g > b && l < 135 && (r - g) * 100 > (g - b) * 140,
            6 => r > g && 100 * b > 94 * g && r > b,
            _ => g * 100 >= r * 77 && g > b + 8 && r.saturating_sub(g) < g - b && b * 100 < g * 82,
        };
        if !match_cloth {
            continue;
        }
        // Lift dark wool less than a light shirt, retaining folds and neutral highlights.
        const MIDTONE: [u32; 7] = [62, 116, 79, 153, 94, 69, 91];
        let mid = MIDTONE[index - 1];
        for (c, tint) in tone.into_iter().enumerate() {
            let v = (u32::from(tint) * l) / mid;
            p[c] = ((v.min(255) * 4 + u32::from(p[c])) / 5) as u8;
        }
    }
    out
}
