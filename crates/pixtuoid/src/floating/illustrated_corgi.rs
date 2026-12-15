//! Extra local acting cels; normal roaming retains the original walking atlas.
use crate::floating::illustrated_stage::CorgiPose;
use anyhow::{anyhow, ensure, Result};
use image::{imageops, RgbaImage};
use std::sync::LazyLock;

pub(super) const CELL: (u32, u32) = (64, 52);
const COLUMNS: u32 = 4;
const ROWS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum Cels {
    Sit,
    Wag,
    Smile,
    Pet,
    Nose,
    Sniff,
    Crouch,
    Side,
    Shoulder,
    Back,
    Paws,
    Flank,
}
impl Cels {
    #[cfg(test)]
    const ALL: [Self; 12] = [
        Self::Sit,
        Self::Wag,
        Self::Smile,
        Self::Pet,
        Self::Nose,
        Self::Sniff,
        Self::Crouch,
        Self::Side,
        Self::Shoulder,
        Self::Back,
        Self::Paws,
        Self::Flank,
    ];
}

const ROLL: &[Cels] = &[
    Cels::Crouch,
    Cels::Side,
    Cels::Shoulder,
    Cels::Back,
    Cels::Paws,
    Cels::Back,
    Cels::Paws,
    Cels::Flank,
    Cels::Side,
    Cels::Crouch,
];

fn action_cel(pose: CorgiPose, ms: u64) -> Option<Cels> {
    // Tail beats are quick, sniffs have a slower floor-to-nose arc.
    const WAG_BEAT: u64 = 220;
    const SNIFF_BEAT: u64 = 540;
    let pulse = |beat| (ms / beat) % 2 == 1;
    Some(match pose {
        CorgiPose::Normal => return None,
        CorgiPose::SitWag => {
            if pulse(WAG_BEAT) {
                Cels::Wag
            } else {
                Cels::Sit
            }
        }
        CorgiPose::SitSmile => Cels::Smile,
        CorgiPose::Sniff => {
            if pulse(SNIFF_BEAT) {
                Cels::Sniff
            } else {
                Cels::Nose
            }
        }
        CorgiPose::BeingPetted => Cels::Pet,
        CorgiPose::BellyRoll => {
            let duration = pose.duration_ms();
            let segment = ms.min(duration - 1) * ROLL.len() as u64 / duration;
            ROLL[segment as usize]
        }
    })
}

fn sprite(cel: Cels, left: bool) -> Result<&'static RgbaImage> {
    static FRAMES: LazyLock<Result<Vec<RgbaImage>>> = LazyLock::new(|| {
        let sheet = image::load_from_memory(include_bytes!("waterfront_art/corgi_actions.png"))?
            .into_rgba8();
        ensure!(
            sheet.dimensions() == (COLUMNS * CELL.0, ROWS * CELL.1),
            "misregistered corgi action cels"
        );
        let right: Vec<_> = (0..COLUMNS * ROWS)
            .map(|n| {
                imageops::crop_imm(
                    &sheet,
                    (n % COLUMNS) * CELL.0,
                    (n / COLUMNS) * CELL.1,
                    CELL.0,
                    CELL.1,
                )
                .to_image()
            })
            .collect();
        let left: Vec<_> = right.iter().map(imageops::flip_horizontal).collect();
        Ok(right.into_iter().chain(left).collect())
    });
    let index = cel as usize + usize::from(left) * (ROWS * COLUMNS) as usize;
    Ok(&FRAMES.as_ref().map_err(|e| anyhow!("{e:#}"))?[index])
}

pub(super) fn action(pose: CorgiPose, ms: u64, left: bool) -> Result<Option<&'static RgbaImage>> {
    action_cel(pose, ms)
        .map(|cel| sprite(cel, left))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_cels_are_distinct_grounded_and_mirrored() {
        let mut signatures = std::collections::HashSet::new();
        for &id in &Cels::ALL {
            let right = sprite(id, false).unwrap();
            assert_eq!(right.dimensions(), CELL);
            assert_eq!(*sprite(id, true).unwrap(), imageops::flip_horizontal(right));
            let ys = right
                .enumerate_pixels()
                .filter(|(_, _, p)| p[3] > 128)
                .map(|(_, y, _)| y);
            assert!(ys.clone().count() > 300, "{id:?} empty");
            assert_eq!(ys.max(), Some(CELL.1 - 3), "{id:?} feet drift");
            assert!(signatures.insert(right.as_raw()), "identical {id:?}");
        }
    }

    #[test]
    fn roll_reaches_and_holds_its_back_before_regaining_feet() {
        let roll = CorgiPose::BellyRoll;
        let at = |part: u64| action_cel(roll, roll.duration_ms() * part / ROLL.len() as u64);
        assert_eq!(at(0), Some(Cels::Crouch));
        assert_eq!(at(1), Some(Cels::Side));
        assert_eq!(at(3), Some(Cels::Back));
        assert_eq!(at(4), Some(Cels::Paws));
        assert_eq!(action_cel(roll, u64::MAX), Some(Cels::Crouch));
        assert_eq!(action_cel(CorgiPose::Normal, 0), None);
    }
}
