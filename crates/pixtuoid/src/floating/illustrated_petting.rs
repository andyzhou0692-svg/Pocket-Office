//! Pose the coworker's own cel, clothes and face intact, for a brief ear scratch.
use super::super::illustrated_stage::CorgiPose;
use image::RgbaImage;

// Landmarks in the registered 96×160 walking cels. The shoes remain planted;
// knee and hip flexion lower the hand, with a small shoulder dip for each pat.
const KNEE: f32 = 122.;
const HIP: f32 = 83.;
const DOWNSHIFT: f32 = 19.;
const BACKSHIFT: f32 = 8.;
const KNEE_BEND: f32 = 7.;
const LEAN: f32 = 0.79;
const EDGE: i32 = 24;

#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
}

fn triangle(out: &mut RgbaImage, src: &RgbaImage, [a, b, c]: [Vertex; 3]) {
    let (b1, b2, c1, c2) = (b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y);
    let area = b1 * c2 - b2 * c1;
    if area.abs() < f32::EPSILON {
        return;
    }
    let xmin = a.x.min(b.x).min(c.x).floor().max(0.) as u32;
    let xmax = (a.x.max(b.x).max(c.x).ceil() as u32).min(out.width());
    let ymin = a.y.min(b.y).min(c.y).floor().max(0.) as u32;
    let ymax = (a.y.max(b.y).max(c.y).ceil() as u32).min(out.height());
    for y in ymin..ymax {
        for x in xmin..xmax {
            let (dx, dy) = (x as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
            let (i, j) = ((dx * c2 - dy * c1) / area, (b1 * dy - b2 * dx) / area);
            if i >= 0. && j >= 0. && i + j <= 1. {
                let u = (a.u + i * (b.u - a.u) + j * (c.u - a.u)).floor() as u32;
                let v = (a.v + i * (b.v - a.v) + j * (c.v - a.v)).floor() as u32;
                if let Some(p) = src.get_pixel_checked(u, v).filter(|p| p[3] != 0) {
                    out.put_pixel(x, y, *p);
                }
            }
        }
    }
}

pub(super) fn pose(src: &RgbaImage, left: bool, elapsed: u64) -> RgbaImage {
    const EASE_MS: f32 = 220.;
    const STROKE_MS: f32 = 340.;
    let remaining = CorgiPose::BeingPetted.duration_ms().saturating_sub(elapsed);
    let bend = (elapsed.min(remaining) as f32 / EASE_MS).min(1.);
    let stroke = (elapsed as f32 * std::f32::consts::TAU / STROKE_MS).cos();
    let angle = (LEAN - 0.045 * stroke) * bend;
    let (sin, cos) = angle.sin_cos();
    let (w, h) = (src.width() as f32, src.height() as f32);
    let center = w / 2.;
    let forward = if left { -1. } else { 1. };
    let joint = |u: f32, v: f32| {
        let x = (u - center) * forward;
        let (x, y) = if v <= HIP {
            let y = v - HIP;
            (
                x * cos - y * sin - BACKSHIFT * bend,
                HIP + x * sin + y * cos + DOWNSHIFT * bend,
            )
        } else if v == KNEE {
            (x + KNEE_BEND * bend, v + KNEE_BEND * bend)
        } else {
            (x, v)
        };
        Vertex {
            x: center + EDGE as f32 + forward * x,
            y,
            u,
            v,
        }
    };
    let mut out = RgbaImage::new(src.width() + 2 * EDGE as u32, src.height());
    // Lower layers first, so the hand in front of the hips stays visible.
    let levels = [h, KNEE, HIP, 0.];
    for span in levels.windows(2) {
        let (a, b, c, d) = (
            joint(0., span[0]),
            joint(w, span[0]),
            joint(w, span[1]),
            joint(0., span[1]),
        );
        triangle(&mut out, src, [a, b, c]);
        triangle(&mut out, src, [a, c, d]);
    }
    out
}
