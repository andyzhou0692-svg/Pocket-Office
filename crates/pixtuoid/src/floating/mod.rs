//! The default graphical office. It shares the terminal's source construction, reducer,
//! and floor simulation. The stock window composites registered Waterfront illustrations;
//! custom sprite packs retain their own pixel painter. All window code stays in the binary.

mod companion;
mod geometry;
mod illustrated;
mod illustrated_cast;
mod illustrated_inspector;
mod illustrated_room;
mod illustrated_stage;
pub mod offscreen;
mod waterfront;
mod waterfront_art;
mod waterfront_session;
mod window;
pub use waterfront::run_waterfront;
pub(crate) const ILLUSTRATED_WINDOW_SIZE: (u32, u32) = illustrated::SIZE;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use anyhow::{Context, Result};
use pixtuoid_core::source::claude_code::ClaudeCodeSource;
use pixtuoid_core::source::daemon;
use pixtuoid_core::source::manager::SourceManager;
use pixtuoid_core::state::{SceneState, MAX_FLOORS};
use pixtuoid_core::{AgentEvent, Transport};
use tokio::sync::{mpsc, watch};
use winit::event_loop::EventLoop;
#[cfg(target_os = "macos")]
use winit::platform::macos::ActivationPolicy;

#[cfg(target_os = "macos")]
fn mac_launch_policy(custom: bool, popup: bool) -> (ActivationPolicy, bool) {
    // The cold popup can become the regular office in the SAME process. Keep that
    // process switchable, but only bring it to the front on a direct office launch.
    if custom {
        (ActivationPolicy::Accessory, false)
    } else {
        (ActivationPolicy::Regular, !popup)
    }
}

use crate::config;
use crate::runtime::driver::{build_source_set, codex_source, reducer_task};
use crate::runtime::{ConnectedSources, RunConfig};
use window::{FloatingApp, FloatingEvent};

/// The not-yet-surfaced tail of the grow-only `SourceDeath` watch Vec, advancing
/// `seen` past it — the pure half of the health-bridge dedup ("tracked by count:
/// the watch Vec only grows", the same contract headless_loop keeps inline).
fn unseen_deaths<'a>(
    deaths: &'a [pixtuoid_core::source::manager::SourceDeath],
    seen: &mut usize,
) -> &'a [pixtuoid_core::source::manager::SourceDeath] {
    let start = (*seen).min(deaths.len());
    *seen = deaths.len();
    &deaths[start..]
}

/// Open the floating window and drive it until the user closes it.
///
/// `winit`'s event loop must own the main thread, so the source pipeline runs on a
/// background tokio runtime (spawned, NEVER `block_on` — that would stall the window),
/// and scene changes reach the loop via an `EventLoopProxy`. BLOCKS until the window
/// closes; the runtime + source handles are held alive across the call.
pub fn run(mut cfg: RunConfig) -> Result<()> {
    let custom = cfg.pack_dir.is_some();
    let pack = pixtuoid_scene::embedded_pack::load_sprite_pack(cfg.pack_dir.take())
        .context("loading the sprite pack for the floating window")?;
    run_with_view(
        cfg,
        View::Office {
            pack: Box::new(pack),
            custom,
            popup: false,
        },
    )
}

/// The compact and full office share one event loop, reducer and hook socket.
pub fn run_popup(cfg: RunConfig) -> Result<()> {
    let pack = pixtuoid_scene::embedded_pack::load_sprite_pack(None)?;
    run_with_view(
        cfg,
        View::Office {
            pack: Box::new(pack),
            custom: false,
            popup: true,
        },
    )
}

pub fn configure_companion_observer(enable: bool) -> Result<()> {
    companion::configure_observer(enable)
}

pub fn forward_companion_event() {
    companion::forward_event();
}

enum View {
    Office {
        pack: Box<pixtuoid_core::sprite::format::Pack>,
        custom: bool,
        popup: bool,
    },
    OriginalArt {
        session: Option<String>,
        root: PathBuf,
    },
}

