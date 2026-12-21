//! Native-resolution composition shared by the regular desktop window and its visual proofs.
use super::illustrated_cast::{self as cast, Action as Pose, Direction};
use super::illustrated_room::{Room, CANVAS};
use super::illustrated_stage::{Action, Actor, Nav, StageFrame, StagePetKind, State};
use crate::aa_text;
use anyhow::{anyhow, ensure, Result};
use image::{imageops, Rgb, RgbImage, RgbaImage};
use pixtuoid_scene::floor::DisplayFloorRole;
use std::borrow::Cow;
use std::sync::LazyLock;

#[path = "illustrated_blit.rs"]
pub(super) mod blit;
#[path = "illustrated_corgi.rs"]
mod corgi;
#[path = "illustrated_dialogue.rs"]
mod dialogue;
#[path = "illustrated_morale.rs"]
mod morale;
#[path = "illustrated_petting.rs"]
mod petting;

const RAIL: u32 = 44;
pub(super) const SIZE: (u32, u32) = (CANVAS.0, CANVAS.1 + RAIL);
const NAV_WIDTH: i32 = 104;
const RAIL_SHORTCUT_X: i32 = NAV_WIDTH + 12;
const RAIL_SHORTCUT_FONT: f32 = 16.;
const PANEL_SHORTCUTS: &str = "Tab agents · S skills · Shift+S chats · ";
const POPUP_SHORTCUT: &str = "O popup";
const ORG_SHORTCUT: &str = "G Org chart";
const BRAIN_SHORTCUT: &str = "B 2nd brain";
const CONTROL_GAP: i32 = 18;

fn popup_label_x() -> i32 {
    RAIL_SHORTCUT_X + aa_text::text_width(PANEL_SHORTCUTS, RAIL_SHORTCUT_FONT)
}
fn org_label_x() -> i32 {
    popup_label_x() + aa_text::text_width(POPUP_SHORTCUT, RAIL_SHORTCUT_FONT) + CONTROL_GAP
}
fn brain_label_x() -> i32 {
    org_label_x() + aa_text::text_width(ORG_SHORTCUT, RAIL_SHORTCUT_FONT) + CONTROL_GAP
}
const SETUP_HINT: &str = "To connect your tools, close this window and run: pocket-office run";
const SETUP_FONT: f32 = 19.;
const PAPER: [u8; 3] = [240, 231, 210];
const BRASS: [u8; 3] = [215, 181, 124];
const INK: [u8; 3] = [22, 35, 43];

pub(super) fn caption(frame: &StageFrame) -> String {
    match frame.role {
        DisplayFloorRole::Trading => "Trading floor".into(),
        DisplayFloorRole::Standard { operational_floor } => {
            format!("Office floor {operational_floor}")
        }
        DisplayFloorRole::Vivian => "Vivian’s office".into(),
    }
}

pub(super) fn window_title(frame: &StageFrame, first_run: bool) -> String {
    if first_run {
        // The OS title stays readable when the artwork is scaled to a thumbnail.
        "Setup: pocket-office run".into()
    } else {
        format!("Pocket Office · {}", caption(frame))
    }
}

fn paint_text(bg: &mut RgbImage, line: &str, x: i32, y: i32, font: f32, rgb: [u8; 3]) {
    aa_text::draw_text_at(line, x, y, font, |x, y, alpha| {
        if let Some(p) = bg.get_pixel_mut_checked(x as u32, y as u32) {
            for (dst, src) in p.0.iter_mut().zip(rgb) {
                *dst = aa_text::blend_channel(*dst, src, alpha);
            }
        }
    });
}

struct Layer<'a> {
    art: Cow<'a, RgbaImage>,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    depth: i32,
    contact: bool,
}

