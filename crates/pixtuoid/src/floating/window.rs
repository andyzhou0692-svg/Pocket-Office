//! The illustrated desktop window and the legacy custom-pack window share one event loop.
//! The stock view fits the native painted scene and navigation rail to the window;
//! explicit custom packs still use the low-resolution pack painter. Real source
//! notifications request redraws. A bounded animation tick advances walks between events.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use pixtuoid_core::sprite::format::Pack;
use pixtuoid_core::state::{DaemonLiveness, SceneState, MAX_FLOORS};
use tokio::sync::watch;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, NamedKey};
#[cfg(target_os = "macos")]
use winit::platform::macos::{WindowAttributesExtMacOS, WindowExtMacOS};
use winit::window::{Fullscreen, ResizeDirection, Window, WindowId, WindowLevel};

use super::illustrated_stage::Nav;
use super::offscreen::OfficeRenderer;
use super::org_panel::{Origin, Panel as OrgPanel};
use crate::config::{self, FloatingConfig};
use pixtuoid_scene::floor::{project_display_floor_scene, DisplayFloorRole, FloorMeta};
use pixtuoid_scene::theme::Theme;

/// Wake reasons delivered to the winit loop from the background tokio pipeline.
#[derive(Debug, Clone, Copy)]
pub(crate) enum FloatingEvent {
    /// The reducer published a new scene — repaint.
    SceneChanged,
}

/// The floating window app: window + surface (created lazily on `Resumed`), the office
/// renderer (owns cross-frame caches), the live scene receiver, and the per-floor desk
/// capacity atomics it keeps in sync with the rendered office.
pub(crate) struct FloatingApp {
    companion: Option<super::companion::Host>,
    popup_active: bool,
    startup_error: Option<anyhow::Error>,
    inspector: super::illustrated_inspector::Inspector,
    org: Option<OrgPanel>,
    brain: Option<super::brain_panel::Panel>,
    org_aliases: BTreeMap<String, String>,
    org_sessions: PathBuf,
    illustrated: Option<super::illustrated_stage::Stage>,
    elevator: Option<Elevator>,
    surface_blit: super::illustrated::blit::SurfaceBlit,
    draw_started: Instant,
    first_run: bool,
    coverage: super::tracking::CoverageFeed,
    epoch: Instant,
    title: String,
    office: OfficePresentation,
    #[cfg(target_os = "macos")]
    focus_first_office_frame: bool,
    theme: &'static Theme,
    pack: Pack,
    config_path: PathBuf,
    /// The configured office pets — one is selected per floor (v1 shows floor 0's).
    pets: Vec<pixtuoid_scene::pet::Pet>,
    renderer: OfficeRenderer,
    visual_coworkers: crate::runtime::VisualCoworkers,
    scene_rx: watch::Receiver<Arc<SceneState>>,
    floor_caps: Arc<[AtomicUsize; MAX_FLOORS]>,
    /// The buffer size the capacity atomics were last synced for — capacity only changes
    /// with the window size, so re-sync only on a size change (not every frame).
    last_caps_size: Option<(u16, u16)>,
    /// Latest cursor position (physical px) — for the corner resize hit-test on click.
    cursor: PhysicalPosition<f64>,
    window: Option<Rc<Window>>,
    // softbuffer's `Context` must outlive the `Surface` it spawned, so keep both.
    context: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
}

/// Click within this many physical px of the bottom-right corner = resize, else move.
const RESIZE_CORNER_PX: f64 = 18.0;

/// Animation tick rate WHILE agents are present — motion (walk/breathe) is time-driven.
/// `1000 / 30 = 33ms`, the prior fixed cadence.
const ACTIVE_FPS: u64 = 30;
/// Slow ambient tick when the office is EMPTY — keeps the time-driven ambient layer
/// (clock/weather/lightning/day-night/pet) moving without the 30fps cost of the active path.
const IDLE_AMBIENT_FPS: u64 = 1;
const INSPECTOR_POLL: Duration = Duration::from_millis(100);

fn next_draw(started: Instant, now: Instant, interval: Duration) -> (Instant, bool) {
    let deadline = started + interval;
    if now < deadline {
        (deadline, false)
    } else {
        // A hidden/occluded OS window may decline a requested redraw. Let its
        // next timer wake sleep normally rather than spinning on a past deadline.
        (now + interval, true)
    }
}

fn startup_fullscreen(illustrated: bool) -> Option<Fullscreen> {
    illustrated.then_some(Fullscreen::Borderless(None))
}

#[cfg(target_os = "macos")]
fn mac_observed_fullscreen(native: Option<Fullscreen>, simple: bool) -> Option<Fullscreen> {
    native.or_else(|| startup_fullscreen(simple))
}

#[cfg(target_os = "macos")]
fn initial_mac_window(
    attrs: winit::window::WindowAttributes,
    illustrated: bool,
) -> winit::window::WindowAttributes {
    // Create the saved windowed frame invisibly, then fill this desktop BEFORE
    // showing it. Native fullscreen would open a new, potentially inactive Space.
    attrs
        .with_visible(!illustrated)
        .with_has_shadow(true)
        .with_titlebar_hidden(!illustrated)
}

fn observed_fullscreen(window: &Window) -> Option<Fullscreen> {
    #[cfg(target_os = "macos")]
    return mac_observed_fullscreen(window.fullscreen(), window.simple_fullscreen());
    #[cfg(not(target_os = "macos"))]
    window.fullscreen()
}