/// Opt-in original artwork over the regular floating office's unprojected reducer feed.
pub fn run_original_art(cfg: RunConfig, session: Option<String>) -> Result<()> {
    require_preview_socket(
        cfg.socket.as_deref(),
        &ClaudeCodeSource::default_socket_path(),
    )?;
    let root = codex_source(cfg.codex_sessions_root.clone()).sessions_root;
    run_with_view(cfg, View::OriginalArt { session, root })
}

fn require_preview_socket(chosen: Option<&Path>, regular: &Path) -> Result<()> {
    let chosen = chosen.context("the original art preview needs a separate, explicit --socket")?;
    anyhow::ensure!(
        chosen != regular,
        "choose a preview --socket distinct from the regular office"
    );
    #[cfg(unix)]
    {
        let location = |path: &Path| -> Option<PathBuf> {
            let parent = path.parent()?.to_owned();
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &parent
            };
            Some(parent.canonicalize().ok()?.join(path.file_name()?))
        };
        let target =
            location(chosen).context("the preview socket needs an existing parent directory")?;
        anyhow::ensure!(
            Some(target) != location(regular),
            "choose a preview --socket distinct from the regular office"
        );
        match std::fs::symlink_metadata(chosen) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => anyhow::bail!("the preview --socket already exists; choose an unused path"),
            Err(e) => return Err(e).context("checking the preview socket location"),
        }
    }
    Ok(())
}

fn run_with_view(cfg: RunConfig, view: View) -> Result<()> {
    let RunConfig {
        socket,
        projects_root,
        codex_sessions_root,
        theme,
        pets,
        agent_names,
        connected,
        first_run,
        config_path,
        ..
    } = cfg;

    let app_config = config::load(&config_path, &mut Vec::new());
    let floating_cfg = config::resolve_floating(&app_config);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building the floating tokio runtime")?;

    // --- the live pipeline (mirrors runtime::driver::run_async; build_source_set is the
    //     shared ONE source-construction site, reused not duplicated) ---
    let connected = ConnectedSources::new(connected);
    let socket_path = socket.unwrap_or_else(ClaudeCodeSource::default_socket_path);
    let (presence_tx, presence_rx) = mpsc::unbounded_channel();
    let sources = rt.block_on(build_source_set(
        socket_path.clone(),
        projects_root,
        codex_sessions_root,
        Some(presence_tx.clone()),
    )).context("starting the office: if Pocket Office is already open, press O in that window to switch between the office and popup")?;
    // Enter the runtime on the main thread so the source set's internal `tokio::spawn`s
    // (presence watch, source manager) have a runtime context. The endpoint is already
    // claimed above, before the window event loop or renderer is constructed.
    let _guard = rt.enter();
    let presence_exit_watch = daemon::spawn_presence_exit_watch(presence_tx.clone());
    let (tx, rx) =
        mpsc::channel::<(Transport, AgentEvent)>(pixtuoid_core::source::EVENT_CHANNEL_CAPACITY);
    // The illustrated room pages seats without changing capacity on resize. A
    // custom pack still derives its capacity from its own resizable pixel grid.
    let dims = if matches!(view, View::Office { custom: false, .. }) {
        illustrated::SIZE
    } else {
        (floating_cfg.width, floating_cfg.height)
    };
    let boot_caps = offscreen::boot_capacities_for_window(dims.0, dims.1);
    let (scene_tx, scene_rx) = watch::channel(Arc::new(SceneState::new(boot_caps)));
    let visual_coworker_names = agent_names.clone();
    let floor_caps: Arc<[AtomicUsize; MAX_FLOORS]> =
        Arc::new(std::array::from_fn(|i| AtomicUsize::new(boot_caps[i])));
    rt.spawn(reducer_task(
        rx,
        scene_tx,
        Arc::clone(&floor_caps),
        connected.clone(),
        agent_names,
        presence_rx,
        presence_exit_watch,
    ));
    let (health_tx, health_rx) = watch::channel(Vec::new());
    let mut manager = SourceManager::new();
    for src in sources {
        manager = manager.with_source(src);
    }
    // Held until `run` returns — dropping the handles would drop the source tasks.
    let _source_handles = manager.spawn_with_health(tx, health_tx);

    // Source deaths have no footer in floating — log them (the office partially
    // freezes). Deduped by count exactly like headless_loop's consumer of the
    // SAME channel: the watch value is a grow-only Vec, so logging the whole
    // borrow on every change re-warns all prior deaths (N deaths → N(N+1)/2
    // lines, reading as repeated crashes in log forensics).
    {
        let mut health_rx = health_rx;
        rt.spawn(async move {
            let mut deaths_seen = 0usize;
            while health_rx.changed().await.is_ok() {
                let deaths = health_rx.borrow_and_update().clone();
                for death in unseen_deaths(&deaths, &mut deaths_seen) {
                    tracing::warn!("pixtuoid floating: source exited: {death:?}");
                }
            }
        });
    }

    let (pack, custom, popup) = match view {
        View::OriginalArt { session, root } => {
            return waterfront::show_regular_office(
                scene_rx,
                session,
                &visual_coworker_names,
                root,
            );
        }
        View::Office {
            pack,
            custom,
            popup,
        } => (*pack, custom, popup),
    };
    let mut builder = EventLoop::<FloatingEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        let (policy, activate) = mac_launch_policy(custom, popup);
        builder
            .with_activation_policy(policy)
            .with_activate_ignoring_other_apps(activate);
    }
    let event_loop = builder
        .build()
        .context("building the floating event loop")?;
    let proxy = event_loop.create_proxy();
    {
        let mut scene_rx = scene_rx.clone();
        rt.spawn(async move {
            while scene_rx.changed().await.is_ok() {
                if proxy.send_event(FloatingEvent::SceneChanged).is_err() {
                    break;
                }
            }
        });
    }

    let mut app = FloatingApp::new(
        floating_cfg,
        custom,
        theme,
        pack,
        config_path,
        pets,
        visual_coworker_names,
        scene_rx,
        floor_caps,
        first_run,
    );
    app.start_in_popup(popup);
    event_loop
        .run_app(&mut app)
        .context("running the floating window event loop")?;
    app.finish()
}

