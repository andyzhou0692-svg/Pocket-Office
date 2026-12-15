use image::{Rgb, RgbImage};
use std::time::Duration;
#[path = "art.rs"]
mod art;
pub(super) use art::{companion, CompanionPose};
const BREATH_PHASE: Duration = Duration::from_millis(2400);

fn rgb(hex: u32) -> Rgb<u8> {
    Rgb([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8])
}

fn rect(im: &mut RgbImage, x: u32, y: u32, width: u32, height: u32, ink: u32) {
    let ink = rgb(ink);
    for row in y..(y + height).min(im.height()) {
        for col in x..(x + width).min(im.width()) {
            im.put_pixel(col, row, ink);
        }
    }
}

fn frame(im: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, highlight: u32, shade: u32) {
    rect(im, x, y, w, 1, highlight);
    rect(im, x, y + 1, 1, h - 1, highlight);
    rect(im, x + w - 1, y + 1, 1, h - 1, shade);
    rect(im, x, y + h - 1, w, 1, shade);
}

pub(super) fn inhale(elapsed: Duration) -> bool {
    elapsed.as_nanos() / BREATH_PHASE.as_nanos() % 2 == 1
}

pub(super) fn until_next_breath(elapsed: Duration) -> Duration {
    let phase_ns = BREATH_PHASE.as_nanos();
    Duration::from_nanos((phase_ns - elapsed.as_nanos() % phase_ns) as u64)
}
