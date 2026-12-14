//! The opt-in Waterfront view subscribes to Codex without binding the normal office's hook endpoint.
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use pixtuoid_core::source::{codex::SOURCE_NAME, EVENT_CHANNEL_CAPACITY};
use pixtuoid_core::state::{SceneState, MAX_FLOORS};
use tokio::sync::{mpsc, watch};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId, WindowLevel},
};

use super::{
    waterfront_art as art,
    waterfront_session::{Observation, VivianState, VivianTracker},
};
use crate::{
    config,
    runtime::{
        driver::{codex_source, reducer_task},
        ConnectedSources, FALLBACK_DESKS,
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Feed {
    Session(VivianState),
    Offline,
}
impl Feed {
    fn state(self) -> VivianState {
        match self {
            Self::Session(state) => state,
            Self::Offline => VivianState::Absent,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Session(VivianState::Working) => "Vivian is working",
            Self::Session(VivianState::Idle) => "Vivian is idle",
            Self::Session(VivianState::Waiting) => "Vivian is waiting",
            Self::Session(VivianState::Absent) => "Waiting for a Codex session",
            Self::Session(VivianState::Ambiguous) => "Multiple chats — use --session THREAD_ID",
            Self::Offline => "Codex activity feed unavailable",
        }
    }
}

/// This explicit launch only observes local Codex activity. It never connects or
/// disconnects sources in the normal office, installs hooks, or persists a palette.
pub fn run_waterfront(session: Option<String>, root: Option<PathBuf>, status: bool) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _guard = rt.enter();
    let source = codex_source(root);
    anyhow::ensure!(source.sessions_root.is_dir(),
        "Codex sessions directory not found: {}. Start Codex first, or pass --codex-sessions-root DIR.", source.sessions_root.display());
    let names = config::load(&config::config_path(), &mut Vec::new()).agent_names;
    let tracker = VivianTracker::new(
        session,
        &names,
        source.sessions_root.clone(),
        Observation::Standalone,
    )
    .context("starting Waterfront's Codex session observer")?;
    let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
    let (scenes, scene) = watch::channel(Arc::new(SceneState::new([FALLBACK_DESKS; MAX_FLOORS])));
    let (_presence, presence_rx) = mpsc::unbounded_channel();
    rt.spawn(reducer_task(
        rx,
        scenes,
        Arc::new(std::array::from_fn(|_| AtomicUsize::new(FALLBACK_DESKS))),
        ConnectedSources::new([SOURCE_NAME.to_owned()].into_iter().collect()),
        names,
        presence_rx,
        None,
    ));
    rt.spawn(async move {
        if let Err(error) = source.watch_existing(tx).await {
            tracing::warn!(%error, "Waterfront's Codex watcher stopped");
        }
    });
    let live = observe(scene, tracker);
    if status {
        rt.block_on(print_status(live))
    } else {
        Studio::run(live, "Waterfront Studio")
    }
}

pub(super) fn show_regular_office(
    scene: watch::Receiver<Arc<SceneState>>,
    session: Option<String>,
    names: &std::collections::BTreeMap<String, String>,
    sessions_root: PathBuf,
) -> Result<()> {
    let tracker = VivianTracker::new(session, names, sessions_root, Observation::RegularOffice)
        .context("observing the regular office's selected Codex root")?;
    Studio::run(
        observe(scene, tracker),
        "Pocket Office · Original art preview",
    )
}

fn observe(
    scene: watch::Receiver<Arc<SceneState>>,
    mut tracker: VivianTracker,
) -> watch::Receiver<Feed> {
    let (publish, live) = watch::channel(Feed::Session(VivianState::Absent));
    // Sampling the latest watch value coalesces tool bursts. The UI and --status
    // consume the same signal; neither reads transcripts or synthesizes activity.
    tokio::spawn(async move {
        const SAMPLE: Duration = Duration::from_millis(250);
        let mut sample = tokio::time::interval(SAMPLE);
        sample.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            sample.tick().await;
            if scene.has_changed().is_err() {
                publish.send_replace(Feed::Offline);
                break;
            }
            let snapshot = scene.borrow().clone();
            let next = Feed::Session(tracker.observe(&snapshot));
            publish.send_if_modified(|current| {
                if *current == next {
                    false
                } else {
                    *current = next;
                    true
                }
            });
        }
    });
    live
}

