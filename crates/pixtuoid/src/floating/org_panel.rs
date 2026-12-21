use super::illustrated_cast::Look;
use super::org_chart::Chart;
use super::org_data::{live_rows, prepare_link, LiveRow, Profile};
use super::org_lineage::Lineage;
use super::tracking::Coverage;
use crossterm::event::KeyCode;
use image::RgbImage;
use pixtuoid_core::{AgentId, SceneState};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    Office,
    Popup,
}

pub(super) const PROFILE_FILE: &str = "org-chart.toml";

pub(super) struct Panel {
    refresh: Option<Refresh>,
    writer: Option<std::thread::JoinHandle<Option<Profile>>>,
    path: std::path::PathBuf,
    origin: Origin,
    profile: Option<Profile>,
    chart: Chart,
    lineage: Lineage,
    cache: Option<Frame>,
}

struct Frame {
    rows: Vec<LiveRow>,
    looks: HashMap<AgentId, Look>,
    scale: f64,
    image: RgbImage,
}

// File-provider reads can stall. Keep at most one outstanding read off
// the event loop, and release the worker when the chart closes.
struct Refresh {
    request: SyncSender<()>,
    reply: Receiver<ProfileRead>,
    next: Instant,
    pending: bool,
}

struct ProfileRead {
    profile: Option<Profile>,
    unavailable: bool,
}

