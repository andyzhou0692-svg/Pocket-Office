//! The `native`-only runtime half of the Codex source: the liveness probe
//! (open-rollout FD binding plus desktop turn-state filtering) + `CodexSource`
//! and its `JsonlWatcher` wiring.
//! The pure decoder stays in the always-compiled parent module; this whole
//! file sits behind the parent's ONE `#[cfg(feature = "native")] mod native;`
//! gate and is re-exported there, so public paths don't move.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;

use super::{
    codex_home, codex_id_from_path, codex_turn_boundary, decode_codex_line, derive_codex_label,
    CodexTurnBoundary, SOURCE_NAME,
};
use crate::source::fd_probe;
use crate::source::jsonl::{
    ChildEndUnclaims, JsonlWatcher, ProbeSnapshot, TurnEvidence, DEFAULT_INITIAL_WINDOW,
};
use crate::source::{Source, TaggedSender};

/// Codex writes no session-end marker; the reducer's stale-sweep reaps dead
/// sessions. Always false (defer to mtime window + stale-sweep).
fn codex_session_ended(_tail: &[u8]) -> bool {
    false
}

/// Codex's liveness probe: the rollout UUIDs (in `codex_id_from_path`
/// id-space, so they join the watcher's first-sight gate directly) of every
/// live rollout under `sessions_root`, plus the owning pid per id.
///
/// Codex has no session registry (unlike CC's `sessions/<pid>.json`), but a
/// live `codex` process holds its rollout file open in append mode for the
/// whole session (upstream `RolloutRecorder` owns the handle), so a standalone
/// process's open rollout fd is the first-party liveness signal. Codex Desktop
/// multiplexes many completed rollouts through one long-lived app-server pid;
/// for that shape, the latest task/turn boundary must still be a start. Failure
/// is explicit (#223): `None` ONLY when the proc-table
/// enumeration itself fails (the watcher then changes nothing). An ABSENT
/// sessions root is NOT a failure — codex may simply never have run — so it
/// returns `Some(empty)`: a healthy "nothing alive" observation. Per-pid fd
/// failures stay non-failures (a pid exiting mid-probe is normal).
pub fn live_codex_rollout_ids(sessions_root: &Path) -> Option<ProbeSnapshot> {
    live_codex_rollout_ids_with_cache(sessions_root, &Mutex::new(TurnStateCache::default()))
}

/// Rollouts still held by Codex, including resting Desktop chats. Unlike
/// desk admission these paths do not attest to a currently running turn.
pub fn open_codex_rollouts(sessions_root: &Path) -> Option<Vec<PathBuf>> {
    let Ok(root) = sessions_root.canonicalize() else {
        return Some(vec![]);
    };
    Some(
        open_pairs()?
            .map(|(_, p)| p)
            .filter(|p| p.starts_with(&root) && is_rollout_filename(p))
            .collect(),
    )
}

fn open_pairs() -> Option<impl Iterator<Item = (i32, PathBuf)>> {
    Some(
        fd_probe::pids_by_name("codex")?
            .into_iter()
            .flat_map(|pid| {
                fd_probe::open_vnode_paths(pid)
                    .into_iter()
                    .map(move |path| (pid, path))
            }),
    )
}

fn live_codex_rollout_ids_with_cache(
    sessions_root: &Path,
    turn_states: &Mutex<TurnStateCache>,
) -> Option<ProbeSnapshot> {
    // Canonicalize once per probe call: kernel-reported fd paths are fully
    // resolved (e.g. /tmp → /private/tmp on macOS), so the prefix compare
    // must run against the canonical root or every rollout misses.
    let Ok(root) = sessions_root.canonicalize() else {
        tracing::debug!(
            "codex probe: sessions root {} not canonicalizable; nothing alive there",
            sessions_root.display()
        );
        return Some(ProbeSnapshot::default());
    };
    let pairs = open_pairs()?;
    let mut turn_states = turn_states.lock().ok()?;
    Some(rollout_ids_from_paths_with_cache(
        &root,
        pairs,
        &mut turn_states,
    ))
}

