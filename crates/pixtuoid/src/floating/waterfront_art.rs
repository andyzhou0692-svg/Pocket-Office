//! The approved Waterfront room is static. Only the registered desk cutout and its
//! name vary; wide and close atlases use the same row-major pose order.
use super::waterfront_session::VivianState;
use crate::aa_text;
use anyhow::{anyhow, ensure, Context, Result};
use image::{imageops, ImageFormat, Rgb, RgbImage, RgbaImage};
use std::{cell::RefCell, sync::LazyLock, time::Duration};

const ROOM: (u32, u32) = (280, 180);
// Registration in the approved room's logical texels: the lip of the middle desk stays put.
const STATION_X: f64 = 134.;
const LIP_Y: f64 = 125.;
const STATION_W: f64 = 32.;
const STATION_CELL: (u32, u32) = (100, 96);
const LIP_ROW: f64 = 70.;
const STATION_TOP: f64 = LIP_Y - STATION_W * LIP_ROW / STATION_CELL.0 as f64;
const CLOSE_CELL: (u32, u32) = (288, 192);
const ATLAS_COLS: u32 = 4;
const ATLAS_ROWS: u32 = 2;
const MATTE: Rgb<u8> = Rgb([23, 33, 39]);
const NAME: &str = "Vivian";

#[derive(Clone, Copy)]
#[repr(u8)]
enum Pose {
    Keyboard,
    LeftKey,
    RightKey,
    LookUp,
    HoldMug,
    Sip,
    HandRaised,
    Empty,
}

fn pose(state: VivianState, elapsed: Duration) -> Pose {
    use Pose::*;
    match state {
        VivianState::Working => {
            const STRIKE: Duration = Duration::from_millis(250);
            const PHRASE: &[Pose] = &[Keyboard, LeftKey, RightKey, Keyboard, RightKey, LeftKey];
            PHRASE[(elapsed.as_nanos() / STRIKE.as_nanos() % PHRASE.len() as u128) as usize]
        }
        VivianState::Idle => {
            const PAUSE: Duration = Duration::from_secs(40);
            let t = elapsed.as_millis() % PAUSE.as_millis();
            match t {
                34_000..35_100 | 37_000..38_200 => HoldMug,
                35_100..37_000 => Sip,
                _ => LookUp,
            }
        }
        VivianState::Waiting => HandRaised,
        VivianState::Absent | VivianState::Ambiguous => Empty,
    }
}

pub(super) fn frame_key(state: VivianState, elapsed: Duration) -> u8 {
    pose(state, elapsed) as u8
}

struct Art {
    room: RgbImage,
    desks: RgbaImage,
    close: RgbImage,
}
impl Art {
    fn load() -> Result<Self> {
        let png = |bytes: &[u8]| image::load_from_memory_with_format(bytes, ImageFormat::Png);
        let room = png(include_bytes!("waterfront_art/room.png"))
            .context("decode Waterfront room")?
            .into_rgb8();
        let desks = png(include_bytes!("waterfront_art/station.png"))
            .context("decode Waterfront workstations")?
            .into_rgba8();
        let close = png(include_bytes!("waterfront_art/close.png"))
            .context("decode Waterfront close-ups")?
            .into_rgb8();
        ensure!(
            u64::from(room.width()) * u64::from(ROOM.1)
                == u64::from(room.height()) * u64::from(ROOM.0),
            "invalid Waterfront room ratio"
        );
        for (dimensions, (cw, ch)) in [
            (desks.dimensions(), STATION_CELL),
            (close.dimensions(), CLOSE_CELL),
        ] {
            ensure!(
                dimensions == (cw * ATLAS_COLS, ch * ATLAS_ROWS),
                "invalid Waterfront atlas dimensions"
            );
        }
        Ok(Self { room, desks, close })
    }
}

fn assets() -> Result<&'static Art> {
    static ART: LazyLock<Result<Art>> = LazyLock::new(Art::load);
    ART.as_ref().map_err(|error| anyhow!("{error:#}"))
}

