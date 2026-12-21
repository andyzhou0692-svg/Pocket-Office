//! The standing team and live delegations are different relationships.
pub(super) mod canvas;

use super::illustrated_cast::{self as cast, Look};
use super::org_data::{LiveRow, Owner, Person, Profile};
use crate::aa_text;
use canvas::*;
use crossterm::event::KeyCode;
use image::RgbImage;
use pixtuoid_core::AgentId;
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

const BODY_TOP: i32 = 64;
const FOOT: i32 = 35;
const PAD: i32 = 20;
const MAX_WIDTH: i32 = 1060;
const PEER_WIDTH: i32 = 184;
const SUMMARY_BREAK: i32 = 560;
const PEERS_PER_BRANCH: usize = 5;
const PORTRAIT_CARD: i32 = 186;
const CARD_H: i32 = 118;
const ROW: i32 = 30;
const GAP: i32 = 12;
const BODY_FONT: f32 = 17.;
const SMALL: f32 = 14.;
const NAME: f32 = 23.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Back,
    Member(usize),
    Up,
    Down,
    Pick,
    Link(AgentId, SystemTime),
}

#[derive(Default)]
pub(super) struct Chart {
    pub(super) unavailable: bool,
    pub(super) tracking_incomplete: bool,
    pub(super) saving: Option<Owner>,
    detail: Option<usize>,
    focus: Option<usize>,
    offset: i32,
    limit: i32,
    scale: f64,
    hits: Vec<(Rect, Hit)>,
    reveal_focus: bool,
    picking: bool,
    candidates: Vec<(AgentId, SystemTime)>,
    chosen: Option<(AgentId, SystemTime)>,
    pending: Option<(Owner, AgentId, SystemTime)>,
    result: Option<bool>,
}

fn person(p: &Profile, i: usize) -> Option<&Person> {
    match i {
        0 => Some(&p.lead),
        1 => Some(&p.partner),
        n => p.specialists.get(n - 2),
    }
}
fn owner(i: usize) -> Owner {
    match i {
        0 => Owner::Lead,
        1 => Owner::Partner,
        n => Owner::Specialist(n - 2),
    }
}
fn index(o: Owner) -> Option<usize> {
    match o {
        Owner::Lead => Some(0),
        Owner::Partner => Some(1),
        Owner::Specialist(n) => Some(n + 2),
        Owner::Unbound => None,
    }
}

fn activity_summary(rows: &[LiveRow], complete: bool) -> String {
    const INCOMPLETE: &str = "Tracking incomplete";
    if rows.is_empty() {
        return if complete {
            "No live sessions"
        } else {
            INCOMPLETE
        }
        .to_owned();
    }
    let count = |s: &str| rows.iter().filter(|r| r.status == s).count();
    let unbound = rows
        .iter()
        .filter(|r| r.owner == Owner::Unbound && !r.spawned)
        .count();
    let mut text = ["Working", "Waiting", "Idle"]
        .iter()
        .filter_map(|s| {
            let n = count(s);
            (n > 0).then(|| format!("{n} {}", s.to_lowercase()))
        })
        .collect::<Vec<_>>()
        .join("  ·  ");
    if unbound > 0 {
        text.push_str(&format!("  ·  {unbound} unlinked"));
    }
    if !complete {
        text.insert_str(0, &format!("{INCOMPLETE}  ·  "));
    }
    text
}