/// The pure join half of the probe (unit-testable without FFI): keep the
/// (pid, path) pairs whose path is a `rollout-*.jsonl` under `root`, mapped
/// through `codex_id_from_path` — the watcher's `IdDeriver`, so probe ids and
/// gate ids can't drift. Each surviving pair also binds id → pid for the
/// snapshot's `pid_of` (the exit-watch half).
#[cfg(test)]
fn rollout_ids_from_paths(
    root: &Path,
    pairs: impl Iterator<Item = (i32, PathBuf)>,
) -> ProbeSnapshot {
    rollout_ids_from_paths_with_cache(root, pairs, &mut TurnStateCache::default())
}

fn rollout_ids_from_paths_with_cache(
    root: &Path,
    pairs: impl Iterator<Item = (i32, PathBuf)>,
    turn_states: &mut TurnStateCache,
) -> ProbeSnapshot {
    let mut paths_by_pid: HashMap<i32, Vec<PathBuf>> = HashMap::new();
    for (pid, path) in pairs {
        if path.starts_with(root) && is_rollout_filename(&path) {
            paths_by_pid.entry(pid).or_default().push(path);
        }
    }
    let open_paths: HashSet<_> = paths_by_pid.values().flatten().cloned().collect();

    let mut snap = ProbeSnapshot::default();
    for (pid, paths) in paths_by_pid {
        let distinct_path_count = paths.iter().collect::<HashSet<_>>().len();
        for path in paths {
            // A standalone CLI owns one rollout for its whole lifetime, so an
            // open fd remains authoritative even while that session is idle.
            // Codex desktop's app-server is different: one long-lived process
            // keeps many completed task rollouts open. For that multiplexed
            // shape, only the rollout whose latest turn boundary is a start is
            // live. Otherwise historical tasks fill every desk and starve new
            // hook events before the renderer's idle cap can apply.
            let running = turn_states.running_turn(&path);
            if distinct_path_count > 1 && running != Some(true) {
                tracing::debug!(
                    "codex probe: pid {pid} multiplexes completed rollout {}; excluding",
                    path.display()
                );
                continue;
            }
            tracing::debug!("codex probe: pid {pid} holds {} open", path.display());
            let id = codex_id_from_path(&path);
            // Two live processes holding ONE rollout open (a resume overlap) must
            // not bind id→pid by proc-enumeration order — the same determinism
            // rule as the CC registry fold's no-startedAt arm (#252): larger pid
            // wins, arbitrary but stable for live processes.
            let bound = snap.pid_of.entry(id).or_insert(pid);
            if pid > *bound {
                *bound = pid;
            }
        }
    }
    turn_states
        .by_path
        .retain(|path, _| open_paths.contains(path));
    snap
}

const TURN_SCAN_BLOCK_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy)]
enum LatestTurn {
    StartedAt(u64),
    Ended,
}

#[derive(Clone, Copy)]
struct CachedTurnState {
    file_len: u64,
    complete_end: u64,
    boundary: Option<LatestTurn>,
}

impl CachedTurnState {
    fn running(self) -> Option<bool> {
        self.boundary.map(|b| matches!(b, LatestTurn::StartedAt(_)))
    }
}

#[derive(Default)]
struct TurnStateCache {
    by_path: HashMap<PathBuf, CachedTurnState>,
}

impl TurnStateCache {
    fn running_turn(&mut self, path: &Path) -> Option<bool> {
        // A descriptor can outlive the file. Failed reads must not republish
        // the previous snapshot as fresh turn evidence on a standalone CLI.
        let (key, previous) = self.by_path.remove_entry(path).unzip();
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let mut file = std::fs::File::open(path).ok()?;
        let file_len = file.metadata().ok()?.len();
        let key = key.unwrap_or_else(|| path.to_path_buf());
        if let Some(state) = previous.filter(|state| state.file_len == file_len) {
            self.by_path.insert(key, state);
            return state.running();
        }

        let scan_floor = previous
            .filter(|state| file_len > state.file_len)
            .map_or(0, |state| state.complete_end);
        let (appended_state, complete_end) =
            scan_latest_turn_marker(&mut file, file_len, scan_floor).ok()?;
        let boundary = appended_state.or_else(|| {
            previous
                .filter(|state| file_len >= state.file_len)
                .and_then(|state| state.boundary)
        });
        let state = CachedTurnState {
            file_len,
            complete_end,
            boundary,
        };
        self.by_path.insert(key, state);
        state.running()
    }
}

