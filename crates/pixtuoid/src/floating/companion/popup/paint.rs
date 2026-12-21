use super::super::approvals::Status;
use super::super::scene::{companion, CompanionPose};
use super::activity::Activity;
use super::model::{Control, Model, Timer};
use super::SIZE;
use crate::aa_text;
use image::{imageops, Rgb, RgbImage};
use std::time::Duration;

const BG: u32 = 0x17212b;
const PANEL: u32 = 0x202d38;
const BORDER: u32 = 0x3c4c59;
const TEXT: u32 = 0xf1eee5;
const MUTED: u32 = 0xb4c0c5;
const GOLD: u32 = 0xe7c891;
const ACCENT_BG: u32 = 0x34414b;
// The right-hand column can show both groups without covering the pin or controls.
const STATUS_COLUMN: Rect = Rect::new(155, 44, 240, 69);
const ROSTER_DWELL: Duration = Duration::from_secs(4);
const MAX_DISPLAY_CHARS: usize = 350;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Office,
    OrgChart,
    Brain,
    Details,
    Pin,
    Timer,
    Save,
    Cancel,
    Previous,
    Next,
    Back,
}
#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
impl Rect {
    const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    fn contains(self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && x < f64::from(self.x + self.w)
            && y >= f64::from(self.y)
            && y < f64::from(self.y + self.h)
    }
}
const OFFICE: Rect = Rect::new(254, 3, 142, 28);
const ORG: Rect = Rect::new(145, 3, 104, 28);
const HERO: Rect = Rect::new(14, 45, 128, 99);
const DETAILS: Rect = Rect::new(155, 116, 159, 25);
const DETAILS_WITH_GUIDE: Rect = Rect::new(155, 116, 101, 25);
const GUIDE: Rect = Rect::new(262, 116, 133, 25);
const PIN: Rect = Rect::new(13, 152, 382, 36);
const SAVE: Rect = Rect::new(330, 157, 58, 26);
const CANCEL: Rect = Rect::new(270, 157, 55, 26);
const TIMER: Rect = Rect::new(13, 195, 382, 30);
const PREV: Rect = Rect::new(14, 193, 70, 29);
const NEXT: Rect = Rect::new(90, 193, 70, 29);
const BACK: Rect = Rect::new(302, 193, 92, 29);

struct Viewport {
    scale: f64,
    dx: f64,
    dy: f64,
}
impl Viewport {
    fn new(w: u32, h: u32) -> Self {
        let scale = (f64::from(w) / f64::from(SIZE.0)).min(f64::from(h) / f64::from(SIZE.1));
        Self {
            scale,
            dx: (f64::from(w) - f64::from(SIZE.0) * scale) / 2.,
            dy: (f64::from(h) - f64::from(SIZE.1) * scale) / 2.,
        }
    }
    fn x(&self, v: i32) -> i32 {
        (self.dx + f64::from(v) * self.scale).round() as i32
    }
    fn y(&self, v: i32) -> i32 {
        (self.dy + f64::from(v) * self.scale).round() as i32
    }
}
pub(super) fn hit(m: &Model, w: u32, h: u32, p: (f64, f64)) -> Option<Hit> {
    let v = Viewport::new(w, h);
    if v.scale == 0. {
        return None;
    }
    let (x, y) = ((p.0 - v.dx) / v.scale, (p.1 - v.dy) / v.scale);
    if m.edit.is_none() && OFFICE.contains(x, y) {
        return Some(Hit::Office);
    }
    if m.edit.is_none() && ORG.contains(x, y) {
        return Some(Hit::OrgChart);
    }
    let controls: &[(Rect, Hit)] = if m.details {
        &[(PREV, Hit::Previous), (NEXT, Hit::Next), (BACK, Hit::Back)]
    } else if m.edit.is_some() {
        &[(SAVE, Hit::Save), (CANCEL, Hit::Cancel)]
    } else {
        &[
            (DETAILS_WITH_GUIDE, Hit::Details),
            (GUIDE, Hit::Brain),
            (PIN, Hit::Pin),
            (TIMER, Hit::Timer),
        ]
    };
    controls
        .iter()
        .find(|(r, _)| r.contains(x, y))
        .map(|(_, h)| *h)
}