fn present_fullscreen(window: &Window, mode: Option<Fullscreen>) {
    #[cfg(target_os = "macos")]
    if window.fullscreen().is_none() {
        // Simple fullscreen covers NSScreen.frame immediately. winit saves the
        // normal frame/style and restores the Dock/menu presentation on exit.
        window.set_simple_fullscreen(mode.is_some());
        return;
    }
    // Also let Escape exit a native fullscreen entered via the green button.
    window.set_fullscreen(mode);
}

struct OfficePresentation {
    windowed: FloatingConfig,
    fullscreen: Option<Fullscreen>,
}

impl OfficePresentation {
    fn new(windowed: FloatingConfig, illustrated: bool) -> Self {
        Self {
            windowed,
            fullscreen: startup_fullscreen(illustrated),
        }
    }

    fn remember(
        &mut self,
        fullscreen: Option<Fullscreen>,
        size: PhysicalSize<u32>,
        scale: f64,
        position: Option<PhysicalPosition<i32>>,
    ) -> bool {
        self.fullscreen = fullscreen;
        let Some((width, height)) = windowed_size(size, scale, self.fullscreen.is_some()) else {
            return false;
        };
        self.windowed = FloatingConfig {
            width,
            height,
            x: position.map(|p| p.x),
            y: position.map(|p| p.y),
            ..self.windowed
        };
        true
    }
}

fn fullscreen_shortcut(key: &Key, panel_open: bool, fullscreen: bool) -> Option<bool> {
    match key {
        Key::Named(NamedKey::F11) => Some(!fullscreen),
        Key::Character(c) if !panel_open && c.eq_ignore_ascii_case("f") => Some(!fullscreen),
        Key::Named(NamedKey::Escape) if !panel_open && fullscreen => Some(false),
        _ => None,
    }
}

fn windowed_size(size: PhysicalSize<u32>, scale: f64, fullscreen: bool) -> Option<(u32, u32)> {
    if fullscreen || size.width == 0 || size.height == 0 {
        return None;
    }
    let logical = size.to_logical::<f64>(scale);
    Some((logical.width.round() as u32, logical.height.round() as u32))
}

fn nav_key(key: &Key) -> Option<Nav> {
    match key {
        Key::Named(NamedKey::ArrowUp | NamedKey::PageUp) => Some(Nav::Up),
        Key::Named(NamedKey::ArrowDown | NamedKey::PageDown) => Some(Nav::Down),
        Key::Character(c) if c == "k" => Some(Nav::Up),
        Key::Character(c) if c == "j" => Some(Nav::Down),
        Key::Named(NamedKey::ArrowRight) => Some(Nav::NextRoom),
        Key::Named(NamedKey::ArrowLeft) => Some(Nav::PrevRoom),
        _ => None,
    }
}

struct Elevator {
    trip: pixtuoid_scene::floor::FloorTransition,
    departed: image::RgbImage,
}

impl Elevator {
    fn paint(&self, into: &mut image::RgbImage, now: SystemTime) {
        // Both images are native room frames. Move only the room; keep the
        // destination controls fixed and clickable once the elevator lands.
        let (w, h) = super::illustrated_room::CANVAS;
        debug_assert_eq!(self.departed.dimensions(), into.dimensions());
        let stride = w as usize * 3;
        let len = stride * h as usize;
        let advance = (self.trip.t(now) * h as f32).round() as usize * stride;
        let left = len - advance;
        let dest = &mut into.as_mut()[..len];
        let from = &self.departed.as_raw()[..len];
        if self.trip.to_floor > self.trip.from_floor {
            dest.copy_within(left..len, 0);
            dest[advance..].copy_from_slice(&from[..left]);
        } else {
            dest.copy_within(..advance, left);
            dest[..left].copy_from_slice(&from[advance..]);
        }
    }
}

impl FloatingApp {
    #[allow(clippy::too_many_arguments)] // flat construction inputs; bundling adds no clarity
    pub(super) fn new(
        cfg: FloatingConfig,
        custom: bool,
        theme: &'static Theme,
        pack: Pack,
        config_path: PathBuf,
        pets: Vec<pixtuoid_scene::pet::Pet>,
        visual_coworker_names: BTreeMap<String, String>,
        scene_rx: watch::Receiver<Arc<SceneState>>,
        floor_caps: Arc<[AtomicUsize; MAX_FLOORS]>,
        first_run: bool,
        coverage: super::tracking::CoverageFeed,
        org_sessions: PathBuf,
    ) -> Self {
        Self {
            companion: None,
            popup_active: false,
            startup_error: None,
            inspector: Default::default(),
            org: None,
            brain: None,
            org_aliases: visual_coworker_names.clone(),
            org_sessions,
            illustrated: (!custom).then(|| {
                super::illustrated_stage::Stage::new(
                    visual_coworker_names.clone(),
                    pets.clone(),
                    pack.clone(),
                )
            }),
            elevator: None,
            surface_blit: Default::default(),
            draw_started: Instant::now(),
            first_run,
            coverage,
            epoch: Instant::now(),
            title: String::new(),
            office: OfficePresentation::new(cfg, !custom),
            #[cfg(target_os = "macos")]
            focus_first_office_frame: false,
            theme,
            pack,
            config_path,
            pets,
            renderer: OfficeRenderer::new(),
            visual_coworkers: crate::runtime::VisualCoworkers::new(visual_coworker_names),
            scene_rx,
            floor_caps,
            last_caps_size: None,
            cursor: PhysicalPosition::new(0.0, 0.0),
            window: None,
            context: None,
            surface: None,
        }
    }