#[cfg(test)]
fn rollout_has_running_turn(path: &Path) -> bool {
    TurnStateCache::default()
        .running_turn(path)
        .unwrap_or(false)
}

// Deserialize only the two protocol discriminators. A nested "type" in a
// tool result, copied chat, or other record is not a task boundary.
#[derive(serde::Deserialize)]
struct Envelope {
    r#type: String,
    payload: Payload,
}

#[derive(serde::Deserialize)]
struct Payload {
    r#type: String,
}

fn scan_latest_turn_marker(
    file: &mut std::fs::File,
    file_len: u64,
    scan_floor: u64,
) -> std::io::Result<(Option<LatestTurn>, u64)> {
    let mut hi = file_len;
    let mut complete_end = None;
    let mut line_end = None;
    let mut buf = vec![0; TURN_SCAN_BLOCK_BYTES as usize];
    while hi > scan_floor {
        let lo = hi.saturating_sub(TURN_SCAN_BLOCK_BYTES).max(scan_floor);
        let block = &mut buf[..(hi - lo) as usize];
        file.seek(SeekFrom::Start(lo))?;
        file.read_exact(block)?;
        let starts = block
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, byte)| **byte == b'\n')
            .map(|(i, _)| lo + i as u64 + 1)
            .chain((lo == scan_floor).then_some(lo));
        for start in starts {
            if let Some(end) = line_end {
                let event: Result<Envelope, _> = if end <= hi {
                    serde_json::from_slice(&block[(start - lo) as usize..(end - lo) as usize])
                } else {
                    // A long completion can span blocks. Stream that record
                    // without materializing the assistant response.
                    file.seek(SeekFrom::Start(start))?;
                    serde_json::from_reader(std::io::BufReader::new(file.take(end - start)))
                };
                if let Some(boundary) = event
                    .ok()
                    .and_then(|e| codex_turn_boundary(&e.r#type, &e.payload.r#type))
                {
                    return Ok((
                        Some(match boundary {
                            CodexTurnBoundary::Started => LatestTurn::StartedAt(start),
                            CodexTurnBoundary::Ended => LatestTurn::Ended,
                        }),
                        complete_end.unwrap_or(end),
                    ));
                }
            }
            complete_end.get_or_insert(start);
            line_end = Some(start);
        }
        hi = lo;
    }
    Ok((None, complete_end.unwrap_or(scan_floor)))
}

fn is_rollout_filename(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("jsonl")
        && path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("rollout-"))
}

/// Attach the probe ONLY for codex's first-party layout: the standard
/// `~/.codex/sessions` shape (the root's file_name is literally `sessions`
/// AND its parent's is `.codex`) or the resolved `codex_home()/sessions` for
/// THIS environment (a `CODEX_HOME` user's real rollout root — codex itself
/// writes there, and rejecting it would silently drop the whole liveness
/// ladder for a supported config). Mirrors `cc_sessions_dir`'s gating: a
/// `--codex-sessions-root /tmp/fixture` replay points at an arbitrary dir,
/// and those runs must keep the pure-mtime first-sight gate (the probe is
/// additive-only; a replayed rollout vouched for by a coincidentally-running
/// codex would resurrect as live).
fn codex_probe_root(sessions_root: &Path) -> Option<PathBuf> {
    codex_probe_root_resolved(sessions_root, &codex_home())
}

/// The injectable core of [`codex_probe_root`] (mirrors
/// `platform::resolve_codex_home`'s testable split): `home` is the resolved
/// codex home for this environment.
fn codex_probe_root_resolved(sessions_root: &Path, home: &Path) -> Option<PathBuf> {
    if sessions_root.file_name().and_then(|n| n.to_str()) != Some("sessions") {
        return None;
    }
    let parent = sessions_root.parent();
    let parent_is_codex =
        parent.and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some(".codex");
    // A parent that IS the resolved codex home is first-party even when not
    // named `.codex` — the CODEX_HOME case (`codex_home()` honors the env
    // var the same way `default_paths` does, one resolution for both).
    let parent_is_resolved_home = parent.is_some_and(|p| p == home);
    if !parent_is_codex && !parent_is_resolved_home {
        return None;
    }
    // Not canonicalized here: the dir may not exist yet at wiring time
    // (codex never run); `live_codex_rollout_ids` canonicalizes per probe
    // call, which also picks up a root created after startup.
    Some(sessions_root.to_path_buf())
}