impl Layer<'_> {
    fn paint(&self, frame: &mut RgbImage) {
        // Chairs already carry the plate's contact shadow. Free-standing feet
        // need their own small, soft patch of shade on the same blue carpet.
        if self.contact {
            let (rx, ry) = ((self.w as i32 / 4).max(1), (self.w as i32 / 16).max(1));
            let cx = self.x + self.w as i32 / 2;
            for dy in -ry..=ry {
                for dx in -rx..=rx {
                    let radial =
                        1. - (dx as f32 / rx as f32).powi(2) - (dy as f32 / ry as f32).powi(2);
                    if radial <= 0. {
                        continue;
                    }
                    if let Some(p) =
                        frame.get_pixel_mut_checked((cx + dx) as u32, (self.depth + dy) as u32)
                    {
                        for (c, shadow) in p.0.iter_mut().zip(INK) {
                            *c = aa_text::blend_channel(*c, shadow, radial * 0.48);
                        }
                    }
                }
            }
        }
        for dy in 0..self.h {
            let y = (self.y + dy as i32) as u32;
            if y >= CANVAS.1 {
                continue;
            }
            let sy = (2 * dy + 1) * self.art.height() / (2 * self.h);
            for dx in 0..self.w {
                let x = (self.x + dx as i32) as u32;
                if x >= CANVAS.0 {
                    continue;
                }
                let sx = (2 * dx + 1) * self.art.width() / (2 * self.w);
                let p = self.art.get_pixel(sx, sy);
                if p[3] == 0 {
                    continue;
                }
                let out = frame.get_pixel_mut(x, y);
                if p[3] == 255 {
                    out.0.copy_from_slice(&p.0[..3]);
                } else {
                    let a = u32::from(p[3]);
                    for i in 0..3 {
                        out[i] = ((u32::from(p[i]) * a + u32::from(out[i]) * (255 - a) + 127) / 255)
                            as u8;
                    }
                }
            }
        }
    }
}

fn companion(kind: StagePetKind, tick: u64, left: bool) -> Result<&'static RgbaImage> {
    const CELL: (u32, u32) = corgi::CELL;
    const PHASE_MS: u64 = 380;
    const COLS: usize = 4;
    static FRAMES: LazyLock<Result<Vec<RgbaImage>>> = LazyLock::new(|| {
        let sheet =
            image::load_from_memory(include_bytes!("waterfront_art/companions.png"))?.into_rgba8();
        ensure!(
            sheet.dimensions() == (COLS as u32 * CELL.0, 3 * CELL.1),
            "misregistered office companions"
        );
        let right: Vec<_> = (0..3 * COLS as u32)
            .map(|n| {
                imageops::crop_imm(
                    &sheet,
                    n % COLS as u32 * CELL.0,
                    n / COLS as u32 * CELL.1,
                    CELL.0,
                    CELL.1,
                )
                .to_image()
            })
            .collect();
        let mirrored: Vec<_> = right.iter().map(imageops::flip_horizontal).collect();
        Ok(right.into_iter().chain(mirrored).collect())
    });
    let row = match kind {
        StagePetKind::Cat => 0,
        StagePetKind::Dog => 1,
        StagePetKind::Lobster => 2,
    };
    Ok(&FRAMES.as_ref().map_err(|e| anyhow!("{e:#}"))?
        [(usize::from(left) * 3 + row) * COLS + (tick / PHASE_MS % COLS as u64) as usize])
}

fn seated(room: Room, actor: &Actor) -> Option<Pose> {
    if actor.at != room.stations().get(actor.desk)?.feet()
        || matches!(
            actor.action,
            Action::Walk { .. } | Action::Pet { .. } | Action::Stand
        )
    {
        return None;
    }
    Some(match (actor.state, &actor.action) {
        (State::Waiting, _) => Pose::Waiting,
        (_, Action::Work) => Pose::Working,
        (_, Action::Coffee) => Pose::Drinking,
        (_, Action::Sleep) => Pose::Sleeping,
        _ => Pose::Resting,
    })
}

pub(super) fn title(label: &str) -> &str {
    label.split_once(" (").map_or(label, |(name, _)| name)
}

const BADGE_FONT: f32 = 18.;

fn badge_height() -> i32 {
    aa_text::line_height(BADGE_FONT) + 1
}

