use crate::install::io::write_config_atomic;
use anyhow::{bail, Context as _, Result};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::time::Duration;

pub(super) const FOCUS_TIME: Duration = Duration::from_secs(25 * 60);
const PIN_LIMIT: usize = 100;

fn printable(ch: char) -> bool {
    !ch.is_control() && !matches!(ch,'\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(super) fn read_note(file: &Path) -> Result<String> {
    let file = match File::open(file) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(err) => return Err(err.into()),
    };
    // Up to four UTF-8 bytes per scalar, plus one optional final newline.
    const MAX_BYTES: usize = PIN_LIMIT * 4 + 1;
    let mut raw = String::new();
    file.take((MAX_BYTES + 1) as u64).read_to_string(&mut raw)?;
    let text = raw.strip_suffix('\n').unwrap_or(&raw);
    if raw.len() > MAX_BYTES || text.chars().count() > PIN_LIMIT || !text.chars().all(printable) {
        bail!("invalid companion pin");
    }
    Ok(text.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Timer {
    Ready,
    Running { until: Duration },
    Coffee,
}

impl Timer {
    pub(super) fn check(&mut self, now: Duration) {
        if matches!(*self,Self::Running{until} if now>=until) {
            *self = Self::Coffee;
        }
    }
    pub(super) fn press(&mut self, now: Duration) {
        self.check(now);
        *self = match *self {
            Self::Ready => Self::Running {
                until: now.saturating_add(FOCUS_TIME),
            },
            Self::Running { .. } | Self::Coffee => Self::Ready,
        };
    }
    pub(super) fn remaining(self, now: Duration) -> String {
        let left = match self {
            Self::Ready => FOCUS_TIME,
            Self::Coffee => Duration::ZERO,
            Self::Running { until } => until.saturating_sub(now),
        };
        let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(super) struct Editor {
    chars: Vec<char>,
    cursor: usize,
    selected: bool,
}

impl Editor {
    fn new(text: &str) -> Self {
        let chars: Vec<_> = text.chars().collect();
        Self {
            cursor: chars.len(),
            chars,
            selected: false,
        }
    }
    pub(super) fn text(&self) -> String {
        self.chars.iter().collect()
    }
    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }
    pub(super) fn selected(&self) -> bool {
        self.selected
    }
    pub(super) fn select_all(&mut self) {
        self.selected = true;
    }
    fn clear_selection(&mut self) -> bool {
        if !self.selected {
            return false;
        }
        self.chars.clear();
        self.cursor = 0;
        self.selected = false;
        true
    }
    pub(super) fn insert(&mut self, input: &str) {
        let mut iter = input.chars().filter(|c| printable(*c)).peekable();
        if iter.peek().is_none() {
            return;
        }
        self.clear_selection();
        for c in iter.take(PIN_LIMIT - self.chars.len()) {
            self.chars.insert(self.cursor, c);
            self.cursor += 1;
        }
    }
    pub(super) fn backspace(&mut self) {
        if !self.clear_selection() && self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }
    pub(super) fn delete(&mut self) {
        if !self.clear_selection() && self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }
    pub(super) fn jump(&mut self, end: bool) {
        self.selected = false;
        self.cursor = if end { self.chars.len() } else { 0 };
    }
    pub(super) fn step(&mut self, right: bool) {
        if self.selected {
            self.jump(right);
        } else if right {
            self.cursor = (self.cursor + 1).min(self.chars.len());
        } else {
            self.cursor = self.cursor.saturating_sub(1);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Approvals,
    Pin,
    Timer,
}
impl Control {
    pub(super) fn next(self, reverse: bool) -> Self {
        use Control::*;
        match (self, reverse) {
            (Approvals, false) | (Timer, true) => Pin,
            (Pin, false) | (Approvals, true) => Timer,
            _ => Approvals,
        }
    }
}

pub(super) struct Model {
    pub pin: String,
    pub edit: Option<Editor>,
    pub details: bool,
    pub page: usize,
    pub timer: Timer,
    pub focus: Option<Control>,
    pub notice: Option<&'static str>,
}
impl Model {
    pub(super) fn reopen(path: &Path) -> Self {
        match read_note(path) {
            Ok(pin) => Self::new(pin),
            Err(_) => {
                let mut model = Self::new(String::new());
                model.notice = Some("Could not read the saved pin.");
                model
            }
        }
    }
    pub(super) fn new(pin: String) -> Self {
        Self {
            pin,
            edit: None,
            details: false,
            page: 0,
            timer: Timer::Ready,
            focus: None,
            notice: None,
        }
    }
    pub(super) fn start_edit(&mut self) {
        self.notice = None;
        self.edit = Some(Editor::new(&self.pin));
        self.focus = Some(Control::Pin);
    }
    pub(super) fn save(&mut self, path: &Path) -> Result<()> {
        let Some(edit) = self.edit.as_ref() else {
            return Ok(());
        };
        let value = edit.text().trim().to_string();
        write_config_atomic(path, &value).context("saving companion pin")?;
        self.pin = value;
        self.edit = None;
        self.notice = None;
        Ok(())
    }
    pub(super) fn toggle_details(&mut self) {
        self.details = !self.details;
        self.page = 0;
        self.focus = Some(Control::Approvals);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_expires_to_quiet_coffee_until_explicit_reset() {
        let mut t = Timer::Ready;
        let start = Duration::from_secs(9);
        t.press(start);
        assert_eq!(t.remaining(start + Duration::from_millis(999)), "25:00");
        t.check(start + FOCUS_TIME - Duration::from_millis(1));
        assert!(matches!(t, Timer::Running { .. }));
        t.check(start + FOCUS_TIME);
        assert_eq!(t, Timer::Coffee);
        t.check(start + FOCUS_TIME * 4);
        assert_eq!(t, Timer::Coffee);
        t.press(start + FOCUS_TIME * 4);
        assert_eq!(t, Timer::Ready);
        t.press(start);
        t.press(start + Duration::from_secs(1));
        assert_eq!(t, Timer::Ready);
    }
    #[test]
    fn a_pin_is_explicitly_saved_roundtrippable_and_one_unicode_line() {
        let temp = tempfile::tempdir().unwrap();
        let note = temp.path().join("child/pin.txt");
        let mut m = Model::new(read_note(&note).unwrap());
        m.start_edit();
        let e = m.edit.as_mut().unwrap();
        e.insert("午饭\n");
        e.step(false);
        e.insert("茶");
        assert!(!note.exists());
        m.save(&note).unwrap();
        assert_eq!(read_note(&note).unwrap(), "午茶饭");
        let reopened = Model::reopen(&note);
        assert_eq!(reopened.pin, "午茶饭");
        assert!(reopened.edit.is_none() && reopened.notice.is_none());
        m.start_edit();
        let e = m.edit.as_mut().unwrap();
        e.select_all();
        e.insert(&"é".repeat(PIN_LIMIT + 2));
        assert_eq!(e.text().chars().count(), PIN_LIMIT);
        m.edit = None;
        assert_eq!(read_note(&note).unwrap(), "午茶饭");
    }
    #[test]
    fn a_save_error_keeps_the_draft_in_the_editor() {
        let temp = tempfile::tempdir().unwrap();
        let mut m = Model::new("prior".into());
        m.start_edit();
        m.edit.as_mut().unwrap().insert("!");
        assert!(m.save(temp.path()).is_err());
        assert_eq!(m.pin, "prior");
        assert_eq!(m.edit.as_ref().unwrap().text(), "prior!");
    }
}