#[cfg(test)]
mod tests {
    use super::{require_preview_socket, unseen_deaths};
    use pixtuoid_core::source::manager::SourceDeath;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_desktop_is_switchable_even_when_launched_through_the_quiet_popup() {
        use super::{mac_launch_policy, ActivationPolicy};
        assert_eq!(
            mac_launch_policy(false, false),
            (ActivationPolicy::Regular, true)
        );
        assert_eq!(
            mac_launch_policy(false, true),
            (ActivationPolicy::Regular, false)
        );
        assert_eq!(
            mac_launch_policy(true, false),
            (ActivationPolicy::Accessory, false)
        );
    }

    #[test]
    fn preview_never_implicitly_claims_the_regular_endpoint() {
        let dir = tempfile::tempdir().unwrap();
        let normal = dir.path().join("normal.sock");
        assert!(require_preview_socket(None, &normal).is_err());
        assert!(require_preview_socket(Some(&normal), &normal).is_err());
        let distinct = dir.path().join("preview.sock");
        assert!(require_preview_socket(Some(&distinct), &normal).is_ok());
        #[cfg(unix)]
        {
            std::fs::write(&distinct, b"not ours").unwrap();
            assert!(require_preview_socket(Some(&distinct), &normal).is_err());
            assert_eq!(std::fs::read(&distinct).unwrap(), b"not ours");
            let linked = dir.path().join("link");
            std::os::unix::fs::symlink(dir.path(), &linked).unwrap();
            assert!(require_preview_socket(Some(&linked.join("normal.sock")), &normal).is_err());
        }
    }

    #[test]
    fn unseen_deaths_yields_each_death_exactly_once() {
        let mut seen = 0usize;
        let one = vec![SourceDeath::new("codex", "boom")];
        assert_eq!(unseen_deaths(&one, &mut seen).len(), 1);
        assert_eq!(seen, 1);

        // The grow-only Vec gains a second death: only the NEW one surfaces —
        // the first must not be re-logged on every later change.
        let two = vec![
            SourceDeath::new("codex", "boom"),
            SourceDeath::new("claude-code", "bind"),
        ];
        let fresh = unseen_deaths(&two, &mut seen);
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].source, "claude-code");

        // No growth → nothing to log.
        assert!(unseen_deaths(&two, &mut seen).is_empty());
    }
}