fn rgb(v: u32) -> Rgb<u8> {
    Rgb([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}
struct Canvas {
    im: RgbImage,
    v: Viewport,
}
impl Canvas {
    fn rect(&mut self, r: Rect, color: u32) {
        let (x, y) = (self.v.x(r.x).max(0) as u32, self.v.y(r.y).max(0) as u32);
        let right = (self.v.x(r.x + r.w).max(0) as u32).min(self.im.width());
        let bottom = (self.v.y(r.y + r.h).max(0) as u32).min(self.im.height());
        for yy in y..bottom {
            for xx in x..right {
                self.im.put_pixel(xx, yy, rgb(color));
            }
        }
    }
    fn panel(&mut self, r: Rect, color: u32, edge: u32) {
        self.rect(r, edge);
        self.rect(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), color);
    }
    fn px(&self, sz: f32) -> f32 {
        (sz * self.v.scale as f32).max(1.)
    }
    fn width(&self, s: &str, sz: f32) -> f32 {
        aa_text::text_width(s, self.px(sz)) as f32 / self.v.scale as f32
    }
    fn text(&mut self, x: i32, y: i32, s: &str, size: f32, color: u32) {
        let (left, top, sz) = (self.v.x(x), self.v.y(y), self.px(size));
        let ink = rgb(color);
        aa_text::draw_text_at(s, left, top, sz, |x, y, cov| {
            if x < 0 || y < 0 || x as u32 >= self.im.width() || y as u32 >= self.im.height() {
                return;
            }
            let dst = self.im.get_pixel_mut(x as u32, y as u32);
            for k in 0..3 {
                dst[k] = aa_text::blend_channel(dst[k], ink[k], cov);
            }
        });
    }
    fn fit(&self, s: &str, width: i32, size: f32) -> String {
        let mut out: String = s
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_DISPLAY_CHARS)
            .collect();
        if self.width(&out, size) <= width as f32 {
            return out;
        }
        while !out.is_empty() {
            out.pop();
            if self.width(&out, size) + self.width("…", size) <= width as f32 {
                break;
            }
        }
        out.push('…');
        out
    }
    fn button(&mut self, r: Rect, title: &str, selected: bool) {
        self.panel(r, ACCENT_BG, if selected { GOLD } else { BORDER });
        let x = r.x + (r.w - self.width(title, 13.) as i32) / 2;
        self.text(x, r.y + (r.h - 15) / 2, title, 13., TEXT);
    }
}

fn requests(s: &Status) -> usize {
    match s {
        Status::Ready(q) => q.len(),
        Status::Unavailable => 0,
    }
}
pub(super) fn detail_pages(activity: &Activity, status: &Status) -> usize {
    activity.waiting.len() + requests(status)
}

pub(super) fn pose(activity: &Activity, s: &Status) -> CompanionPose {
    if detail_pages(activity, s) > 0 {
        CompanionPose::HandRaised
    } else if !activity.working.is_empty() {
        CompanionPose::Working
    } else if activity.tracking_unavailable {
        // A disconnected feed is not evidence that everyone is idle.
        CompanionPose::Coffee
    } else {
        CompanionPose::Nap
    }
}

pub(super) fn roster_page(activity: &Activity, elapsed: Duration) -> u64 {
    if activity.working.len() > 1 || activity.waiting.len() > 1 {
        elapsed.as_secs() / ROSTER_DWELL.as_secs()
    } else {
        0
    }
}

fn roster_line(c: &Canvas, label: &str, names: &[String], page: u64) -> String {
    const FONT: f32 = 13.;
    let mut line = format!("{label}: ");
    for (i, name) in names.iter().enumerate() {
        if i != 0 {
            line.push_str(", ");
        }
        line.extend(name.chars().take(MAX_DISPLAY_CHARS));
        if c.width(&line, FONT) > STATUS_COLUMN.w as f32 {
            let i = (page % names.len() as u64) as usize;
            let page_label = if names.len() > 1 {
                format!("{label} ({}/{}): ", i + 1, names.len())
            } else {
                format!("{label}: ")
            };
            let mut row = page_label;
            row.extend(names[i].chars().take(MAX_DISPLAY_CHARS));
            return c.fit(&row, STATUS_COLUMN.w, FONT);
        }
    }
    c.fit(&line, STATUS_COLUMN.w, FONT)
}