impl Chart {
    pub(super) fn take_link(&mut self) -> Option<(Owner, AgentId, SystemTime)> {
        self.pending.take()
    }
    pub(super) fn link_result(&mut self, success: bool) {
        self.result = self
            .saving
            .take()
            .filter(|who| Some(*who) == self.detail.map(owner))
            .map(|_| success);
    }
    fn start_picker(&mut self) {
        self.picking = true;
        self.chosen = self.candidates.first().copied();
        self.offset = 0;
        self.hits.clear();
        self.result = None;
    }
    fn choose(&mut self, id: AgentId, stamp: SystemTime) {
        if let Some(i) = self.detail {
            self.pending = Some((owner(i), id, stamp));
            self.picking = false;
            self.hits.clear();
            self.offset = 0;
        }
    }
    fn select(&mut self, detail: Option<usize>) {
        self.detail = detail;
        self.offset = 0;
        self.limit = 0;
        self.hits.clear();
        self.picking = false;
        self.result = None;
    }
    fn back(&mut self) -> bool {
        if self.picking {
            self.picking = false;
            self.offset = 0;
            self.hits.clear();
            true
        } else if self.detail.is_some() {
            self.select(None);
            true
        } else {
            false
        }
    }
    pub(super) fn key(&mut self, key: KeyCode, profile: Option<&Profile>) -> bool {
        match key {
            KeyCode::Esc | KeyCode::Backspace => self.back(),
            KeyCode::Char('q' | 'g' | 'G') => false,
            KeyCode::Char('l' | 'L')
                if self.detail.is_some() && !self.picking && !self.candidates.is_empty() =>
            {
                self.start_picker();
                true
            }
            KeyCode::Enter if self.picking => {
                if let Some((id, stamp)) = self.chosen {
                    self.choose(id, stamp);
                }
                true
            }
            KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab if self.picking => {
                let n = self.candidates.len();
                if n > 0 {
                    let at = self.candidates.iter().position(|r| Some(*r) == self.chosen);
                    let previous = matches!(key, KeyCode::Up | KeyCode::BackTab);
                    let next = match at {
                        Some(i) if previous => (i + n - 1) % n,
                        Some(i) => (i + 1) % n,
                        None => 0,
                    };
                    self.chosen = Some(self.candidates[next]);
                    self.reveal_focus = true;
                }
                true
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.scroll(-1);
                true
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.scroll(1);
                true
            }
            KeyCode::PageDown => {
                self.scroll(6);
                true
            }
            KeyCode::PageUp => {
                self.scroll(-6);
                true
            }
            KeyCode::Home => {
                self.offset = 0;
                true
            }
            KeyCode::End => {
                self.offset = self.limit;
                true
            }
            KeyCode::Tab | KeyCode::Right | KeyCode::BackTab | KeyCode::Left
                if self.detail.is_none() =>
            {
                if let Some(profile) = profile {
                    let n = profile.specialists.len() + 2;
                    let backwards = matches!(key, KeyCode::BackTab | KeyCode::Left);
                    self.focus = Some(match self.focus {
                        Some(i) if backwards => (i + n - 1) % n,
                        Some(i) => (i + 1) % n,
                        None if backwards => n - 1,
                        None => 0,
                    });
                    // Reveal the focused card on the next layout, including cards below the viewport.
                    self.reveal_focus = true;
                }
                true
            }
            KeyCode::Enter if self.detail.is_none() => {
                if profile.is_some() {
                    let i = self.focus.unwrap_or(0);
                    self.focus = Some(i);
                    self.select(Some(i));
                }
                true
            }
            _ => true,
        }
    }
    pub(super) fn click(&mut self, x: f64, y: f64, _profile: Option<&Profile>) -> bool {
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x / self.scale, y / self.scale))
            .map(|v| v.1);
        match hit {
            Some(Hit::Member(i)) => {
                self.focus = Some(i);
                self.select(Some(i));
                true
            }
            Some(Hit::Back) => self.back(),
            Some(Hit::Pick) => {
                self.start_picker();
                true
            }
            Some(Hit::Link(id, stamp)) => {
                self.choose(id, stamp);
                true
            }
            Some(Hit::Up) => {
                self.scroll(-4);
                true
            }
            Some(Hit::Down) => {
                self.scroll(4);
                true
            }
            None => true,
        }
    }
    pub(super) fn scroll(&mut self, rows: i32) {
        self.offset = self
            .offset
            .saturating_add(rows.saturating_mul(ROW))
            .clamp(0, self.limit);
    }
    pub(super) fn render(
        &mut self,
        profile: Option<&Profile>,
        rows: &[LiveRow],
        size: (u32, u32),
        scale: f64,
        look: impl Fn(AgentId) -> Option<Look>,
    ) -> RgbImage {
        let mut c = Canvas::new(size, scale);
        self.scale = c.scale;
        let margin = PAD.min(c.w / 12);
        let w = (c.w - 2 * margin).clamp(1, MAX_WIDTH);
        let x = (c.w - w) / 2;
        let body_end = (c.h - FOOT).max(BODY_TOP);
        let selected = self
            .detail
            .and_then(|i| profile.and_then(|p| person(p, i).map(|v| (i, v))));
        self.candidates = rows
            .iter()
            .filter(|r| r.linkable && self.saving.is_none() && !self.unavailable)
            .map(|r| (r.id, r.generation))
            .collect();
        if self.picking && !self.candidates.iter().any(|v| Some(*v) == self.chosen) {
            self.chosen = None;
        }
        // Only a focus jump, shrinking live tree, or resize can need a second layout.
        for _ in 0..2 {
            self.hits.clear();
            c.top = BODY_TOP;
            c.bottom = body_end;
            c.rect(Rect::new(0, c.top, c.w, body_end - c.top), BG);
            let start = BODY_TOP + PAD - self.offset;
            let mut y = start;
            if self.picking {
                y = self.picker(
                    &mut c,
                    Rect::new(x, y, w, 0),
                    rows,
                    selected.map(|v| v.1),
                    &look,
                );
            } else if let Some((i, p)) = selected {
                y = self.detail_view(&mut c, Rect::new(x, y, w, 0), p, i, rows, &look);
            } else if let Some(profile) = profile {
                y = self.overview(&mut c, Rect::new(x, y, w, 0), profile, rows, &look);
            } else {
                c.text(
                    x,
                    y,
                    if self.unavailable {
                        "Team record unavailable"
                    } else {
                        "No team profile"
                    },
                    NAME,
                    TEXT,
                );
                y += 34;
                let help = if self.unavailable {
                    "Check the vault connection and team record. Retrying automatically."
                } else {
                    "Place org-chart.toml beside your Pocket Office config to add a standing team. Live sessions are listed below."
                };
                y = paragraph(&mut c, x, y, w, help, MUTED);
            }
            if !self.picking {
                y = draw_live(
                    &mut c,
                    Rect::new(x, y + PAD, w, 0),
                    rows,
                    profile,
                    selected.map(|v| owner(v.0)),
                    self.tracking_incomplete,
                    &look,
                );
            }
            self.limit = (self.offset + y + PAD - body_end).max(0);
            let mut next = self.offset.min(self.limit);
            if self.reveal_focus {
                self.reveal_focus = false;
                if let Some((r, _)) = self.hits.iter().find(|(_, hit)| match hit {
                    Hit::Member(i) => !self.picking && Some(*i) == self.focus,
                    Hit::Link(id, stamp) => self.picking && Some((*id, *stamp)) == self.chosen,
                    _ => false,
                }) {
                    if r.y < BODY_TOP {
                        next = (next + r.y - BODY_TOP - PAD).max(0);
                    } else if r.y + r.h > body_end {
                        next = (next + r.y + r.h - body_end + PAD).min(self.limit);
                    }
                }
            }
            if self.offset == next {
                break;
            }
            self.offset = next;
        }
        self.hits.retain_mut(|(r, _)| {
            if let Some(clip) = r.clipped(BODY_TOP, body_end) {
                *r = clip;
                true
            } else {
                false
            }
        });
        c.top = 0;
        c.bottom = c.h;
        c.rect(Rect::new(0, 0, c.w, BODY_TOP), BG);
        c.line((0, BODY_TOP - 1), (c.w, BODY_TOP - 1), false, FRAME);
        let heading = if self.unavailable {
            if profile.is_some() {
                "TEAM OFFLINE  /  LAST GOOD VIEW"
            } else {
                "TEAM RECORD UNAVAILABLE"
            }
        } else {
            "POCKET OFFICE  /  TEAM"
        };
        c.label(x, 8, heading, SMALL, AQUA, w - 102);
        c.label(
            x,
            26,
            if self.picking {
                "Link a session"
            } else if selected.is_some() {
                "Member profile"
            } else {
                "Org chart"
            },
            28.,
            TEXT,
            w - 100,
        );
        if !self.picking && selected.is_none() && w >= SUMMARY_BREAK {
            let text = activity_summary(rows, !self.tracking_incomplete);
            let color = if rows.iter().any(|r| r.status == "Waiting") {
                GOLD
            } else {
                AQUA
            };
            let room = w - 280;
            let left = x + w - 125 - room.min(aa_text::text_width(&text, SMALL));
            c.label(left, 33, &text, SMALL, color, room);
        }
        let back = Rect::new(x + w - 100, 17, 100, 32);
        c.panel(back, FRAME);
        let title = if selected.is_some() {
            "‹ Back"
        } else {
            "Close chart"
        };
        c.text(
            back.x + (back.w - aa_text::text_width(title, SMALL)) / 2,
            back.y + 8,
            title,
            SMALL,
            TEXT,
        );
        self.hits.push((back, Hit::Back));
        let foot = c.h - FOOT;
        c.rect(Rect::new(0, foot, c.w, FOOT), BG);
        c.line((0, foot), (c.w, foot), false, FRAME);
        c.label(
            x,
            foot + 9,
            if self.picking {
                "↑↓ select · Enter link · Esc back"
            } else if selected.is_some() {
                "Scroll for details  ·  Esc back"
            } else {
                if w < SUMMARY_BREAK {
                    "Tab / Enter  ·  Esc close"
                } else {
                    "Select a portrait  ·  Tab / Enter  ·  Esc close"
                }
            },
            SMALL,
            MUTED,
            w - 86,
        );
        for (at, title, hit, enabled) in [
            (x + w - 73, "↑", Hit::Up, self.offset > 0),
            (x + w - 34, "↓", Hit::Down, self.offset < self.limit),
        ] {
            let r = Rect::new(at, foot + 4, 34, 27);
            c.panel(r, if enabled { MUTED } else { FRAME });
            c.text(
                at + 11,
                foot + 8,
                title,
                BODY_FONT,
                if enabled { TEXT } else { MUTED },
            );
            if enabled {
                self.hits.push((r, hit));
            }
        }
        c.image
    }
    fn overview(
        &mut self,
        c: &mut Canvas,
        area: Rect,
        p: &Profile,
        rows: &[LiveRow],
        look: &impl Fn(AgentId) -> Option<Look>,
    ) -> i32 {
        let Rect { x, y, w, .. } = area;
        const PARTNER_JOIN: i32 = 126;
        const BRANCH: i32 = 50;
        const COORDINATION_OFFSET: i32 = 10;
        let small = w < SUMMARY_BREAK;
        if small {
            let summary = activity_summary(rows, !self.tracking_incomplete);
            c.label(
                x,
                y,
                &summary,
                if aa_text::text_width(&summary, SMALL) > w {
                    12.
                } else {
                    SMALL
                },
                AQUA,
                w,
            );
        } else {
            c.text(x, y, "01   TEAM STRUCTURE", SMALL, GOLD);
        }
        let top = y + 28;
        let join = if small {
            (w / 10).clamp(2, 36)
        } else {
            PARTNER_JOIN
        };
        let tw = ((w - join) / 2).clamp(1, 330);
        let x1 = x + (w - 2 * tw - join) / 2;
        let x2 = x1 + tw + join;
        let height = if tw < 255 { PORTRAIT_CARD } else { CARD_H };
        let mid = top + height / 2;
        c.line((x1 + tw, mid), (x2, mid), false, GOLD);
        if !small {
            let label = "Partners";
            c.text(
                x1 + tw + (join - aa_text::text_width(label, SMALL)) / 2,
                mid - 22,
                label,
                SMALL,
                GOLD,
            );
        }
        self.card(c, Rect::new(x1, top, tw, height), p, 0, rows, look);
        self.card(c, Rect::new(x2, top, tw, height), p, 1, rows, look);
        if p.specialists.is_empty() {
            return top + height + GAP;
        }
        // Keep peers on one connected level whenever the available width allows it.
        let cap = (((w + GAP) / (PEER_WIDTH + GAP)) as usize).clamp(2, PEERS_PER_BRANCH);
        // Balance a short final branch instead of singling out the last member.
        let branches = p.specialists.len().div_ceil(cap);
        let columns = p.specialists.len().div_ceil(branches);
        let multi = p.specialists.len() > columns;
        let gutter = if multi { GAP } else { 0 };
        let sw = ((w - 2 * gutter + GAP) / columns as i32 - GAP).clamp(1, 260);
        let branch = if small { 36 } else { BRANCH };
        let stem_lead = x1 + tw / 2;
        let stem_partner = x2 + tw / 2;
        let mut bottom = top + height;
        let mut solid = bottom + branch / 3;
        let mut dotted = bottom + 2 * branch / 3;
        c.line((stem_lead, bottom), (stem_lead, solid), false, GOLD);
        c.line((stem_partner, bottom), (stem_partner, dotted), true, AQUA);
        // Route the shared trunks outside the cards. A lower row never reports
        // to a peer on the row above it.
        let right = x + w - 2;
        for (row, group) in p.specialists.chunks(columns).enumerate() {
            let count = group.len() as i32;
            let left = x + (w - count * sw - (count - 1) * GAP) / 2;
            let first = left + sw / 2;
            let last = first + (count - 1) * (sw + GAP);
            if row > 0 {
                let next = bottom + branch / 3;
                c.line((x, solid), (x, next), false, GOLD);
                solid = next;
                let next = bottom + 2 * branch / 3;
                c.line((right, dotted), (right, next), true, AQUA);
                dotted = next;
            }
            let from = if multi { x } else { first.min(stem_lead) };
            let to = if multi {
                right
            } else {
                (last + COORDINATION_OFFSET).max(stem_partner)
            };
            c.line((from, solid), (last.max(stem_lead), solid), false, GOLD);
            c.line(
                ((first + COORDINATION_OFFSET).min(stem_partner), dotted),
                (to, dotted),
                true,
                AQUA,
            );
            let spec_y = bottom + branch;
            for i in 0..count {
                let cx = first + i * (sw + GAP);
                let coord = cx + COORDINATION_OFFSET;
                c.line((cx, solid), (cx, spec_y), false, GOLD);
                c.line((coord, dotted), (coord, spec_y), true, AQUA);
                self.card(
                    c,
                    Rect::new(cx - sw / 2, spec_y, sw, PORTRAIT_CARD),
                    p,
                    row * columns + i as usize + 2,
                    rows,
                    look,
                );
            }
            bottom = spec_y + PORTRAIT_CARD;
        }
        let legend = bottom + GAP;
        c.line((x, legend + 9), (x + 28, legend + 9), false, GOLD);
        c.text(x + 36, legend, "Reports to", SMALL, MUTED);
        c.line((x + 148, legend + 9), (x + 176, legend + 9), true, AQUA);
        c.label(x + 184, legend, "Coordinates", SMALL, MUTED, w - 184);
        legend + 28
    }
    fn card(
        &mut self,
        c: &mut Canvas,
        r: Rect,
        p: &Profile,
        i: usize,
        rows: &[LiveRow],
        look: &impl Fn(AgentId) -> Option<Look>,
    ) {
        let Some(member) = person(p, i) else { return };
        self.hits.push((r, Hit::Member(i)));
        if r.clipped(c.top, c.bottom).is_none() {
            return;
        }
        let own = owner(i);
        let pic = portrait(member, i, rows, look);
        let members = rows.iter().filter(|v| v.owner == own);
        let status = members.clone().map(|r| r.status).max_by_key(|s| match *s {
            "Waiting" => 2,
            "Working" => 1,
            _ => 0,
        });
        let helpers = members.filter(|r| r.spawned).count();
        let color = match status {
            Some("Working") => AQUA,
            Some("Waiting") => GOLD,
            _ => MUTED,
        };
        let edge = if self.focus == Some(i) {
            GOLD
        } else if matches!(status, Some("Working" | "Waiting")) {
            color
        } else {
            FRAME
        };
        c.panel(r, edge);
        if r.w < 24 {
            return;
        }
        let centered = r.h == PORTRAIT_CARD;
        let side = if centered { 70.min(r.w - 16) } else { r.h - 32 };
        let left = if centered {
            r.x + (r.w - side) / 2
        } else {
            r.x + 14
        };
        c.portrait(Rect::new(left, r.y + 12, side, side), pic, &member.name);
        let tx = if centered { r.x + 7 } else { left + side + GAP };
        let max = r.x + r.w - tx - 7;
        let line = |c: &mut Canvas, y, text: &str, font, color| {
            let offset = if centered {
                ((max - aa_text::text_width(text, font)) / 2).max(0)
            } else {
                0
            };
            c.label(tx + offset, y, text, font, color, max - offset);
        };
        let name_y = r.y + if centered { 85 } else { 12 };
        line(
            c,
            name_y,
            &member.name,
            if centered { 20. } else { NAME },
            TEXT,
        );
        let role_size = if centered { 13. } else { SMALL };
        for (j, text) in wrap(&member.role, max, role_size)
            .iter()
            .take(if centered { 3 } else { 2 })
            .enumerate()
        {
            line(
                c,
                name_y + if centered { 25 } else { 30 } + j as i32 * 15,
                text,
                role_size,
                MUTED,
            );
        }
        let sy = r.y + r.h - 25;
        let state = status.unwrap_or(
            if !member.sessions.is_empty() || member.office_alias.is_some() {
                if self.tracking_incomplete {
                    "Status unknown"
                } else {
                    "No live session"
                }
            } else if i == 0 {
                "Team lead"
            } else {
                "Not linked"
            },
        );
        if helpers == 0 {
            line(c, sy, state, SMALL, color);
        } else {
            let count = format!("{helpers}");
            let width = aa_text::text_width(state, SMALL) + aa_text::text_width(&count, SMALL) + 34;
            let left = tx
                + if centered {
                    ((max - width) / 2).max(0)
                } else {
                    0
                };
            c.label(left, sy, state, SMALL, color, max);
            if width <= max {
                let bx = left + aa_text::text_width(state, SMALL) + 10;
                c.bot(bx, sy);
                c.text(bx + 22, sy, &count, SMALL, AQUA);
            }
        }
        c.text(r.x + r.w - 15, r.y + 7, "›", SMALL, edge);
    }
    fn picker(
        &mut self,
        c: &mut Canvas,
        area: Rect,
        rows: &[LiveRow],
        p: Option<&Person>,
        look: &impl Fn(AgentId) -> Option<Look>,
    ) -> i32 {
        let Rect { x, mut y, w, .. } = area;
        if let Some(p) = p {
            c.label(
                x,
                y,
                &format!("Link a live session to {}", p.name),
                NAME,
                TEXT,
                w,
            );
            y += 32;
            y = paragraph(
                c,
                x,
                y,
                w,
                "Choose its office session. Helpers it spawns will appear under this member.",
                MUTED,
            ) + GAP;
        }
        if self.candidates.is_empty() {
            return paragraph(
                c,
                x,
                y,
                w,
                "No verified, unassigned root sessions available.",
                MUTED,
            );
        }
        let tags = picker_tags(rows);
        for r in rows.iter().filter(|r| r.linkable) {
            let bounds = Rect::new(x, y, w, 36);
            let selected = self.chosen == Some((r.id, r.generation));
            c.panel(bounds, if selected { GOLD } else { FRAME });
            c.portrait(Rect::new(x + 7, y + 3, 30, 30), look(r.id), &r.label);
            let label = tagged_label(r, &tags);
            c.label(x + 46, y + 9, &label, BODY_FONT, TEXT, w - 152);
            c.text(x + w - 98, y + 10, r.status, SMALL, AQUA);
            c.text(x + w - 20, y + 7, "›", BODY_FONT, GOLD);
            self.hits.push((bounds, Hit::Link(r.id, r.generation)));
            y += 42;
        }
        y
    }
    fn detail_view(
        &mut self,
        c: &mut Canvas,
        area: Rect,
        p: &Person,
        i: usize,
        rows: &[LiveRow],
        look: &impl Fn(AgentId) -> Option<Look>,
    ) -> i32 {
        let Rect { x, mut y, w, .. } = area;
        c.text(x, y, "01   STANDING TEAM   /   PROFILE", SMALL, GOLD);
        y += 26;
        let pic = portrait(p, i, rows, look);
        let portrait_size = 76;
        c.portrait(Rect::new(x, y, portrait_size, portrait_size), pic, &p.name);
        let tx = x + portrait_size + GAP;
        c.label(tx, y, &p.name, 27., TEXT, w - portrait_size - GAP);
        let mut role_end = paragraph(c, tx, y + 32, w - portrait_size - GAP, &p.role, MUTED);
        if matches!(pic, Some(Look::Guest(_))) {
            c.label(
                tx,
                role_end,
                "Office wardrobe portrait",
                SMALL,
                AQUA,
                w - portrait_size - GAP,
            );
            role_end += 18;
        }
        y = (y + portrait_size).max(role_end) + GAP;
        let text_w = w.min(820);
        if !self.candidates.is_empty() {
            let r = Rect::new(x, y, 170, 32);
            c.panel(r, FRAME);
            c.text(x + 12, y + 8, "[L] Link a session", SMALL, AQUA);
            self.hits.push((r, Hit::Pick));
            y += 42;
        }
        if self.saving == Some(owner(i)) {
            y = paragraph(c, x, y, text_w, "Saving link…", MUTED) + GAP;
        } else if let Some(ok) = self.result {
            y = paragraph(
                c,
                x,
                y,
                text_w,
                if ok {
                    "Session linked."
                } else {
                    "Could not link. Check the local profile and choose a verified session."
                },
                if ok { AQUA } else { GOLD },
            ) + GAP;
        }
        if !p.scope.is_empty() {
            c.text(x, y, "SCOPE", SMALL, GOLD);
            y += 23;
            y = paragraph(c, x, y, text_w, &p.scope, TEXT) + GAP;
        }
        if !p.workflows.is_empty() {
            c.text(x, y, "WORKFLOWS", SMALL, GOLD);
            y += 23;
        }
        for line in &p.workflows {
            c.rect(Rect::new(x + 2, y + 7, 4, 4), GOLD);
            y = paragraph(c, x + 16, y, text_w - 16, line, TEXT) + 4;
        }
        y
    }
}

