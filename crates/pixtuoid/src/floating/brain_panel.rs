use super::brain_data::{Guide, Section, SourceGuide};
use super::brain_page::Page;
use super::org_panel::Origin;
use crossterm::event::KeyCode;
use image::RgbImage;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, LazyLock};
use std::time::{Duration, Instant};

pub(super) const FILE: &str = "second-brain.toml";
// The guide is passive; a document edit shouldn't require reopening the office.
const POLL: Duration = Duration::from_secs(3);
const WAIT_FOR_READ: Duration = Duration::from_millis(50);

type Update = (SourceGuide, Option<Guide>);

struct Read {
    path: PathBuf,
    source: Option<SourceGuide>,
    reply: mpsc::SyncSender<Update>,
}

// A cloud-backed document may stall indefinitely. Even closing and reopening
// the guide must not accumulate reader threads, nor wait for a previous load.
static READER: LazyLock<Option<mpsc::SyncSender<Read>>> = LazyLock::new(|| {
    let (request, inbox) = mpsc::sync_channel::<Read>(1);
    std::thread::Builder::new()
        .spawn(move || {
            while let Ok(read) = inbox.recv() {
                let (source, changed) = match read.source {
                    Some(mut source) => {
                        let changed = source.refresh();
                        (source, changed)
                    }
                    None => (SourceGuide::new(&read.path), true),
                };
                let snapshot = changed.then(|| source.guide().clone());
                let _ = read.reply.send((source, snapshot));
            }
        })
        .ok()?;
    Some(request)
});

pub(super) struct Panel {
    path: PathBuf,
    source: Option<SourceGuide>,
    pending: Option<mpsc::Receiver<Update>>,
    guide: Guide,
    page: Page,
    next: Instant,
    cache: Option<(f64, RgbImage)>,
    origin: Origin,
}

impl Panel {
    pub(super) fn open(config: &Path, origin: Origin) -> Self {
        let mut panel = Self {
            path: config.with_file_name(FILE),
            source: None,
            pending: None,
            guide: Guide::default(),
            page: Page::default(),
            next: Instant::now(),
            cache: None,
            origin,
        };
        panel.poll();
        panel
    }

    pub(super) fn next_tick(&self) -> Duration {
        if self.pending.is_some() || self.next <= Instant::now() {
            WAIT_FOR_READ
        } else {
            POLL
        }
    }

    fn unavailable(&mut self) {
        self.next = Instant::now() + POLL;
        self.guide.sections = vec![Section {
            title: "Brain guide".into(),
            lines: vec!["Guide reader unavailable. Retrying…".into()],
        }];
        self.cache = None;
    }

    fn poll(&mut self) {
        if let Some(reply) = &self.pending {
            match reply.try_recv() {
                Ok((source, update)) => {
                    self.source = Some(source);
                    self.next = Instant::now() + POLL;
                    if let Some(guide) = update {
                        self.guide = guide;
                        self.cache = None;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.unavailable(),
            }
            self.pending = None;
        } else if Instant::now() >= self.next {
            let Some(reader) = READER.as_ref() else {
                return self.unavailable();
            };
            let (reply, pending) = mpsc::sync_channel(1);
            let read = Read {
                path: self.path.clone(),
                source: self.source.take(),
                reply,
            };
            match reader.try_send(read) {
                Ok(()) => self.pending = Some(pending),
                Err(mpsc::TrySendError::Full(read)) => self.source = read.source,
                Err(mpsc::TrySendError::Disconnected(_)) => self.unavailable(),
            }
        }
    }
    pub(super) fn key(&mut self, key: KeyCode) -> Option<Origin> {
        self.cache = None;
        (!self.page.key(key)).then_some(self.origin)
    }
    pub(super) fn click(&mut self, x: f64, y: f64) -> Option<Origin> {
        self.cache = None;
        (!self.page.click(x, y)).then_some(self.origin)
    }
    pub(super) fn scroll(&mut self, rows: i32) {
        self.page.scroll(rows);
        self.cache = None;
    }
    pub(super) fn render(&mut self, size: (u32, u32), scale: f64) -> &RgbImage {
        self.poll();
        let old = self
            .cache
            .take()
            .filter(|(s, image)| *s == scale && image.dimensions() == size);
        &self
            .cache
            .insert(old.unwrap_or_else(|| (scale, self.page.render(&self.guide, size, scale))))
            .1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for_read(panel: &mut Panel) {
        let deadline = Instant::now() + POLL * 5;
        loop {
            panel.poll();
            if panel.pending.is_none() && panel.source.is_some() {
                return;
            }
            assert!(Instant::now() < deadline, "guide reader timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn pending_read_never_blocks_or_enqueues_more_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut panel = Panel::open(&dir.path().join("config.toml"), Origin::Office);
        wait_for_read(&mut panel);
        let source = panel.source.take().unwrap();
        let (send, reply) = mpsc::sync_channel(1);
        panel.pending = Some(reply);
        panel.next = Instant::now();
        let frame = panel.render((720, 480), 1.).clone();
        assert!(panel.next_tick() < POLL);
        assert_eq!(*panel.render((720, 480), 1.), frame);
        assert!(send.send((source, None)).is_ok());
        panel.poll();
        assert_eq!(panel.next_tick(), POLL);
        assert!(panel.cache.is_some());
        assert_eq!(panel.key(KeyCode::Esc), Some(Origin::Office));
    }

    #[test]
    fn guide_refreshes_in_place_and_goes_back_to_its_origin() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            "[[section]]\ntitle='How it works'\nkind='markdown'\nfile='note.md'",
        )
        .unwrap();
        let note = dir.path().join("note.md");
        std::fs::write(&note, "The current setup.").unwrap();
        let mut panel = Panel::open(&dir.path().join("config.toml"), Origin::Popup);
        wait_for_read(&mut panel);
        let first = panel.render((720, 480), 1.).clone();
        std::fs::write(&note, "A different, updated setup.").unwrap();
        panel.next = Instant::now();
        wait_for_read(&mut panel);
        assert_ne!(*panel.render((720, 480), 1.), first);
        assert_eq!(panel.key(KeyCode::Char('B')), Some(Origin::Popup));
    }

    #[test]
    #[ignore = "opt-in screenshot of a private local setup, never a public fixture"]
    fn render_local_brain_guide() {
        let dir =
            std::path::PathBuf::from(std::env::var_os("POCKET_OFFICE_BRAIN_PROOF_DIR").unwrap());
        let mut panel = Panel::open(&dir.join("config.toml"), Origin::Office);
        wait_for_read(&mut panel);
        assert!(panel.guide.sections.len() > 1);
        panel
            .render((1200, 764), 1.)
            .save(dir.join("second-brain.png"))
            .unwrap();
        for section in &panel.guide.sections {
            assert!(
                !section.lines.is_empty(),
                "empty section: {}",
                section.title
            );
        }
    }
}