pub(super) fn render(
    w: u32,
    h: u32,
    m: &Model,
    s: &Status,
    a: &Activity,
    now: Duration,
) -> RgbImage {
    frame(w, h, m, s, a, now, true)
}

pub(in crate::floating) fn snapshot() -> RgbImage {
    frame(
        SIZE.0,
        SIZE.1,
        &Model::new(String::new()),
        &Status::Unavailable,
        &Activity::default(),
        Duration::ZERO,
        false,
    )
}

fn frame(
    w: u32,
    h: u32,
    m: &Model,
    s: &Status,
    a: &Activity,
    now: Duration,
    interactive: bool,
) -> RgbImage {
    let mut c = Canvas {
        im: RgbImage::from_pixel(w, h, rgb(BG)),
        v: Viewport::new(w, h),
    };
    if w == 0 || h == 0 {
        return c.im;
    }
    c.rect(Rect::new(0, 0, SIZE.0 as i32, 34), PANEL);
    c.rect(Rect::new(0, 33, SIZE.0 as i32, 1), BORDER);
    c.rect(Rect::new(14, 10, 4, 15), GOLD);
    let title_size = if interactive && m.edit.is_none() {
        16.
    } else {
        19.
    };
    c.text(25, 6, "Pocket Office", title_size, TEXT);
    if !interactive {
        c.text(314, 11, "COMPANION", 12., MUTED);
    } else if m.edit.is_none() {
        c.button(ORG, "[G] Org chart", false);
        c.button(OFFICE, "[O] Full office", false);
    }
    if m.details {
        detail(&mut c, m, s, a);
        return c.im;
    }
    let live_pose = pose(a, s);
    let avatar = companion(
        live_pose,
        (c.v.x(HERO.x + HERO.w) - c.v.x(HERO.x)).max(1) as u32,
        (c.v.y(HERO.y + HERO.h) - c.v.y(HERO.y)).max(1) as u32,
        now,
    );
    c.panel(
        Rect::new(HERO.x - 1, HERO.y - 1, HERO.w + 2, HERO.h + 2),
        PANEL,
        BORDER,
    );
    imageops::replace(
        &mut c.im,
        &avatar,
        i64::from(c.v.x(HERO.x)),
        i64::from(c.v.y(HERO.y)),
    );
    let title = match live_pose {
        CompanionPose::HandRaised => "Needs you",
        CompanionPose::Working => "Working now",
        CompanionPose::Coffee => "Status unavailable",
        CompanionPose::Nap => "Office idle",
    };
    let page = roster_page(a, now);
    let left = STATUS_COLUMN.x;
    c.text(left, STATUS_COLUMN.y, "VIVIAN", 12., GOLD);
    c.text(left, 59, title, 20., TEXT);
    let mut row = 82;
    if !a.waiting.is_empty() {
        c.text(
            left,
            row,
            &roster_line(&c, "Waiting", &a.waiting, page),
            13.,
            GOLD,
        );
        row = 98;
    } else if let Status::Ready(q) = s {
        if let Some(first) = q.first() {
            let info = if q.len() == 1 {
                format!("Approval: {}", first.source)
            } else {
                format!("{} approval requests", q.len())
            };
            c.text(left, row, &info, 13., GOLD);
            row = 98;
        }
    }
    if !a.working.is_empty() {
        c.text(
            left,
            row,
            &roster_line(&c, "Working", &a.working, page),
            13.,
            MUTED,
        );
    } else if live_pose == CompanionPose::Nap {
        c.text(left, row, "No active sessions", 13., MUTED);
    } else if live_pose == CompanionPose::Coffee {
        c.text(left, row, "Check: pocket-office sources", 13., MUTED);
    }
    if interactive && m.edit.is_none() {
        c.button(
            DETAILS_WITH_GUIDE,
            "[A] Details",
            m.focus == Some(Control::Approvals),
        );
        c.button(GUIDE, "[B] 2nd brain", false);
    } else {
        c.button(DETAILS, "[A] Details", m.focus == Some(Control::Approvals));
    }
    c.panel(
        PIN,
        PANEL,
        if m.focus == Some(Control::Pin) {
            GOLD
        } else {
            BORDER
        },
    );
    if let Some(edit) = &m.edit {
        let draft = edit.text();
        let mut lhs: String = draft.chars().take(edit.cursor()).collect();
        // The visible slice follows the insertion point when the note is longer than the row.
        while c.width(&lhs, 14.) > 222. {
            lhs = lhs.chars().skip(1).collect();
        }
        let rest: String = draft.chars().skip(edit.cursor()).collect();
        let shown = c.fit(&format!("{lhs}{rest}"), 237, 14.);
        if edit.selected() {
            c.rect(
                Rect::new(21, 162, c.width(&shown, 14.).ceil() as i32, 17),
                0x50606a,
            );
        }
        c.text(21, 161, &shown, 14., TEXT);
        c.rect(Rect::new(21 + c.width(&lhs, 14.) as i32, 162, 1, 16), GOLD);
        c.button(CANCEL, "Cancel", false);
        c.button(SAVE, "Save", true);
    } else {
        c.text(21, 162, "PIN", 12., GOLD);
        let note = if m.pin.is_empty() {
            "Pin a note…"
        } else {
            &m.pin
        };
        c.text(
            57,
            161,
            &c.fit(note, 246, 14.),
            14.,
            if m.pin.is_empty() { MUTED } else { TEXT },
        );
        c.text(325, 162, "[P] Edit", 12., MUTED);
    }
    c.panel(
        TIMER,
        PANEL,
        if m.focus == Some(Control::Timer) {
            GOLD
        } else {
            BORDER
        },
    );
    let (label, cta) = match m.timer {
        Timer::Ready => ("Focus timer", "[F] Start"),
        Timer::Running { .. } => ("Focus timer", "[F] Stop"),
        Timer::Coffee => ("Coffee break", "[F] Reset"),
    };
    c.text(21, 202, label, 14., TEXT);
    if m.timer != Timer::Coffee {
        c.text(145, 202, &m.timer.remaining(now), 14., GOLD);
    }
    c.text(312, 202, cta, 13., GOLD);
    if m.edit.is_some() {
        c.panel(TIMER, PANEL, BORDER);
        c.text(21, 202, "Enter to save   ·   Esc to cancel", 13., MUTED);
    }
    if let Some(error) = m.notice {
        c.rect(Rect::new(13, 130, 383, 20), 0x503e37);
        c.text(20, 132, error, 13., TEXT);
    }
    c.im
}

