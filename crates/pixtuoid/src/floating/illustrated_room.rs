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
const TRADING_DESKS: [Station; 8] = [
    Station::at(188, 254),
    Station::at(384, 254),
    Station::at(580, 254),
    Station::at(776, 254),
    Station::at(188, 489),
    Station::at(384, 489),
    Station::at(580, 489),
    Station::at(776, 489),
];
const EXECUTIVE_DESK: [Station; 1] = [Station::at(465, 329)];

impl Room {
    pub(crate) fn stations(self) -> &'static [Station] {
        match self {
            Self::Trading => &TRADING_DESKS,
            Self::Standard => &OPEN_DESKS,
            Self::Vivian => &EXECUTIVE_DESK,
        }
    }

    pub(crate) fn landmarks(self) -> Landmarks {
        match self {
            Self::Trading => Landmarks {
                door: Pt { x: 1054, y: 230 },
                meeting: Pt { x: 142, y: 432 },
                pantry: Pt { x: 126, y: 632 },
                board: Pt { x: 990, y: 309 },
                printer: Pt { x: 972, y: 654 },
            },
            Self::Standard => Landmarks {
                door: Pt { x: 1026, y: 241 },
                meeting: Pt { x: 278, y: 444 },
                pantry: Pt { x: 245, y: 620 },
                board: Pt { x: 268, y: 300 },
                printer: Pt { x: 950, y: 583 },
            },
            Self::Vivian => Landmarks {
                door: Pt { x: 1062, y: 411 },
                meeting: Pt { x: 394, y: 479 },
                pantry: Pt { x: 913, y: 521 },
                board: Pt { x: 325, y: 429 },
                printer: Pt { x: 866, y: 646 },
            },
        }
    }

    pub(crate) fn plate(self) -> Result<&'static RgbImage> {
        static STANDARD: LazyLock<Result<RgbImage>> = LazyLock::new(|| {
            let mut base = architecture(include_bytes!("waterfront_art/room.png"))?;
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
            furnished(
                include_bytes!("waterfront_art/rooms/trading-floor.png"),
                &TRADING_DESKS,
            )
        });
        static EXECUTIVE: LazyLock<Result<RgbImage>> = LazyLock::new(|| {
            furnished(
                include_bytes!("waterfront_art/rooms/executive-gallery.png"),
                &EXECUTIVE_DESK,
            )
        });
        match self {
            Self::Trading => &TRADING,
            Self::Standard => &STANDARD,
            Self::Vivian => &EXECUTIVE,
        }
        .as_ref()
        .map_err(|e| anyhow!("{e:#}"))
    }
}

fn architecture(art: &[u8]) -> Result<RgbImage> {
    let plate = image::load_from_memory_with_format(art, ImageFormat::Png)
        .context("decode the illustrated floor")?
        .into_rgb8();
    ensure!(
        plate.dimensions() == CANVAS,
        "unexpected illustrated floor dimensions"
    );
    Ok(plate)
}

fn furnished(art: &[u8], chairs: &[Station]) -> Result<RgbImage> {
    let mut plate = architecture(art)?;
    for &chair in chairs {
        chair_shadow(&mut plate, chair);
    }
    Ok(plate)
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
    fn private_gallery_and_trading_floor_are_not_open_office_reskins() {
        let studio = image::load_from_memory(include_bytes!("waterfront_art/room.png"))
            .unwrap()
            .into_rgb8();
        let executive = Room::Vivian.plate().unwrap();
        let standard = Room::Standard.plate().unwrap();
        let trading = Room::Trading.plate().unwrap();
        let changed_fraction = |a: &RgbImage, b: &RgbImage, area: (u32, u32, u32, u32)| {
            let (x, y, w, h) = area;
            let changes = (y..y + h)
                .flat_map(|py| (x..x + w).map(move |px| (px, py)))
                .filter(|&(px, py)| {
                    let a = a.get_pixel(px, py).0;
                    let b = b.get_pixel(px, py).0;
                    a.into_iter().zip(b).any(|(l, r)| l.abs_diff(r) > 24)
                })
                .count();
            changes as f64 / f64::from(w * h)
        };
        // The old bug changed just a few tickers above eight identical desks;
        // the gallery even inherited six unused computers from the studio plate.
        for rect in [
            (30, 22, 410, 140),
            (410, 455, 300, 150),
            (870, 449, 200, 200),
        ] {
            assert!(
                changed_fraction(executive, &studio, rect) > 0.45,
                "gallery area {rect:?}"
            );
        }
        assert!(changed_fraction(trading, standard, (24, 280, 180, 240)) > 0.45);
        assert_eq!(Room::Vivian.stations().len(), 1);
        assert!(Room::Vivian.stations()[0].feet().y < 460);
        assert!(Room::Trading.stations()[0].feet().x < Room::Standard.stations()[0].feet().x);
    }

    #[test]
    fn chair_sockets_leave_walking_and_label_space() {
        for room in [Room::Trading, Room::Standard] {
            let seats = room.stations();
            assert_eq!(seats.len(), 8);
            for (i, seat) in seats.iter().enumerate() {
                let feet = seat.feet();
                assert!(seat.left > 160 && feet.y < 690);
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
        let [desk] = EXECUTIVE_DESK;
        assert!(desk.feet().y < Room::Vivian.landmarks().meeting.y);
    }

    #[test]
    fn standard_floor_keeps_the_studio_architecture_but_removes_each_baked_workstation() {
        let original = image::load_from_memory(include_bytes!("waterfront_art/room.png"))
            .unwrap()
            .into_rgb8();
        {
            let plate = Room::Standard.plate().unwrap();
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
}
