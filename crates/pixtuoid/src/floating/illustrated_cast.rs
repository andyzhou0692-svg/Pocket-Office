//! Registered character illustrations for the multi-agent office. Time picks a cel
//! only within the state chosen by the office, never a different activity.
use anyhow::{anyhow, ensure, Context, Result};
use image::{imageops, ImageFormat, Rgba, RgbaImage};
use std::borrow::Cow;
use std::sync::{LazyLock, OnceLock};
mod wardrobe;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Working,
    Resting,
    Waiting,
    Drinking,
    Sleeping,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Left,
    Right,
    UpLeft,
    UpRight,
}

const NAMES: [&str; 8] = [
    "Vivian", "Tom", "Tristan", "Alex", "Amy", "Jess", "Maya", "Alison",
];
// The original rows still supply the guest wardrobe. New portraits replace
// only the named person, in desk and aisle views together.
const PROFILE_ROWS: &str = include_str!("waterfront_art/cast_profiles.txt");
const DESK: (u32, u32) = (100, 96);
const TORSO: (u32, u32) = (64, 66);
const WALK: (u32, u32) = (96, 160);
// Registered coordinates in the approved maple desk plate.
const TORSO_LEFT: i64 = 16;
const UNDER_LIP: u32 = 75;
const WALK_CELS: usize = 8;

fn given_name(name: &str) -> &str {
    name.trim()
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("")
}

// Four market spectators and their helmeted performer own the last five
// outfits. They aren't sessions, even when the trading floor is full.
pub(super) const EVENT_ONLOOKERS: usize = 4;
pub(super) const GUEST_LOOKS: usize = wardrobe::COUNT - EVENT_ONLOOKERS - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Look {
    Named(&'static str),
    Guest(usize),
    Event(usize),
}

pub(super) fn canonical(label: &str) -> Option<&'static str> {
    let label = label.trim();
    let full = label
        .strip_suffix(')')
        .and_then(|s| s.split_once(" ("))
        .map_or(label, |(s, _)| s.trim());
    if full.eq_ignore_ascii_case("Tristan Pembroke") {
        return Some("Tristan");
    }
    NAMES
        .into_iter()
        .chain(crate::runtime::RECURRING_AGENT_NAMES)
        .find(|s| full.eq_ignore_ascii_case(s))
}

impl From<&str> for Look {
    fn from(name: &str) -> Self {
        canonical(name).map_or_else(
            || Self::Guest(wardrobe::extra(name) % GUEST_LOOKS),
            Self::Named,
        )
    }
}

type Variants = (Vec<RgbaImage>, Vec<RgbaImage>);
struct Bank {
    profiles: Vec<&'static str>,
    desks: Vec<Vec<RgbaImage>>,
    walkers: Vec<Vec<RgbaImage>>,
    empty: RgbaImage,
    extras: Vec<OnceLock<Variants>>,
}
static ART: LazyLock<std::result::Result<Bank, String>> =
    LazyLock::new(|| Bank::load().map_err(|e| format!("{e:#}")));
fn art() -> Result<&'static Bank> {
    ART.as_ref().map_err(|msg| anyhow!("{msg}"))
}

fn tile(im: &RgbaImage, size: (u32, u32), col: usize, row: usize) -> RgbaImage {
    imageops::crop_imm(im, col as u32 * size.0, row as u32 * size.1, size.0, size.1).to_image()
}

fn load_atlas(bytes: &[u8], expected: (u32, u32), label: &'static str) -> Result<RgbaImage> {
    let im = image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .context(label)?
        .into_rgba8();
    ensure!(
        im.dimensions() == expected,
        "{label}: expected {expected:?}, got {:?}",
        im.dimensions()
    );
    Ok(im)
}