fn detail(c: &mut Canvas, m: &Model, s: &Status, a: &Activity) {
    let pages = detail_pages(a, s);
    let index = m.page.min(pages.saturating_sub(1));
    if let Some(name) = a.waiting.get(index) {
        c.text(15, 44, "WAITING FOR YOU", 13., GOLD);
        let meta = format!("Live office  ·  {} of {pages}", index + 1);
        c.text(15, 65, &meta, 14., MUTED);
        c.text(15, 91, &c.fit(name, 377, 19.), 19., TEXT);
        c.text(15, 125, "Open the agent’s session to respond.", 14., MUTED);
        detail_controls(c, pages);
        return;
    }
    c.text(15, 44, "APPROVAL DETAILS", 13., GOLD);
    match s {
        Status::Unavailable => {
            c.text(15, 70, "Claude status unavailable", 19., TEXT);
            c.text(
                16,
                104,
                "Check Claude Code for pending requests.",
                14.,
                MUTED,
            );
            c.text(
                16,
                125,
                "Codex shows only relayed approval events.",
                14.,
                MUTED,
            );
        }
        Status::Ready(q) if q.is_empty() => {
            c.text(15, 70, "No requests seen", 19., TEXT);
            c.text(
                16,
                105,
                "No Claude Code permission prompts reported.",
                14.,
                MUTED,
            );
            c.text(
                16,
                125,
                "Codex shows only relayed approval events.",
                14.,
                MUTED,
            );
        }
        Status::Ready(q) => {
            let r = &q[index - a.waiting.len()];
            let meta = format!("{}  ·  {} of {pages}", r.source, index + 1);
            c.text(15, 65, &c.fit(&meta, 375, 14.), 14., MUTED);
            let mut rest: String = r
                .title
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_DISPLAY_CHARS)
                .collect();
            for line in 0..3 {
                if rest.is_empty() {
                    break;
                }
                if line == 2 {
                    c.text(15, 91 + line * 19, &c.fit(&rest, 377, 16.), 16., TEXT);
                    break;
                }
                let cut = rest
                    .char_indices()
                    .find(|(i, ch)| c.width(&rest[..i + ch.len_utf8()], 16.) > 377.)
                    .map_or(rest.len(), |(i, _)| i);
                let cut = if cut < rest.len() {
                    rest[..cut].rfind(' ').filter(|i| *i > 0).unwrap_or(cut)
                } else {
                    cut
                };
                c.text(15, 91 + line * 19, &rest[..cut], 16., TEXT);
                rest = rest[cut..].trim_start().to_owned();
            }
            c.text(15, 156, "Respond in your agent, not here.", 13., GOLD);
        }
    }
    detail_controls(c, pages);
}

