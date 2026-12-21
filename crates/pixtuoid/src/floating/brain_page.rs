//! A read-only view of the guide. Navigation is local to the window.
use super::brain_data::{Guide, Section};
use super::org_chart::{canvas::*, wrap};
use crossterm::event::KeyCode;
use image::RgbImage;

const HEADER: i32 = 72;
const FOOT: i32 = 48;
const PAD: i32 = 18;
const BODY: f32 = 18.;
const SMALL: f32 = 14.;
const ROW: i32 = 24;
const PAGE_MAX: i32 = 1120;
const WIDE: i32 = 750;
const RAIL: i32 = 238;
const TEXT_MAX: i32 = 780;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Close,
    Contents,
    Previous,
    Next,
    Section(usize),
    Up,
    Down,
}

#[derive(Default)]
pub(super) struct Page {
    selected: usize,
    focus: usize,
    count: usize,
    contents: bool,
    offset: i32,
    limit: i32,
    body_height: i32,
    focus_scroll: bool,
    scale: f64,
    hits: Vec<(Rect, Hit)>,
}

impl Page {
    fn open_section(&mut self, i: usize) {
        self.selected = i.min(self.count.saturating_sub(1));
        self.focus = self.selected;
        self.contents = false;
        self.offset = 0;
        self.limit = 0;
        self.focus_scroll = false;
        self.hits.clear();
    }
    fn show_contents(&mut self) {
        self.focus = self.selected;
        self.contents = true;
        self.offset = 0;
        self.focus_scroll = true;
        self.hits.clear();
    }
    pub(super) fn scroll(&mut self, rows: i32) {
        self.offset = self
            .offset
            .saturating_add(rows.saturating_mul(ROW))
            .clamp(0, self.limit);
    }
    pub(super) fn key(&mut self, key: KeyCode) -> bool {
        let last = self.count.saturating_sub(1);
        match key {
            KeyCode::Char('q' | 'b' | 'B') => return false,
            KeyCode::Esc | KeyCode::Backspace if self.contents => self.open_section(self.selected),
            KeyCode::Esc | KeyCode::Backspace => return false,
            KeyCode::Tab | KeyCode::Char('c' | 'C') if self.count > 0 => {
                if self.contents {
                    self.open_section(self.selected)
                } else {
                    self.show_contents()
                }
            }
            KeyCode::Enter if self.contents => self.open_section(self.focus),
            KeyCode::Left => self.open_section(self.selected.saturating_sub(1)),
            KeyCode::Right => self.open_section(self.selected.saturating_add(1).min(last)),
            KeyCode::Up | KeyCode::Char('k') if self.contents => {
                self.focus = self.focus.saturating_sub(1);
                self.focus_scroll = true;
            }
            KeyCode::Down | KeyCode::Char('j') if self.contents => {
                self.focus = self.focus.saturating_add(1).min(last);
                self.focus_scroll = true;
            }
            KeyCode::Up | KeyCode::Char('k') => self.scroll(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(1),
            KeyCode::PageUp => self.offset = self.offset.saturating_sub(self.body_height).max(0),
            KeyCode::PageDown => {
                self.offset = self.offset.saturating_add(self.body_height).min(self.limit)
            }
            KeyCode::Home if self.contents => {
                self.focus = 0;
                self.focus_scroll = true;
            }
            KeyCode::End if self.contents => {
                self.focus = last;
                self.focus_scroll = true;
            }
            KeyCode::Home => self.offset = 0,
            KeyCode::End => self.offset = self.limit,
            _ => {}
        }
        true
    }
    pub(super) fn click(&mut self, x: f64, y: f64) -> bool {
        let h = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x / self.scale, y / self.scale))
            .map(|(_, h)| *h);
        match h {
            Some(Hit::Close) => return false,
            Some(Hit::Contents) => {
                if self.contents {
                    self.open_section(self.focus)
                } else {
                    self.show_contents()
                }
            }
            Some(Hit::Previous) => self.open_section(self.selected.saturating_sub(1)),
            Some(Hit::Next) => self.open_section(self.selected.saturating_add(1)),
            Some(Hit::Section(i)) => self.open_section(i),
            Some(Hit::Up) => self.scroll(-3),
            Some(Hit::Down) => self.scroll(3),
            None => {}
        }
        true
    }
    fn action(&mut self, c: &mut Canvas, r: Rect, h: Hit, label: &str, enabled: bool) {
        c.panel(r, if enabled { FRAME } else { SURFACE });
        let color = if enabled { TEXT } else { MUTED };
        let left = r.x + (r.w - crate::aa_text::text_width(label, SMALL)) / 2;
        c.text(left, r.y + (r.h - SMALL as i32) / 2, label, SMALL, color);
        if enabled {
            self.hits.push((r, h))
        }
    }
    pub(super) fn render(&mut self, guide: &Guide, size: (u32, u32), scale: f64) -> RgbImage {
        let mut c = Canvas::new(size, scale);
        self.scale = c.scale;
        self.hits.clear();
        self.count = guide.sections.len();
        let last = self.count.saturating_sub(1);
        if self.selected > last {
            self.open_section(last);
        }
        self.focus = self.focus.min(last);
        let w = (c.w - 2 * PAD).clamp(1, PAGE_MAX);
        let x = (c.w - w) / 2;
        let foot = (c.h - FOOT).max(HEADER);
        self.body_height = (foot - HEADER).max(1);
        c.text(x, 9, "POCKET OFFICE  /  FIELD GUIDE", SMALL, AQUA);
        c.label(x, 29, "Second Brain", 31., TEXT, w - 92);
        self.action(
            &mut c,
            Rect::new(x + w - 76, 20, 76, 32),
            Hit::Close,
            "Close",
            true,
        );
        c.line((0, HEADER - 1), (x + x + w, HEADER - 1), false, FRAME);
        c.top = HEADER;
        c.bottom = foot;
        if guide.sections.is_empty() {
            self.contents = false;
            self.offset = 0;
            self.limit = 0;
            c.label(x, HEADER + PAD, "Loading local guide…", 22., TEXT, w);
        } else if self.contents {
            self.contents_view(&mut c, guide, Rect::new(x, HEADER, w, self.body_height));
        } else {
            let rail = if w >= WIDE { RAIL } else { 0 };
            if rail > 0 {
                self.sidebar(&mut c, guide, x, foot);
            }
            let ax = x + rail;
            let aw = (w - rail).clamp(1, TEXT_MAX);
            self.article(&mut c, &guide.sections[self.selected], ax, aw);
        }
        c.top = 0;
        c.bottom = c.h;
        c.line((0, foot), (x + x + w, foot), false, FRAME);
        let y = foot + 7;
        let bw = if w >= WIDE {
            105
        } else {
            (w / 5).clamp(34, 70)
        };
        self.action(
            &mut c,
            Rect::new(x, y, bw, 32),
            Hit::Previous,
            "‹ Prev",
            !self.contents && self.selected > 0,
        );
        self.action(
            &mut c,
            Rect::new(x + bw + 5, y, bw, 32),
            Hit::Contents,
            if self.contents { "Read" } else { "Contents" },
            self.count > 0,
        );
        self.action(
            &mut c,
            Rect::new(x + 2 * (bw + 5), y, bw, 32),
            Hit::Next,
            "Next ›",
            !self.contents && self.selected < last,
        );
        let rhs = x + w;
        if w >= WIDE {
            c.label(
                x + 3 * (bw + 5) + 12,
                y + 7,
                "← → section  ·  ↑ ↓ scroll  ·  Esc back",
                SMALL,
                MUTED,
                w - 3 * (bw + 5) - 100,
            );
        }
        const ARROW: i32 = 32;
        self.action(
            &mut c,
            Rect::new(rhs - ARROW * 2 - 4, y, ARROW, 32),
            Hit::Up,
            "↑",
            self.offset > 0,
        );
        self.action(
            &mut c,
            Rect::new(rhs - ARROW, y, ARROW, 32),
            Hit::Down,
            "↓",
            self.offset < self.limit,
        );
        c.image
    }
    fn sidebar(&mut self, c: &mut Canvas, g: &Guide, x: i32, foot: i32) {
        c.text(x, HEADER + PAD, "IN THIS GUIDE", SMALL, GOLD);
        const ITEM: i32 = 41;
        let first_y = HEADER + PAD + 29;
        let capacity = ((foot - first_y) / ITEM).max(1) as usize;
        let start = self
            .selected
            .saturating_sub(capacity / 2)
            .min(g.sections.len().saturating_sub(capacity));
        for (index, sec) in g.sections.iter().enumerate().skip(start).take(capacity) {
            let r = Rect::new(
                x,
                first_y + (index - start) as i32 * ITEM,
                RAIL - PAD,
                ITEM - 4,
            );
            let active = index == self.selected;
            if active {
                c.panel(r, FRAME);
                c.rect(Rect::new(r.x, r.y, 3, r.h), AQUA);
            }
            c.text(
                x + 9,
                r.y + 10,
                &format!("{:02}", index + 1),
                SMALL,
                if active { AQUA } else { MUTED },
            );
            c.label(
                x + 38,
                r.y + 9,
                &sec.title,
                16.,
                if active { TEXT } else { MUTED },
                r.w - 44,
            );
            if let Some(hit) = r.clipped(c.top, c.bottom) {
                self.hits.push((hit, Hit::Section(index)))
            }
        }
        c.line(
            (x + RAIL - PAD / 2, HEADER + PAD),
            (x + RAIL - PAD / 2, foot - PAD),
            false,
            FRAME,
        );
    }
    fn contents_view(&mut self, c: &mut Canvas, g: &Guide, r: Rect) {
        const ITEM: i32 = 48;
        let start = PAD + 48;
        self.limit = (start + (g.sections.len() as i32).saturating_mul(ITEM) + PAD - r.h).max(0);
        self.offset = self.offset.min(self.limit);
        if self.focus_scroll {
            self.focus_scroll = false;
            let y = start + (self.focus as i32).saturating_mul(ITEM);
            if y < self.offset {
                self.offset = y.saturating_sub(PAD).max(0)
            } else if y + ITEM > self.offset + r.h {
                self.offset = (y + ITEM + PAD - r.h).min(self.limit);
            }
        }
        let top = r.y - self.offset;
        c.text(r.x, top + PAD, "Contents", 27., TEXT);
        let w = r.w.min(TEXT_MAX);
        for (i, sec) in g.sections.iter().enumerate() {
            let y = top + start + (i as i32).saturating_mul(ITEM);
            let tile = Rect::new(r.x, y, w, ITEM - 5);
            let Some(hit) = tile.clipped(c.top, c.bottom) else {
                continue;
            };
            let selected = i == self.focus;
            c.panel(tile, if selected { GOLD } else { FRAME });
            c.text(r.x + 12, y + 13, &format!("{:02}", i + 1), SMALL, AQUA);
            c.label(r.x + 48, y + 11, &sec.title, BODY, TEXT, w - 80);
            c.text(r.x + w - 22, y + 11, "›", BODY, GOLD);
            self.hits.push((hit, Hit::Section(i)));
        }
    }
    fn article(&mut self, c: &mut Canvas, section: &Section, x: i32, w: i32) {
        let margin = if w > TEXT_MAX / 2 { PAD } else { 0 };
        let x = x + margin;
        let w = (w - margin * 2).max(1);
        let mut lines = Vec::new();
        let mut y = PAD;
        lines.push((
            0,
            y,
            format!("SECTION {:02} / {:02}", self.selected + 1, self.count),
            SMALL,
            AQUA,
            false,
        ));
        y += 27;
        let heading = if w > 450 { 30. } else { 25. };
        for title in wrap(&section.title, w, heading) {
            lines.push((0, y, title, heading, TEXT, false));
            y += heading.ceil() as i32 + 3;
        }
        y += 16;
        for raw in &section.lines {
            if raw.trim().is_empty() {
                y += 8;
                continue;
            }
            let stripped = raw.trim();
            let heading = stripped
                .strip_prefix("### ")
                .or_else(|| stripped.strip_prefix("## "))
                .or_else(|| stripped.strip_prefix("# "));
            let bullet = stripped
                .strip_prefix("- ")
                .or_else(|| stripped.strip_prefix("* "))
                .or_else(|| stripped.strip_prefix("• "));
            let (text, font, color, indent) = if let Some(sub) = heading {
                y += GAP;
                (sub, 20., GOLD, 0)
            } else if let Some(text) = bullet {
                (text, BODY, TEXT, 18)
            } else {
                (stripped, BODY, TEXT, 0)
            };
            for (i, line) in wrap(text, (w - indent).max(1), font)
                .into_iter()
                .enumerate()
            {
                lines.push((indent, y, line, font, color, bullet.is_some() && i == 0));
                y += ROW;
            }
            y += if bullet.is_some() { 6 } else { 10 };
        }
        self.limit = (y + PAD - self.body_height).max(0);
        self.offset = self.offset.min(self.limit);
        for (indent, y, line, font, color, bullet) in lines {
            let sy = HEADER + y - self.offset;
            if sy + ROW < c.top || sy >= c.bottom {
                continue;
            }
            if bullet {
                c.rect(Rect::new(x + 2, sy + 8, 5, 5), GOLD);
            }
            c.text(x + indent, sy, &line, font, color);
        }
    }
}
const GAP: i32 = 12;

