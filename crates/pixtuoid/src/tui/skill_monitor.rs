//! Read-only skills panel. The office and the standalone dashboard share one local collector.
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{backend::Backend, Frame, Terminal};
use serde::{de::DeserializeOwned, Deserialize};

const PERIODS: [(&str, &str); 4] = [
    ("week", "This week"),
    ("today", "Today"),
    ("previous", "Last week"),
    ("month", "Last 30 days"),
];
const TABS: [&str; 5] = ["Skills", "Chats", "Agents", "Harnesses", "Hooks"];

#[derive(Deserialize)]
struct Row {
    label: String,
    summary: String,
    details: Vec<String>,
    #[serde(rename = "chatKey")]
    chat_key: Option<String>,
}
#[derive(Deserialize)]
struct Group {
    name: String,
    rows: Vec<Row>,
}
#[derive(Deserialize)]
struct Snapshot {
    period: String,
    updated: String,
    summary: String,
    groups: Vec<Group>,
}

fn fetch_json<T: DeserializeOwned>(path: &str, timeout: Duration, limit: usize) -> io::Result<T> {
    let addr = SocketAddr::from(([127, 0, 0, 1], 4781));
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    write!(
        stream,
        "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:4781\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = Vec::new();
    let mut chunk = [0; 16384];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(remaining))?;
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if response.len() + n > limit {
            return Err(io::Error::other(
                "Local monitor response exceeds size limit",
            ));
        }
        response.extend_from_slice(&chunk[..n]);
    }
    let sep = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::other("Invalid monitor response"))?;
    if !response.starts_with(b"HTTP/1.0 200 ") && !response.starts_with(b"HTTP/1.1 200 ") {
        return Err(io::Error::other("Monitor could not read the live sources"));
    }
    serde_json::from_slice(&response[sep + 4..]).map_err(io::Error::other)
}