fn badge(bg: &mut RgbImage, actor: &Actor, short: &str, left: i32, y: i32) {
    paint_text(bg, short, left + 1, y + 1, BADGE_FONT, INK);
    let ink = match actor.state {
        State::Active => [255, 217, 147],
        State::Waiting => [159, 230, 230],
        _ => PAPER,
    };
    paint_text(bg, short, left, y, BADGE_FONT, ink);
}

pub(super) fn render(frame: &StageFrame, tick: u64, first_run: bool) -> Result<RgbImage> {
    let room = match frame.role {
        DisplayFloorRole::Trading => Room::Trading,
        DisplayFloorRole::Standard { .. } => Room::Standard,
        DisplayFloorRole::Vivian => Room::Vivian,
    };
    let mut bg = RgbImage::from_pixel(SIZE.0, SIZE.1, Rgb(INK));
    // All registered plates are already the canvas width, packed RGB with no stride gap.
    let plate = room.plate()?.as_raw();
    bg.as_mut()[..plate.len()].copy_from_slice(plate);
    let mut layers = Vec::new();
    let mut badges = Vec::new();
    for (desk, slot) in room.stations().iter().enumerate() {
        let occupied = frame
            .actors
            .iter()
            .find(|a| a.desk == desk)
            .and_then(|a| seated(room, a).map(|pose| (a, pose)));
        let art = if let Some((a, pose)) = occupied {
            badges.push((a, slot.feet().x, slot.top));
            cast::dress(
                a.look,
                cast::station(a.look, pose, tick.wrapping_add(a.id.raw() % 4096))?,
                true,
            )?
        } else {
            Cow::Borrowed(cast::empty_station()?)
        };
        layers.push(Layer {
            art,
            x: slot.left,
            y: slot.top,
            w: slot.width,
            h: slot.height,
            depth: slot.feet().y,
            contact: false,
        });
    }
    for a in &frame.actors {
        if seated(room, a).is_some() {
            continue;
        }
        let (left, back, clock) = match a.action {
            Action::Walk { left, back } => (left, back, tick.wrapping_add(a.id.raw() % 4096)),
            Action::Pet { left, .. } => (left, false, 0),
            _ => (dialogue::faces_left(a, &frame.actors, room), false, 0),
        };
        let facing = match (left, back) {
            (true, true) => Direction::UpLeft,
            (false, true) => Direction::UpRight,
            (true, false) => Direction::Left,
            (false, false) => Direction::Right,
        };
        let art = if matches!(a.action, Action::Walk { .. } | Action::Pet { .. }) {
            cast::walker(a.look, facing, clock)?
        } else {
            cast::standing(a.look, facing)?
        };
        // At the same depth a standing adult is about 1.4× the height from a
        // seated coworker's crown to shoes. Register the ankle, not the crop.
        const FOOT: i32 = 154;
        let y = a.at.y - FOOT;
        let art = cast::dress(a.look, art, false)?;
        let art = if let Action::Pet { left, elapsed_ms } = a.action {
            Cow::Owned(petting::pose(&art, left, elapsed_ms))
        } else {
            art
        };
        let (w, h) = art.dimensions();
        layers.push(Layer {
            art,
            x: a.at.x - w as i32 / 2,
            y,
            w,
            h,
            depth: a.at.y,
            contact: true,
        });
        badges.push((a, a.at.x, y));
    }
    for p in &frame.pets {
        let acting = if p.kind == StagePetKind::Dog {
            corgi::action(p.corgi, p.action_ms, p.left)?
        } else {
            None
        };
        let art = match acting {
            Some(cel) => cel,
            None => companion(p.kind, if p.moving { tick } else { 0 }, p.left)?,
        };
        layers.push(Layer {
            art: Cow::Borrowed(art),
            x: p.at.x - art.width() as i32 / 2,
            y: p.at.y - art.height() as i32,
            w: art.width(),
            h: art.height(),
            depth: p.at.y,
            contact: true,
        });
    }
    if room == Room::Trading {
        morale::add_refreshments(&mut layers, frame.trading_event)?;
    }
    layers.sort_by_key(|l| l.depth);
    for layer in layers {
        layer.paint(&mut bg);
    }
    dialogue::paint(&mut bg, &mut badges);
    let y = CANVAS.1 as i32;
    for x in 0..CANVAS.0 {
        bg.put_pixel(x, CANVAS.1, Rgb(BRASS));
    }
    let elevator_button = |enabled| if enabled { BRASS } else { [116, 126, 128] };
    paint_text(
        &mut bg,
        "↑ Up",
        14,
        y + 2,
        17.,
        elevator_button(frame.floor + 1 < frame.floors),
    );
    paint_text(
        &mut bg,
        "↓ Down",
        14,
        y + (RAIL / 2) as i32,
        17.,
        elevator_button(frame.floor > 0),
    );
    if frame.pages > 1 {
        let x = SIZE.0 as i32 - NAV_WIDTH;
        paint_text(
            &mut bg,
            "‹",
            x + 16,
            y + 4,
            28.,
            elevator_button(frame.page > 0),
        );
        paint_text(
            &mut bg,
            "›",
            x + NAV_WIDTH / 2 + 16,
            y + 4,
            28.,
            elevator_button(frame.page + 1 < frame.pages),
        );
    }
    paint_text(
        &mut bg,
        ORG_SHORTCUT,
        org_label_x(),
        y + (RAIL / 2) as i32,
        RAIL_SHORTCUT_FONT,
        BRASS,
    );
    paint_text(
        &mut bg,
        BRAIN_SHORTCUT,
        brain_label_x(),
        y + (RAIL / 2) as i32,
        RAIL_SHORTCUT_FONT,
        BRASS,
    );
    if first_run {
        let x = (SIZE.0 as i32 - aa_text::text_width(SETUP_HINT, SETUP_FONT)) / 2;
        paint_text(&mut bg, SETUP_HINT, x, y + 2, SETUP_FONT, PAPER);
        return Ok(bg);
    }
    let extra = if frame.pages > 1 {
        format!("  ·  Room {}/{}", frame.page + 1, frame.pages)
    } else {
        String::new()
    };
    let nav = format!(
        "{}  ·  {}/{}{}",
        caption(frame),
        frame.floor + 1,
        frame.floors,
        extra
    );
    paint_text(&mut bg, &nav, RAIL_SHORTCUT_X, y + 2, 20., PAPER);
    paint_text(
        &mut bg,
        PANEL_SHORTCUTS,
        RAIL_SHORTCUT_X,
        y + (RAIL / 2) as i32,
        RAIL_SHORTCUT_FONT,
        [176, 190, 190],
    );
    paint_text(
        &mut bg,
        POPUP_SHORTCUT,
        popup_label_x(),
        y + (RAIL / 2) as i32,
        RAIL_SHORTCUT_FONT,
        BRASS,
    );
    let live = frame.actors.iter().filter(|a| !a.resident).count();
    let residents = frame.actors.len() - live;
    let status = {
        let pet = frame
            .pets
            .first()
            .map(|p| format!("  ·  {}", p.name))
            .unwrap_or_default();
        format!(
            "{live} live  ·  {residents} resident{}{pet}",
            if residents == 1 { "" } else { "s" }
        )
    };
    const STATUS_PADDING: i32 = 22;
    const STATUS_FONT: f32 = 17.;
    let status_edge = SIZE.0 as i32 - NAV_WIDTH - STATUS_PADDING;
    let space = status_edge
        - brain_label_x()
        - aa_text::text_width(BRAIN_SHORTCUT, RAIL_SHORTCUT_FONT)
        - CONTROL_GAP;
    let mut short = String::new();
    for c in status.chars().take(96) {
        short.push(c);
        if aa_text::text_width(&short, STATUS_FONT) > space {
            short.pop();
            break;
        }
    }
    let left = status_edge - aa_text::text_width(&short, STATUS_FONT);
    paint_text(
        &mut bg,
        &short,
        left,
        y + (RAIL / 2) as i32,
        STATUS_FONT,
        [176, 190, 190],
    );
    Ok(bg)
}

