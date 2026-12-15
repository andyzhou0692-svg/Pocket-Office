//! The trading-floor stunt is ambient theater, not a session or a counted resident.
use super::{cast, Direction, Layer};
use anyhow::{anyhow, Result};
use image::{imageops, Rgba, RgbaImage};
use pixtuoid_scene::pixel_painter::TradingEventPhase as Phase;
use std::sync::LazyLock;

// Landmarks registered to the carpet aisle and the painted Velcro bullseye.
const TARGET: (i32, i32) = (1071, 345);
const TAKEOFF: (i32, i32) = (747, 410);
const ARC_HEIGHT: f32 = 64.;
const ADULT: (u32, u32) = (76, 127);
const ONLOOKERS: [(i32, i32); cast::EVENT_ONLOOKERS] =
    [(647, 477), (708, 490), (912, 484), (984, 495)];

// The original performer wears a golden helmet. Fit it to the registered crown
// of the stock dark-suit cel once; turning that same cel preserves its identity in flight.
static COSTUME: LazyLock<Result<(RgbaImage, RgbaImage), String>> = LazyLock::new(|| {
    let mut suit = cast::standing(cast::Look::Event(0), Direction::Right)
        .map_err(|e| e.to_string())?
        .clone();
    for y in 8_i32..29 {
        for x in 21_i32..66 {
            let (dx, dy) = ((x - 44) as f32 / 22., (y - 28) as f32 / 20.);
            let r = dx * dx + dy * dy;
            if r > 1. {
                continue;
            }
            let rgb = if r > 0.84 || y >= 26 {
                [112, 74, 32, 255]
            } else if x < 38 {
                [249, 210, 120, 255]
            } else {
                [216, 158, 58, 255]
            };
            suit.put_pixel(x as u32, y as u32, Rgba(rgb));
        }
    }
    let flying = imageops::rotate90(&suit);
    Ok((suit, flying))
});

fn standing(art: &'static RgbaImage, feet: (i32, i32), height: u32) -> Layer<'static> {
    Layer {
        art: std::borrow::Cow::Borrowed(art),
        x: feet.0 - ADULT.0 as i32 / 2,
        y: feet.1 - height as i32,
        w: ADULT.0,
        h: height,
        depth: feet.1,
        contact: true,
    }
}

pub(super) fn add_cast(layers: &mut Vec<Layer<'static>>, phase: Phase) -> Result<()> {
    if phase == Phase::Inactive {
        return Ok(());
    }
    let dispersed = phase == Phase::Dispersal;
    let travel = match phase {
        Phase::Gathering => 0.,
        Phase::Flight(t) => t,
        _ => 1.,
    };
    let mix = |a: i32, b: i32| a as f32 + (b - a) as f32 * travel;
    let performer_x = mix(TAKEOFF.0, TARGET.0).round() as i32;
    for (i, &(x, y)) in ONLOOKERS.iter().enumerate() {
        if dispersed && i % 2 == 1 {
            continue;
        }
        let facing = if x < performer_x {
            Direction::Right
        } else {
            Direction::Left
        };
        layers.push(standing(
            cast::standing(cast::Look::Event(1 + i), facing)?,
            (x, y),
            ADULT.1,
        ));
    }
    let (suit, flying) = COSTUME.as_ref().map_err(|s| anyhow!("{s}"))?;
    let performer = match phase {
        Phase::Gathering => standing(suit, (TAKEOFF.0, 471), ADULT.1),
        Phase::Flight(_) | Phase::Impact => {
            let y = mix(TAKEOFF.1, TARGET.1) - ARC_HEIGHT * (4. * travel * (1. - travel));
            // After the quarter turn the helmet center is (143,44) on the 160×96 cel.
            Layer {
                art: std::borrow::Cow::Borrowed(flying),
                x: performer_x - (ADULT.1 * 143 / flying.width()) as i32,
                y: y.round() as i32 - (ADULT.0 * 44 / flying.height()) as i32,
                w: ADULT.1,
                h: ADULT.0,
                depth: TAKEOFF.1,
                contact: false,
            }
        }
        Phase::Bow | Phase::Dispersal => {
            let height = if dispersed { ADULT.1 } else { ADULT.1 * 4 / 5 };
            standing(suit, (TARGET.0 - 52, 431), height)
        }
        Phase::Inactive => return Ok(()),
    };
    layers.push(performer);
    Ok(())
}