fn fetch(period: usize) -> io::Result<Snapshot> {
    fetch_json(
        &format!("/api/pocket-office?period={}", PERIODS[period].0),
        Duration::from_secs(90),
        64 * 1024 * 1024,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Speaker {
    User,
    Assistant,
}

#[derive(Deserialize)]
struct Message {
    role: Speaker,
    text: String,
}

#[derive(Deserialize)]
struct Messages {
    state: String,
    messages: Vec<Message>,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 1024
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn terminal_text(value: &str) -> String {
    value
        .chars()
        .filter_map(|c| match c {
            '\n' => Some(c),
            '\t' => Some(' '),
            c if c.is_control() => None,
            _ => Some(c),
        })
        .collect()
}

enum PreviewBody {
    Loading,
    Unavailable,
    Empty,
    Text(String),
}

impl PreviewBody {
    fn from_response(result: io::Result<Messages>) -> Self {
        let Ok(response) = result else {
            return Self::Unavailable;
        };
        if response.state != "available" {
            return Self::Unavailable;
        }
        let mut entries = Vec::new();
        for message in response.messages {
            let text = terminal_text(&message.text);
            if text.trim().is_empty() {
                continue;
            }
            let speaker = match message.role {
                Speaker::User => "User",
                Speaker::Assistant => "Assistant",
            };
            entries.push(format!("{speaker}\n{text}"));
        }
        if entries.is_empty() {
            Self::Empty
        } else {
            Self::Text(entries.join("\n\n"))
        }
    }

    fn text(&self) -> &str {
        match self {
            Self::Loading => "Loading message excerpts…",
            Self::Unavailable => "Message excerpts are unavailable for this conversation.",
            Self::Empty => "No user or assistant message excerpts were found.",
            Self::Text(text) => text,
        }
    }
}

struct ChatPreview {
    title: String,
    key: Option<String>,
    body: PreviewBody,
}

#[derive(Default)]
struct Panel {
    period: usize,
    tab: usize,
    index: usize,
    scroll: u16,
    detail: bool,
    searching: bool,
    query: String,
    data: Option<Snapshot>,
    warning: String,
    preview: Option<ChatPreview>,
}

impl Panel {
    fn rows(&self) -> Vec<&Row> {
        let Some(g) = self
            .data
            .as_ref()
            .and_then(|d| d.groups.iter().find(|g| g.name == TABS[self.tab]))
        else {
            return Vec::new();
        };
        let needle = self.query.to_lowercase();
        g.rows
            .iter()
            .filter(|r| {
                needle.is_empty()
                    || r.label.to_lowercase().contains(&needle)
                    || r.details
                        .first()
                        .is_some_and(|s| s.to_lowercase().contains(&needle))
            })
            .collect()
    }
    fn reset_selection(&mut self) {
        self.index = 0;
        self.scroll = 0;
        self.detail = false;
        self.preview = None;
    }
    fn open_detail(&mut self) {
        if TABS[self.tab] == "Chats" {
            let rows = self.rows();
            let Some(row) = rows.get(self.index.min(rows.len().saturating_sub(1))) else {
                return;
            };
            let key = row
                .chat_key
                .as_deref()
                .filter(|k| valid_key(k))
                .map(str::to_owned);
            let body = if key.is_some() {
                PreviewBody::Loading
            } else {
                PreviewBody::Unavailable
            };
            self.preview = Some(ChatPreview {
                title: terminal_text(&row.label),
                key,
                body,
            });
        }
        self.detail = true;
        self.scroll = 0;
    }
    fn close_detail(&mut self) {
        if let Some(key) = self.preview.take().and_then(|p| p.key) {
            // Keep the same list row selected if a live refresh reordered the chats.
            if let Some(index) = self
                .rows()
                .iter()
                .position(|r| r.chat_key.as_ref() == Some(&key))
            {
                self.index = index;
            }
        }
        self.detail = false;
        self.scroll = 0;
    }
    fn apply_preview(&mut self, key: &str, result: io::Result<Messages>) {
        if let Some(p) = self
            .preview
            .as_mut()
            .filter(|p| p.key.as_deref() == Some(key))
        {
            p.body = PreviewBody::from_response(result);
        }
    }
    fn change_tab(&mut self, delta: isize) {
        self.tab = (self.tab as isize + delta).rem_euclid(TABS.len() as isize) as usize;
        self.query.clear();
        self.reset_selection();
    }
    fn move_row(&mut self, down: bool) {
        if self.detail {
            self.scroll = if down {
                self.scroll.saturating_add(1)
            } else {
                self.scroll.saturating_sub(1)
            };
        } else {
            self.index = if down {
                (self.index + 1).min(self.rows().len().saturating_sub(1))
            } else {
                self.index.saturating_sub(1)
            };
            self.scroll = 0;
        }
    }
    fn draw(&self, f: &mut Frame<'_>) {
        let accent = Style::default()
            .fg(Color::LightCyan)
            .add_modifier(Modifier::BOLD);
        if let Some(p) = &self.preview {
            let chunks = Layout::vertical([
                Constraint::Length(2),
                Constraint::Min(1),
                Constraint::Length(2),
            ])
            .split(f.area());
            f.render_widget(
                Paragraph::new("  POCKET OFFICE   /   Chat preview").style(accent),
                chunks[0],
            );
            let text = Paragraph::new(p.body.text()).wrap(Wrap { trim: false });
            let block = Block::default()
                .title(format!(" {} ", p.title))
                .borders(Borders::ALL);
            f.render_widget(text.block(block).scroll((self.scroll, 0)), chunks[1]);
            f.render_widget(
                Paragraph::new("  ↑↓ scroll · Enter or Esc back to chats")
                    .style(Style::default().fg(Color::LightCyan)),
                chunks[2],
            );
            return;
        }
        let chunks = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(f.area());
        let title = format!(
            "  POCKET OFFICE   /   Skill dashboard     ·     {}",
            PERIODS[self.period].1
        );
        f.render_widget(Paragraph::new(title).style(accent), chunks[0]);
        let status = self
            .data
            .as_ref()
            .map(|d| format!("  {}   ·   {} PT", d.summary, d.updated))
            .unwrap_or_else(|| format!("  Loading {}…", PERIODS[self.period].1));
        f.render_widget(
            Paragraph::new(if self.warning.is_empty() {
                status
            } else {
                format!("  {}   {}", self.warning, status.trim())
            })
            .wrap(Wrap { trim: false }),
            chunks[1],
        );
        let tabs = TABS
            .iter()
            .enumerate()
            .map(|(i, t)| {
                if i == self.tab {
                    format!("[{t}]")
                } else {
                    t.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("   ");
        f.render_widget(
            Paragraph::new(format!("  {tabs}")).style(Style::default().fg(Color::LightYellow)),
            chunks[2],
        );
        let rows = self.rows();
        let selected = self.index.min(rows.len().saturating_sub(1));
        let narrow = f.area().width < 78;
        if self.detail {
            Self::draw_detail(f, chunks[3], rows.get(selected).copied(), self.scroll);
        } else {
            let panels = Layout::default()
                .direction(Direction::Horizontal)
                .constraints(if narrow {
                    vec![Constraint::Percentage(100)]
                } else {
                    vec![Constraint::Percentage(45), Constraint::Percentage(55)]
                })
                .split(chunks[3]);
            let label = if self.query.is_empty() {
                format!(" {} · {} ", TABS[self.tab], rows.len())
            } else {
                format!(" {} · {} · /{} ", TABS[self.tab], rows.len(), self.query)
            };
            if rows.is_empty() {
                let msg = if self.data.is_none() {
                    "Waiting for the local monitor."
                } else {
                    "No matching rows in this period."
                };
                f.render_widget(
                    Paragraph::new(msg).block(Block::default().title(label).borders(Borders::ALL)),
                    panels[0],
                );
            } else {
                let items = rows
                    .iter()
                    .map(|r| {
                        ListItem::new(vec![
                            Line::from(r.label.as_str()),
                            Line::styled(
                                format!("   {}", r.summary),
                                Style::default().fg(Color::Gray),
                            ),
                        ])
                    })
                    .collect::<Vec<_>>();
                let mut state = ListState::default().with_selected(Some(selected));
                f.render_stateful_widget(
                    List::new(items)
                        .block(Block::default().title(label).borders(Borders::ALL))
                        .highlight_symbol("› ")
                        .highlight_style(Style::default().bg(Color::DarkGray).fg(Color::White)),
                    panels[0],
                    &mut state,
                );
            }
            if !narrow {
                Self::draw_detail(f, panels[1], rows.get(selected).copied(), 0);
            }
        }
        let footer = if self.searching {
            format!("  Search: {}▌   Enter apply · Esc clear", self.query)
        } else if self.detail {
            "  ↑↓ scroll · Enter or Esc back to list".into()
        } else if TABS[self.tab] == "Chats" {
            "  ←→ tab · ↑↓ row · Enter read chat · / search · p period · r refresh · Esc office"
                .into()
        } else {
            "  ←→ tab · ↑↓ row · Enter detail · / search · p period · r refresh · Esc office".into()
        };
        f.render_widget(
            Paragraph::new(footer)
                .style(Style::default().fg(Color::LightCyan))
                .wrap(Wrap { trim: false }),
            chunks[4],
        );
    }
    fn draw_detail(f: &mut Frame<'_>, area: Rect, row: Option<&Row>, scroll: u16) {
        let Some(r) = row else { return };
        let text = format!("{}\n\n{}\n\n{}", r.label, r.summary, r.details.join("\n\n"));
        let block = Block::default().title(" Detail ").borders(Borders::ALL);
        f.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0))
                .block(block),
            area,
        );
    }
}

pub(super) fn show<B: Backend>(terminal: &mut Terminal<B>) -> io::Result<()>
where
    B::Error: Into<io::Error>,
{
    let mut panel = Panel::default();
    let (tx, rx) = mpsc::channel();
    let (preview_tx, preview_rx) = mpsc::channel::<(String, io::Result<Messages>)>();
    let mut preview_pending = false;
    let mut request: Option<usize> = None;
    let mut refresh_at = Instant::now();
    loop {
        if request.is_none() && Instant::now() >= refresh_at {
            let period = panel.period;
            let sender = tx.clone();
            std::thread::spawn(move || {
                let _ = sender.send((period, fetch(period)));
            });
            request = Some(period);
        }
        if let Ok((period, result)) = rx.try_recv() {
            request = None;
            if period == panel.period {
                refresh_at = Instant::now() + Duration::from_secs(15);
                match result {
                    Ok(data) if data.period == PERIODS[period].1 => {
                        panel.data = Some(data);
                        panel.warning.clear();
                    }
                    _ => {
                        panel.warning =
                            "Live data unavailable. Open the local Skill Monitor launcher.".into()
                    }
                }
            }
        }
        if let Ok((key, result)) = preview_rx.try_recv() {
            preview_pending = false;
            panel.apply_preview(&key, result);
        }
        if !preview_pending {
            if let Some(key) = panel
                .preview
                .as_ref()
                .filter(|p| matches!(p.body, PreviewBody::Loading))
                .and_then(|p| p.key.clone())
            {
                preview_pending = true;
                let sender = preview_tx.clone();
                std::thread::spawn(move || {
                    let result = fetch_json(
                        &format!("/api/chat-preview?key={key}"),
                        Duration::from_secs(12),
                        2 * 1024 * 1024,
                    );
                    let _ = sender.send((key, result));
                });
            }
        }
        terminal.draw(|f| panel.draw(f)).map_err(Into::into)?;
        if !event::poll(Duration::from_millis(180))? {
            continue;
        }
        match event::read()? {
            Event::Mouse(m) => match m.kind {
                MouseEventKind::ScrollDown => panel.move_row(true),
                MouseEventKind::ScrollUp => panel.move_row(false),
                _ => {}
            },
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
                    break;
                }
                if panel.searching {
                    match k.code {
                        KeyCode::Esc => {
                            panel.searching = false;
                            panel.query.clear();
                        }
                        KeyCode::Enter => panel.searching = false,
                        KeyCode::Backspace => {
                            panel.query.pop();
                        }
                        KeyCode::Char(c) => panel.query.push(c),
                        _ => {}
                    }
                    panel.reset_selection();
                    continue;
                }
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') if !panel.detail => break,
                    KeyCode::Esc | KeyCode::Char('q') => {
                        panel.close_detail();
                    }
                    KeyCode::Right | KeyCode::Tab => panel.change_tab(1),
                    KeyCode::Left | KeyCode::BackTab => panel.change_tab(-1),
                    KeyCode::Down | KeyCode::Char('j') => panel.move_row(true),
                    KeyCode::Up | KeyCode::Char('k') => panel.move_row(false),
                    KeyCode::Enter => {
                        if panel.detail {
                            panel.close_detail();
                        } else {
                            panel.open_detail();
                        }
                    }
                    KeyCode::Char('/') => {
                        panel.searching = true;
                        panel.close_detail();
                    }
                    KeyCode::Char('p') => {
                        panel.period = (panel.period + 1) % PERIODS.len();
                        panel.reset_selection();
                        panel.data = None;
                        panel.warning.clear();
                        refresh_at = Instant::now();
                    }
                    KeyCode::Char('r') => refresh_at = Instant::now(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    terminal.clear().map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages() -> io::Result<Messages> {
        Ok(Messages {
            state: "available".into(),
            messages: vec![
                Message {
                    role: Speaker::User,
                    text: "Question?".into(),
                },
                Message {
                    role: Speaker::Assistant,
                    text: "Line one.\nLine two.".into(),
                },
            ],
        })
    }

    #[test]
    fn only_local_token_characters_can_enter_the_request_path() {
        assert!(valid_key("a080-Z_29"));
        for invalid in ["", "/", "other?key=value", "a\r\nheader"] {
            assert!(!valid_key(invalid));
        }
    }

    #[test]
    fn older_chat_response_cannot_replace_the_selected_preview() {
        let mut panel = Panel {
            preview: Some(ChatPreview {
                title: "Second".into(),
                key: Some("second".into()),
                body: PreviewBody::Loading,
            }),
            ..Panel::default()
        };
        panel.apply_preview("first", messages());
        assert!(matches!(
            panel.preview.as_ref().unwrap().body,
            PreviewBody::Loading
        ));
        panel.apply_preview("second", messages());
        assert_eq!(
            panel.preview.as_ref().unwrap().body.text(),
            "User\nQuestion?\n\nAssistant\nLine one.\nLine two."
        );
    }

    #[test]
    fn missing_and_empty_messages_have_distinct_states() {
        let unavailable = Messages {
            state: "unavailable".into(),
            messages: vec![],
        };
        let empty = Messages {
            state: "available".into(),
            messages: vec![],
        };
        assert!(matches!(
            PreviewBody::from_response(Ok(unavailable)),
            PreviewBody::Unavailable
        ));
        assert!(matches!(
            PreviewBody::from_response(Ok(empty)),
            PreviewBody::Empty
        ));
        assert_eq!(terminal_text("one\x1b\x07\tword\nnext"), "one word\nnext");
    }
}