const FIRST_PARTY_INITIAL_WINDOW: Duration = Duration::from_secs(30);

fn codex_startup_window(sessions_root: &Path) -> Duration {
    codex_startup_window_resolved(sessions_root, &codex_home())
}

fn codex_startup_window_resolved(sessions_root: &Path, home: &Path) -> Duration {
    codex_startup_window_resolved_with_probe_support(
        sessions_root,
        home,
        cfg!(any(target_os = "macos", target_os = "linux")),
    )
}

fn codex_startup_window_resolved_with_probe_support(
    sessions_root: &Path,
    home: &Path,
    supports_fd_probe: bool,
) -> Duration {
    if supports_fd_probe && codex_probe_root_resolved(sessions_root, home).is_some() {
        FIRST_PARTY_INITIAL_WINDOW
    } else {
        DEFAULT_INITIAL_WINDOW
    }
}

/// Source that watches the Codex session transcript directory.
pub struct CodexSource {
    pub sessions_root: PathBuf,
    /// The #246 child-end un-claim side-channel — Codex is consumer-only:
    /// its `SubagentStop` hooks ride the shared socket the `HookRouter`
    /// owns (whose tee is the producer), and THIS watcher releases the ended
    /// child's rollout claim so a multi-turn child's turn-N+1 append
    /// re-registers (the motivating #246 case). The runtime shares ONE
    /// handle across the router + the CC and Codex watchers; `None` disables
    /// it (bare test construction).
    pub child_end_unclaims: Option<ChildEndUnclaims>,
}

impl CodexSource {
    pub fn default_paths() -> Self {
        Self {
            sessions_root: codex_home().join("sessions"),
            child_end_unclaims: None,
        }
    }
}

impl Source for CodexSource {
    fn name(&self) -> &str {
        SOURCE_NAME
    }

    async fn run(self: Box<Self>, tx: TaggedSender) -> Result<()> {
        self.watcher().run(tx).await
    }
}

impl CodexSource {
    /// Subscribe without creating a Codex directory (e.g. a passive session inspector).
    pub async fn watch_existing(self, tx: TaggedSender) -> Result<()> {
        self.watcher().run_with_root(tx, false).await
    }

    fn watcher(&self) -> JsonlWatcher {
        // Open descriptors report resolved paths. The walker's cursor keys
        // must use that same spelling through aliases such as /tmp on macOS.
        // Keep first-party eligibility based on the configured path below.
        let root = self
            .sessions_root
            .canonicalize()
            .unwrap_or_else(|_| self.sessions_root.clone());
        let mut watcher = JsonlWatcher::new(
            root,
            SOURCE_NAME.to_string(),
            decode_codex_line,
            derive_codex_label,
            codex_session_ended,
        )
        .with_id_deriver(codex_id_from_path)
        .with_initial_window(codex_startup_window(&self.sessions_root));
        if let Some(root) = codex_probe_root(&self.sessions_root) {
            let turn_states = std::sync::Arc::new(Mutex::new(TurnStateCache::default()));
            watcher = with_turn_probe(watcher, turn_states, move |cache| {
                live_codex_rollout_ids_with_cache(&root, cache)
            });
        }
        if let Some(unclaims) = &self.child_end_unclaims {
            watcher = watcher.with_child_end_unclaims(unclaims.clone());
        }
        watcher
    }
}