fn detail_controls(c: &mut Canvas, pages: usize) {
    if pages > 1 {
        c.button(PREV, "‹ Prev", false);
        c.button(NEXT, "Next ›", false);
    }
    c.button(BACK, "[A] Back", true);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_timer_does_not_make_an_idle_office_look_busy() {
        let mut model = Model::new(String::new());
        let clear = Status::Ready(vec![]);
        let portrait = |m: &Model| {
            let im = render(
                SIZE.0,
                SIZE.1,
                m,
                &clear,
                &Activity::default(),
                Duration::ZERO,
            );
            imageops::crop_imm(
                &im,
                HERO.x as u32,
                HERO.y as u32,
                HERO.w as u32,
                HERO.h as u32,
            )
            .to_image()
        };
        let idle = portrait(&model);
        model.timer.press(Duration::ZERO);
        assert!(
            idle == portrait(&model),
            "the timer must not wake an idle Vivian"
        );
        model.timer.check(super::super::model::FOCUS_TIME);
        assert!(
            idle == portrait(&model),
            "the timer ending does not change office activity"
        );
    }
    #[test]
    fn a_reopened_popup_draws_the_saved_pin_only_in_the_pin_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pin");
        let cold = Model::reopen(&path);
        let before = render(
            SIZE.0,
            SIZE.1,
            &cold,
            &Status::Unavailable,
            &Activity::default(),
            Duration::ZERO,
        );
        let mut m = Model::new(String::new());
        m.start_edit();
        m.edit.as_mut().unwrap().insert("Bring the notebook");
        m.save(&path).unwrap();
        let after = render(
            SIZE.0,
            SIZE.1,
            &Model::reopen(&path),
            &Status::Unavailable,
            &Activity::default(),
            Duration::ZERO,
        );
        let mut changed = 0;
        for (x, y, p) in before.enumerate_pixels() {
            if p != after.get_pixel(x, y) {
                assert!(PIN.contains(f64::from(x), f64::from(y)));
                changed += 1;
            }
        }
        assert!(changed > 0);
    }

    #[test]
    fn live_activity_precedes_the_timer_and_alerts_precede_work() {
        use crate::floating::companion::approvals::Request;
        let clear = Status::Ready(vec![]);
        let pending = Status::Ready(vec![Request {
            source: "Codex",
            title: "pocket-office · permission requested".into(),
        }]);
        let quiet = Activity::default();
        let active = Activity {
            working: vec!["Amy".into(), "Vivian".into()],
            ..Activity::default()
        };
        let mixed = Activity {
            waiting: vec!["Alison".into()],
            working: active.working.clone(),
            ..Activity::default()
        };
        let offline = Activity {
            tracking_unavailable: true,
            ..Activity::default()
        };
        let mut m = Model::new("Review the window before lunch".into());
        let frame =
            |m: &Model, s: &Status, a: &Activity| render(SIZE.0, SIZE.1, m, s, a, Duration::ZERO);
        assert_eq!(pose(&quiet, &clear), CompanionPose::Nap);
        let idle = frame(&m, &clear, &quiet);
        assert_eq!(pose(&active, &Status::Unavailable), CompanionPose::Working);
        let working = frame(&m, &clear, &active);
        assert_eq!(pose(&offline, &clear), CompanionPose::Coffee);
        let disconnected = frame(&m, &clear, &offline);
        assert_eq!(
            pose(&mixed, &Status::Unavailable),
            CompanionPose::HandRaised
        );
        assert_eq!(pose(&active, &pending), CompanionPose::HandRaised);
        assert_eq!(pose(&offline, &pending), CompanionPose::HandRaised);
        let waiting = frame(&m, &clear, &mixed);
        assert_eq!(detail_pages(&mixed, &pending), 2);
        m.toggle_details();
        let detail = frame(&m, &pending, &mixed);
        m.page = 1;
        let request_detail = frame(&m, &pending, &mixed);
        assert_ne!(request_detail, detail);
        let portraits = [&idle, &working, &waiting, &disconnected].map(|im| {
            imageops::crop_imm(
                im,
                HERO.x as u32,
                HERO.y as u32,
                HERO.w as u32,
                HERO.h as u32,
            )
            .to_image()
        });
        for (i, a) in portraits.iter().enumerate() {
            assert!(portraits[..i].iter().all(|b| a != b));
        }
        assert_ne!(detail, waiting);
        // Visual QA is explicitly opt-in and uses synthetic metadata only.
        if let Some(dir) = std::env::var_os("VIVIAN_POPUP_REVIEW_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, im) in [
                ("idle", idle),
                ("working", working),
                ("waiting", waiting),
                ("detail", detail),
                ("request_detail", request_detail),
                ("unavailable", disconnected),
            ] {
                im.save(dir.join(format!("{name}.png"))).unwrap();
            }
        }
    }

    #[test]
    fn names_fit_at_normal_size_and_every_worker_is_reachable() {
        let make = |scale| Canvas {
            im: RgbImage::new(SIZE.0 * scale, SIZE.1 * scale),
            v: Viewport::new(SIZE.0 * scale, SIZE.1 * scale),
        };
        let short = vec!["Amy".into(), "Vivian".into()];
        let long = vec!["A".repeat(80), "Tom".into(), "Jess".into()];
        let a = Activity {
            working: long.clone(),
            ..Activity::default()
        };
        for scale in [1, 2] {
            let c = make(scale);
            assert_eq!(
                roster_line(&c, "Working", &short, 0),
                "Working: Amy, Vivian"
            );
            for (i, name) in long.iter().enumerate() {
                let elapsed = ROSTER_DWELL * i as u32;
                let line = roster_line(&c, "Working", &a.working, roster_page(&a, elapsed));
                assert!(c.width(&line, 13.) <= STATUS_COLUMN.w as f32);
                assert!(line.starts_with(&format!("Working ({}/3): ", i + 1)));
                assert!(if i == 0 {
                    line.ends_with('…')
                } else {
                    line.ends_with(name)
                });
            }
        }
    }

    #[test]
    fn handing_off_work_changes_the_name_even_while_another_agent_needs_you() {
        let model = Model::new(String::new());
        let mut live = Activity {
            waiting: vec!["Tom".into()],
            working: vec!["Jess".into()],
            ..Activity::default()
        };
        let draw = |activity: &Activity| {
            render(
                SIZE.0,
                SIZE.1,
                &model,
                &Status::Unavailable,
                activity,
                Duration::ZERO,
            )
        };
        let before = draw(&live);
        live.working[0] = "Amy".into();
        let after = draw(&live);
        let mut changed = 0;
        for (x, y, p) in before.enumerate_pixels() {
            if p != after.get_pixel(x, y) {
                assert!(STATUS_COLUMN.contains(f64::from(x), f64::from(y)));
                changed += 1;
            }
        }
        assert!(changed > 0);
    }
    #[test]
    fn hit_regions_follow_dpi_and_do_not_leak_through_the_detail_modal() {
        let mut m = Model::new(String::new());
        for scale in [1u32, 2, 3] {
            assert_eq!(
                hit(
                    &m,
                    SIZE.0 * scale,
                    SIZE.1 * scale,
                    (42. * f64::from(scale), 169. * f64::from(scale))
                ),
                Some(Hit::Pin)
            );
        }
        m.toggle_details();
        assert_eq!(hit(&m, SIZE.0, SIZE.1, (42., 169.)), None);
        assert_eq!(hit(&m, SIZE.0, SIZE.1, (350., 210.)), Some(Hit::Back));
    }
}