impl Bank {
    fn load() -> Result<Self> {
        let profiles: Vec<_> = PROFILE_ROWS.lines().collect();
        let rows = NAMES.len() + profiles.len();
        let original = load_atlas(
            include_bytes!("waterfront_art/station.png"),
            (DESK.0 * 4, DESK.1 * 2),
            "Waterfront registered desk",
        )?;
        let bodies = load_atlas(
            include_bytes!("waterfront_art/cast_seated.png"),
            (TORSO.0 * 4, TORSO.1 * (rows - 1) as u32),
            "illustrated seated actors",
        )?;
        let feet = load_atlas(
            include_bytes!("waterfront_art/cast_walk.png"),
            (WALK.0 * WALK_CELS as u32, WALK.1 * rows as u32),
            "illustrated walking actors",
        )?;
        let mut approved: Vec<_> = (0..8)
            .map(|i| tile(&original, DESK, i % 4, i / 4))
            .collect();
        let empty = approved.pop().context("no empty registered desk")?;
        let mut desks = Vec::with_capacity(rows);
        // Below the table the original atlas already has a complete generic
        // seated trouser-and-chair assembly. Keep its geometry rather than
        // stacking additional chairs or leaving disembodied torsos.
        let mut occupied = empty.clone();
        imageops::replace(
            &mut occupied,
            &imageops::crop_imm(&approved[0], 0, UNDER_LIP, DESK.0, DESK.1 - UNDER_LIP).to_image(),
            0,
            i64::from(UNDER_LIP),
        );
        desks.push(approved);
        for row in 0..rows - 1 {
            let drawn = |pose| tile(&bodies, TORSO, pose, row);
            let working = drawn(0);
            let drink = drawn(3);
            let cels = [
                working.clone(),
                strike(&working, false),
                strike(&working, true),
                drawn(1),
                drink.clone(),
                drink,
                drawn(2),
            ];
            desks.push(
                cels.iter()
                    .map(|upper| {
                        let mut out = occupied.clone();
                        imageops::overlay(&mut out, upper, TORSO_LEFT, 0);
                        out
                    })
                    .collect(),
            );
        }
        let walkers = (0..rows)
            .map(|row| {
                let mut cels: Vec<_> = (0..WALK_CELS)
                    .map(|col| tile(&feet, WALK, col, row))
                    .collect();
                let mirrored: Vec<_> = cels.iter().map(imageops::flip_horizontal).collect();
                cels.extend(mirrored);
                cels
            })
            .collect();
        Ok(Self {
            profiles,
            desks,
            walkers,
            empty,
            extras: (0..wardrobe::COUNT).map(|_| OnceLock::new()).collect(),
        })
    }

    fn frames(&self, appearance: impl Into<Look>) -> (&[RgbaImage], &[RgbaImage]) {
        let extra = match appearance.into() {
            Look::Guest(slot) => slot % GUEST_LOOKS,
            Look::Event(slot) => GUEST_LOOKS + slot,
            Look::Named(name) => {
                let given = given_name(name);
                let named = |n: &&str| given.eq_ignore_ascii_case(n);
                if let Some(row) = self
                    .profiles
                    .iter()
                    .position(named)
                    .map(|i| NAMES.len() + i)
                    .or_else(|| NAMES.iter().position(named))
                {
                    return (&self.desks[row], &self.walkers[row]);
                }
                wardrobe::extra(name)
            }
        };
        let base = wardrobe::base(extra);
        let frames = self.extras[extra].get_or_init(|| {
            (
                self.desks[base]
                    .iter()
                    .map(|im| wardrobe::dye(im, Some(&self.empty), extra))
                    .collect(),
                self.walkers[base]
                    .iter()
                    .map(|im| wardrobe::dye(im, None, extra))
                    .collect(),
            )
        });
        (&frames.0, &frames.1)
    }
}

// A short inward wrist arc raises one hand at a time; only illustrated pixels
// in the lower sleeve/palm flex. Eyes, shoulders, keyboard and table are fixed.
fn strike(src: &RgbaImage, right: bool) -> RgbaImage {
    const FLEX_TOP: u32 = 48;
    const HAND_LEFT: i32 = 22;
    const HAND_RIGHT: i32 = 44;
    const RADIUS: i32 = 12;
    let wrist = if right { HAND_RIGHT } else { HAND_LEFT };
    let mut out = src.clone();
    for y in FLEX_TOP..src.height() {
        for x in 0..src.width() {
            let influence = (RADIUS - (x as i32 - wrist).abs()).max(0) as u32;
            let shift =
                (influence * (y - FLEX_TOP) * 3 + 75) / (RADIUS as u32 * (src.height() - FLEX_TOP));
            if shift > 0 {
                out.put_pixel(
                    x,
                    y,
                    src.get_pixel_checked(x, y + shift)
                        .copied()
                        .unwrap_or(Rgba([0; 4])),
                );
            }
        }
    }
    out
}

pub(super) fn empty_station() -> Result<&'static RgbaImage> {
    Ok(&art()?.empty)
}