#[derive(Clone, Copy)]
struct Camera {
    scale: f64,
    left: i64,
    top: i64,
}
impl Camera {
    fn new(w: u32, h: u32) -> Self {
        let scale = (f64::from(w) / f64::from(ROOM.0)).min(f64::from(h) / f64::from(ROOM.1));
        let left = (f64::from(w) - f64::from(ROOM.0) * scale).round() as i64 / 2;
        let top = (f64::from(h) - f64::from(ROOM.1) * scale).round() as i64 / 2;
        Self { scale, left, top }
    }
    fn width(self, v: f64) -> u32 {
        (v * self.scale).round().max(1.) as u32
    }
    fn pos(self, x: f64, y: f64) -> (i64, i64) {
        (
            self.left + (x * self.scale).round() as i64,
            self.top + (y * self.scale).round() as i64,
        )
    }
    fn label(self) -> (i32, i32, i32, i32, f32) {
        let font = (5.75 * self.scale).clamp(9., 24.) as f32;
        let (w, h) = (aa_text::text_width(NAME, font), aa_text::line_height(font));
        let (cx, cy) = self.pos(STATION_X + STATION_W / 2., STATION_TOP);
        (
            cx as i32 - w / 2,
            cy as i32 - h - self.width(0.5) as i32,
            w + 1,
            h + 1,
            font,
        )
    }
}

fn filter(src: u32, dst: u32) -> imageops::FilterType {
    if dst < src {
        imageops::FilterType::CatmullRom
    } else {
        imageops::FilterType::Nearest
    }
}

struct Wide {
    base: RgbImage,
    stations: [RgbaImage; (ATLAS_COLS * ATLAS_ROWS) as usize],
}
impl Wide {
    fn new(w: u32, h: u32, c: Camera, art: &Art) -> Self {
        let mut base = RgbImage::from_pixel(w, h, MATTE);
        let rw = c.width(ROOM.0.into());
        let rh = c.width(ROOM.1.into());
        let room = imageops::resize(&art.room, rw, rh, filter(art.room.width(), rw));
        imageops::replace(&mut base, &room, c.left, c.top);
        let sw = c.width(STATION_W);
        let sh = ((u64::from(sw) * u64::from(STATION_CELL.1) + u64::from(STATION_CELL.0 / 2))
            / u64::from(STATION_CELL.0))
        .max(1) as u32;
        let stations = std::array::from_fn(|i| {
            let (cw, ch) = STATION_CELL;
            let cell = imageops::crop_imm(
                &art.desks,
                i as u32 % ATLAS_COLS * cw,
                i as u32 / ATLAS_COLS * ch,
                cw,
                ch,
            );
            imageops::resize(&*cell, sw, sh, filter(cw, sw))
        });
        Self { base, stations }
    }
}

fn label(bg: &mut RgbImage, c: Camera) {
    let (left, top, _, _, font) = c.label();
    for (off, color) in [(1, [19, 27, 33]), (0, [243, 231, 208])] {
        aa_text::draw_text_at(NAME, left + off, top + off, font, |x, y, coverage| {
            if x < 0 || y < 0 {
                return;
            }
            if let Some(p) = bg.get_pixel_mut_checked(x as u32, y as u32) {
                for (dst, src) in p.0.iter_mut().zip(color) {
                    *dst = aa_text::blend_channel(*dst, src, coverage);
                }
            }
        });
    }
}

