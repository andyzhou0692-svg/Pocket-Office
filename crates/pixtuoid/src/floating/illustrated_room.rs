//! Native Waterfront room plates and registered landmarks, in the original artwork's pixels.
use anyhow::{anyhow, ensure, Context, Result};
use image::{ImageFormat, RgbImage, RgbaImage};
use std::sync::LazyLock;

pub(crate) const CANVAS: (u32, u32) = (1120, 720);
const CELL: (u32, u32) = (128, 123);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Room {
    Trading,
    Standard,
    Vivian,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pt {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Station {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Station {
    const fn at(left: i32, top: i32) -> Self {
        Self {
            left,
            top,
            width: CELL.0,
            height: CELL.1,
        }
    }

    pub(crate) const fn feet(self) -> Pt {
        Pt {
            x: self.left + self.width as i32 / 2,
            y: self.top + self.height as i32 - 1,
        }
    }
}

pub(crate) struct Landmarks {
    pub(crate) door: Pt,
    pub(crate) meeting: Pt,
    pub(crate) pantry: Pt,
    pub(crate) board: Pt,
    pub(crate) printer: Pt,
}

const OPEN_DESKS: [Station; 8] = [
    Station::at(286, 277),
    Station::at(463, 277),
    Station::at(640, 277),
    Station::at(817, 277),
    Station::at(286, 513),
    Station::at(463, 513),
    Station::at(640, 513),
    Station::at(817, 513),
];
const EXECUTIVE_DESK: [Station; 1] = [Station::at(536, 410)];

impl Room {
    pub(crate) fn stations(self) -> &'static [Station] {
        match self {
            Self::Trading | Self::Standard => &OPEN_DESKS,
            Self::Vivian => &EXECUTIVE_DESK,
        }
    }

    pub(crate) fn landmarks(self) -> Landmarks {
        Landmarks {
            door: Pt { x: 1026, y: 241 },
            meeting: Pt { x: 278, y: 444 },
            pantry: Pt { x: 245, y: 620 },
            board: match self {
                Self::Trading => Pt { x: 513, y: 250 },
                Self::Standard => Pt { x: 268, y: 300 },
                Self::Vivian => Pt { x: 460, y: 328 },
            },
            printer: Pt { x: 950, y: 583 },
        }
    }

    pub(crate) fn plate(self) -> Result<&'static RgbImage> {
        static ORIGINAL: LazyLock<Result<RgbImage>> = LazyLock::new(|| {
            let image = image::load_from_memory_with_format(
                include_bytes!("waterfront_art/room.png"),
                ImageFormat::Png,
            )
            .context("decode the original Waterfront architecture")?
            .into_rgb8();
            ensure!(
                image.dimensions() == CANVAS,
                "unexpected Waterfront room dimensions"
            );
            Ok(image)
        });
        static STANDARD: LazyLock<Result<RgbImage>> = LazyLock::new(|| {
            let mut base = Room::Vivian.plate()?.clone();
            let overlay = rgba(include_bytes!("waterfront_art/rooms/fitout.png"))?;
            ensure!(
                overlay.dimensions() == CANVAS,
                "misregistered Waterfront carpet patches"
            );
            apply(&mut base, &overlay, 0, 0);
            for desk in &OPEN_DESKS {
                chair_shadow(&mut base, *desk);
            }
            Ok(base)
        });
        static TRADING: LazyLock<Result<RgbImage>> = LazyLock::new(|| {
            let mut base = Room::Standard.plate()?.clone();
            let display = rgba(include_bytes!("waterfront_art/rooms/market.png"))?;
            const PANEL: (u32, u32) = (320, 169);
            apply(&mut base, &display, PANEL.0, PANEL.1);
            Ok(base)
        });
        match self {
            Self::Trading => &TRADING,
            Self::Standard => &STANDARD,
            Self::Vivian => &ORIGINAL,
        }
        .as_ref()
        .map_err(|e| anyhow!("{e:#}"))
    }
}

fn rgba(art: &[u8]) -> Result<RgbaImage> {
    Ok(image::load_from_memory_with_format(art, ImageFormat::Png)
        .context("decode the Waterfront furnishing layer")?
        .into_rgba8())
}

fn apply(base: &mut RgbImage, art: &RgbaImage, x: u32, y: u32) {
    // Keep untouched native canvas pixels bit-for-bit, including the painted daylight.
    use image::{Pixel, Rgba};
    for (dx, dy, p) in art.enumerate_pixels().filter(|(_, _, p)| p.0[3] != 0) {
        if let Some(dst) = base.get_pixel_mut_checked(x + dx, y + dy) {
            let mut out: Rgba<u8> = dst.to_rgba();
            out.blend(p);
            *dst = out.to_rgb();
        }
    }
}

fn chair_shadow(plate: &mut RgbImage, desk: Station) {
    // The original station uses this soft, blue reflected-light contact on its
    // carpet: it belongs to the occupied OR vacant chair, never to a walking actor.
    const INK: [f32; 3] = [13., 21., 28.];
    let foot = desk.feet();
    let (cx, cy) = (foot.x as f32, foot.y as f32 - 3.);
    let rx = desk.width as f32 * 0.55;
    let ry = desk.width as f32 * 0.155;
    for y in (cy - ry).floor().max(0.) as u32..=(cy + ry).ceil() as u32 {
        for x in (cx - rx).floor().max(0.) as u32..=(cx + rx).ceil() as u32 {
            let t =
                1. - ((x as f32 + 0.5 - cx) / rx).powi(2) - ((y as f32 + 0.5 - cy) / ry).powi(2);
            if t > 0. {
                let a = 0.34 * t * t;
                if let Some(dst) = plate.get_pixel_mut_checked(x, y) {
                    for (ch, ink) in dst.0.iter_mut().zip(INK) {
                        *ch = (f32::from(*ch) * (1. - a) + ink * a).round() as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chair_sockets_leave_walking_and_label_space() {
        for room in [Room::Trading, Room::Standard] {
            let seats = room.stations();
            assert_eq!(seats.len(), 8);
            for (i, seat) in seats.iter().enumerate() {
                let feet = seat.feet();
                assert!(seat.left >= 270 && feet.y < 690);
                assert!(seat.left + seat.width as i32 <= 963);
                if i % 4 != 0 {
                    let last = seats[i - 1];
                    assert!(last.left + last.width as i32 + 35 < seat.left);
                }
                if i >= 4 {
                    assert!(seats[i - 4].feet().y + 100 < seat.top);
                }
            }
        }
        assert_eq!(Room::Vivian.stations(), &[Station::at(536, 410)]);
    }

    #[test]
    fn general_floors_keep_the_architecture_but_remove_each_baked_workstation() {
        let original = image::load_from_memory(include_bytes!("waterfront_art/room.png"))
            .unwrap()
            .into_rgb8();
        assert_eq!(Room::Vivian.plate().unwrap(), &original);
        for room in [Room::Trading, Room::Standard] {
            let plate = room.plate().unwrap();
            assert_eq!(plate.dimensions(), original.dimensions());
            for y in 0..150 {
                for x in 0..1120 {
                    assert_eq!(plate.get_pixel(x, y), original.get_pixel(x, y));
                }
            }
            assert_eq!(plate.get_pixel(141, 636), original.get_pixel(141, 636));
            for y in [296, 548] {
                for x in [330, 626, 834] {
                    let changed = (y..y + 60)
                        .flat_map(|py| (x..x + 124).map(move |px| (px, py)))
                        .filter(|&(px, py)| plate.get_pixel(px, py) != original.get_pixel(px, py))
                        .count();
                    assert!(changed > 2000, "baked desk at {x},{y} remains");
                }
            }
        }
    }

    #[test]
    fn trading_market_displays_stay_on_the_back_wall() {
        let standard = Room::Standard.plate().unwrap();
        let trading = Room::Trading.plate().unwrap();
        let mut changed = 0;
        for (x, y, p) in standard.enumerate_pixels() {
            if p != trading.get_pixel(x, y) {
                assert!((225..820).contains(&x) && (160..224).contains(&y));
                changed += 1;
            }
        }
        assert!(changed > 12_000);
    }
}