fn portrait(
    p: &Person,
    i: usize,
    rows: &[LiveRow],
    look: &impl Fn(AgentId) -> Option<Look>,
) -> Option<Look> {
    if i == 0 {
        return None;
    }
    // A manually mapped chat may have a different random stage resident.
    // Linking its activity should not replace the member's chosen portrait.
    if let Some(live) = rows
        .iter()
        .filter(|r| {
            r.owner == owner(i) && !r.spawned && (p.sessions.is_empty() || p.avatar.is_none())
        })
        .find_map(|r| look(r.id))
    {
        return Some(live);
    }
    let label = p.avatar.as_deref().unwrap_or(&p.name);
    if let Some(n) = label.strip_prefix("guest:") {
        return n
            .parse::<usize>()
            .ok()
            .filter(|&n| n < cast::GUEST_LOOKS)
            .map(Look::Guest);
    }
    Some(Look::from(label))
}
pub(super) fn wrap(s: &str, max: i32, font: f32) -> Vec<String> {
    let max = max.max(1);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        if !line.is_empty()
            && aa_text::text_width(&line, font)
                + aa_text::text_width(" ", font)
                + aa_text::text_width(word, font)
                > max
        {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ')
        }
        for ch in word.chars() {
            let mut buf = [0; 4];
            if !line.is_empty()
                && aa_text::text_width(&line, font)
                    + aa_text::text_width(ch.encode_utf8(&mut buf), font)
                    > max
            {
                lines.push(std::mem::take(&mut line));
            }
            line.push(ch);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
fn paragraph(c: &mut Canvas, x: i32, mut y: i32, w: i32, s: &str, color: Color) -> i32 {
    for line in wrap(s, w, BODY_FONT) {
        c.label(x, y, &line, BODY_FONT, color, w);
        y += 23;
    }
    y
}

fn picker_tags(rows: &[LiveRow]) -> BTreeMap<AgentId, String> {
    // AgentId is already a source-namespaced hash; don't send a raw session id
    // to the painter. Extend the short code when the first four digits collide.
    const SHORT: usize = 4;
    let mut groups = BTreeMap::<&str, Vec<AgentId>>::new();
    for r in rows.iter().filter(|r| r.linkable) {
        groups.entry(&r.label).or_default().push(r.id);
    }
    let mut tags = BTreeMap::new();
    for ids in groups.values().filter(|v| v.len() > 1) {
        let full: Vec<_> = ids.iter().map(|id| format!("{:016x}", id.raw())).collect();
        let len = full[0].len();
        let width = (SHORT..=len)
            .step_by(SHORT)
            .find(|n| {
                full.iter()
                    .map(|s| &s[len - n..])
                    .collect::<BTreeSet<_>>()
                    .len()
                    == ids.len()
            })
            .unwrap_or(len);
        tags.extend(
            ids.iter()
                .zip(full)
                .map(|(&id, tag)| (id, tag[len - width..].to_owned())),
        );
    }
    tags
}
fn tagged_label<'a>(r: &'a LiveRow, tags: &BTreeMap<AgentId, String>) -> std::borrow::Cow<'a, str> {
    tags.get(&r.id).map_or_else(
        || std::borrow::Cow::Borrowed(r.label.as_str()),
        |tag| format!("#{tag}  {}", r.label).into(),
    )
}

