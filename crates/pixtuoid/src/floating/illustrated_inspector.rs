//! Read-only panels in the desktop window; leaving a panel preserves the office and its sources.
use crate::aa_text;
use crate::inspection::dashboard::{self, DashboardUi, RowState};
use crate::inspection::monitor::{Monitor, StartTab};
use crossterm::event::KeyCode;
use image::{Rgb, RgbImage};
use pixtuoid_core::state::SceneState;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use std::sync::{Arc, Weak};
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum View {
    #[default]
    Office,
    Agents,
    Monitor,
}

pub(super) struct Inspector {
    view: View,
    tree: DashboardUi,
    monitor: Monitor,
    cached: Option<PanelFrame>,
}

struct PanelFrame {
    view: View,
    scale: f64,
    // Identity only: the cache must not keep a reducer snapshot or chat record alive.
    scene: Weak<SceneState>,
    // The reducer publishes even on an idle sweep. Compare just the visible
    // agent cells in that case; never keep a second buffer of chat text.
    agent_cells: Option<Buffer>,
    image: RgbImage,
}

impl Default for Inspector {
    fn default() -> Self {
        Self {
            view: View::Office,
            tree: DashboardUi::default(),
            monitor: Monitor::new(StartTab::Chats),
            cached: None,
        }
    }
}

pub(super) fn input(key: &Key) -> Option<KeyCode> {
    Some(match key {
        Key::Named(NamedKey::ArrowUp) => KeyCode::Up,
        Key::Named(NamedKey::ArrowDown) => KeyCode::Down,
        Key::Named(NamedKey::ArrowLeft) => KeyCode::Left,
        Key::Named(NamedKey::ArrowRight) => KeyCode::Right,
        Key::Named(NamedKey::Home) => KeyCode::Home,
        Key::Named(NamedKey::End) => KeyCode::End,
        Key::Named(NamedKey::PageUp) => KeyCode::PageUp,
        Key::Named(NamedKey::PageDown) => KeyCode::PageDown,
        Key::Named(NamedKey::Escape) => KeyCode::Esc,
        Key::Named(NamedKey::Tab) => KeyCode::Tab,
        Key::Named(NamedKey::Enter) => KeyCode::Enter,
        Key::Named(NamedKey::Backspace) => KeyCode::Backspace,
        Key::Named(NamedKey::Space) => KeyCode::Char(' '),
        Key::Character(s) if s.chars().count() == 1 => KeyCode::Char(s.chars().next()?),
        _ => return None,
    })
}