fn with_turn_probe(
    watcher: JsonlWatcher,
    cache: std::sync::Arc<Mutex<TurnStateCache>>,
    probe: impl Fn(&Mutex<TurnStateCache>) -> Option<ProbeSnapshot> + Send + Sync + 'static,
) -> JsonlWatcher {
    let reader = std::sync::Arc::clone(&cache);
    watcher
        .with_liveness_probe(std::sync::Arc::new(move || probe(&cache)))
        .with_verified_turns(std::sync::Arc::new(move || {
            let Ok(states) = reader.lock() else {
                return Vec::new();
            };
            states
                .by_path
                .iter()
                .filter_map(|(path, state)| {
                    let LatestTurn::StartedAt(start) = state.boundary? else {
                        return None;
                    };
                    (state.file_len == state.complete_end).then(|| TurnEvidence {
                        path: path.clone(),
                        start,
                        offset: state.file_len,
                    })
                })
                .collect()
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn passive_observer_refuses_to_create_a_missing_sessions_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("typo");
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        let source = CodexSource {
            sessions_root: root.clone(),
            child_end_unclaims: None,
        };
        assert!(source.watch_existing(tx).await.is_err());
        assert!(!root.exists());
    }

    #[test]
    fn codex_session_ended_is_always_false() {
        // Codex writes no end marker — the checker always defers to the
        // mtime window + stale-sweep.
        assert!(!codex_session_ended(b"anything"));
        assert!(!codex_session_ended(b""));
    }

    // ---- liveness probe (open-rollout FD binding) ----

    const UUID: &str = "019e7762-9ded-7e33-be41-946ecf105bf4";

    #[test]
    fn codex_work_ignores_nested_or_unrelated_turn_markers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-test.jsonl");
        std::fs::write(&path,concat!(
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_aborted\"}}\n",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"task_started\"}}\n",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"log\",\"data\":{\"type\":\"task_started\"}}}\n",
        )).unwrap();
        assert_eq!(TurnStateCache::default().running_turn(&path), Some(false));
    }

    #[test]
    fn codex_work_does_not_confirm_a_missing_rollout_from_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-test.jsonl");
        let mut cache = TurnStateCache::default();
        std::fs::write(
            &path,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        )
        .unwrap();
        assert_eq!(cache.running_turn(&path), Some(true));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cache.running_turn(&path), None);
        assert!(!cache.by_path.contains_key(&path));
    }

    #[test]
    fn codex_work_reads_only_complete_records_across_blocks_and_appends() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-test.jsonl");
        let mut file = std::fs::File::create(&path).unwrap();
        let mut states = TurnStateCache::default();
        file.write_all(b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_started\"}}\n")
            .unwrap();
        assert_eq!(states.running_turn(&path), Some(true));
        let mut complete = serde_json::json!({"type":"event_msg","payload":{"type":"turn_complete","result":"x".repeat((2*TURN_SCAN_BLOCK_BYTES) as usize)}}).to_string();
        complete.push('\n');
        let split = complete.len() - 1;
        file.write_all(&complete.as_bytes()[..split]).unwrap();
        assert_eq!(states.running_turn(&path), Some(true));
        file.write_all(&complete.as_bytes()[split..]).unwrap();
        assert_eq!(states.running_turn(&path), Some(false));
    }

    #[tokio::test]
    async fn codex_work_only_a_new_skipped_turn_can_release_a_stop() {
        use crate::source::decoder::decode_hook_payload;
        use crate::state::{reducer::ACTIVE_GRACE_WINDOW, ActivityState};
        use crate::{AgentEvent, AgentId, Reducer, SceneState, Transport};
        use std::io::Write;

        crate::source::jsonl::force_polling_backend_for_tests(Duration::from_millis(50));
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join(format!("rollout-2026-06-10T08-00-00-{UUID}.jsonl"));
        let start = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n";
        let padding =
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n".repeat(30_000);
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(start.as_bytes()).unwrap();
        let source = CodexSource {
            sessions_root: root.clone(),
            child_end_unclaims: None,
        };
        let watcher = with_turn_probe(source.watcher(), Default::default(), move |cache| {
            Some(rollout_ids_from_paths_with_cache(
                &root,
                [(std::process::id() as i32, path.clone())].into_iter(),
                &mut cache.lock().unwrap(),
            ))
        })
        .with_poll_interval(Duration::from_millis(150));
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let task = tokio::spawn(watcher.run(tx));
        let mut scene = SceneState::uniform(1);
        let mut reducer = Reducer::new();
        let id = AgentId::from_parts(SOURCE_NAME, UUID);
        let mut now = std::time::SystemTime::UNIX_EPOCH;
        for (append, expected) in [
            ("", true),
            (padding.as_str(), false),
            (&format!("{start}{padding}"), true),
            ("", false),
        ] {
            file.write_all(append.as_bytes()).unwrap();
            for _ in 0..2 {
                tokio::time::timeout(Duration::from_secs(5), async {
                    while let Some((transport, event)) = rx.recv().await {
                        let proof = matches!(event, AgentEvent::ProofOfLife { .. });
                        reducer.apply(&mut scene, event, now, transport);
                        if proof {
                            return;
                        }
                    }
                    panic!("missing probe");
                })
                .await
                .unwrap();
            }
            assert_eq!(
                matches!(scene.agents[&id].state, ActivityState::Active { .. }),
                expected
            );
            for name in ["Stop", "UserPromptSubmit"] {
                for event in decode_hook_payload(serde_json::json!({
                    "session_id": UUID, "_pixtuoid_source": SOURCE_NAME,
                    "hook_event_name": name, "cwd": "/repo"
                }))
                .unwrap()
                {
                    reducer.apply(&mut scene, event, now, Transport::Hook);
                }
            }
            now += ACTIVE_GRACE_WINDOW;
            reducer.tick(&mut scene, now);
            assert!(matches!(scene.agents[&id].state, ActivityState::Idle));
        }
        task.abort();
    }

    #[tokio::test]
    async fn codex_work_restores_a_confirmed_oversized_turn_without_replaying_history() {
        use crate::state::ActivityState;
        use crate::{AgentId, Reducer, SceneState};
        crate::source::jsonl::force_polling_backend_for_tests(Duration::from_millis(50));
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join(format!("rollout-2026-06-10T08-00-00-{UUID}.jsonl"));
        let mut data =
            String::from("{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n");
        data.push_str(
            &"{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n".repeat(30_000),
        );
        std::fs::write(&path, data).unwrap();
        #[cfg(unix)]
        let alias = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let sessions_root = {
            let link = alias.path().join("sessions");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let sessions_root = root.clone();
        let source = CodexSource {
            sessions_root,
            child_end_unclaims: None,
        };
        let watcher = with_turn_probe(source.watcher(), Default::default(), move |cache| {
            Some(rollout_ids_from_paths_with_cache(
                &root,
                [(std::process::id() as i32, path.clone())].into_iter(),
                &mut cache.lock().unwrap(),
            ))
        });
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let task = tokio::spawn(async move { watcher.run(tx).await });
        let mut scene = SceneState::uniform(1);
        let mut reducer = Reducer::new();
        let id = AgentId::from_parts(SOURCE_NAME, UUID);
        let mut proof = false;
        while let Ok(Some((t, event))) =
            tokio::time::timeout(Duration::from_secs(5), rx.recv()).await
        {
            proof |= matches!(event, crate::AgentEvent::ProofOfLife { .. });
            reducer.apply(&mut scene, event, std::time::SystemTime::now(), t);
            if proof {
                break;
            }
        }
        task.abort();
        assert!(proof);
        let slot = &scene.agents[&id];
        assert!(matches!(slot.state, ActivityState::Active { .. }));
        assert!(scene.is_live_generation(id, slot.created_at));
        assert_eq!(slot.tool_call_count, 0);
    }

    fn snap_of(root: &Path, paths: Vec<PathBuf>) -> ProbeSnapshot {
        rollout_ids_from_paths(root, paths.into_iter().map(|p| (42, p)))
    }

    #[test]
    fn rollout_under_root_yields_its_uuid_bound_to_its_pid() {
        let root = Path::new("/home/u/.codex/sessions");
        // Real layout nests YYYY/MM/DD below the root — starts_with must
        // admit the whole subtree, not only direct children.
        let nested = root.join(format!(
            "2026/06/10/rollout-2026-06-10T08-00-00-{UUID}.jsonl"
        ));
        let got = snap_of(root, vec![nested]);
        assert_eq!(
            got.ids().cloned().collect::<Vec<_>>(),
            vec![UUID.to_string()]
        );
        // #223: the snapshot binds each id to the OWNING pid (the exit-watch
        // half) — the (42, path) pair above must survive the join intact.
        assert_eq!(got.pid_of.get(UUID), Some(&42));
    }

    #[test]
    fn shared_rollout_binds_the_larger_pid_regardless_of_enumeration_order() {
        // Two live processes holding ONE rollout (a resume overlap, #252's
        // codex sibling): the binding must be the deterministic tiebreak
        // winner in BOTH presentation orders, never last-writer-wins.
        let root = Path::new("/home/u/.codex/sessions");
        let path = root.join(format!(
            "2026/06/10/rollout-2026-06-10T08-00-00-{UUID}.jsonl"
        ));
        for pids in [[100, 200], [200, 100]] {
            let got = rollout_ids_from_paths(root, pids.into_iter().map(|p| (p, path.clone())));
            assert_eq!(
                got.ids().cloned().collect::<Vec<_>>(),
                vec![UUID.to_string()]
            );
            assert_eq!(
                got.pid_of.get(UUID),
                Some(&200),
                "the larger pid must win in both enumeration orders"
            );
        }
    }

    #[test]
    fn multiplexed_codex_process_admits_only_rollouts_with_a_running_turn() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let active_id = "019e7762-9ded-7e33-be41-946ecf105bf5";
        let completed_id = "019e7762-9ded-7e33-be41-946ecf105bf6";
        let active = root.join(format!("rollout-2026-06-10T08-00-00-{active_id}.jsonl"));
        let completed = root.join(format!("rollout-2026-06-10T08-00-00-{completed_id}.jsonl"));
        std::fs::write(
            &active,
            concat!(
                r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#,
                "\n",
                r#"{"type":"event_msg","payload":{"type":"task_started"}}"#,
                "\n"
            ),
        )
        .unwrap();
        std::fs::write(
            &completed,
            concat!(
                r#"{"type":"event_msg","payload":{"type":"task_started"}}"#,
                "\n",
                r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#,
                "\n"
            ),
        )
        .unwrap();

        let got = rollout_ids_from_paths(root, [(42, active), (42, completed)].into_iter());

        assert_eq!(
            got.ids().cloned().collect::<Vec<_>>(),
            vec![active_id.to_string()],
            "a desktop app-server that holds many historical rollouts open must not vouch for completed tasks"
        );
        assert_eq!(got.pid_of.get(active_id), Some(&42));
    }

    #[test]
    fn multiplexed_rollout_keeps_a_running_turn_when_its_start_is_far_from_eof() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join(format!("rollout-2026-06-10T08-00-00-{UUID}.jsonl"));
        let mut body = br#"{"type":"event_msg","payload":{"type":"task_started"}}