    pub(super) fn finish(self) -> anyhow::Result<()> {
        self.startup_error.map_or(Ok(()), Err)
    }

    fn show_popup(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let first = self.window.is_none();
        if self.companion.is_none() {
            self.companion = Some(super::companion::create(
                self.config_path.with_file_name("companion-pin.txt"),
                self.scene_rx.clone(),
                self.coverage.clone(),
            )?);
        }
        if let Some(popup) = self.companion.as_mut() {
            popup.show(event_loop, !first)?;
        }
        self.persist_geometry();
        self.popup_active = true;
        if let Some(window) = self.window.take() {
            // The Dock/menu visibility belongs to the process, not the window.
            #[cfg(target_os = "macos")]
            if window.simple_fullscreen() {
                window.set_simple_fullscreen(false);
            }
            window.set_visible(false);
            self.surface = None;
            self.context = None;
        }
        Ok(())
    }

    fn restore_office(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(popup) = self.companion.as_mut() {
            popup.hide();
        }
        self.popup_active = false;
        self.title.clear();
        self.resumed(event_loop);
        #[cfg(not(target_os = "macos"))]
        if let Some(window) = self.window.as_ref() {
            window.focus_window();
        }
    }

    fn open_org(&mut self, origin: Origin) {
        self.org = Some(
            OrgPanel::open(&self.config_path, origin).with_sessions(self.org_sessions.clone()),
        );
        self.elevator = None;
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn open_brain(&mut self, origin: Origin) {
        self.brain = Some(super::brain_panel::Panel::open(&self.config_path, origin));
        self.elevator = None;
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn brain_input(&mut self, close: Option<Origin>, event_loop: &ActiveEventLoop) {
        if let Some(origin) = close {
            self.brain = None;
            if origin == Origin::Popup {
                self.try_show_popup(event_loop);
            }
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn org_input(&mut self, close: Option<Origin>, event_loop: &ActiveEventLoop) {
        if let Some(origin) = close {
            self.org = None;
            if origin == Origin::Popup {
                self.try_show_popup(event_loop);
            }
        } else if let Some(org) = self.org.as_mut() {
            // A profile write may fsync; never hold the reducer watch lock over disk I/O.
            let scene = Arc::clone(&self.scene_rx.borrow());
            let coverage = self.coverage.borrow().clone();
            org.apply_link(&scene, &self.org_aliases, &coverage);
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn try_show_popup(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(e) = self.show_popup(event_loop) {
            tracing::warn!("could not open Vivian's popup: {e:#}");
            if let Some(w) = self.window.as_ref() {
                w.set_title("Popup unavailable · close any older Vivian popup and press O");
            }
        }
    }

    /// Persist the current window geometry into `[floating]` (best-effort — a save error
    /// must not block quitting). Size is stored LOGICAL (HiDPI-stable); position PHYSICAL.
    fn persist_geometry(&mut self) {
        // Never substitute a display-sized fullscreen surface for the user's
        // restored window rectangle in [floating].
        if !self.remember_geometry() {
            return;
        }
        let rect = self.office.windowed;
        if let Err(e) =
            config::save_floating(&self.config_path, rect.width, rect.height, rect.x, rect.y)
        {
            tracing::warn!("pixtuoid floating: could not persist window geometry: {e}");
        }
    }

    fn remember_geometry(&mut self) -> bool {
        self.window.as_ref().is_some_and(|w| {
            self.office.remember(
                observed_fullscreen(w),
                w.inner_size(),
                w.scale_factor(),
                w.outer_position().ok(),
            )
        })
    }

    fn navigate(&mut self, nav: Nav) {
        let now = SystemTime::now();
        if self.elevator.as_ref().is_some_and(|e| !e.trip.is_done(now)) {
            return;
        }
        let Some(stage) = self.illustrated.as_mut() else {
            return;
        };
        let old = nav
            .is_floor()
            .then(|| stage.frame(&self.scene_rx.borrow(), now, self.theme));
        let Some((from, to)) = stage.navigate(nav) else {
            return;
        };
        self.elevator = old.and_then(|frame| {
            super::illustrated::render(
                &frame,
                self.epoch.elapsed().as_millis() as u64,
                self.first_run,
            )
            .ok()
            .map(|departed| Elevator {
                departed,
                trip: pixtuoid_scene::floor::FloorTransition::new(from, to, now),
            })
        });
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn handle_fullscreen(&mut self, key: &Key) -> bool {
        let Some(window) = self
            .window
            .as_ref()
            .filter(|_| self.illustrated.is_some())
            .cloned()
        else {
            return false;
        };
        let Some(enter) = fullscreen_shortcut(
            key,
            self.org.is_some() || self.brain.is_some() || self.inspector.title().is_some(),
            observed_fullscreen(&window).is_some(),
        ) else {
            return false;
        };
        if enter {
            self.persist_geometry();
        }
        present_fullscreen(&window, startup_fullscreen(enter));
        true
    }

    /// Fit the authored rooms to the window, or upscale the smaller custom-pack sprites.
    fn redraw(&mut self) {
        self.draw_started = Instant::now();
        // Clone the Rc to release the `self.window` borrow before touching `self.surface`.
        let Some(window) = self.window.clone() else {
            return;
        };
        let size = window.inner_size();
        let (win_w, win_h) = (size.width, size.height);
        let (Some(nw), Some(nh)) = (NonZeroU32::new(win_w), NonZeroU32::new(win_h)) else {
            return; // a 0-area window: nothing to draw
        };
        if let Some(stage) = self.illustrated.as_mut() {
            let now = SystemTime::now();
            let frame = stage.frame(&self.scene_rx.borrow(), now, self.theme);
            let panel = self
                .org
                .as_ref()
                .map(|_| "Org chart")
                .or_else(|| self.brain.as_ref().map(|_| "Second Brain"))
                .or_else(|| self.inspector.title());
            let title = panel.map_or_else(
                || super::illustrated::window_title(&frame, self.first_run),
                |tab| format!("Pocket Office · {tab}"),
            );
            if self.title != title {
                window.set_title(&title);
                self.title = title;
            }
            if self.elevator.as_ref().is_some_and(|e| e.trip.is_done(now)) {
                self.elevator = None;
            }
            let room_image;
            let (image, (l, t, w, h)) = if let Some(org) = self.org.as_mut() {
                let scene = Arc::clone(&self.scene_rx.borrow());
                let coverage = self.coverage.borrow().clone();
                (
                    org.render(
                        &scene,
                        &self.org_aliases,
                        &coverage,
                        (win_w, win_h),
                        window.scale_factor(),
                        |id| stage.look(id),
                    ),
                    (0, 0, win_w, win_h),
                )
            } else if let Some(brain) = self.brain.as_mut() {
                (
                    brain.render((win_w, win_h), window.scale_factor()),
                    (0, 0, win_w, win_h),
                )
            } else if panel.is_some() {
                (
                    self.inspector.render(
                        &self.scene_rx.borrow(),
                        (win_w, win_h),
                        window.scale_factor(),
                    ),
                    (0, 0, win_w, win_h),
                )
            } else {
                let mut image = match super::illustrated::render(
                    &frame,
                    self.epoch.elapsed().as_millis() as u64,
                    self.first_run,
                ) {
                    Ok(img) => img,
                    Err(e) => {
                        tracing::error!("illustrated office: {e:#}");
                        return;
                    }
                };
                if let Some(e) = &self.elevator {
                    e.paint(&mut image, now);
                }
                room_image = image;
                (&room_image, super::illustrated::viewport(win_w, win_h))
            };
            let Some(surface) = self.surface.as_mut() else {
                return;
            };
            if surface.resize(nw, nh).is_err() {
                return;
            }
            let Ok(mut dst) = surface.buffer_mut() else {
                return;
            };
            if dst.len() != win_w as usize * win_h as usize {
                return;
            }
            self.surface_blit
                .paint(image, &mut dst, win_w as usize, (l, t, w, h));
            window.pre_present_notify();
            let _ = dst.present();
            return;
        }
        // Office buffer = window / SCALE (kept ~OFFICE_TARGET_H tall → chunky sprites).
        // The ONE projection helper, shared with the boot seed so the two can't drift.
        let (scale, buf_w, buf_h) = super::offscreen::window_buffer_geometry(win_w, win_h);
        // Keep the reducer's desk capacity in lockstep with the office actually rendered at
        // this BUFFER size (authority = the layout's home-desk count, same as the TUI).
        if self.last_caps_size != Some((buf_w, buf_h)) {
            sync_floor_caps(&self.floor_caps, buf_w, buf_h);
            self.last_caps_size = Some((buf_w, buf_h));
        }
        // Arc clone releases the watch borrow before the (mutable) renderer borrow.
        let scene = self.scene_rx.borrow().clone();
        let now = SystemTime::now();
        let render_scene = self.visual_coworkers.render_scene(&scene, now);
        let projected_scene = project_display_floor_scene(&render_scene, DisplayFloorRole::Trading);
        let floor_meta =
            FloorMeta::for_display_floor(0, pixtuoid_scene::floor::num_floors(&render_scene));
        let floor_pet =
            pixtuoid_scene::pet::select_pet_for_floor(floor_meta.floor_seed, &self.pets);
        let office = self.renderer.render(
            &projected_scene,
            &self.pack,
            self.theme,
            now,
            buf_w,
            buf_h,
            floor_meta,
            floor_pet,
        );
        // Collect office pixels (release the `self.renderer` borrow) as `0x00RRGGBB`.
        let (ow, oh) = (office.width() as usize, office.height() as usize);
        let opx: Vec<u32> = office
            .as_slice()
            .iter()
            .map(|p| super::offscreen::pack_xrgb(*p))
            .collect();

        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        if surface.resize(nw, nh).is_err() {
            return;
        }
        let Ok(mut sb) = surface.buffer_mut() else {
            return;
        };
        // Nearest-neighbor upscale opx (ow×oh) → the window (win_w×win_h). Source indices
        // are clamped so the integer-division remainder edge repeats the last office pixel.
        let (win_w, win_h, scale) = (win_w as usize, win_h as usize, scale as usize);
        if ow == 0 || oh == 0 || sb.len() < win_w * win_h {
            return; // nothing rendered / a transient resize race — skip this frame
        }
        for wy in 0..win_h {
            let src_row = (wy / scale).min(oh - 1) * ow;
            let dst_row = wy * win_w;
            for wx in 0..win_w {
                sb[dst_row + wx] = opx[src_row + (wx / scale).min(ow - 1)];
            }
        }
        // Name badges + the neon wall board, drawn POST-upscale at native surface res
        // (crisp anti-aliased Monaspace Neon) using the same layout/route state the office
        // pass just used. Badges are a fixed caption height; the board scales with the panel.
        let labels = self.renderer.labels(&projected_scene, now);
        super::offscreen::paint_labels_into_surface(
            &mut sb,
            win_w,
            win_h,
            &labels,
            scale as i32,
            self.theme,
        );
        let board = self.renderer.board(&scene, now);
        super::offscreen::paint_wall_board_into_surface(
            &mut sb,
            win_w,
            win_h,
            &board,
            scale as i32,
            self.theme,
        );
        window.pre_present_notify();
        let _ = sb.present();
    }
}

/// Sync the per-floor desk-capacity atomics to the office layout at `buf_w`×`buf_h` —
/// the authority is the layout's `home_desks` count (mirrors the TUI's per-frame sync,
/// `tui/mod.rs`). `store` (not `fetch_max`): floating tracks its window exactly, so a shrink
/// lowers capacity (excess agents become invisible-but-alive, like the TUI on shrink).
fn sync_floor_caps(floor_caps: &[AtomicUsize; MAX_FLOORS], buf_w: u16, buf_h: u16) {
    for (floor_idx, cap) in floor_caps.iter().enumerate() {
        let seed = pixtuoid_scene::floor::operational_floor_seed(floor_idx);
        let capacity = pixtuoid_scene::floor::floor_capacity(buf_w, buf_h, seed);
        cap.store(capacity, Ordering::Relaxed);
    }
}

/// Does the saved window rect `(x, y, w, h)` overlap ANY currently-connected monitor?
/// Thin winit binding over the pure [`super::geometry::window_visible_on_monitors`] (the
/// overlap logic + empty-list guard is unit-tested there; this just pulls the monitor rects).
fn position_on_a_monitor(event_loop: &ActiveEventLoop, x: i32, y: i32, w: u32, h: u32) -> bool {
    super::geometry::window_visible_on_monitors(
        (x, y, w, h),
        event_loop.available_monitors().map(|m| {
            let (pos, size) = (m.position(), m.size());
            (pos.x, pos.y, size.width, size.height)
        }),
    )
}

impl ApplicationHandler<FloatingEvent> for FloatingApp {
    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.popup_active {
            if let Err(e) = self.show_popup(event_loop) {
                self.startup_error = Some(e.context("opening Vivian’s popup"));
                event_loop.exit();
            }
            return;
        }
        if self.window.is_some() {
            return; // already created — a re-resume must not spawn a second window
        }
        let rect = self.office.windowed;
        let mut attrs = Window::default_attributes()
            .with_title("Pocket Office")
            .with_decorations(self.illustrated.is_some())
            .with_resizable(true)
            .with_window_level(if self.illustrated.is_some() {
                WindowLevel::Normal
            } else {
                WindowLevel::AlwaysOnTop
            })
            .with_inner_size(LogicalSize::new(rect.width as f64, rect.height as f64))
            .with_min_inner_size(LogicalSize::new(
                config::FLOATING_MIN_W as f64,
                config::FLOATING_MIN_H as f64,
            ));
        // Restore the saved position (physical px) ONLY if it still lands on a currently
        // connected monitor; else let the OS place it. A window last closed on a now-
        // disconnected monitor would otherwise restore fully off-screen and be
        // unrecoverable (frameless + no taskbar + always-on-top → no way to drag it back).
        if let (Some(x), Some(y)) = (rect.x, rect.y) {
            if position_on_a_monitor(event_loop, x, y, rect.width, rect.height) {
                attrs = attrs.with_position(PhysicalPosition::new(x, y));
            }
        }
        let mode = self.office.fullscreen.clone().map(|mode| match mode {
            Fullscreen::Borderless(Some(ref prior))
                if !event_loop.available_monitors().any(|m| m == *prior) =>
            {
                Fullscreen::Borderless(None)
            }
            other => other,
        });
        #[cfg(target_os = "macos")]
        {
            attrs = initial_mac_window(attrs, self.illustrated.is_some());
        }
        #[cfg(target_os = "windows")]
        {
            // Keep legacy overlays out of the taskbar; the full office is a primary window.
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_skip_taskbar(self.illustrated.is_none());
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                tracing::error!("pixtuoid floating: failed to create window: {e}");
                event_loop.exit();
                return;
            }
        };
        if mode.is_some() {
            present_fullscreen(&window, mode);
        }
        #[cfg(target_os = "macos")]
        if self.illustrated.is_some() {
            window.set_visible(true);
            self.focus_first_office_frame = true;
        }
        let context = match softbuffer::Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("pixtuoid floating: failed to create softbuffer context: {e}");
                event_loop.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("pixtuoid floating: failed to create softbuffer surface: {e}");
                event_loop.exit();
                return;
            }
        };
        // `cfg.opacity` is parsed + clamped but NOT applied in v1: winit 0.30 exposes no
        // per-window opacity, and softbuffer writes opaque XRGB (no alpha). Honest no-op —
        // real translucency needs a native shim or a wgpu surface (deferred, see spec §11).
        window.request_redraw();
        self.window = Some(window);
        self.context = Some(context);
        self.surface = Some(surface);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: FloatingEvent) {
        match event {
            FloatingEvent::SceneChanged => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.popup_active {
            if let Some(popup) = self.companion.as_mut() {
                popup.window_event(event_loop, window_id, event);
                if let Some(dest) = popup.take_destination() {
                    match dest {
                        super::companion::Destination::OrgChart => self.open_org(Origin::Popup),
                        super::companion::Destination::Brain => self.open_brain(Origin::Popup),
                        super::companion::Destination::Office => {}
                    }
                    self.restore_office(event_loop);
                }
            }
            return;
        }
        if self.window.as_ref().is_none_or(|w| w.id() != window_id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.persist_geometry();
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => {
                self.redraw();
                #[cfg(target_os = "macos")]
                if std::mem::take(&mut self.focus_first_office_frame) {
                    if let Some(window) = &self.window {
                        // Application activation during launch can precede a key
                        // window. Present once, then leave later Cmd-Tab alone.
                        if let Ok(pid) = i32::try_from(std::process::id()) {
                            crate::focus::activate_os(pid);
                        }
                        window.focus_window();
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                if self.handle_fullscreen(&event.logical_key) {
                    return;
                }
                if let Some(brain) = self.brain.as_mut() {
                    if let Some(key) = super::illustrated_inspector::input(&event.logical_key) {
                        let close = brain.key(key);
                        self.brain_input(close, event_loop);
                    }
                    return;
                }
                if let Some(org) = self.org.as_mut() {
                    if let Some(key) = super::illustrated_inspector::input(&event.logical_key) {
                        let close = org.key(key);
                        self.org_input(close, event_loop);
                    }
                    return;
                }
                if self.illustrated.is_some()
                    && self.inspector.title().is_none()
                    && matches!(event.logical_key.as_ref(), Key::Character("b" | "B"))
                {
                    self.open_brain(Origin::Office);
                    return;
                }
                if self.illustrated.is_some()
                    && self.inspector.title().is_none()
                    && matches!(event.logical_key.as_ref(), Key::Character("g" | "G"))
                {
                    self.open_org(Origin::Office);
                    return;
                }
                if self.illustrated.is_some()
                    && self
                        .inspector
                        .key(&event.logical_key, &self.scene_rx.borrow())
                {
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                    return;
                }
                if let Some(nav) = nav_key(&event.logical_key) {
                    self.navigate(nav);
                } else if self.illustrated.is_some()
                    && matches!(event.logical_key.as_ref(), Key::Character("o" | "O"))
                {
                    self.try_show_popup(event_loop);
                }
            }
            WindowEvent::Resized(_) => {
                self.remember_geometry();
                self.elevator = None;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::Moved(_) => {
                self.remember_geometry();
            }
            WindowEvent::CursorMoved { position, .. } => self.cursor = position,
            WindowEvent::MouseWheel { delta, .. } if self.org.is_some() || self.brain.is_some() => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y,
                };
                if y.abs() > 0. {
                    let rows = if y > 0. { -1 } else { 1 };
                    if let Some(org) = self.org.as_mut() {
                        org.scroll(rows);
                    }
                    if let Some(brain) = self.brain.as_mut() {
                        brain.scroll(rows);
                    }
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(brain) = self.brain.as_mut() {
                    let close = brain.click(self.cursor.x, self.cursor.y);
                    self.brain_input(close, event_loop);
                    return;
                }
                if let Some(org) = self.org.as_mut() {
                    let close = org.click(self.cursor.x, self.cursor.y);
                    self.org_input(close, event_loop);
                    return;
                }
                if self.inspector.title().is_some() {
                    return;
                }
                // Frameless: a left-press drags the window, EXCEPT near the bottom-right
                // corner, which resizes (the OS takes over until release). Errors are
                // non-fatal (some platforms refuse outside a real press).
                if let Some(window) = &self.window {
                    let size = window.inner_size();
                    if self.illustrated.is_some() {
                        if let Some(nav) = super::illustrated::nav_at(
                            size.width,
                            size.height,
                            self.cursor.x,
                            self.cursor.y,
                        ) {
                            self.navigate(nav);
                        } else if super::illustrated::org_at(
                            size.width,
                            size.height,
                            self.cursor.x,
                            self.cursor.y,
                        ) {
                            self.open_org(Origin::Office);
                        } else if super::illustrated::brain_at(
                            size.width,
                            size.height,
                            self.cursor.x,
                            self.cursor.y,
                        ) {
                            self.open_brain(Origin::Office);
                        } else if !self.first_run
                            && super::illustrated::popup_at(
                                size.width,
                                size.height,
                                self.cursor.x,
                                self.cursor.y,
                            )
                        {
                            self.try_show_popup(event_loop);
                        }
                        return;
                    }
                    let near_corner = super::geometry::near_resize_corner(
                        (self.cursor.x, self.cursor.y),
                        (size.width, size.height),
                        RESIZE_CORNER_PX,
                    );
                    let _ = if near_corner {
                        window.drag_resize_window(ResizeDirection::SouthEast)
                    } else {
                        window.drag_window()
                    };
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(popup) = self.companion.as_mut() {
            if self.popup_active {
                popup.about_to_wait(event_loop);
                return;
            }
            popup.poll_hidden_relay(Instant::now());
        }
        // Real and render-only agents animate continuously (walk/breathe — time-driven), so
        // tick ~30fps WHILE either can be drawn. When the office is EMPTY because it has no
        // real agents and no free desk for a visual coworker, we don't go fully idle: the
        // time-driven AMBIENT layer (clock hands, weather cycle, lightning, day/night
        // lighting, the wandering pet) still advances, so a 0fps idle would freeze it and
        // an empty-office window would look dead/broken. Drop to a slow ~1fps ambient tick
        // instead — enough to keep the office alive while preserving the CPU-saving intent
        // (nowhere near the 30fps agents-present path). A LIVE gateway daemon (the OpenClaw
        // lobster) lives in `daemons`, not `agents`, and is a time-driven WANDERING mascot
        // — not slow ambient decor — so it keeps the 30fps path unless every daemon is Down
        // (a Down daemon is gone/leaving within MASCOT_LEAVE_MS, not a sustained wanderer, so
        // it stays on the ambient tick — same brief terminal transition as before this change).
        let scene = self.scene_rx.borrow();
        let office_idle = scene.agents.is_empty()
            && scene.next_free_desk().is_none()
            && scene
                .daemons()
                .values()
                .all(|d| d.liveness == DaemonLiveness::Down);
        let next_tick = if let Some(brain) = &self.brain {
            brain.next_tick()
        } else if self.org.is_some() {
            // State events still wake the window immediately. An open chart has no room animation.
            super::org_panel::POLL
        } else if self.inspector.title().is_some() {
            // Poll the inspector's local async results independently of room animation.
            INSPECTOR_POLL
        } else if self.elevator.is_some() || self.illustrated.is_some() {
            // A held walking cel still changes position between its authored frames.
            Duration::from_millis(1000 / ACTIVE_FPS)
        } else if office_idle {
            Duration::from_millis(1000 / IDLE_AMBIENT_FPS)
        } else {
            Duration::from_millis(1000 / ACTIVE_FPS)
        };
        drop(scene);
        // A cursor event may wake winit before the timer. Never postpone an
        // animation frame each time the user moves the mouse.
        let (deadline, due) = next_draw(self.draw_started, Instant::now(), next_tick);
        if due {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
    }
}

#[cfg(test)]
mod elevator_tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use pixtuoid_scene::floor::FloorTransition;

    #[test]
    fn pointer_activity_does_not_restart_the_frame_interval() {
        let start = Instant::now();
        let tick = Duration::from_millis(1000 / ACTIVE_FPS);
        let due = start + tick;
        assert_eq!(next_draw(start, start + tick / 3, tick), (due, false));
        assert_eq!(next_draw(start, start + tick / 2, tick), (due, false));
        assert_eq!(next_draw(start, due, tick), (due + tick, true));
    }

    #[test]
    fn regular_office_starts_fullscreen_but_legacy_custom_pack_stays_windowed() {
        assert!(matches!(
            startup_fullscreen(true),
            Some(Fullscreen::Borderless(None))
        ));
        assert_eq!(startup_fullscreen(false), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_office_uses_the_current_desktop_and_tracks_both_fullscreen_styles() {
        let fullscreen = startup_fullscreen(true);
        let attrs = initial_mac_window(Window::default_attributes(), true);
        assert!(attrs.fullscreen.is_none(), "must not create a second Space");
        assert!(
            !attrs.visible,
            "do not flash a small window before presentation"
        );
        assert_eq!(mac_observed_fullscreen(None, true), fullscreen);
        assert_eq!(
            mac_observed_fullscreen(fullscreen.clone(), false),
            fullscreen
        );
        assert_eq!(mac_observed_fullscreen(None, false), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn first_fullscreen_exit_does_not_replace_the_saved_windowed_rect_with_the_screen() {
        let saved = FloatingConfig {
            width: 850,
            height: 642,
            x: Some(-16),
            y: Some(60),
            opacity: 1.0,
        };
        let mut office = OfficePresentation::new(saved, true);
        assert!(!office.remember(
            mac_observed_fullscreen(None, true),
            PhysicalSize::new(3200, 2000),
            2.,
            Some(PhysicalPosition::new(0, 0))
        ));
        assert_eq!(office.windowed, saved);
        assert!(office.fullscreen.is_some());
    }

    #[test]
    fn only_windowed_geometry_is_saved_and_uses_logical_size() {
        let monitor = PhysicalSize::new(3024, 1964);
        assert_eq!(windowed_size(monitor, 2., true), None);
        let window = PhysicalSize::new(1800, 1200);
        assert_eq!(windowed_size(window, 2., false), Some((900, 600)));
        assert_eq!(windowed_size(PhysicalSize::new(0, 0), 2., false), None);
    }

    #[test]
    fn popup_round_trips_use_the_last_real_office_presentation() {
        let startup = FloatingConfig {
            width: 350,
            height: 250,
            x: Some(14),
            y: Some(6),
            opacity: 0.9,
        };
        let mut state = OfficePresentation::new(startup, true);
        assert!(state.fullscreen.is_some());
        assert_eq!(state.windowed, startup);
        assert!(OfficePresentation::new(startup, false).fullscreen.is_none());
        // The user exits fullscreen, moves and resizes the office, then presses O.
        assert!(state.remember(
            None,
            PhysicalSize::new(2000, 1360),
            2.,
            Some(PhysicalPosition::new(-200, 71))
        ));
        let restored = FloatingConfig {
            width: 1000,
            height: 680,
            x: Some(-200),
            y: Some(71),
            ..startup
        };
        assert_eq!(state.windowed, restored);
        assert!(state.fullscreen.is_none());
        // A subsequent fullscreen→popup→office trip must not overwrite the rectangle.
        assert!(!state.remember(
            Some(Fullscreen::Borderless(None)),
            PhysicalSize::new(3024, 1964),
            2.,
            Some(PhysicalPosition::new(0, 0))
        ));
        assert!(state.fullscreen.is_some());
        assert_eq!(state.windowed, restored);
    }

    #[test]
    fn fullscreen_shortcuts_dont_steal_panel_navigation_or_search_text() {
        for full in [true, false] {
            for key in [Key::Named(NamedKey::F11), Key::Character("f".into())] {
                assert_eq!(fullscreen_shortcut(&key, false, full), Some(!full));
            }
            assert_eq!(
                fullscreen_shortcut(&Key::Named(NamedKey::F11), true, full),
                Some(!full)
            );
            for modal_key in [Key::Named(NamedKey::Escape), Key::Character("f".into())] {
                assert_eq!(fullscreen_shortcut(&modal_key, true, full), None);
            }
            assert_eq!(
                fullscreen_shortcut(&Key::Named(NamedKey::Tab), false, full),
                None
            );
        }
        assert_eq!(
            fullscreen_shortcut(&Key::Named(NamedKey::Escape), false, true),
            Some(false)
        );
        assert_eq!(
            fullscreen_shortcut(&Key::Named(NamedKey::Escape), false, false),
            None
        );
    }

    #[test]
    fn arrows_page_keys_and_vi_keys_match_the_building() {
        for key in [
            Key::Named(NamedKey::ArrowUp),
            Key::Named(NamedKey::PageUp),
            Key::Character("k".into()),
        ] {
            assert_eq!(nav_key(&key), Some(Nav::Up));
        }
        for key in [
            Key::Named(NamedKey::ArrowDown),
            Key::Named(NamedKey::PageDown),
            Key::Character("j".into()),
        ] {
            assert_eq!(nav_key(&key), Some(Nav::Down));
        }
        assert_eq!(
            nav_key(&Key::Named(NamedKey::ArrowLeft)),
            Some(Nav::PrevRoom)
        );
        assert_eq!(
            nav_key(&Key::Named(NamedKey::ArrowRight)),
            Some(Nav::NextRoom)
        );
        assert_eq!(nav_key(&Key::Named(NamedKey::Space)), None);
    }

    #[test]
    fn upper_room_enters_from_above_and_lower_room_from_below_without_moving_the_rail() {
        let old = Rgb([42u8, 0, 0]);
        let new = Rgb([0u8, 42, 0]);
        let (w, h) = super::super::illustrated::SIZE;
        let room_h = super::super::illustrated_room::CANVAS.1;
        let start = SystemTime::UNIX_EPOCH;
        for (from, to, upper, lower) in [(0, 1, new, old), (1, 0, old, new)] {
            let mut dest = RgbImage::from_pixel(w, h, new);
            let e = Elevator {
                trip: FloorTransition::new(from, to, start),
                departed: RgbImage::from_pixel(w, h, old),
            };
            e.paint(
                &mut dest,
                start + Duration::from_millis(e.trip.duration_ms / 2),
            );
            assert_eq!(*dest.get_pixel(0, room_h / 4), upper);
            assert_eq!(*dest.get_pixel(0, 3 * room_h / 4), lower);
            assert_eq!(*dest.get_pixel(0, room_h), new);
        }
    }

    #[test]
    fn elevator_composes_the_actual_stage_without_scrolling_its_controls() {
        use super::super::{illustrated, illustrated_stage::Stage};
        let scene = SceneState::uniform(16);
        let pack = pixtuoid_scene::embedded_pack::load_sprite_pack(None).unwrap();
        let mut stage = Stage::new(BTreeMap::new(), Vec::new(), pack);
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let observe = |stage: &mut Stage| {
            illustrated::render(
                &stage.frame(&scene, start, &pixtuoid_scene::theme::GOLDMAN),
                0,
                false,
            )
            .unwrap()
        };
        let _ = observe(&mut stage);
        stage.navigate(Nav::Up).unwrap();
        let standard = observe(&mut stage);
        let (from, to) = stage.navigate(Nav::Up).unwrap();
        let executive = observe(&mut stage);
        let e = Elevator {
            trip: FloorTransition::new(from, to, start),
            departed: standard,
        };
        let mut midpoint = executive.clone();
        e.paint(
            &mut midpoint,
            start + Duration::from_millis(e.trip.duration_ms / 2),
        );
        let (w, h) = super::super::illustrated_room::CANVAS;
        let x = w / 3;
        assert_eq!(
            midpoint.get_pixel(x, h / 4),
            executive.get_pixel(x, 3 * h / 4)
        );
        assert_eq!(
            midpoint.get_pixel(x, 3 * h / 4),
            e.departed.get_pixel(x, h / 4)
        );
        let rail = (w * h * 3) as usize;
        assert_eq!(midpoint.as_raw()[rail..], executive.as_raw()[rail..]);
        if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
            midpoint
                .save(std::path::PathBuf::from(dir).join("office-elevator.png"))
                .unwrap();
        }
    }
}