impl Inspector {
    pub(super) fn title(&self) -> Option<&'static str> {
        match self.view {
            View::Office => None,
            View::Agents => Some("Agents"),
            View::Monitor => Some(self.monitor.tab_label()),
        }
    }

    pub(super) fn key(&mut self, key: &Key, scene: &SceneState) -> bool {
        // Closing a panel, changing the selection, or editing a search must
        // release its previous pixels even if no later redraw is delivered.
        self.cached = None;
        let Some(key) = input(key) else {
            return self.view != View::Office;
        };
        match self.view {
            View::Office => match key {
                KeyCode::Tab => self.view = View::Agents,
                KeyCode::Char('s') => {
                    self.monitor.reset(StartTab::Skills);
                    self.view = View::Monitor;
                }
                KeyCode::Char('S') => self.view = View::Monitor,
                _ => return false,
            },
            View::Monitor => {
                if !self.monitor.input(key) {
                    self.monitor.reset(StartTab::Chats);
                    self.view = View::Office;
                }
            }
            View::Agents => match key {
                KeyCode::Esc | KeyCode::Tab | KeyCode::Char('q') => self.view = View::Office,
                KeyCode::Char('s') => {
                    self.monitor.reset(StartTab::Skills);
                    self.view = View::Monitor;
                }
                KeyCode::Char('S') => self.view = View::Monitor,
                _ => {
                    let rows = dashboard::build_dashboard_rows(scene, &self.tree.folds);
                    let selected = dashboard::reanchor_selection(&rows, self.tree.selected);
                    let row = rows.iter().find(|r| Some(r.agent_id) == selected);
                    self.tree.selected = match (key, row) {
                        (KeyCode::Up | KeyCode::Char('k'), _) => {
                            dashboard::move_selection(&rows, selected, -1)
                        }
                        (KeyCode::Down | KeyCode::Char('j'), _) => {
                            dashboard::move_selection(&rows, selected, 1)
                        }
                        (KeyCode::Left | KeyCode::Char('h'), Some(r)) => {
                            let root = r.parent_id.unwrap_or(r.agent_id);
                            self.tree.folds.fold_all([root]);
                            Some(root)
                        }
                        (KeyCode::Right | KeyCode::Char('l'), Some(r)) if r.parent_id.is_none() => {
                            self.tree.folds.unfold_all([r.agent_id]);
                            selected
                        }
                        _ => selected,
                    };
                }
            },
        }
        true
    }

    pub(super) fn render(
        &mut self,
        scene: &Arc<SceneState>,
        size: (u32, u32),
        scale: f64,
    ) -> &RgbImage {
        let changed = self.view == View::Monitor && self.monitor.tick();
        let cached = self.cached.take().filter(|frame| {
            frame.view == self.view && frame.image.dimensions() == size && frame.scale == scale
        });
        let agents = self.view == View::Agents;
        let frame = match cached {
            Some(frame) if !changed && (!agents || frame.scene.as_ptr() == Arc::as_ptr(scene)) => {
                frame
            }
            cached => {
                let (term, cell, px) = self.text_grid(scene, size, scale);
                let cells = term.backend().buffer();
                let mut frame = cached
                    .filter(|f| agents && f.agent_cells.as_ref() == Some(cells))
                    .unwrap_or_else(|| PanelFrame {
                        view: self.view,
                        scale,
                        scene: Weak::new(),
                        agent_cells: agents.then(|| cells.clone()),
                        image: rasterize(cells, size, cell, px),
                    });
                if agents {
                    frame.scene = Arc::downgrade(scene);
                }
                frame
            }
        };
        &self.cached.insert(frame).image
    }

    fn text_grid(
        &mut self,
        scene: &SceneState,
        (w, h): (u32, u32),
        scale: f64,
    ) -> (Terminal<TestBackend>, (u32, u32), f32) {
        // Size text in logical window pixels, like a terminal font. Compact
        // windows reflow the actual widget rather than downsampling tiny text.
        const FONT_LOGICAL: f32 = 18.;
        let px = FONT_LOGICAL * scale as f32;
        let cw = aa_text::text_width("M", px).max(1) as u32;
        let ch = aa_text::line_height(px).max(1) as u32;
        let (cols, rows) = (
            u16::try_from(w / cw).unwrap_or(u16::MAX).max(1),
            u16::try_from(h / ch).unwrap_or(u16::MAX).max(1),
        );
        let mut term =
            Terminal::new(TestBackend::new(cols, rows)).unwrap_or_else(|never| match never {});
        term.draw(|f| match self.view {
            View::Agents => self.draw_tree(f, scene),
            View::Monitor => self.monitor.draw(f),
            View::Office => {}
        })
        .unwrap_or_else(|never| match never {});
        (term, (cw, ch), px)
    }

    fn draw_tree(&mut self, f: &mut Frame<'_>, scene: &SceneState) {
        let rows = dashboard::build_dashboard_rows(scene, &self.tree.folds);
        self.tree.selected = dashboard::reanchor_selection(&rows, self.tree.selected);
        let areas = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .split(f.area());
        f.render_widget(
            Paragraph::new("  POCKET OFFICE   /   Live agent tree")
                .style(Style::default().fg(Color::LightCyan)),
            areas[0],
        );
        let block = Block::default().borders(Borders::ALL).title(" Agents ");
        if rows.is_empty() {
            f.render_widget(Paragraph::new("No active agents").block(block), areas[1]);
        } else {
            let selected = rows
                .iter()
                .position(|r| Some(r.agent_id) == self.tree.selected);
            let items = rows.iter().map(|row| {
                let badge = if row.depth > 0 {
                    "└ "
                } else if row.child_count == 0 {
                    "  "
                } else if row.collapsed {
                    "▸ "
                } else {
                    "▾ "
                };
                let status = match &row.state {
                    RowState::Active(Some(detail)) => format!("working: {detail}"),
                    RowState::Active(None) => "working".into(),
                    RowState::Waiting(reason) => format!("waiting: {reason}"),
                    RowState::Idle => "idle".into(),
                };
                ListItem::new(vec![
                    Line::from(format!(
                        "{}{}{}",
                        "  ".repeat(row.depth.into()),
                        badge,
                        row.label
                    )),
                    Line::styled(
                        format!("    {}  ·  {status}", row.source),
                        Style::default().fg(Color::Gray),
                    ),
                ])
            });
            let mut state = ListState::default()
                .with_selected(selected)
                .with_offset(self.tree.scroll);
            f.render_stateful_widget(
                List::new(items)
                    .block(block)
                    .highlight_symbol("› ")
                    .highlight_style(Style::default().bg(Color::DarkGray).fg(Color::White)),
                areas[1],
                &mut state,
            );
            self.tree.scroll = state.offset();
        }
        f.render_widget(
            Paragraph::new("  ↑↓ agent · ←→ fold · Shift+S chats · Tab or Esc office")
                .style(Style::default().fg(Color::LightCyan))
                .wrap(Wrap { trim: false }),
            areas[2],
        );
    }
}