"#
        .to_vec();
        body.extend(std::iter::repeat_n(b'x', 17 * 1024 * 1024));
        std::fs::write(&path, body).unwrap();

        assert!(
            rollout_has_running_turn(&path),
            "a long running task must not be declared complete because its start marker is older than a fixed tail window"
        );
    }

    #[test]
    fn cached_turn_state_updates_from_only_new_rollout_bytes() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join(format!("rollout-2026-06-10T08-00-00-{UUID}.jsonl"));
        std::fs::write(
            &path,
            concat!(
                r#"{"type":"event_msg","payload":{"type":"task_started"}}"#,
                "\n"
            ),
        )
        .unwrap();
        let mut states = TurnStateCache::default();
        assert_eq!(states.running_turn(&path), Some(true));

        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(
            file,
            r#"{{"type":"event_msg","payload":{{"type":"task_complete"}}}}"#
        )
        .unwrap();
        assert_eq!(states.running_turn(&path), Some(false));
    }

    #[test]
    fn rollout_outside_root_is_excluded() {
        let root = Path::new("/home/u/.codex/sessions");
        let outside = PathBuf::from(format!("/tmp/elsewhere/rollout-1-{UUID}.jsonl"));
        let got = snap_of(root, vec![outside]);
        assert!(got.is_empty());
        assert!(got.pid_of.is_empty());
    }

    #[test]
    fn non_rollout_files_under_root_are_excluded() {
        let root = Path::new("/home/u/.codex/sessions");
        let wrong_stem = root.join("2026/06/10/history.jsonl");
        let wrong_ext = root.join(format!("2026/06/10/rollout-1-{UUID}.log"));
        let no_ext = root.join("2026/06/10/rollout-noext");
        assert!(snap_of(root, vec![wrong_stem, wrong_ext, no_ext]).is_empty());
    }

    #[test]
    fn probe_root_requires_dot_codex_sessions_layout() {
        assert_eq!(
            codex_probe_root(Path::new("/home/u/.codex/sessions")),
            Some(PathBuf::from("/home/u/.codex/sessions"))
        );
        // A fixture replay root must get NO probe (pure-mtime behavior).
        assert_eq!(codex_probe_root(Path::new("/tmp/fixture")), None);
        // A bare relative `sessions` has no parent to check.
        assert_eq!(codex_probe_root(Path::new("sessions")), None);
    }

    #[test]
    fn probe_root_accepts_resolved_codex_home_sessions_layout() {
        // A CODEX_HOME-shaped layout: the resolved home is NOT named
        // `.codex`, but its `sessions` child is codex's first-party rollout
        // root for this environment — the probe must attach, or CODEX_HOME
        // users silently lose the entire liveness ladder (admission bypass,
        // ProofOfLife, negative vouch, instant exit). The env→home
        // resolution itself is pinned by `platform::resolve_codex_home`'s
        // unit tests; this pins the probe gate against the resolved value.
        let home = tempfile::tempdir().unwrap();
        let sessions = home.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        assert_eq!(
            codex_probe_root_resolved(&sessions, home.path()),
            Some(sessions.clone())
        );
        // Replay roots stay probe-less even with a custom home resolved.
        assert_eq!(
            codex_probe_root_resolved(Path::new("/tmp/fixture"), home.path()),
            None
        );
        // `sessions` under a parent that is neither `.codex` nor the
        // resolved home is not first-party.
        assert_eq!(
            codex_probe_root_resolved(Path::new("/srv/other/sessions"), home.path()),
            None
        );
    }

    #[test]
    fn first_party_startup_window_excludes_old_finished_sessions() {
        let home = tempfile::tempdir().unwrap();
        let sessions = home.path().join("sessions");
        assert_eq!(
            codex_startup_window_resolved_with_probe_support(&sessions, home.path(), true),
            FIRST_PARTY_INITIAL_WINDOW
        );
        assert_eq!(
            codex_startup_window_resolved(Path::new("/tmp/fixture"), home.path()),
            DEFAULT_INITIAL_WINDOW,
            "custom replay roots keep the upstream history window"
        );
        assert_eq!(
            codex_startup_window_resolved_with_probe_support(&sessions, home.path(), false),
            DEFAULT_INITIAL_WINDOW,
            "platforms without an fd probe must retain the full startup reconstruction window"
        );
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        assert_eq!(
            codex_startup_window_resolved(&sessions, home.path()),
            FIRST_PARTY_INITIAL_WINDOW
        );
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        assert_eq!(
            codex_startup_window_resolved(&sessions, home.path()),
            DEFAULT_INITIAL_WINDOW
        );
    }

    #[test]
    fn live_ids_for_missing_root_is_some_empty_not_a_failure() {
        // canonicalize() fails on a nonexistent dir, but an ABSENT root is
        // not a probe failure — codex may simply never have run. Some(empty)
        // is the healthy "nothing alive" observation (#223: None would freeze
        // the negative-vouch ledger forever on machines without codex).
        let missing = Path::new("/definitely/not/a/real/.codex/sessions");
        let snap = live_codex_rollout_ids(missing).expect("absent root is not a probe failure");
        assert!(snap.is_empty());
        assert!(snap.pid_of.is_empty());
    }

    #[test]
    fn live_ids_for_unrelated_root_is_empty() {
        // Real FFI smoke: whatever processes exist, none hold a rollout open
        // under a fresh tempdir.
        let dir = tempfile::tempdir().unwrap();
        let snap = live_codex_rollout_ids(dir.path())
            .expect("a healthy system's enumeration must succeed");
        assert!(snap.is_empty());
    }
}