#[cfg(test)]
mod tests {
    use super::super::brain_data::Section;
    use super::*;

    fn fixture() -> Guide {
        Guide{sections:vec![
            Section{title:"How it works".into(),lines:vec!["The guide is built from your selected local sources.".into(),"- Review the current material.".into(),"- Keep source and summary separate.".into()]},
            Section{title:"Notes and reviews".into(),lines:(0..40).map(|i|format!("Local paragraph {i}: review the references before recording a change.")).collect()},
            Section{title:"Review cycle".into(),lines:vec!["This page links back to the reading sequence.".into()]},
        ]}
    }
    #[test]
    fn read_opens_the_keyboard_highlight_in_contents() {
        let guide = fixture();
        let mut page = Page::default();
        let size = (680, 480);
        page.render(&guide, size, 1.);
        page.key(KeyCode::Tab);
        page.key(KeyCode::Down);
        page.render(&guide, size, 1.);
        assert_eq!(page.focus, 1);
        let (r, _) = *page.hits.iter().find(|(_, h)| *h == Hit::Contents).unwrap();
        assert!(page.click(f64::from(r.x + r.w / 2), f64::from(r.y + r.h / 2)));
        assert!(!page.contents);
        assert_eq!(page.selected, 1);
    }

    #[test]
    fn compact_reader_scrolls_and_sections_are_reachable_by_pointer_and_keyboard() {
        let data = fixture();
        let mut page = Page::default();
        let size = (684, 490);
        page.render(&data, size, 2.);
        assert!(page.key(KeyCode::Right));
        assert_eq!(page.selected, 1);
        page.render(&data, size, 2.);
        page.scroll(i32::MAX);
        assert!(page.offset > 0);
        assert!(page.key(KeyCode::Right));
        assert_eq!(page.offset, 0);
        page.render(&data, size, 2.);
        let (r, _) = *page.hits.iter().find(|(_, h)| *h == Hit::Contents).unwrap();
        assert!(page.click(f64::from(r.x + r.w / 2) * 2., f64::from(r.y + r.h / 2) * 2.));
        page.render(&data, size, 2.);
        assert!(page.contents);
        assert!(page.key(KeyCode::Esc));
        assert!(!page.contents);
        assert!(!page.key(KeyCode::Esc));
    }
    #[test]
    fn changing_sources_never_leaves_reader_on_a_vanished_section_or_stale_scroll() {
        let mut page = Page::default();
        let mut data = fixture();
        page.render(&data, (700, 390), 1.);
        page.key(KeyCode::Right);
        page.render(&data, (700, 390), 1.);
        page.scroll(i32::MAX);
        data.sections.truncate(1);
        page.render(&data, (700, 390), 1.);
        assert_eq!(page.selected, 0);
        assert_eq!(page.offset, 0);
        data.sections.clear();
        page.render(&data, (390, 280), 1.);
        assert!(!page.key(KeyCode::Esc));
    }

    #[test]
    fn desktop_section_links_select_the_document_and_close_without_running_its_content() {
        let guide = fixture();
        let mut page = Page::default();
        let first = page.render(&guide, (1040, 650), 1.);
        let (r, _) = *page
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::Section(2))
            .unwrap();
        assert!(page.click(f64::from(r.x + r.w / 2), f64::from(r.y + r.h / 2)));
        assert_eq!(page.selected, 2);
        let next = page.render(&guide, (1040, 650), 1.);
        assert_ne!(next, first);
        let (r, _) = *page.hits.iter().find(|(_, h)| *h == Hit::Close).unwrap();
        assert!(!page.click(f64::from(r.x + 3), f64::from(r.y + 3)));
        if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
            first
                .save(std::path::Path::new(&dir).join("brain-guide-desktop.png"))
                .unwrap();
            page.open_section(1);
            page.render(&guide, (390, 460), 1.)
                .save(std::path::Path::new(&dir).join("brain-guide-compact.png"))
                .unwrap();
            page.key(KeyCode::Tab);
            page.render(&guide, (390, 460), 1.)
                .save(std::path::Path::new(&dir).join("brain-guide-contents.png"))
                .unwrap();
        }
    }
}