struct BranchNode {
    rect: Rect,
    parent: Option<usize>,
}

fn branch_nodes(rows: &[LiveRow], area: Rect) -> Vec<BranchNode> {
    const MIN_NODE: i32 = 160;
    const MAX_NODE: i32 = 258;
    const CONNECTOR: i32 = 32;
    const HEIGHT: i32 = 52;
    const INDENT: i32 = 18;
    let levels = rows
        .iter()
        .map(|r| r.depth)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let capacity = ((area.w + CONNECTOR) / (MIN_NODE + CONNECTOR)).max(1) as usize;
    let columns = levels.min(capacity) as i32;
    let width = ((area.w + CONNECTOR) / columns - CONNECTOR).clamp(1, MAX_NODE);
    let mut y = area.y;
    let mut result: Vec<BranchNode> = Vec::with_capacity(rows.len());
    let mut ancestors = Vec::new();
    for row in rows {
        ancestors.truncate(row.depth);
        let parent = ancestors.last().copied();
        let col = ancestors.len().min(columns as usize - 1);
        // Once the window runs out of columns, continue down the last column.
        let inset = ((ancestors.len() - col) as i32 * INDENT).min(width / 4);
        let x = area.x + col as i32 * (width + CONNECTOR) + inset;
        if let Some(last) = result.last() {
            if x < last.rect.x + last.rect.w {
                y += HEIGHT + GAP;
            }
        }
        ancestors.push(result.len());
        result.push(BranchNode {
            rect: Rect::new(x, y, width - inset, HEIGHT),
            parent,
        });
    }
    result
}