// Only the current pose of an overflow guest gets an extra woven colorway.
// No all-poses atlas or permanent texture is allocated for these variants.
pub(super) fn dress(
    look: Look,
    cel: &'static RgbaImage,
    seated: bool,
) -> Result<Cow<'static, RgbaImage>> {
    let Look::Guest(n) = look else {
        return Ok(Cow::Borrowed(cel));
    };
    let tier = n / GUEST_LOOKS;
    if tier == 0 {
        return Ok(Cow::Borrowed(cel));
    }
    let bank = art()?;
    let (desks, walks) = bank.frames(look);
    let row = wardrobe::base(n % GUEST_LOOKS);
    let (cels, undyed) = if seated {
        (desks, &bank.desks[row])
    } else {
        (walks, &bank.walkers[row])
    };
    let i = cels
        .iter()
        .position(|p| std::ptr::eq(p, cel))
        .context("unregistered guest cel")?;
    Ok(Cow::Owned(wardrobe::weave(cel, &undyed[i], tier - 1)))
}

/// Tick is elapsed milliseconds; names may include their regular office title.
pub(super) fn station(
    name: impl Into<Look>,
    action: Action,
    tick: u64,
) -> Result<&'static RgbaImage> {
    const KEY_MS: u64 = 250;
    const DRINK_MS: u64 = 1250;
    let cel = match action {
        Action::Working => [0, 1, 2, 0, 2, 1][(tick / KEY_MS % 6) as usize],
        Action::Resting | Action::Sleeping => 3,
        Action::Drinking => 4 + (tick / DRINK_MS % 2) as usize,
        Action::Waiting => 6,
    };
    Ok(&art()?.frames(name).0[cel])
}

fn facing(direction: Direction) -> usize {
    match direction {
        Direction::Right => 0,
        Direction::UpRight => 4,
        Direction::Left => WALK_CELS,
        Direction::UpLeft => WALK_CELS + 4,
    }
}

pub(super) fn walker(
    name: impl Into<Look>,
    direction: Direction,
    tick: u64,
) -> Result<&'static RgbaImage> {
    let i = [0, 1, 2, 1][(tick / pixtuoid_scene::pose::WALKING_FRAME_MS % 4) as usize];
    Ok(&art()?.frames(name).1[facing(direction) + i])
}