impl Refresh {
    fn start(path: std::path::PathBuf) -> Option<Self> {
        let (request, inbox) = mpsc::sync_channel(1);
        let (output, reply) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || {
                while inbox.recv().is_ok() {
                    let profile = Profile::load(&path).ok();
                    let unavailable = profile.is_none() && path.try_exists().unwrap_or(true);
                    if output
                        .send(ProfileRead {
                            profile,
                            unavailable,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            request,
            reply,
            next: Instant::now() + POLL,
            pending: false,
        })
    }
    fn poll(&mut self) -> Option<ProfileRead> {
        let result = self.reply.try_recv().ok();
        if result.is_some() {
            self.pending = false
        }
        let now = Instant::now();
        if !self.pending && now >= self.next && self.request.try_send(()).is_ok() {
            self.pending = true;
            self.next = now + POLL;
        }
        result
    }

    fn first_read(&mut self) -> Option<ProfileRead> {
        // Let an already-local file populate the first frame, but do not block the
        // office indefinitely on cloud hydration. A late reply goes through poll().
        const FIRST_FRAME_BUDGET: Duration = Duration::from_millis(100);
        self.request.try_send(()).ok()?;
        self.pending = true;
        let value = self.reply.recv_timeout(FIRST_FRAME_BUDGET).ok()?;
        self.pending = false;
        Some(value)
    }
}

pub(super) const POLL: Duration = Duration::from_secs(1);

impl Panel {
    pub(super) fn open(config: &Path, origin: Origin) -> Self {
        let path = config.with_file_name(PROFILE_FILE);
        let mut refresh = Refresh::start(path.clone());
        let ProfileRead {
            profile,
            unavailable,
        } = refresh
            .as_mut()
            .and_then(Refresh::first_read)
            .unwrap_or(ProfileRead {
                profile: None,
                unavailable: true,
            });
        if unavailable {
            // Parsing errors may quote private profile content.
            tracing::warn!("Team record unavailable; retrying while the chart is open");
        }
        let mut chart = Chart::default();
        chart.unavailable = unavailable;
        Self {
            refresh,
            writer: None,
            path,
            origin,
            profile,
            chart,
            lineage: Lineage::default(),
            cache: None,
        }
    }

    pub(super) fn with_sessions(mut self, root: std::path::PathBuf) -> Self {
        self.lineage = Lineage::new(root);
        self
    }

    fn accept(&mut self, read: ProfileRead) {
        let ProfileRead {
            profile: update,
            unavailable,
        } = read;
        if self.chart.unavailable != unavailable {
            self.chart.unavailable = unavailable;
            self.cache = None;
        }
        if !unavailable && update != self.profile {
            self.profile = update;
            // Hit regions, picker and detail focus refer to the previous row indices.
            self.chart = Chart::default();
            self.cache = None;
        }
    }

    #[cfg(test)]
    fn refresh_now(&mut self) {
        let refresh = self.refresh.as_mut().unwrap();
        refresh.next = Instant::now();
        assert!(refresh.poll().is_none());
        let update = refresh.reply.recv_timeout(POLL * 5).unwrap();
        refresh.pending = false;
        self.accept(update);
    }

    pub(super) fn key(&mut self, key: KeyCode) -> Option<Origin> {
        self.cache = None;
        (!self.chart.key(key, self.profile.as_ref())).then_some(self.origin)
    }

    pub(super) fn click(&mut self, x: f64, y: f64) -> Option<Origin> {
        self.cache = None;
        (!self.chart.click(x, y, self.profile.as_ref())).then_some(self.origin)
    }

    pub(super) fn scroll(&mut self, rows: i32) {
        self.cache = None;
        self.chart.scroll(rows);
    }

    pub(super) fn apply_link(
        &mut self,
        scene: &SceneState,
        aliases: &BTreeMap<String, String>,
        coverage: &Coverage,
    ) {
        let Some((who, id, generation)) = self.chart.take_link() else {
            return;
        };
        if self.writer.is_some() || self.chart.unavailable {
            return;
        }
        self.writer = self.profile.as_ref().and_then(|expected| {
            let write = prepare_link(
                &self.path,
                expected,
                who,
                id,
                generation,
                scene,
                aliases,
                coverage,
                &self.lineage,
            )
            .ok()?;
            std::thread::Builder::new().spawn(move || write().ok()).ok()
        });
        self.chart.saving = self.writer.is_some();
        if !self.chart.saving {
            self.chart.link_result(false);
        }
        self.cache = None;
    }

    pub(super) fn render(
        &mut self,
        scene: &SceneState,
        aliases: &BTreeMap<String, String>,
        coverage: &Coverage,
        size: (u32, u32),
        scale: f64,
        look: impl Fn(AgentId) -> Option<Look>,
    ) -> &RgbImage {
        if self.writer.as_ref().is_some_and(|w| w.is_finished()) {
            let updated = self.writer.take().and_then(|w| w.join().ok()).flatten();
            self.chart.saving = false;
            self.chart.link_result(updated.is_some());
            if let Some(profile) = updated {
                // Drop any pending read from before the link was saved.
                self.refresh = Refresh::start(self.path.clone());
                self.profile = Some(profile);
            }
            self.cache = None;
        } else if self.writer.is_none() {
            if let Some(update) = self.refresh.as_mut().and_then(Refresh::poll) {
                self.accept(update);
            }
        }
        if self.chart.tracking_incomplete == coverage.can_confirm_idle {
            self.chart.tracking_incomplete = !coverage.can_confirm_idle;
            self.cache = None;
        }
        self.lineage.refresh(scene, coverage);
        let rows = live_rows(
            self.profile.as_ref(),
            scene,
            aliases,
            coverage,
            &self.lineage,
        );
        let looks: HashMap<_, _> = rows
            .iter()
            .filter_map(|r| look(r.id).map(|l| (r.id, l)))
            .collect();
        let cached = self.cache.take().filter(|f| {
            f.scale == scale && f.image.dimensions() == size && f.rows == rows && f.looks == looks
        });
        let frame = cached.unwrap_or_else(|| {
            let image = self
                .chart
                .render(self.profile.as_ref(), &rows, size, scale, |id| {
                    looks.get(&id).copied()
                });
            Frame {
                rows,
                looks,
                scale,
                image,
            }
        });
        &self.cache.insert(frame).image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_panel_reloads_without_reopening_and_keeps_last_valid_view() {
        let d = tempfile::tempdir().unwrap();
        let config = d.path().join("config.toml");
        let master = d.path().join("team.md");
        let text="## Chief\n<!-- office: lead first -->\n**Role:** Founder\n**Scope:** Direction\n## Peer\n<!-- office: partner peer -->\n**Role:** Partner\n**Scope:** Advice\n";
        std::fs::write(
            config.with_file_name(PROFILE_FILE),
            format!(
                "team_file = {}",
                toml::Value::String(master.to_string_lossy().into_owned())
            ),
        )
        .unwrap();
        std::fs::write(&master, text).unwrap();
        let mut panel = Panel::open(&config, Origin::Office);
        let frame = |p: &mut Panel| {
            p.render(
                &SceneState::uniform(1),
                &BTreeMap::new(),
                &Coverage::default(),
                (960, 640),
                1.,
                |_| None,
            )
            .clone()
        };
        let first = frame(&mut panel);
        assert_eq!(panel.profile.as_ref().unwrap().lead.role, "Founder");
        std::fs::write(&master, text.replace("Founder", "Manager")).unwrap();
        panel.refresh_now();
        let changed = frame(&mut panel);
        assert_ne!(first, changed);
        assert_eq!(panel.profile.as_ref().unwrap().lead.role, "Manager");
        std::fs::write(&master, "# Incomplete").unwrap();
        panel.refresh_now();
        assert_eq!(panel.profile.as_ref().unwrap().lead.role, "Manager");
        assert_ne!(changed, frame(&mut panel));
        std::fs::write(&master, text).unwrap();
        panel.refresh_now();
        assert_eq!(first, frame(&mut panel));
    }

    #[test]
    fn close_returns_to_the_opening_surface_even_without_a_team_profile() {
        let dir = tempfile::tempdir().unwrap();
        for origin in [Origin::Office, Origin::Popup] {
            let mut panel = Panel::open(&dir.path().join("config.toml"), origin);
            assert!(panel.profile.is_none());
            panel.refresh_now();
            assert!(
                !panel.chart.unavailable,
                "an optional profile is not a read failure"
            );
            let frame = panel.render(
                &SceneState::uniform(1),
                &BTreeMap::new(),
                &Coverage::default(),
                (720, 480),
                1.,
                |_| None,
            );
            assert_eq!(frame.dimensions(), (720, 480));
            assert_eq!(panel.key(KeyCode::Esc), Some(origin));
        }
    }

    #[test]
    #[ignore = "opt-in render of a local standing chart, never a public fixture"]
    fn render_local_org_chart() {
        let path = std::path::PathBuf::from(
            std::env::var_os("POCKET_OFFICE_ORG_PROOF_PROFILE").expect("select a local profile"),
        );
        let dir = std::path::PathBuf::from(
            std::env::var_os("POCKET_OFFICE_ORG_PROOF_DIR")
                .expect("select a private output directory"),
        );
        let mut panel = Panel::open(&path.with_file_name("config.toml"), Origin::Office);
        assert!(panel.profile.is_some());
        let scene = SceneState::uniform(4);
        for (filename, size) in [
            ("org-chart.png", (1200, 764)),
            ("org-compact.png", (408, 360)),
        ] {
            panel
                .render(
                    &scene,
                    &BTreeMap::new(),
                    &Coverage::default(),
                    size,
                    1.,
                    |_| None,
                )
                .save(dir.join(filename))
                .unwrap();
        }
        // Render an explicitly synthetic example without writing any real session bindings.
        use pixtuoid_core::{AgentEvent, Reducer, Transport};
        let mut scene = SceneState::uniform(4);
        let mut reducer = Reducer::new();
        panel
            .profile
            .as_mut()
            .unwrap()
            .partner
            .sessions
            .push("codex:example-parent".into());
        let id = |s| AgentId::from_parts("codex", s);
        for (key, parent, label) in [
            ("example-parent", None, "Example parent"),
            ("example-helper", Some(id("example-parent")), "Echo"),
            ("example-nested", Some(id("example-helper")), "Delta"),
        ] {
            let agent_id = id(key);
            reducer.apply(
                &mut scene,
                AgentEvent::SessionStart {
                    agent_id,
                    parent_id: parent,
                    source: "codex".into(),
                    session_id: key.into(),
                    cwd: "/example".into(),
                },
                std::time::SystemTime::UNIX_EPOCH,
                Transport::Hook,
            );
            scene.agents.get_mut(&agent_id).unwrap().label = label.into();
        }
        let coverage = Coverage::for_sources(&["codex".to_owned()].into_iter().collect(), &[]);
        panel
            .render(&scene, &BTreeMap::new(), &coverage, (1200, 764), 1., |_| {
                None
            })
            .save(dir.join("org-example-delegation.png"))
            .unwrap();
    }
}