fn rgb(color: Color, default: [u8; 3]) -> [u8; 3] {
    match color {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::LightCyan => [137, 217, 220],
        Color::LightYellow => [239, 211, 151],
        Color::White => [253, 250, 239],
        Color::Gray => [176, 189, 195],
        Color::DarkGray => [51, 75, 85],
        _ => default,
    }
}

fn rasterize(cells: &Buffer, (w, h): (u32, u32), (cw, ch): (u32, u32), px: f32) -> RgbImage {
    const PAPER: [u8; 3] = [232, 231, 219];
    const INK: [u8; 3] = [22, 35, 43];
    let mut img = RgbImage::from_pixel(w, h, Rgb(INK));
    for y in 0..cells.area.height {
        for x in 0..cells.area.width {
            let cell = &cells[(x, y)];
            let (x, y) = (u32::from(x) * cw, u32::from(y) * ch);
            if cell.bg != Color::Reset {
                let color = Rgb(rgb(cell.bg, INK));
                for dy in y..(y + ch).min(h) {
                    for dx in x..(x + cw).min(w) {
                        img.put_pixel(dx, dy, color);
                    }
                }
            }
            if cell.symbol() != " " {
                let fg = rgb(cell.fg, PAPER);
                aa_text::draw_text_at(cell.symbol(), x as i32, y as i32, px, |tx, ty, a| {
                    if let Some(p) = img.get_pixel_mut_checked(tx as u32, ty as u32) {
                        for (v, c) in p.0.iter_mut().zip(fg) {
                            *v = aa_text::blend_channel(*v, c, a);
                        }
                    }
                });
            }
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_inspector_reuses_pixels_but_input_scale_size_and_new_agents_invalidate() {
        use std::sync::Arc;
        let scene = Arc::new(SceneState::uniform(4));
        let mut ui = Inspector::default();
        ui.key(&Key::Named(NamedKey::Tab), &scene);
        const MARK: Rgb<u8> = Rgb([11, 12, 13]);
        for (sz, scale) in [((600, 360), 1.), ((600, 360), 2.), ((520, 340), 2.)] {
            assert_ne!(ui.render(&scene, sz, scale).get_pixel(0, 0), &MARK);
            ui.cached.as_mut().unwrap().image.put_pixel(0, 0, MARK);
            assert_eq!(ui.render(&scene, sz, scale).get_pixel(0, 0), &MARK);
        }
        let mut new_scene = Arc::new(SceneState::uniform(8));
        // A fresh allocation by the 1-Hz reducer sweep need not change any pixels.
        assert_eq!(ui.render(&new_scene, (520, 340), 2.).get_pixel(0, 0), &MARK);
        let mut reducer = pixtuoid_core::Reducer::new();
        reducer.apply(
            Arc::make_mut(&mut new_scene),
            pixtuoid_core::AgentEvent::SessionStart {
                agent_id: pixtuoid_core::AgentId::from_parts("codex", "new"),
                source: "codex".into(),
                session_id: "new".into(),
                cwd: "/fixture".into(),
                parent_id: None,
            },
            std::time::SystemTime::UNIX_EPOCH,
            pixtuoid_core::Transport::Hook,
        );
        assert_ne!(ui.render(&new_scene, (520, 340), 2.).get_pixel(0, 0), &MARK);
        ui.key(&Key::Named(NamedKey::ArrowLeft), &new_scene);
        assert!(ui.cached.is_none());
        ui.render(&new_scene, (520, 340), 2.);
        ui.key(&Key::Named(NamedKey::Escape), &new_scene);
        assert!(ui.cached.is_none(), "never retain a closed inspector frame");
    }

    #[test]
    fn existing_chat_list_paints_at_desktop_and_compact_window_sizes() {
        let scene = Arc::new(SceneState::uniform(4));
        let mut ui = Inspector {
            monitor: Monitor::fixture_chats(
                r#"{
                "period":"This week","updated":"09:30","summary":"One sample chat",
                "groups":[{"name":"Chats","rows":[{"label":"Office layout","summary":"Codex · active",
                    "details":["Example project"],"chatKey":"sample"}]}]
            }"#,
            ),
            ..Inspector::default()
        };
        ui.key(&Key::Character("S".into()), &scene);
        for (w, h) in [(720, 420), (348, 230)] {
            let img = ui.render(&scene, (w, h), 1.);
            assert_eq!(img.dimensions(), (w, h));
            assert!(img.pixels().any(|p| *p != *img.get_pixel(0, 0)));
            if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
                img.save(std::path::PathBuf::from(dir).join(format!("chats-{w}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    #[ignore = "manual release timing: unchanged fullscreen agent panel, excluding surface presentation"]
    fn time_fullscreen_panel_repaint_and_reuse() {
        use std::{hint::black_box, time::Instant};
        let scene = Arc::new(SceneState::uniform(8));
        let mut ui = Inspector::default();
        ui.key(&Key::Named(NamedKey::Tab), &scene);
        let size = (3024, 1964);
        let scale = 2.;
        let original_paint = |ui: &mut Inspector| {
            let (term, cell, px) = ui.text_grid(&scene, size, scale);
            rasterize(term.backend().buffer(), size, cell, px)
        };
        let baseline = original_paint(&mut ui);
        assert_eq!(ui.render(&scene, size, scale), &baseline);
        drop(baseline);
        let from = Instant::now();
        for _ in 0..20 {
            black_box(original_paint(&mut ui));
        }
        let repaint = from.elapsed() / 20;
        let from = Instant::now();
        for _ in 0..1000 {
            black_box(ui.render(black_box(&scene), size, scale));
        }
        eprintln!(
            "Retina agent panel raster: {repaint:?}; unchanged cached frame: {:?}",
            from.elapsed() / 1000
        );
    }

    #[test]
    fn tree_shows_only_real_reducer_rows_and_folded_children_on_demand() {
        use pixtuoid_core::{AgentEvent, AgentId, Reducer, Transport};
        let mut scene = SceneState::uniform(8);
        let mut reducer = Reducer::new();
        let mut ui = Inspector::default();
        let mut term = Terminal::new(TestBackend::new(90, 24)).unwrap();
        ui.key(&Key::Named(NamedKey::Tab), &scene);
        let read = |ui: &mut Inspector, scene: &SceneState, term: &mut Terminal<TestBackend>| {
            term.draw(|f| ui.draw_tree(f, scene)).unwrap();
            term.backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        assert!(read(&mut ui, &scene, &mut term).contains("No active agents"));
        let root = AgentId::from_parts("codex", "office");
        for (session, label, parent) in [
            ("office", "Vivian (Executive)", None),
            ("worker", "Desk artist", Some(root)),
        ] {
            let id = AgentId::from_parts("codex", session);
            reducer.apply(
                &mut scene,
                AgentEvent::SessionStart {
                    agent_id: id,
                    source: "codex".into(),
                    session_id: session.into(),
                    cwd: "/fixture".into(),
                    parent_id: parent,
                },
                std::time::SystemTime::UNIX_EPOCH,
                Transport::Hook,
            );
            scene.agents.get_mut(&id).unwrap().label = label.into();
        }
        let tree = read(&mut ui, &scene, &mut term);
        assert!(tree.contains("Vivian (Executive)"));
        assert!(
            !tree.contains("·  F1"),
            "the reducer's first desk is not Vivian's display floor"
        );
        assert!(tree.contains("codex  ·  idle"));
        assert!(tree.contains("└ Desk artist"));
        ui.key(&Key::Named(NamedKey::ArrowLeft), &scene);
        assert!(!read(&mut ui, &scene, &mut term).contains("Desk artist"));
        ui.key(&Key::Named(NamedKey::ArrowRight), &scene);
        assert!(read(&mut ui, &scene, &mut term).contains("Desk artist"));
        if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
            ui.render(&Arc::new(scene), (720, 420), 1.)
                .save(std::path::PathBuf::from(dir).join("agent-tree.png"))
                .unwrap();
        }
    }

    #[test]
    fn open_keys_are_modal_and_escape_returns_to_the_office() {
        let scene = SceneState::uniform(4);
        let mut ui = Inspector::default();
        assert!(!ui.key(&Key::Named(NamedKey::ArrowUp), &scene));
        assert!(ui.key(&Key::Character("s".into()), &scene));
        assert_eq!(ui.title(), Some("Skills"));
        assert!(ui.key(&Key::Named(NamedKey::ArrowRight), &scene));
        assert_eq!(ui.title(), Some("Chats"));
        assert!(ui.key(&Key::Named(NamedKey::Escape), &scene));
        assert!(ui.key(&Key::Named(NamedKey::Tab), &scene));
        assert_eq!(ui.title(), Some("Agents"));
        assert!(ui.key(&Key::Named(NamedKey::ArrowUp), &scene));
        assert!(ui.key(&Key::Named(NamedKey::Escape), &scene));
        assert_eq!(ui.title(), None);
        assert!(ui.key(&Key::Character("S".into()), &scene));
        assert_eq!(ui.title(), Some("Chats"));
        assert!(ui.key(&Key::Named(NamedKey::Escape), &scene));
        assert_eq!(ui.title(), None);
    }
}