pub(super) fn render(w: u32, h: u32, state: VivianState, elapsed: Duration) -> Result<RgbImage> {
    if w == 0 || h == 0 {
        return Ok(RgbImage::new(w, h));
    }
    let art = assets()?;
    let c = Camera::new(w, h);
    // Layer caches are limited to the current window; full rooms aren't copied eight times.
    thread_local! { static VIEW: RefCell<Option<Wide>> = const { RefCell::new(None) }; }
    Ok(VIEW.with_borrow_mut(|view| {
        if view.as_ref().is_none_or(|v| v.base.dimensions() != (w, h)) {
            *view = Some(Wide::new(w, h, c, art));
        }
        let v = view.as_ref().expect("just initialized the current camera");
        let mut frame = v.base.clone();
        let cel = pose(state, elapsed);
        let (left, top) = c.pos(STATION_X, STATION_TOP);
        for (x, y, p) in v.stations[cel as usize]
            .enumerate_pixels()
            .filter(|(_, _, p)| p[3] != 0)
        {
            let (x, y) = (left + i64::from(x), top + i64::from(y));
            if x < 0 || y < 0 {
                continue;
            }
            if let Some(out) = frame.get_pixel_mut_checked(x as u32, y as u32) {
                let a = u32::from(p[3]);
                for i in 0..3 {
                    out[i] =
                        ((u32::from(p[i]) * a + u32::from(out[i]) * (255 - a) + 127) / 255) as u8;
                }
            }
        }
        if !matches!(cel, Pose::Empty) {
            label(&mut frame, c);
        }
        frame
    }))
}

pub(super) fn render_close(
    w: u32,
    h: u32,
    state: VivianState,
    elapsed: Duration,
) -> Result<RgbImage> {
    if w == 0 || h == 0 {
        return Ok(RgbImage::new(w, h));
    }
    let (cw, ch) = CLOSE_CELL;
    let k = u32::from(frame_key(state, elapsed));
    let src = imageops::crop_imm(
        &assets()?.close,
        (k % ATLAS_COLS) * cw,
        (k / ATLAS_COLS) * ch,
        cw,
        ch,
    );
    // The approved close framing lets a small amount of wall/floor bleed off
    // the edge to get four crisp logical pixels in a 560×360 window.
    const GRID: (u32, u32) = (144, 96);
    const BLEED: (u32, u32) = (6, 4);
    let integer = (w / (GRID.0 - 2 * BLEED.0)).min(h / (GRID.1 - 2 * BLEED.1));
    let (sw, sh) = if integer > 0 {
        (GRID.0 * integer, GRID.1 * integer)
    } else {
        let scale = (f64::from(w) / f64::from(cw)).min(f64::from(h) / f64::from(ch));
        (
            (f64::from(cw) * scale).round().max(1.) as u32,
            (f64::from(ch) * scale).round().max(1.) as u32,
        )
    };
    let tile = imageops::resize(&*src, sw, sh, imageops::FilterType::Nearest);
    if (sw, sh) == (w, h) {
        return Ok(tile);
    }
    let mut im = RgbImage::from_pixel(w, h, Rgb([32, 45, 60]));
    imageops::replace(
        &mut im,
        &tile,
        (i64::from(w) - i64::from(sw)) / 2,
        (i64::from(h) - i64::from(sh)) / 2,
    );
    Ok(im)
}