/// Fit the entire painted room including its controls, regardless of saved window ratio.
pub(super) fn viewport(w: u32, h: u32) -> (u32, u32, u32, u32) {
    if w == 0 || h == 0 {
        return (0, 0, 0, 0);
    }
    let scale = (f64::from(w) / f64::from(SIZE.0)).min(f64::from(h) / f64::from(SIZE.1));
    let vw = (f64::from(SIZE.0) * scale).round().clamp(1., f64::from(w)) as u32;
    let vh = (f64::from(SIZE.1) * scale).round().clamp(1., f64::from(h)) as u32;
    ((w - vw) / 2, (h - vh) / 2, vw, vh)
}

fn rail_point(w: u32, h: u32, x: f64, y: f64) -> Option<(f64, f64)> {
    let (l, t, vw, vh) = viewport(w, h);
    if vw == 0 || vh == 0 {
        return None;
    }
    let nx = (x - f64::from(l)) * f64::from(SIZE.0) / f64::from(vw);
    let ny = (y - f64::from(t)) * f64::from(SIZE.1) / f64::from(vh);
    if !(f64::from(CANVAS.1)..f64::from(SIZE.1)).contains(&ny) {
        return None;
    }
    Some((nx, ny))
}

pub(super) fn popup_at(w: u32, h: u32, x: f64, y: f64) -> bool {
    shortcut_at(w, h, x, y, popup_label_x(), POPUP_SHORTCUT)
}

