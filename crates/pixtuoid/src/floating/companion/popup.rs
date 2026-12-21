//! An explicitly opted-in desktop companion. The snapshot path has no feed or file handles.
mod activity;
mod model;
mod paint;

use super::approvals::{Feed, Status};
use super::codex_bridge::Listener;
use crate::floating::tracking::CoverageFeed;
use activity::Activity;
use anyhow::{anyhow, Result};
use model::{Control, Model};
pub(in crate::floating) use paint::snapshot;
use paint::Hit;
use pixtuoid_core::SceneState;
use softbuffer::{Context, Surface};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

pub(super) const SIZE: (u32, u32) = (408, 236);

const FEED_POLL: Duration = Duration::from_secs(2);

fn window_attrs() -> WindowAttributes {
    Window::default_attributes()
        .with_title("Pocket Office · Companion")
        .with_inner_size(LogicalSize::new(SIZE.0, SIZE.1))
        .with_resizable(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_active(false)
}

type SceneFeed = watch::Receiver<Arc<SceneState>>;

pub(in crate::floating) fn create(
    note: PathBuf,
    scene: SceneFeed,
    coverage: CoverageFeed,
) -> Result<Host> {
    // Acquire the relay before creating a native event loop or reading the
    // pin. Reopening an existing companion leaves its focus and timer alone.
    let listener = match Listener::open() {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(error.into()),
        Err(_) => None,
    };
    Ok(from_note(note, listener, scene, coverage))
}

fn read_activity(scene: &mut SceneFeed, coverage: &mut CoverageFeed) -> Activity {
    let coverage = coverage.borrow_and_update();
    if scene.has_changed().is_err() {
        return Activity {
            tracking_unavailable: true,
            ..Activity::default()
        };
    }
    // Don't hold the watch lock while sorting display names; the reducer writes here.
    let latest = Arc::clone(&*scene.borrow_and_update());
    Activity::from_scene(&latest, &coverage)
}

fn from_note(
    note: PathBuf,
    listener: Option<Listener>,
    mut scene: SceneFeed,
    mut coverage: CoverageFeed,
) -> Host {
    let model = Model::reopen(&note);
    let started = Instant::now();
    Host {
        window: None,
        ever_opened: false,
        model,
        feed: Feed::new(),
        activity: read_activity(&mut scene, &mut coverage),
        scene,
        coverage,
        listener,
        status: Status::Unavailable,
        note,
        started,
        last_visual_tick: None,
        next_feed: started,
        mods: ModifiersState::empty(),
        pointer: None,
        preedit: String::new(),
        destination: None,
    }
}

struct Native {
    surface: Surface<Rc<Window>, Rc<Window>>,
    _context: Context<Rc<Window>>,
    win: Rc<Window>,
}

fn corner(
    origin: PhysicalPosition<i32>,
    screen: PhysicalSize<u32>,
    scale: f64,
) -> PhysicalPosition<i32> {
    // Winit's monitor rectangle includes the system menu bar. Leave enough
    // headroom for a notched Mac's menu bar and the native window titlebar.
    const TOP_GAP: u32 = 50;
    const SIDE_GAP: u32 = 20;
    let px = |logical: u32| (f64::from(logical) * scale).round() as i64;
    let x = (i64::from(screen.width) - px(SIZE.0) - px(SIDE_GAP)).max(0);
    let y = px(TOP_GAP).min((i64::from(screen.height) - px(SIZE.1)).max(0));
    let offset =
        |o: i32, d: i64| (i64::from(o) + d).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    PhysicalPosition::new(offset(origin.x, x), offset(origin.y, y))
}

impl Native {
    fn new(el: &ActiveEventLoop, initial: bool) -> Result<Self> {
        let mut attrs = window_attrs();
        if initial {
            if let Some(m) = el
                .primary_monitor()
                .or_else(|| el.available_monitors().next())
            {
                attrs = attrs.with_position(corner(m.position(), m.size(), m.scale_factor()));
            }
        }
        let win = Rc::new(el.create_window(attrs)?);
        let context =
            Context::new(win.clone()).map_err(|e| anyhow!("creating companion display: {e}"))?;
        let surface = Surface::new(&context, win.clone())
            .map_err(|e| anyhow!("creating companion surface: {e}"))?;
        Ok(Self {
            _context: context,
            surface,
            win,
        })
    }
    fn paint(
        &mut self,
        model: &Model,
        status: &Status,
        activity: &Activity,
        now: Duration,
    ) -> Result<()> {
        let size = self.win.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        self.surface
            .resize(w, h)
            .map_err(|e| anyhow!("sizing companion window: {e}"))?;
        let image = paint::render(w.get(), h.get(), model, status, activity, now);
        let mut buf = self
            .surface
            .buffer_mut()
            .map_err(|e| anyhow!("obtaining companion surface: {e}"))?;
        super::copy_rgb(&image, &mut buf)?;
        self.win.pre_present_notify();
        buf.present().map_err(|e| anyhow!("showing companion: {e}"))
    }
}

pub(in crate::floating) struct Host {
    window: Option<Native>,
    ever_opened: bool,
    model: Model,
    scene: SceneFeed,
    coverage: CoverageFeed,
    activity: Activity,
    feed: Feed,
    listener: Option<Listener>,
    status: Status,
    note: PathBuf,
    started: Instant,
    last_visual_tick: Option<(bool, Option<u64>, u64)>,
    next_feed: Instant,
    mods: ModifiersState,
    pointer: Option<PhysicalPosition<f64>>,
    preedit: String,
    destination: Option<Destination>,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::floating) enum Destination {
    Office,
    OrgChart,
    Brain,
}

fn merge(claude: &Status, mut codex: Vec<super::approvals::Request>) -> Status {
    match claude {
        Status::Unavailable if codex.is_empty() => Status::Unavailable,
        Status::Unavailable => Status::Ready(codex),
        Status::Ready(rows) => {
            let mut all = rows.clone();
            all.append(&mut codex);
            Status::Ready(all)
        }
    }
}

impl Host {
    pub(in crate::floating) fn show(&mut self, el: &ActiveEventLoop, focus: bool) -> Result<()> {
        self.refresh_activity();
        if let Some(w) = &self.window {
            w.win.set_visible(true);
        } else {
            self.window = Some(Native::new(el, !self.ever_opened)?);
            self.ever_opened = true;
        }
        if let Some(w) = self.window.as_ref().filter(|_| focus) {
            w.win.focus_window();
        }
        self.next_feed = Instant::now();
        self.redraw();
        Ok(())
    }

    pub(in crate::floating) fn hide(&mut self) {
        if let Some(w) = &self.window {
            w.win.set_visible(false);
        }
        self.feed = Feed::new();
        self.status = Status::Unavailable;
        self.next_feed = Instant::now();
        self.last_visual_tick = None;
    }

    pub(in crate::floating) fn take_destination(&mut self) -> Option<Destination> {
        self.destination.take()
    }

    pub(in crate::floating) fn poll_hidden_relay(&mut self, now: Instant) {
        // The local datagram queue is bounded. Consume completions while the
        // popup is hidden, without restarting the separate Claude status probe.
        if self.listener.is_some() && now >= self.next_feed {
            self.refresh_requests();
            self.next_feed = now + FEED_POLL;
        }
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }
    fn redraw(&self) {
        if let Some(v) = &self.window {
            v.win.request_redraw();
        }
    }
    fn error(&mut self, el: &ActiveEventLoop, e: anyhow::Error) {
        tracing::error!("Vivian companion: {e:#}");
        el.exit();
    }
    fn refresh_requests(&mut self) -> bool {
        let codex = self
            .listener
            .as_mut()
            .map(Listener::requests)
            .unwrap_or_default();
        let next = merge(self.feed.status(), codex);
        let changed = self.status != next;
        self.status = next;
        self.model.page = self.model.page.min(self.pages().saturating_sub(1));
        changed
    }
    fn refresh_activity(&mut self) -> bool {
        if !self.coverage.borrow().has_changed() && matches!(self.scene.has_changed(), Ok(false)) {
            return false;
        }
        let next = read_activity(&mut self.scene, &mut self.coverage);
        if self.activity == next {
            return false;
        }
        self.activity = next;
        self.model.page = self.model.page.min(self.pages().saturating_sub(1));
        true
    }
    fn pages(&self) -> usize {
        paint::detail_pages(&self.activity, &self.status)
    }
    fn page(&mut self, next: bool) {
        self.model.page = if next {
            (self.model.page + 1).min(self.pages().saturating_sub(1))
        } else {
            self.model.page.saturating_sub(1)
        };
    }
    fn ime(&mut self, on: bool) {
        self.preedit.clear();
        if let Some(v) = &self.window {
            v.win.set_ime_allowed(on);
            if on {
                v.win.set_ime_cursor_area(
                    LogicalPosition::new(22., 160.),
                    LogicalSize::new(220., 21.),
                );
            }
        }
    }
    fn act(&mut self, action: Hit) {
        match action {
            Hit::Office => self.destination = Some(Destination::Office),
            Hit::OrgChart => self.destination = Some(Destination::OrgChart),
            Hit::Brain => self.destination = Some(Destination::Brain),
            Hit::Details | Hit::Back => self.model.toggle_details(),
            Hit::Pin => {
                self.model.start_edit();
                self.ime(true);
            }
            Hit::Timer => {
                self.model.focus = Some(Control::Timer);
                let now = self.now();
                self.model.timer.press(now);
            }
            Hit::Save => match self.model.save(&self.note) {
                Ok(()) => self.ime(false),
                Err(_) => self.model.notice = Some("Could not save. Your draft is still here."),
            },
            Hit::Cancel => {
                self.model.edit = None;
                self.model.notice = None;
                self.ime(false);
            }
            Hit::Previous => self.page(false),
            Hit::Next => self.page(true),
        }
        self.redraw();
    }
    fn key(&mut self, key: Key<&str>, input: Option<&str>, repeat: bool) -> bool {
        if let Some(edit) = self.model.edit.as_mut() {
            match key {
                Key::Named(NamedKey::Escape) => self.act(Hit::Cancel),
                Key::Named(NamedKey::Enter) if self.preedit.is_empty() => self.act(Hit::Save),
                Key::Named(NamedKey::Backspace) => edit.backspace(),
                Key::Named(NamedKey::Delete) => edit.delete(),
                Key::Named(NamedKey::ArrowLeft) => edit.step(false),
                Key::Named(NamedKey::ArrowRight) => edit.step(true),
                Key::Named(NamedKey::Home) => edit.jump(false),
                Key::Named(NamedKey::End) => edit.jump(true),
                Key::Character("a" | "A") if self.mods.control_key() || self.mods.super_key() => {
                    edit.select_all()
                }
                _ if self.preedit.is_empty()
                    && !self.mods.control_key()
                    && !self.mods.super_key() =>
                {
                    if let Some(txt) = input {
                        edit.insert(txt);
                    }
                }
                _ => {}
            }
        } else if !repeat {
            if matches!(key, Key::Character("b" | "B")) {
                self.act(Hit::Brain);
                return false;
            }
            if matches!(key, Key::Character("g" | "G")) {
                self.act(Hit::OrgChart);
                return false;
            }
            if matches!(key, Key::Character("o" | "O")) {
                self.act(Hit::Office);
                return false;
            }
            if self.model.details {
                match key {
                    Key::Named(NamedKey::Escape | NamedKey::Enter) | Key::Character("a" | "A") => {
                        self.act(Hit::Back)
                    }
                    Key::Named(NamedKey::ArrowRight) => self.act(Hit::Next),
                    Key::Named(NamedKey::ArrowLeft) => self.act(Hit::Previous),
                    _ => {}
                }
            } else {
                match key {
                    Key::Named(NamedKey::Escape) | Key::Character("q" | "Q") => return true,
                    Key::Character("a" | "A") => self.act(Hit::Details),
                    Key::Character("p" | "P") => self.act(Hit::Pin),
                    Key::Character("f" | "F") => self.act(Hit::Timer),
                    Key::Named(NamedKey::Tab) => {
                        self.model.focus = Some(self.model.focus.map_or(
                            if self.mods.shift_key() {
                                Control::Timer
                            } else {
                                Control::Approvals
                            },
                            |c| c.next(self.mods.shift_key()),
                        ));
                    }
                    Key::Named(NamedKey::Enter | NamedKey::Space) => {
                        self.act(match self.model.focus.unwrap_or(Control::Approvals) {
                            Control::Approvals => Hit::Details,
                            Control::Pin => Hit::Pin,
                            Control::Timer => Hit::Timer,
                        })
                    }
                    _ => {}
                }
            }
        }
        self.redraw();
        false
    }
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_none() {
            match Native::new(el, !self.ever_opened) {
                Ok(native) => {
                    self.ever_opened = true;
                    self.window = Some(native);
                    if self.model.edit.is_some() {
                        self.ime(true);
                    }
                    self.redraw();
                }
                Err(e) => self.error(el, e),
            }
        }
    }
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.window = None;
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|v| v.win.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.redraw(),
            WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
            WindowEvent::Focused(false) => {
                self.mods = ModifiersState::empty();
                self.preedit.clear();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if self.key(
                    event.logical_key.as_ref(),
                    event.text.as_deref(),
                    event.repeat,
                ) {
                    el.exit();
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => self.preedit = text,
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.preedit.clear();
                if let Some(edit) = self.model.edit.as_mut() {
                    edit.insert(&text);
                    self.redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer = Some(position),
            WindowEvent::CursorLeft { .. } => self.pointer = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let (Some(p), Some(v)) = (self.pointer, &self.window) {
                    let size = v.win.inner_size();
                    if let Some(a) = paint::hit(&self.model, size.width, size.height, (p.x, p.y)) {
                        self.act(a);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = self.now();
                self.model.timer.check(now);
                if let Some(v) = &mut self.window {
                    if let Err(e) = v.paint(&self.model, &self.status, &self.activity, now) {
                        self.error(el, e);
                    }
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if self.window.is_none() {
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        // The office's existing SceneChanged event wakes this same loop even
        // while its main window is hidden. No separate source watcher or timer.
        let mut changed = self.refresh_activity();
        if now >= self.next_feed {
            self.feed.refresh();
            changed |= self.refresh_requests();
            self.next_feed = now + FEED_POLL;
        }
        let elapsed = now.duration_since(self.started);
        let before = self.model.timer;
        self.model.timer.check(elapsed);
        changed |= self.model.timer != before;
        let breathing = !self.model.details
            && paint::pose(&self.activity, &self.status) == super::scene::CompanionPose::Nap;
        let mut wake = self.next_feed;
        if breathing {
            wake = wake.min(now + super::scene::until_next_breath(elapsed));
        }
        let seconds = match self.model.timer {
            model::Timer::Running { until } if !self.model.details => {
                let left = until.saturating_sub(elapsed);
                let nanos = left.subsec_nanos();
                let delay = if nanos == 0 {
                    Duration::from_secs(1)
                } else {
                    Duration::from_nanos(u64::from(nanos))
                };
                wake = wake.min(now + delay);
                Some(left.as_secs() + u64::from(nanos != 0))
            }
            _ => None,
        };
        let roster_page = if self.model.details {
            0
        } else {
            paint::roster_page(&self.activity, elapsed)
        };
        let tick = (
            breathing && super::scene::inhale(elapsed),
            seconds,
            roster_page,
        );
        let animation_changed = self.last_visual_tick.replace(tick) != Some(tick);
        if changed || animation_changed {
            self.redraw();
        }
        el.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn coverage(sources: &[&str]) -> CoverageFeed {
        let connected = sources.iter().map(|s| (*s).to_owned()).collect();
        watch::channel(crate::floating::tracking::Coverage::for_sources(
            &connected,
            &[],
        ))
        .1
    }
    fn fixture_host(note: PathBuf, listener: Option<Listener>) -> Host {
        let (_, scene) = watch::channel(Arc::new(SceneState::default()));
        from_note(note, listener, scene, coverage(&[]))
    }
    #[test]
    fn failed_connected_watcher_updates_an_unchanged_office_without_claiming_idle() {
        use crate::floating::tracking::Coverage;
        use pixtuoid_core::source::manager::SourceDeath;
        let connected = ["copilot".to_owned()].into_iter().collect();
        let (health, coverage) = watch::channel(Coverage::for_sources(&connected, &[]));
        let (_office, scene) = watch::channel(Arc::new(SceneState::default()));
        let dir = tempfile::tempdir().unwrap();
        let mut host = from_note(dir.path().join("pin"), None, scene, coverage);
        assert_eq!(
            paint::pose(&host.activity, &host.status),
            super::super::scene::CompanionPose::Nap
        );
        let mut deaths = vec![SourceDeath::new("omp", "watch setup failed")];
        health.send_replace(Coverage::for_sources(&connected, &deaths));
        assert!(
            !host.refresh_activity(),
            "disconnected watcher is irrelevant"
        );
        deaths.push(SourceDeath::new("copilot", "watch setup failed"));
        health.send_replace(Coverage::for_sources(&connected, &deaths));
        assert!(
            host.refresh_activity(),
            "no office event or timer is required"
        );
        assert_eq!(
            paint::pose(&host.activity, &host.status),
            super::super::scene::CompanionPose::Coffee
        );
        assert!(!host.refresh_activity());
    }
    #[test]
    fn popup_follows_the_latest_office_scene_without_starting_the_timer() {
        use pixtuoid_core::{AgentEvent, AgentId, Reducer, Transport};
        use std::time::SystemTime;

        let mut scene = SceneState::uniform(4);
        let mut reducer = Reducer::new();
        let agent = AgentId::from_parts("codex", "synthetic");
        let now = SystemTime::UNIX_EPOCH;
        reducer.apply(
            &mut scene,
            AgentEvent::SessionStart {
                agent_id: agent,
                parent_id: None,
                source: "codex".into(),
                session_id: "synthetic".into(),
                cwd: "/fixture".into(),
            },
            now,
            Transport::Hook,
        );
        scene.agents.get_mut(&agent).unwrap().label = "Vivian".into();
        reducer.apply(
            &mut scene,
            AgentEvent::ActivityStart {
                agent_id: agent,
                tool_use_id: None,
                detail: None,
            },
            now,
            Transport::Hook,
        );
        let (tx, rx) = watch::channel(Arc::new(scene.clone()));
        let dir = tempfile::tempdir().unwrap();
        let mut host = from_note(
            dir.path().join("pin"),
            None,
            rx.clone(),
            coverage(&["codex"]),
        );
        assert_eq!(
            host.activity.working,
            ["Vivian"],
            "already working when popup opened"
        );
        assert_eq!(host.model.timer, model::Timer::Ready);
        reducer.apply(
            &mut scene,
            AgentEvent::Waiting {
                agent_id: agent,
                reason: "input".into(),
            },
            now,
            Transport::Hook,
        );
        tx.send_replace(Arc::new(scene.clone()));
        assert!(host.refresh_activity());
        assert_eq!(host.activity.waiting, ["Vivian"]);
        assert!(host.activity.working.is_empty());
        host.hide();
        reducer.apply(
            &mut scene,
            AgentEvent::ActivityEnd {
                agent_id: agent,
                tool_use_id: None,
            },
            now,
            Transport::Hook,
        );
        reducer.tick(
            &mut scene,
            now + pixtuoid_core::state::reducer::ACTIVE_GRACE_WINDOW,
        );
        tx.send_replace(Arc::new(scene));
        assert!(host.refresh_activity());
        assert_eq!(host.activity, Activity::default());
        assert!(!host.refresh_activity());
        assert_eq!(host.model.timer, model::Timer::Ready);
        let unconfigured = from_note(dir.path().join("unused"), None, rx, coverage(&[]));
        assert!(unconfigured.activity.tracking_unavailable);
        drop(tx);
        assert!(host.refresh_activity());
        assert!(
            host.activity.tracking_unavailable,
            "a stopped tracker is not an idle office"
        );
    }
    #[test]
    fn cold_popup_and_office_round_trip_keep_the_timer_and_saved_pin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("companion-pin.txt");
        std::fs::write(&file, "Saved").unwrap();
        let mut host = fixture_host(file.clone(), None);
        assert_eq!(host.model.pin, "Saved");
        assert!(!host.key(Key::Character("f"), None, false));
        let timer = host.model.timer;
        assert!(matches!(timer, model::Timer::Running { .. }));
        assert!(!host.key(Key::Character("p"), None, false));
        assert!(!host.key(Key::Character("o"), Some("o"), false));
        assert_eq!(
            host.take_destination(),
            None,
            "typing in a note never switches views"
        );
        assert!(!host.key(Key::Named(NamedKey::Enter), None, false));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Savedo");
        assert!(!host.key(Key::Character("O"), None, true));
        assert_eq!(
            host.take_destination(),
            None,
            "holding the shortcut cannot bounce back"
        );
        assert!(!host.key(Key::Character("O"), None, false));
        assert_eq!(host.take_destination(), Some(Destination::Office));
        host.hide();
        assert_eq!(host.model.timer, timer);
        assert_eq!(host.model.pin, "Savedo");
        assert_eq!(host.take_destination(), None);
        let clicked = paint::hit(&host.model, SIZE.0 * 2, SIZE.1 * 2, (640., 30.)).unwrap();
        host.act(clicked);
        assert_eq!(
            host.take_destination(),
            Some(Destination::Office),
            "the Retina button takes the same path as O"
        );
    }
    #[test]
    fn chart_button_and_shortcut_request_the_chart_without_changing_the_pin_or_timer() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = fixture_host(dir.path().join("pin"), None);
        host.key(Key::Character("g"), None, true);
        assert_eq!(host.take_destination(), None);
        host.key(Key::Character("p"), None, false);
        host.key(Key::Character("g"), Some("g"), false);
        assert_eq!(host.take_destination(), None);
        host.key(Key::Named(NamedKey::Escape), None, false);
        host.key(Key::Character("g"), None, false);
        assert_eq!(host.take_destination(), Some(Destination::OrgChart));
        let target = paint::hit(&host.model, SIZE.0 * 2, SIZE.1 * 2, (401., 30.)).unwrap();
        host.act(target);
        assert_eq!(host.take_destination(), Some(Destination::OrgChart));
        assert_eq!(host.take_destination(), None);
    }
    #[test]
    fn brain_shortcut_and_button_open_the_guide_but_typing_in_a_pin_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = fixture_host(dir.path().join("pin"), None);
        host.key(Key::Character("p"), None, false);
        host.key(Key::Character("b"), Some("b"), false);
        assert_eq!(host.take_destination(), None);
        host.key(Key::Named(NamedKey::Escape), None, false);
        host.key(Key::Character("b"), None, false);
        assert_eq!(host.take_destination(), Some(Destination::Brain));
        let target = paint::hit(&host.model, SIZE.0 * 2, SIZE.1 * 2, (660., 254.)).unwrap();
        host.act(target);
        assert_eq!(host.take_destination(), Some(Destination::Brain));
    }
    #[test]
    fn unavailable_feed_never_appears_clear() {
        assert!(matches!(
            merge(&Status::Unavailable, vec![]),
            Status::Unavailable
        ));
        let req = super::super::approvals::Request {
            source: "Codex",
            title: "Waiting for permission".into(),
        };
        assert!(matches!(merge(&Status::Unavailable,vec![req]),Status::Ready(q)if q.len()==1));
    }

    #[cfg(unix)]
    #[test]
    fn while_in_office_the_existing_approval_relay_consumes_request_and_completion() {
        use std::os::unix::{fs::PermissionsExt, net::UnixDatagram};
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let listener = Listener::in_dir(dir.path()).unwrap();
        let sender = UnixDatagram::unbound().unwrap();
        sender.connect(dir.path().join("approvals.sock")).unwrap();
        let mut host = fixture_host(dir.path().join("pin"), Some(listener));
        host.hide();
        let now = Instant::now();
        sender.send(br#"{"event":"Ask","session":"synthetic","call":"example","tool":"Read","project":"demo"}"#).unwrap();
        host.poll_hidden_relay(now);
        assert_eq!(host.pages(), 1);
        sender.send(br#"{"event":"Executed","session":"synthetic","call":"example","tool":null,"project":null}"#).unwrap();
        host.poll_hidden_relay(now + FEED_POLL);
        assert_eq!(
            host.pages(),
            0,
            "a resolved approval cannot reappear after switching back"
        );
        assert!(matches!(host.feed.status(), Status::Unavailable));
    }
    #[test]
    fn popup_stays_on_top_without_asking_to_activate() {
        let a = window_attrs();
        assert!(!a.active);
        assert_eq!(a.window_level, WindowLevel::AlwaysOnTop);
    }
    #[test]
    fn corner_respects_negative_origins_retina_and_small_monitors() {
        let p = corner(
            PhysicalPosition::new(-2500, 20),
            PhysicalSize::new(2400, 1600),
            2.,
        );
        assert!(p.x >= -2500);
        assert_eq!(p.x + 2 * SIZE.0 as i32, -100 - 40);
        assert_eq!(p.y, 120);
        assert_eq!(
            corner(PhysicalPosition::new(7, 9), PhysicalSize::new(200, 90), 1.),
            PhysicalPosition::new(7, 9)
        );
    }
}