pub(super) fn vivian_hit(w: u32, h: u32, state: VivianState, x: f64, y: f64) -> bool {
    if matches!(state, VivianState::Absent | VivianState::Ambiguous)
        || !(0.0..f64::from(w)).contains(&x)
        || !(0.0..f64::from(h)).contains(&y)
    {
        return false;
    }
    let c = Camera::new(w, h);
    let (lx, ly, lw, lh, _) = c.label();
    let (sx, sy) = c.pos(STATION_X, STATION_TOP);
    let sw = c.width(STATION_W);
    let sh = c.width(STATION_W * f64::from(STATION_CELL.1) / f64::from(STATION_CELL.0));
    [
        (sx, sy, i64::from(sw), i64::from(sh)),
        (i64::from(lx), i64::from(ly), i64::from(lw), i64::from(lh)),
    ]
    .iter()
    .any(|&(l, t, w, h)| {
        (l as f64..(l + w) as f64).contains(&x) && (t as f64..(t + h) as f64).contains(&y)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use VivianState::*;

    #[test]
    fn animation_is_bounded_by_the_real_state_not_the_time_in_the_demo() {
        let mut working = std::collections::BTreeSet::new();
        let mut idle = std::collections::BTreeSet::new();
        for i in 0..800 {
            let t = Duration::from_millis(i * 125);
            working.insert(frame_key(Working, t));
            idle.insert(frame_key(Idle, t));
            assert_eq!(frame_key(Waiting, t), Pose::HandRaised as u8);
            assert_eq!(frame_key(Absent, t), Pose::Empty as u8);
            assert_eq!(frame_key(Ambiguous, t), Pose::Empty as u8);
        }
        assert_eq!(
            working,
            [Pose::Keyboard, Pose::LeftKey, Pose::RightKey]
                .map(|p| p as u8)
                .into()
        );
        assert_eq!(
            idle,
            [Pose::LookUp, Pose::HoldMug, Pose::Sip]
                .map(|p| p as u8)
                .into()
        );
        assert!(working.is_disjoint(&idle));
    }

    #[test]
    fn removing_a_session_clears_the_name_without_changing_the_office() {
        let (w, h) = (560, 360);
        let active = render(w, h, Working, Duration::ZERO).unwrap();
        let empty = render(w, h, Absent, Duration::ZERO).unwrap();
        let (l, t, lw, lh, _) = Camera::new(w, h).label();
        let mut name_ink = 0;
        for (x, y, p) in active.enumerate_pixels() {
            if p == empty.get_pixel(x, y) {
                continue;
            }
            assert!(
                vivian_hit(w, h, Working, x.into(), y.into()),
                "extraneous difference at {x},{y}"
            );
            if (l..l + lw).contains(&(x as i32)) && (t..t + lh).contains(&(y as i32)) {
                name_ink += 1;
            }
        }
        assert!(
            name_ink > 10,
            "an absent desk must lose its floating name too"
        );
    }

    #[test]
    fn the_animation_changes_real_pixels_in_both_framings() {
        for paint in [render, render_close] {
            for (s, times) in [(Working, [0, 250, 500]), (Idle, [0, 34_500, 36_000])] {
                let [a, b, c] =
                    times.map(|ms| paint(560, 360, s, Duration::from_millis(ms)).unwrap());
                assert!(
                    a != b && b != c && a != c,
                    "three distinct visible cels expected for {s:?}"
                );
            }
        }
    }

    #[test]
    fn empty_or_uncertain_desks_do_not_claim_an_agent_or_show_a_name() {
        let zero = Duration::ZERO;
        assert!(
            render(560, 360, Absent, zero).unwrap() == render(560, 360, Ambiguous, zero).unwrap()
        );
        assert!(
            render_close(560, 360, Absent, zero).unwrap()
                == render_close(560, 360, Ambiguous, zero).unwrap()
        );
        let (x, y) = (300., 238.);
        assert!(vivian_hit(560, 360, Working, x, y));
        assert!(!vivian_hit(560, 360, Absent, x, y));
        assert!(!vivian_hit(560, 360, Ambiguous, x, y));
        assert!(!vivian_hit(560, 360, Working, 0., 0.));
    }

    #[test]
    fn working_idle_waiting_and_empty_are_distinct_in_wide_and_close_view() {
        for paint in [render, render_close] {
            let frames = [Working, Idle, Waiting, Absent]
                .map(|s| paint(560, 360, s, Duration::ZERO).unwrap());
            for (i, frame) in frames.iter().enumerate() {
                assert_eq!(frame.dimensions(), (560, 360));
                for other in &frames[..i] {
                    assert!(frame != other);
                }
            }
            assert!(paint(560, 360, Waiting, Duration::from_secs(58)).unwrap() == frames[2]);
            assert_eq!(
                paint(0, 5, Absent, Duration::ZERO).unwrap().dimensions(),
                (0, 5)
            );
        }
    }
}