pub(super) fn standing(name: impl Into<Look>, direction: Direction) -> Result<&'static RgbaImage> {
    const AT_EASE: usize = 3;
    Ok(&art()?.frames(name).1[facing(direction) + AT_EASE])
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::imageops;
    const CAST: [&str; 8] = [
        "Vivian",
        "Tom (Head of IBD)",
        "Tristan Pembroke",
        "Alex",
        "Amy (Head of IR)",
        "Jess (Head of Strategy)",
        "Maya",
        "Alison",
    ];

    #[test]
    fn punctuation_and_unrelated_surnames_do_not_claim_a_named_persons_portrait() {
        let alex = station("Alex", Action::Working, 0).unwrap();
        assert!(std::ptr::eq(
            alex,
            station("ALEX (ops)", Action::Working, 0).unwrap()
        ));
        for guest in ["Alex-archive", "Alex Jones", "Alex.2"] {
            assert!(
                !std::ptr::eq(alex, station(guest, Action::Working, 0).unwrap()),
                "{guest}"
            );
        }
        assert!(std::ptr::eq(
            station("Tristan Pembroke", Action::Working, 0).unwrap(),
            station("Tristan (Head of Research)", Action::Working, 0).unwrap()
        ));
    }

    #[test]
    fn every_possible_live_guest_and_reserved_performer_has_distinct_desk_and_walk_art() {
        use std::{
            collections::HashSet,
            hash::{DefaultHasher, Hash, Hasher},
        };
        let size = crate::floating::illustrated::SIZE;
        let desks: usize = crate::floating::offscreen::boot_capacities_for_window(size.0, size.1)
            .into_iter()
            .sum();
        eprintln!(
            "illustrated building capacity: {desks} guests; {} distinct guest outfits",
            GUEST_LOOKS * (1 + wardrobe::TREATMENTS)
        );
        let last_tier_end = desks.next_multiple_of(GUEST_LOOKS);
        assert!(last_tier_end <= GUEST_LOOKS * (1 + wardrobe::TREATMENTS));
        let mut desk_hashes = HashSet::new();
        let mut walk_hashes = HashSet::new();
        let fingerprint = |image: &RgbaImage| {
            let mut hasher = DefaultHasher::new();
            image.as_raw().hash(&mut hasher);
            hasher.finish()
        };
        let named: HashSet<_> = NAMES
            .into_iter()
            .chain(crate::runtime::RECURRING_AGENT_NAMES)
            .filter_map(canonical)
            .map(Look::Named)
            .collect();
        for look in named
            .into_iter()
            .chain((0..last_tier_end).map(Look::Guest))
            .chain((0..=EVENT_ONLOOKERS).map(Look::Event))
        {
            let d = station(look, Action::Working, 0).unwrap();
            let w = walker(look, Direction::Right, 0).unwrap();
            assert!(
                desk_hashes.insert(fingerprint(&dress(look, d, true).unwrap())),
                "duplicate desk {look:?}"
            );
            assert!(
                walk_hashes.insert(fingerprint(&dress(look, w, false).unwrap())),
                "duplicate walk {look:?}"
            );
        }
    }

    #[test]
    fn commissioned_residents_have_their_own_art_not_the_guest_wardrobe_base() {
        let bank = art().unwrap();
        for name in ["Alison", "Tom", "Amy", "Jess"]
            .into_iter()
            .chain(crate::runtime::RECURRING_AGENT_NAMES.into_iter().skip(3))
        {
            let i = bank
                .profiles
                .iter()
                .position(|&n| n == name)
                .expect("missing commissioned profile");
            let base = NAMES
                .iter()
                .position(|n| *n == name)
                .unwrap_or_else(|| wardrobe::base(wardrobe::extra(name)));
            let (desks, walks) = bank.frames(name);
            assert!(
                desks != bank.desks[base],
                "{name}'s old desk art still in use"
            );
            assert!(
                walks != bank.walkers[base],
                "{name}'s old walk cycle still in use"
            );
            assert!(std::ptr::eq(desks, bank.desks[NAMES.len() + i].as_slice()));
            assert!(std::ptr::eq(
                walks,
                bank.walkers[NAMES.len() + i].as_slice()
            ));
            let (titled_desks, titled_walks) = bank.frames(format!("{name} (Director)").as_str());
            assert!(std::ptr::eq(desks, titled_desks));
            assert!(std::ptr::eq(walks, titled_walks));
        }
        for name in ["Vivian", "Tristan", "Maya", "Alex"] {
            let (desks, walks) = bank.frames(name);
            let row = NAMES.iter().position(|n| *n == name).unwrap();
            assert_eq!(desks, &bank.desks[row]);
            assert_eq!(walks, &bank.walkers[row]);
        }
        if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
            for name in bank
                .profiles
                .iter()
                .copied()
                .chain(["Vivian", "Tristan", "Maya", "Alex"])
            {
                let (desks, walks) = bank.frames(name);
                let mut sheet = RgbaImage::new(DESK.0 * 4, DESK.1 + WALK.1 * 2);
                for (col, pose) in [0, 3, 6, 4].into_iter().enumerate() {
                    imageops::replace(&mut sheet, &desks[pose], i64::from(DESK.0) * col as i64, 0);
                }
                for (i, cel) in walks.iter().take(WALK_CELS).enumerate() {
                    imageops::replace(
                        &mut sheet,
                        cel,
                        i64::from(DESK.0) * (i % 4) as i64,
                        i64::from(DESK.1 + WALK.1 * (i / 4) as u32),
                    );
                }
                sheet
                    .save(std::path::Path::new(&dir).join(format!("cast-{name}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    fn recurring_and_guest_wardrobes_survive_both_views_without_touching_the_desk() {
        let mut seen = Vec::new();
        for name in CAST
            .into_iter()
            .chain(crate::runtime::RECURRING_AGENT_NAMES.into_iter().skip(3))
        {
            let desk = station(name, Action::Resting, 0).unwrap();
            let person = standing(name, Direction::Right).unwrap();
            assert!(
                seen.iter().all(|(d, p)| *d != desk && *p != person),
                "indistinguishable cast duplicate: {name}"
            );
            seen.push((desk, person));
        }
        for label in ["Grace", "an unfamiliar session label"] {
            let desk = station(label, Action::Resting, 0).unwrap();
            assert!(CAST
                .into_iter()
                .all(|core| station(core, Action::Resting, 0).unwrap() != desk));
            assert_eq!(
                desk.get_pixel(12, 69),
                empty_station().unwrap().get_pixel(12, 69)
            );
            assert!(std::ptr::eq(
                desk,
                station(label, Action::Resting, 99).unwrap()
            ));
        }
        // This unlisted guest uses the original olive-jacket row, whose palm is at (38, 70).
        let guest = "External visitor";
        let original = &art().unwrap().walkers[wardrobe::base(wardrobe::extra(guest))][3];
        assert_eq!(
            standing(guest, Direction::Right).unwrap().get_pixel(38, 70),
            original.get_pixel(38, 70),
            "jacket dye leaked onto the hand"
        );
    }

    #[test]
    fn named_cast_have_distinct_registered_illustrations_in_each_view() {
        let mut desks = Vec::new();
        let mut people = Vec::new();
        for name in CAST
            .into_iter()
            .chain(PROFILE_ROWS.lines().filter(|n| !NAMES.contains(n)))
        {
            let desk = station(name, Action::Working, 0).unwrap();
            let person = walker(name, Direction::Right, 0).unwrap();
            assert_eq!(desk.dimensions(), (100, 96));
            assert_eq!(person.dimensions(), (96, 160));
            assert!(
                desks.iter().all(|d| *d != desk),
                "repeated desk identity: {name}"
            );
            assert!(
                people.iter().all(|p| *p != person),
                "repeated walker identity: {name}"
            );
            desks.push(desk);
            people.push(person);
        }
        for action in [
            Action::Working,
            Action::Resting,
            Action::Waiting,
            Action::Drinking,
        ] {
            assert_eq!(
                station("Tom", action, 0).unwrap(),
                station(CAST[1], action, 0).unwrap()
            );
            assert_eq!(
                station("Unfamiliar label", action, 0).unwrap(),
                station("Unfamiliar label", action, 0).unwrap()
            );
        }
    }

    #[test]
    fn approved_vivian_cells_and_empty_desk_remain_byte_exact() {
        let im = image::load_from_memory(include_bytes!("waterfront_art/station.png"))
            .unwrap()
            .into_rgba8();
        let crop =
            |i: u32| imageops::crop_imm(&im, (i % 4) * 100, (i / 4) * 96, 100, 96).to_image();
        assert_eq!(*empty_station().unwrap(), crop(7));
        for (action, index) in [
            (Action::Working, 0),
            (Action::Resting, 3),
            (Action::Waiting, 6),
        ] {
            assert_eq!(*station("Vivian", action, 0).unwrap(), crop(index));
        }
    }

    #[test]
    fn desk_actions_differ_and_the_keyboard_does_not_move_the_head_or_furniture() {
        for name in CAST.into_iter().chain(PROFILE_ROWS.lines()) {
            let typing = station(name, Action::Working, 0).unwrap();
            let strike = station(name, Action::Working, 250).unwrap();
            let rest = station(name, Action::Resting, 0).unwrap();
            let wait = station(name, Action::Waiting, 0).unwrap();
            let mug = station(name, Action::Drinking, 0).unwrap();
            for (i, a) in [typing, strike, rest, wait, mug].into_iter().enumerate() {
                for b in &[typing, strike, rest, wait, mug][..i] {
                    assert_ne!(a, *b, "{name} indistinct pose {i}");
                }
                assert_eq!(a.dimensions(), (100, 96));
            }
            if name != "Vivian" {
                assert_eq!(
                    imageops::crop_imm(typing, 0, 0, 100, 40).to_image(),
                    imageops::crop_imm(strike, 0, 0, 100, 40).to_image()
                );
            }
        }
    }

    #[test]
    fn walking_uses_articulated_steps_and_real_front_and_back_cels() {
        for name in CAST.into_iter().chain(PROFILE_ROWS.lines()) {
            let front = walker(name, Direction::Right, 0).unwrap();
            let pass = walker(
                name,
                Direction::Right,
                pixtuoid_scene::pose::WALKING_FRAME_MS,
            )
            .unwrap();
            let back = walker(name, Direction::UpRight, 0).unwrap();
            assert_ne!(front, pass);
            assert_ne!(front, back);
            assert_eq!(
                &imageops::flip_horizontal(front),
                walker(name, Direction::Left, 0).unwrap()
            );
            assert_eq!(
                &imageops::flip_horizontal(back),
                walker(name, Direction::UpLeft, 0).unwrap()
            );
            for cel in [front, pass, back] {
                let lowest = cel
                    .enumerate_pixels()
                    .filter(|(_, _, p)| p[3] > 80)
                    .map(|(_, y, _)| y)
                    .max()
                    .unwrap();
                assert!(
                    (153..=155).contains(&lowest),
                    "{name} floating floor {lowest}"
                );
            }
        }
    }
}