fn draw_live(
    c: &mut Canvas,
    area: Rect,
    rows: &[LiveRow],
    profile: Option<&Profile>,
    filter: Option<Owner>,
    tracking_incomplete: bool,
    look: &impl Fn(AgentId) -> Option<Look>,
) -> i32 {
    let Rect { x, mut y, w, .. } = area;
    c.line((x, y), (x + w, y), false, FRAME);
    y += 15;
    c.text(x, y, "02   LIVE DELEGATIONS", SMALL, AQUA);
    y += 26;
    let tags = picker_tags(rows);
    let selected;
    let visible = if let Some(o) = filter {
        selected = rows
            .iter()
            .filter(|r| r.owner == o)
            .cloned()
            .collect::<Vec<_>>();
        &selected[..]
    } else {
        rows
    };
    let nodes = branch_nodes(visible, Rect::new(x, y, w, 0));
    for node in &nodes {
        let Some(parent) = node.parent.map(|i| nodes[i].rect) else {
            continue;
        };
        let r = node.rect;
        let mid = r.y + r.h / 2;
        if r.x >= parent.x + parent.w {
            let junction = (r.x + parent.x + parent.w) / 2;
            let source = parent.y + parent.h / 2;
            c.line(
                (parent.x + parent.w, source),
                (junction, source),
                false,
                FRAME,
            );
            c.line((junction, source), (junction, mid), false, FRAME);
            c.line((junction, mid), (r.x, mid), false, FRAME);
        } else {
            let rail = parent.x + 6;
            c.line((rail, parent.y + parent.h), (rail, mid), false, FRAME);
            c.line((rail, mid), (r.x, mid), false, FRAME);
        }
    }
    for (node, r) in nodes.iter().zip(visible) {
        let rect = node.rect;
        y = rect.y + rect.h;
        if rect.clipped(c.top, c.bottom).is_none() {
            continue;
        }
        let color = match r.status {
            "Waiting" => GOLD,
            "Working" => AQUA,
            _ => MUTED,
        };
        c.panel(rect, FRAME);
        if rect.w < 44 {
            continue;
        }
        let bx = rect.x + 10;
        if r.spawned {
            c.bot(bx + 5, rect.y + 17);
        } else {
            let face = (|| {
                let member = index(r.owner)?;
                portrait(person(profile?, member)?, member, rows, look)
            })()
            .or_else(|| look(r.id));
            c.portrait(Rect::new(bx, rect.y + 10, 32, 32), face, &r.label);
        }
        let tx = bx + 42;
        let max = rect.w - 58;
        c.label(
            tx,
            rect.y + 6,
            &tagged_label(r, &tags),
            BODY_FONT,
            TEXT,
            max,
        );
        let status = if r.owner == Owner::Unbound && !r.spawned {
            format!("{} · Unlinked", r.status)
        } else {
            r.status.to_owned()
        };
        c.label(tx, rect.y + 27, &status, SMALL, color, max);
    }
    if nodes.is_empty() {
        let s = if tracking_incomplete {
            "Tracking incomplete. Check connected sources."
        } else if filter.is_some() {
            "No linked live sessions for this member."
        } else {
            "No live sessions to display."
        };
        y = paragraph(c, x, y, w, s, MUTED);
    }
    y
}

#[cfg(test)]
mod tests;