pub(super) fn org_at(w: u32, h: u32, x: f64, y: f64) -> bool {
    shortcut_at(w, h, x, y, org_label_x(), ORG_SHORTCUT)
}
pub(super) fn brain_at(w: u32, h: u32, x: f64, y: f64) -> bool {
    shortcut_at(w, h, x, y, brain_label_x(), BRAIN_SHORTCUT)
}

fn shortcut_at(w: u32, h: u32, x: f64, y: f64, left: i32, label: &str) -> bool {
    rail_point(w, h, x, y).is_some_and(|(nx, ny)| {
        let left = f64::from(left);
        let right = left + f64::from(aa_text::text_width(label, RAIL_SHORTCUT_FONT));
        ny >= f64::from(CANVAS.1 + RAIL / 2) && (left..right).contains(&nx)
    })
}

pub(super) fn nav_at(w: u32, h: u32, x: f64, y: f64) -> Option<Nav> {
    let (nx, ny) = rail_point(w, h, x, y)?;
    if (0.0..f64::from(NAV_WIDTH)).contains(&nx) {
        Some(if ny < f64::from(CANVAS.1 + RAIL / 2) {
            Nav::Up
        } else {
            Nav::Down
        })
    } else if (f64::from(SIZE.0) - f64::from(NAV_WIDTH)..f64::from(SIZE.0)).contains(&nx) {
        Some(if nx < f64::from(SIZE.0) - f64::from(NAV_WIDTH / 2) {
            Nav::PrevRoom
        } else {
            Nav::NextRoom
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::illustrated_room::Pt;
    use super::super::illustrated_stage::StagePet;
    use super::*;
    use pixtuoid_core::AgentId;

    fn frame(room: Room) -> StageFrame {
        let (floor, role) = match room {
            Room::Trading => (0, DisplayFloorRole::Trading),
            Room::Standard => (
                1,
                DisplayFloorRole::Standard {
                    operational_floor: 1,
                },
            ),
            Room::Vivian => (2, DisplayFloorRole::Vivian),
        };
        let names = if room == Room::Vivian {
            &["Vivian"][..]
        } else {
            &[
                "Amy",
                "Alex",
                "Jess",
                "Alison",
                "Tristan Pembroke",
                "Tom",
                "Maya",
                "Grace",
            ][..]
        };
        let actors = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let seat = room.stations()[i];
                let (state, action, at) = match i {
                    1 => (
                        State::Idle,
                        Action::Walk {
                            left: true,
                            back: false,
                        },
                        Pt { x: 539, y: 475 },
                    ),
                    2 => (State::Waiting, Action::Sit, seat.feet()),
                    3 | 6 => (State::Idle, Action::Sit, seat.feet()),
                    4 => (State::Idle, Action::Coffee, room.landmarks().pantry),
                    _ => (State::Active, Action::Work, seat.feet()),
                };
                Actor {
                    id: AgentId::from_parts("fixture", name),
                    look: cast::Look::from(*name),
                    label: name.to_string(),
                    desk: i,
                    action,
                    state,
                    at,
                    resident: false,
                    speech: None,
                }
            })
            .collect();
        StageFrame {
            role,
            trading_event: pixtuoid_scene::pixel_painter::TradingEventPhase::Inactive,
            floor,
            floors: 3,
            page: 0,
            pages: 1,
            actors,
            pets: vec![StagePet {
                kind: StagePetKind::resident(room).0,
                name: StagePetKind::resident(room).1.default_name().into(),
                corgi: super::super::illustrated_stage::CorgiPose::Normal,
                action_ms: 0,
                moving: false,
                left: false,
                at: Pt { x: 784, y: 480 },
            }],
        }
    }

    #[test]
    fn corgi_activities_paint_in_the_office_without_reposing_the_cat_or_lobster() {
        use super::super::illustrated_stage::CorgiPose;
        let mut frame = frame(Room::Trading);
        let sample = |frame: &StageFrame| {
            let at = frame.pets[0].at;
            let office = render(frame, 0, false).unwrap();
            imageops::crop_imm(
                &office,
                at.x as u32 - corgi::CELL.0 / 2,
                at.y as u32 - corgi::CELL.1,
                corgi::CELL.0,
                corgi::CELL.1,
            )
            .to_image()
        };
        for kind in [StagePetKind::Dog, StagePetKind::Cat, StagePetKind::Lobster] {
            frame.pets[0].kind = kind;
            frame.pets[0].corgi = CorgiPose::Normal;
            let normal = sample(&frame);
            frame.pets[0].corgi = CorgiPose::BellyRoll;
            frame.pets[0].action_ms = CorgiPose::BellyRoll.duration_ms() / 2;
            assert_eq!(sample(&frame) != normal, kind == StagePetKind::Dog);
        }
    }

    #[test]
    #[ignore = "writes a visual review sequence when explicitly requested"]
    fn export_registered_corgi_actions() {
        use super::super::illustrated_stage::CorgiPose;
        let dir =
            std::path::PathBuf::from(std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR").unwrap());
        let mut frame = frame(Room::Trading);
        let mut i = 0;
        for (pose, duration) in [
            (CorgiPose::Normal, 500),
            (CorgiPose::SitWag, 1_600),
            (CorgiPose::SitSmile, 1_400),
            (CorgiPose::Sniff, 1_400),
            (CorgiPose::BellyRoll, CorgiPose::BellyRoll.duration_ms()),
        ] {
            for ms in (0..duration).step_by(100) {
                frame.pets[0].corgi = pose;
                frame.pets[0].action_ms = ms;
                let image = render(&frame, 0, false).unwrap();
                let crop = imageops::crop_imm(&image, 614, 292, 340, 220).to_image();
                crop.save(dir.join(format!("corgi-{i:04}.png"))).unwrap();
                i += 1;
            }
        }
    }

    #[test]
    fn first_launch_shows_setup_in_the_rail_without_changing_the_room_or_navigation() {
        let mut scene = frame(Room::Trading);
        scene.actors.clear();
        assert_eq!(window_title(&scene, true), "Setup: pocket-office run");
        assert_eq!(window_title(&scene, false), "Pocket Office · Trading floor");
        let configured = render(&scene, 0, false).unwrap();
        let first_run = render(&scene, 0, true).unwrap();
        let mut changed = false;
        for (x, y, p) in first_run.enumerate_pixels() {
            if p != configured.get_pixel(x, y) {
                assert!(
                    y > CANVAS.1 && (NAV_WIDTH..SIZE.0 as i32 - NAV_WIDTH).contains(&(x as i32))
                );
                changed = true;
            }
        }
        assert!(changed);
        assert!(SETUP_HINT.contains("pocket-office run"));
        assert!(aa_text::text_width(SETUP_HINT, SETUP_FONT) < SIZE.0 as i32 - 2 * NAV_WIDTH);
    }

    #[test]
    fn renders_each_populated_floor_in_its_native_artwork() {
        for room in [Room::Trading, Room::Standard, Room::Vivian] {
            let scene = frame(room);
            let painted = render(&scene, 0, false).unwrap();
            let architecture = room.plate().unwrap();
            assert_eq!(painted.dimensions(), SIZE);
            for (x, y) in [(75, 19), (901, 120), (89, 409), (1075, 660)] {
                assert_eq!(painted.get_pixel(x, y), architecture.get_pixel(x, y));
            }
            let mut empty = scene;
            empty.actors.clear();
            let empty_view = render(&empty, 0, false).unwrap();
            let seat = room.stations()[0];
            let differences = (seat.top..seat.feet().y)
                .flat_map(|y| {
                    (seat.left..seat.left + seat.width as i32).map(move |x| (x as u32, y as u32))
                })
                .filter(|&(x, y)| painted.get_pixel(x, y) != empty_view.get_pixel(x, y))
                .count();
            assert!(
                differences > 1000,
                "occupied furniture must contain a full illustrated figure"
            );
            if room != Room::Vivian {
                let pantry = room.landmarks().pantry;
                assert!((pantry.y - 90..pantry.y)
                    .any(|y| painted.get_pixel(pantry.x as u32, y as u32)
                        != empty_view.get_pixel(pantry.x as u32, y as u32)));
            }
            if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
                let name = match room {
                    Room::Trading => "trading",
                    Room::Standard => "office",
                    Room::Vivian => "vivian",
                };
                painted
                    .save(std::path::PathBuf::from(dir).join(format!("{name}.png")))
                    .unwrap();
            }
        }
    }
    #[test]
    fn letterboxing_never_crops_the_controls_or_treats_matte_as_a_button() {
        let popup_x = f64::from(popup_label_x() + 3);
        let popup_y = f64::from(CANVAS.1 + RAIL / 2 + 1);
        assert!(popup_at(SIZE.0, SIZE.1, popup_x, popup_y));
        assert!(!popup_at(SIZE.0, SIZE.1, popup_x, popup_y - 5.));
        assert!(!popup_at(SIZE.0, SIZE.1, popup_x - 8., popup_y));
        assert_eq!(viewport(SIZE.0, SIZE.1), (0, 0, SIZE.0, SIZE.1));
        assert_eq!(nav_at(1200, 764, 56., 730.), Some(Nav::Up));
        assert_eq!(nav_at(1200, 764, 56., 750.), Some(Nav::Down));
        assert_eq!(nav_at(1200, 764, 1060., 745.), Some(Nav::PrevRoom));
        assert_eq!(nav_at(1200, 764, 1142., 745.), Some(Nav::NextRoom));
        assert_eq!(nav_at(1200, 764, 1161., 745.), None);
        assert_eq!(nav_at(1200, 764, 1142., 700.), None);
        assert_eq!(nav_at(0, 0, 0., 0.), None);
    }

    #[test]
    fn org_button_has_its_own_scaled_hit_target_not_the_popup_or_floor_controls() {
        for (w, h) in [SIZE, (820, 820), (2400, 1528)] {
            let (l, t, vw, vh) = viewport(w, h);
            let x = f64::from(l) + f64::from(org_label_x() + 4) * f64::from(vw) / f64::from(SIZE.0);
            let y = f64::from(t)
                + f64::from(CANVAS.1 + RAIL / 2 + 4) * f64::from(vh) / f64::from(SIZE.1);
            assert!(org_at(w, h, x, y));
            assert!(!popup_at(w, h, x, y));
            assert_eq!(nav_at(w, h, x, y), None);
            assert!(!org_at(w, h, 0., 0.));
            let bx =
                f64::from(l) + f64::from(brain_label_x() + 4) * f64::from(vw) / f64::from(SIZE.0);
            assert!(brain_at(w, h, bx, y));
            assert!(!org_at(w, h, bx, y));
            assert!(!brain_at(w, h, x, y));
            assert_eq!(nav_at(w, h, bx, y), None);
        }
    }
}