async fn print_status(mut live: watch::Receiver<Feed>) -> Result<()> {
    loop {
        let current = *live.borrow_and_update();
        println!("{}", current.label());
        anyhow::ensure!(current != Feed::Offline, "Codex source stopped");
        tokio::select! {
            result = live.changed() => result.context("Waterfront activity feed closed")?,
            result = tokio::signal::ctrl_c() => return result.map_err(Into::into),
        }
    }
}

struct Native {
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    _context: softbuffer::Context<Rc<Window>>,
    win: Rc<Window>,
}
struct Studio {
    title: &'static str,
    live: watch::Receiver<Feed>,
    last: Option<Feed>,
    started: Instant,
    close: bool,
    pointer: Option<PhysicalPosition<f64>>,
    frame: Option<u8>,
    native: Option<Native>,
    error: Option<anyhow::Error>,
}
impl Studio {
    fn run(live: watch::Receiver<Feed>, title: &'static str) -> Result<()> {
        let mut builder = EventLoop::builder();
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder
                .with_activation_policy(ActivationPolicy::Accessory)
                .with_activate_ignoring_other_apps(false);
        }
        let mut app = Self {
            title,
            live,
            last: None,
            started: Instant::now(),
            close: false,
            pointer: None,
            frame: None,
            native: None,
            error: None,
        };
        builder.build()?.run_app(&mut app)?;
        app.error.map_or(Ok(()), Err)
    }
    fn open(&mut self, el: &ActiveEventLoop) -> Result<()> {
        const STUDIO_SIZE: (u32, u32) = (560, 360);
        let attrs = Window::default_attributes()
            .with_title(self.title)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_active(false)
            .with_inner_size(LogicalSize::new(STUDIO_SIZE.0, STUDIO_SIZE.1));
        let win = Rc::new(el.create_window(attrs)?);
        let context = softbuffer::Context::new(win.clone()).map_err(|e| anyhow!("{e}"))?;
        let surface =
            softbuffer::Surface::new(&context, win.clone()).map_err(|e| anyhow!("{e}"))?;
        win.request_redraw();
        self.native = Some(Native {
            win,
            _context: context,
            surface,
        });
        Ok(())
    }
    fn paint(&mut self) -> Result<()> {
        let Some(n) = &mut self.native else {
            return Ok(());
        };
        let size = n.win.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        let current = *self.live.borrow();
        let state = current.state();
        if self.last != Some(current) {
            self.started = Instant::now();
            self.last = Some(current);
            if matches!(state, VivianState::Absent | VivianState::Ambiguous) {
                self.close = false;
            }
        }
        n.win
            .set_title(&format!("{} · {}", self.title, current.label()));
        let t = self.started.elapsed();
        let image = if self.close {
            art::render_close(size.width, size.height, state, t)
        } else {
            art::render(size.width, size.height, state, t)
        }?;
        n.surface.resize(w, h).map_err(|e| anyhow!("{e}"))?;
        let mut buffer = n.surface.buffer_mut().map_err(|e| anyhow!("{e}"))?;
        anyhow::ensure!(
            buffer.len() == image.pixels().len(),
            "Waterfront surface changed size"
        );
        for (dst, p) in buffer.iter_mut().zip(image.pixels()) {
            *dst = u32::from_be_bytes([0, p[0], p[1], p[2]]);
        }
        n.win.pre_present_notify();
        buffer.present().map_err(|e| anyhow!("{e}"))?;
        self.frame = Some(art::frame_key(state, t));
        Ok(())
    }
}
impl ApplicationHandler for Studio {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.native.is_none() {
            if let Err(e) = self.open(el) {
                self.error = Some(e);
                el.exit();
            }
        }
    }
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.native = None;
        self.frame = None;
        self.pointer = None;
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.paint() {
                    self.error = Some(e);
                    el.exit();
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.frame = None;
                self.pointer = None;
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer = Some(position),
            WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => self.pointer = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let (Some(n), Some(p)) = (&self.native, self.pointer) {
                    let sz = n.win.inner_size();
                    if self.close
                        || art::vivian_hit(
                            sz.width,
                            sz.height,
                            self.live.borrow().state(),
                            p.x,
                            p.y,
                        )
                    {
                        self.close = !self.close;
                        self.frame = None;
                        n.win.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // The scene can change while the character is sitting still; check the
        // inexpensive watch value without repainting the room on every poll.
        const POLL: Duration = Duration::from_millis(125);
        let current = *self.live.borrow();
        if let Some(n) = &self.native {
            if self.last != Some(current)
                || self.frame != Some(art::frame_key(current.state(), self.started.elapsed()))
            {
                n.win.request_redraw();
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + POLL));
    }
}
