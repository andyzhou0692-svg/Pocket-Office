//! Only a verified Codex root owns this actor. The regular office's rendered
//! names, artificial residents, desk capacity, and "newest root wins" rule
//! are deliberately not identity evidence for this one-person view.
//! Without native descriptor proof or a live hook, automatic discovery stays
//! empty. A pinned non-exiting reducer session may instead be vouched for by
//! a turn start appended to its exact root rollout after we attached.
use pixtuoid_core::source::codex::{
    codex_id_from_path, codex_turn_running, decode_codex_line, derive_codex_label, is_session_uuid,
    open_codex_rollouts, SOURCE_NAME,
};
use pixtuoid_core::state::{ActivityState, SceneState};
use pixtuoid_core::{AgentEvent, AgentId};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VivianState {
    Working,
    Idle,
    Waiting,
    Absent,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    state: VivianState,
    live_hook: bool,
    child: bool,
    exiting: bool,
    generation: SystemTime,
}
type Slots = BTreeMap<String, Slot>;

fn slots(scene: &SceneState) -> Slots {
    scene
        .agents
        .iter()
        .filter_map(|(&id, s)| {
            let session = s.session_id.as_ref();
            if s.source.as_ref() != SOURCE_NAME
                || !is_session_uuid(session)
                || id != AgentId::from_parts(SOURCE_NAME, session)
            {
                return None;
            }
            let state = match s.state {
                ActivityState::Idle => VivianState::Idle,
                ActivityState::Active { .. } => VivianState::Working,
                ActivityState::Waiting { .. } => VivianState::Waiting,
            };
            Some((
                session.to_owned(),
                Slot {
                    state,
                    live_hook: s.exiting_at.is_none() && scene.is_live_generation(id, s.created_at),
                    child: s.parent_id.is_some(),
                    exiting: s.exiting_at.is_some(),
                    generation: s.created_at,
                },
            ))
        })
        .collect()
}

fn choose(
    pin: Option<&str>,
    roots: &BTreeMap<String, bool>,
    slots: &Slots,
) -> Result<String, VivianState> {
    let eligible = |id: &str| !slots.get(id).is_some_and(|s| s.child);
    if let Some(pin) = pin {
        return (eligible(pin) && roots.contains_key(pin))
            .then(|| pin.to_owned())
            .ok_or(VivianState::Absent);
    }
    let mut named = roots
        .iter()
        .filter(|(id, named)| **named && eligible(id))
        .map(|(id, _)| id);
    let mut all = roots.keys().filter(|id| eligible(id));
    let candidates: &mut dyn Iterator<Item = &String> = if named.clone().next().is_some() {
        &mut named
    } else {
        &mut all
    };
    let first = candidates.next().ok_or(VivianState::Absent)?;
    if candidates.next().is_some() {
        Err(VivianState::Ambiguous)
    } else {
        Ok(first.clone())
    }
}

fn display(turn: Option<VivianState>, slot: Option<&Slot>) -> VivianState {
    match turn {
        Some(VivianState::Idle) => VivianState::Idle,
        Some(VivianState::Working) if slot.is_some_and(|s| s.state == VivianState::Waiting) => {
            VivianState::Waiting
        }
        Some(state) => state,
        None => slot
            .filter(|s| s.live_hook)
            .map_or(VivianState::Absent, |s| s.state),
    }
}

pub(super) struct VivianTracker {
    inputs: watch::Sender<Slots>,
    state: watch::Receiver<VivianState>,
    _stop: mpsc::Sender<()>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Observation {
    #[default]
    Standalone,
    RegularOffice,
}

impl VivianTracker {
    pub(super) fn new(
        session: Option<String>,
        names: &BTreeMap<String, String>,
        root: PathBuf,
        observation: Observation,
    ) -> std::io::Result<Self> {
        // An invalid/non-UTF8 inherited binding is still an explicit binding: do not choose a different chat.
        let pin = match observation {
            Observation::Standalone => session.or_else(|| {
                std::env::var_os("CODEX_THREAD_ID").map(|s| s.to_string_lossy().into_owned())
            }),
            Observation::RegularOffice => session,
        };
        let aliases: BTreeSet<_> = names
            .iter()
            .filter(|(_, v)| v.as_str() == "Vivian")
            .map(|(k, _)| k.clone())
            .collect();
        let (inputs, scene) = watch::channel(Slots::new());
        let (tx, state) = watch::channel(VivianState::Absent);
        let (stop, rx) = mpsc::channel();
        thread::Builder::new()
            .name("waterfront-session".into())
            .spawn(move || {
                const POLL: Duration = Duration::from_secs(1);
                let mut monitor = Monitor {
                    observation,
                    ..Monitor::default()
                };
                loop {
                    let slots = scene.borrow().clone();
                    let next = if observation == Observation::RegularOffice
                        && (!slots.iter().any(|(id, slot)| {
                            !slot.child && !slot.exiting && pin.as_ref().is_none_or(|pin| pin == id)
                        }) || (pin.is_none() && aliases.is_empty()))
                    {
                        monitor.journal = None;
                        VivianState::Absent
                    } else {
                        let held = open_codex_rollouts(&root).unwrap_or_default();
                        monitor.update(&root, pin.as_deref(), &aliases, &slots, held)
                    };
                    tx.send_if_modified(|last| {
                        if *last == next {
                            false
                        } else {
                            *last = next;
                            true
                        }
                    });
                    if rx.recv_timeout(POLL) != Err(mpsc::RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            inputs,
            state,
            _stop: stop,
        })
    }
    pub(super) fn observe(&mut self, scene: &SceneState) -> VivianState {
        let next = slots(scene);
        self.inputs.send_if_modified(|old| {
            if old == &next {
                false
            } else {
                *old = next;
                true
            }
        });
        *self.state.borrow()
    }
}

#[derive(Default)]
struct Monitor {
    observation: Observation,
    headers: BTreeMap<PathBuf, Option<String>>,
    journal: Option<(PathBuf, Journal)>,
    // The fallback locates exact filenames only. A historical file by itself is never a live chat.
    located: BTreeMap<String, PathBuf>,
    last_lookup: Option<Instant>,
}

impl Monitor {
    fn update(
        &mut self,
        root: &Path,
        pin: Option<&str>,
        aliases: &BTreeSet<String>,
        slots: &Slots,
        held: Vec<PathBuf>,
    ) -> VivianState {
        if pin.is_some_and(|id| !is_session_uuid(id)) {
            return VivianState::Absent;
        }
        let held: BTreeMap<_, _> = held
            .into_iter()
            .map(|p| (codex_id_from_path(&p), p))
            .collect();
        let mut paths = held.clone();
        let wanted: BTreeSet<_> = pin.map_or_else(
            || {
                slots
                    .iter()
                    .filter(|(_, s)| s.live_hook && !s.child)
                    .map(|(id, _)| id.clone())
                    .collect()
            },
            |p| BTreeSet::from([p.to_owned()]),
        );
        self.located
            .retain(|id, p| wanted.contains(id) && p.is_file());
        let missing: BTreeSet<_> = wanted
            .iter()
            .filter(|id| !held.contains_key(*id) && !self.located.contains_key(*id))
            .cloned()
            .collect();
        const RETRY_LOOKUP: Duration = Duration::from_secs(5);
        if !missing.is_empty() && self.last_lookup.is_none_or(|t| t.elapsed() >= RETRY_LOOKUP) {
            self.last_lookup = Some(Instant::now());
            locate(root, &missing, &mut self.located, 0);
        }
        paths.extend(self.located.iter().map(|(id, p)| (id.clone(), p.clone())));
        paths
            .retain(|id, _| pin.is_none_or(|p| id == p) && !slots.get(id).is_some_and(|s| s.child));
        if self.observation == Observation::RegularOffice {
            paths.retain(|id, _| slots.get(id).is_some_and(|s| !s.exiting));
        }
        self.headers.retain(|p, _| paths.values().any(|v| v == p));
        let mut roots = BTreeMap::new();
        for (id, path) in &paths {
            if !self.headers.contains_key(path) {
                if let Some(classified) = root_alias(path, id) {
                    self.headers.insert(path.clone(), classified);
                }
            }
            if let Some(Some(alias)) = self.headers.get(path) {
                let named = aliases.contains(alias);
                if self.observation == Observation::RegularOffice && pin.is_none() && !named {
                    continue;
                }
                if held.contains_key(id)
                    || slots.get(id).is_some_and(|s| s.live_hook)
                    || pin == Some(id.as_str())
                {
                    roots.insert(id.clone(), named);
                }
            }
        }
        let id = match choose(pin, &roots, slots) {
            Ok(id) => id,
            Err(state) => {
                self.journal = None;
                return state;
            }
        };
        let path = &paths[&id];
        let slot = slots.get(&id);
        if self.observation == Observation::RegularOffice {
            if let Some(slot) = slot.filter(|s| s.live_hook) {
                // Once the regular reducer has live proof for this exact generation,
                // its state wins, including permission waits and debounced activity.
                self.journal = None;
                return slot.state;
            }
        }
        if self.journal.as_ref().is_none_or(|(old, _)| old != path) {
            self.journal = Some((path.clone(), Journal::default()));
        }
        let Some((_, journal)) = self.journal.as_mut() else {
            return VivianState::Absent;
        };
        let open = held.contains_key(&id);
        let generation = slot.filter(|s| !s.exiting).map(|s| s.generation);
        if journal.slot_generation.is_some() && journal.slot_generation != generation {
            journal.saw_live_start = false;
        }
        journal.slot_generation = generation;
        let Some(turn) = journal.read(path, open) else {
            return VivianState::Absent;
        };
        // Without descriptor proof only a fresh start vouches for the reducer slot:
        // a late completion of an old chat cannot create an idle actor.
        if !open
            && !slot.is_some_and(|s| {
                !s.exiting && (s.live_hook || (journal.saw_live_start && !journal.ever_held))
            })
        {
            return VivianState::Absent;
        }
        display(turn, slot)
    }
}

fn locate(dir: &Path, ids: &BTreeSet<String>, out: &mut BTreeMap<String, PathBuf>, depth: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let name = e.file_name();
        let name = name.to_string_lossy();
        if kind.is_dir() && depth < 3 && name.bytes().all(|c| c.is_ascii_digit()) {
            locate(&e.path(), ids, out, depth + 1);
        } else if kind.is_file() && name.starts_with("rollout-") && name.ends_with(".jsonl") {
            let path = e.path();
            let id = codex_id_from_path(&path);
            if ids.contains(&id) {
                out.insert(id, path);
            }
        }
    }
}

pub(super) fn read_rollout_header<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    const MAX_HEADER: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    BufReader::new(File::open(path).ok()?.take(MAX_HEADER))
        .read_until(b'\n', &mut bytes)
        .ok()?;
    if bytes.last() != Some(&b'\n') {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub(super) fn is_root_source(source: &serde_json::Value) -> bool {
    matches!(source.as_str(), Some("cli" | "vscode" | "exec" | "mcp"))
}

// Outer None means not published yet; cache only a conclusive role.
fn root_alias(path: &Path, id: &str) -> Option<Option<String>> {
    #[derive(Deserialize)]
    struct Header {
        r#type: String,
        payload: Meta,
    }
    #[derive(Deserialize)]
    struct Meta {
        id: String,
        source: serde_json::Value,
        cwd: PathBuf,
    }
    let h: Header = read_rollout_header(path)?;
    // Unknown wire roles and both subagent forms (thread_spawn AND other) fail closed.
    if h.r#type != "session_meta" || h.payload.id != id || !is_root_source(&h.payload.source) {
        return Some(None);
    }
    Some(Some(derive_codex_label(path, SOURCE_NAME, &h.payload.cwd)))
}

#[derive(Default)]
struct Journal {
    length: Option<u64>,
    turn: Option<VivianState>,
    saw_live_start: bool,
    slot_generation: Option<SystemTime>,
    ever_held: bool,
}

impl Journal {
    fn read(&mut self, path: &Path, open: bool) -> Option<Option<VivianState>> {
        let mut file = File::open(path).ok()?;
        let end = file.metadata().ok()?.len();
        self.ever_held |= open;
        let prior = self.length;
        if prior != Some(end) {
            let floor = prior.filter(|n| *n < end).unwrap_or(0);
            if floor == 0 {
                self.turn = None;
                self.saw_live_start = false;
            }
            let mut pulse_floor = floor;
            if let Some((turn, offset)) = latest_record(&mut file, end, floor, boundary) {
                self.turn = Some(turn);
                if !self.ever_held && !self.saw_live_start && prior.is_some_and(|n| n <= end) {
                    // A short turn can both start and finish between samples.
                    self.saw_live_start = turn == VivianState::Working
                        || latest_record(&mut file, offset, floor, |record| {
                            boundary(record).filter(|state| *state == VivianState::Working)
                        })
                        .is_some();
                }
                pulse_floor = offset;
            }
            // A large live rollout can be attached at EOF by the regular watcher.
            // Rehydrate a pending permission and its resume only inside the known active turn.
            if matches!(self.turn, Some(VivianState::Working | VivianState::Waiting))
                && pulse_floor < end
            {
                let path = path.to_string_lossy();
                if let Some((state, _)) = latest_record(&mut file, end, pulse_floor, |line| {
                    let record: Event<'_> = serde_json::from_slice(line).ok()?;
                    if !matches!(record.r#type, "event_msg" | "response_item") {
                        return None;
                    }
                    let value = serde_json::from_slice(line).ok()?;
                    decode_codex_line(&path, SOURCE_NAME, value)
                        .ok()?
                        .into_iter()
                        .find_map(|event| match event {
                            AgentEvent::Waiting { .. } => Some(VivianState::Waiting),
                            AgentEvent::ActivityStart { .. } => Some(VivianState::Working),
                            _ => None,
                        })
                }) {
                    self.turn = Some(state);
                }
            }
            self.length = Some(end);
        }
        Some(self.turn)
    }
}

// Deep active turns can have megabytes of output after their start. Scan in
// fixed memory once off the UI thread; subsequent reads stop at the observed length.
// Parse only complete outer event records. Nested tool data and quoted messages cannot set state.
fn latest_record(
    file: &mut File,
    end: u64,
    floor: u64,
    decode: impl Fn(&[u8]) -> Option<VivianState>,
) -> Option<(VivianState, u64)> {
    const BLOCK: usize = 16 * 1024;
    const MAX_RECORD: usize = 256 * 1024;
    let mut hi = end;
    let lower = floor.saturating_sub(MAX_RECORD as u64);
    let mut reverse = Vec::new();
    let mut complete_end = None;
    let mut oversized = false;
    let mut buf = [0; BLOCK];
    while hi > lower {
        let lo = hi.saturating_sub(BLOCK as u64).max(lower);
        let n = (hi - lo) as usize;
        file.seek(SeekFrom::Start(lo)).ok()?;
        file.read_exact(&mut buf[..n]).ok()?;
        for i in (0..n).rev() {
            if buf[i] == b'\n' {
                if let Some(record_end) = complete_end {
                    if record_end <= floor {
                        return None;
                    }
                    if !oversized {
                        reverse.reverse();
                        if let Some(state) = decode(&reverse) {
                            return Some((state, record_end));
                        }
                    }
                }
                complete_end = Some(lo + i as u64 + 1);
                oversized = false;
                reverse.clear();
            } else if complete_end.is_some() && reverse.len() < MAX_RECORD {
                reverse.push(buf[i]);
            } else if complete_end.is_some() {
                oversized = true;
            }
        }
        hi = lo;
    }
    if lower == 0 && !oversized {
        let record_end = complete_end.filter(|end| *end > floor)?;
        reverse.reverse();
        return decode(&reverse).map(|s| (s, record_end));
    }
    None
}

#[derive(Deserialize)]
struct Event<'a> {
    r#type: &'a str,
    #[serde(borrow)]
    payload: Inner<'a>,
}
#[derive(Deserialize)]
struct Inner<'a> {
    r#type: &'a str,
}
fn boundary(line: &[u8]) -> Option<VivianState> {
    let e: Event<'_> = serde_json::from_slice(line).ok()?;
    codex_turn_running(e.r#type, e.payload.r#type).map(|running| {
        if running {
            VivianState::Working
        } else {
            VivianState::Idle
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixtuoid_core::state::reducer::Reducer;
    use pixtuoid_core::{AgentEvent, AgentId, Transport};
    use std::time::SystemTime;

    const ID: &str = "11111111-2222-4333-8444-555555555555";
    const OTHER: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

    fn header(id: &str, source: serde_json::Value) -> String {
        format!(
            "{}\n",
            serde_json::json!({"type":"session_meta","payload":{"id":id,"source":source,"cwd":"/project"}})
        )
    }
    fn append(path: &Path, bytes: &[u8]) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }

    #[test]
    fn regular_office_only_shows_a_verified_selected_reducer_root() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("rollout-{ID}.jsonl"));
        fs::write(&path, header(ID, serde_json::json!("vscode"))).unwrap();
        let mut monitor = Monitor {
            observation: Observation::RegularOffice,
            ..Monitor::default()
        };
        let alias = derive_codex_label(&path, SOURCE_NAME, Path::new("/project"));
        let names = BTreeSet::from([alias]);
        let unnamed = BTreeSet::new();
        let mut scene = SceneState::uniform(8);
        let mut reducer = Reducer::new();
        let id = AgentId::from_parts(SOURCE_NAME, ID);
        let now = SystemTime::now();
        let mut check = |scene: &SceneState, pin, names: &BTreeSet<String>| {
            monitor.update(dir.path(), pin, names, &slots(scene), vec![path.clone()])
        };
        let start = |source: &str| AgentEvent::SessionStart {
            agent_id: AgentId::from_parts(source, ID),
            source: source.into(),
            session_id: ID.into(),
            cwd: "/project".into(),
            parent_id: None,
        };
        reducer.apply(&mut scene, start("visual-coworker"), now, Transport::Hook);
        append(
            &path,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        assert_eq!(
            check(&scene, Some(ID), &names),
            VivianState::Absent,
            "held transcript without a real reducer slot"
        );
        reducer.apply(&mut scene, start(SOURCE_NAME), now, Transport::Hook);
        assert_eq!(
            check(&scene, None, &unnamed),
            VivianState::Absent,
            "never alias an unrelated chat"
        );
        assert_eq!(check(&scene, Some(OTHER), &names), VivianState::Absent);
        assert_eq!(
            check(&scene, Some(ID), &names),
            VivianState::Idle,
            "live reducer slot is authoritative"
        );
        reducer.apply(
            &mut scene,
            AgentEvent::ActivityStart {
                agent_id: id,
                tool_use_id: None,
                detail: None,
            },
            now,
            Transport::Hook,
        );
        assert_eq!(check(&scene, None, &names), VivianState::Working);
        reducer.apply(
            &mut scene,
            AgentEvent::Waiting {
                agent_id: id,
                reason: "approval".into(),
            },
            now,
            Transport::Hook,
        );
        assert_eq!(check(&scene, Some(ID), &names), VivianState::Waiting);
        let slot = scene.agents.get_mut(&id).unwrap();
        slot.parent_id = Some(AgentId::from_parts(SOURCE_NAME, OTHER));
        assert_eq!(check(&scene, Some(ID), &names), VivianState::Absent);
        let slot = scene.agents.get_mut(&id).unwrap();
        slot.parent_id = None;
        slot.exiting_at = Some(now);
        assert_eq!(check(&scene, Some(ID), &names), VivianState::Absent);
    }
    #[test]
    fn first_publish_waits_for_a_real_header_and_held_finished_chat_stays_idle() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        append(&p, b"");
        let mut monitor = Monitor::default();
        let mut step = |open| {
            monitor.update(
                dir.path(),
                Some(ID),
                &BTreeSet::new(),
                &Slots::new(),
                if open { vec![p.clone()] } else { vec![] },
            )
        };
        assert_eq!(step(true), VivianState::Absent);
        append(&p, header(ID, serde_json::json!("vscode")).as_bytes());
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        assert_eq!(step(true), VivianState::Working);
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}",
        );
        assert_eq!(step(true), VivianState::Working);
        append(&p, b"\n");
        assert_eq!(step(true), VivianState::Idle);
        // No reducer slot, live hook, recent event, or idle timeout; the held identity is the proof.
        assert_eq!(step(true), VivianState::Idle);
        assert_eq!(step(false), VivianState::Absent);
    }

    #[test]
    fn a_flat_rollout_child_or_an_unobserved_disk_file_cannot_own_vivian() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        for source in [
            serde_json::json!({"subagent":{"thread_spawn":{"parent_thread_id":OTHER}}}),
            serde_json::json!({"subagent":{"other":"review"}}),
            serde_json::json!("unexpected"),
        ] {
            fs::write(&p, header(ID, source)).unwrap();
            assert_eq!(
                Monitor::default().update(
                    dir.path(),
                    Some(ID),
                    &BTreeSet::new(),
                    &Slots::new(),
                    vec![p.clone()]
                ),
                VivianState::Absent
            );
        }
        fs::write(&p, header(ID, serde_json::json!("vscode"))).unwrap();
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        assert_eq!(
            Monitor::default().update(
                dir.path(),
                Some(ID),
                &BTreeSet::new(),
                &Slots::new(),
                vec![]
            ),
            VivianState::Absent
        );
    }

    #[test]
    fn hookless_decoder_and_real_reducer_drive_the_bound_root() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        fs::write(&p, header(ID, serde_json::json!("vscode"))).unwrap();
        let mut monitors = [
            Monitor::default(),
            Monitor {
                observation: Observation::RegularOffice,
                ..Monitor::default()
            },
        ];
        let now = SystemTime::now();
        let mut reducer = Reducer::new();
        let mut scene = SceneState::uniform(8);
        reducer.apply(
            &mut scene,
            AgentEvent::SessionStart {
                agent_id: AgentId::from_parts("codex", ID),
                source: "codex".into(),
                session_id: ID.into(),
                cwd: "/desk".into(),
                parent_id: None,
            },
            now,
            Transport::Jsonl,
        );
        let mut roots = BTreeMap::from([(ID.to_owned(), false)]);
        for (kind, expected) in [
            ("task_started", VivianState::Working),
            ("task_complete", VivianState::Idle),
        ] {
            let frame = serde_json::json!({"type":"event_msg","payload":{"type":kind}});
            append(&p, format!("{frame}\n").as_bytes());
            for event in pixtuoid_core::source::codex::decode_codex_line(
                &format!("rollout-{ID}.jsonl"),
                "codex",
                frame,
            )
            .unwrap()
            {
                reducer.apply(&mut scene, event, now, Transport::Jsonl);
            }
            let slots = slots(&scene);
            assert_eq!(choose(Some(ID), &roots, &slots), Ok(ID.to_owned()));
            for monitor in &mut monitors {
                assert_eq!(
                    monitor.update(
                        dir.path(),
                        Some(ID),
                        &BTreeSet::new(),
                        &slots,
                        vec![p.clone()]
                    ),
                    expected
                );
            }
        }
        roots.insert(OTHER.into(), false);
        assert_eq!(
            choose(None, &roots, &BTreeMap::new()),
            Err(VivianState::Ambiguous)
        );
        roots.insert(OTHER.into(), true);
        assert_eq!(
            choose(None, &roots, &BTreeMap::new()),
            Ok(OTHER.to_string())
        );
        roots.insert(ID.into(), true);
        assert_eq!(
            choose(None, &roots, &BTreeMap::new()),
            Err(VivianState::Ambiguous)
        );
        roots.remove(ID);
        assert_eq!(
            choose(Some(ID), &roots, &BTreeMap::new()),
            Err(VivianState::Absent)
        );
    }

    #[test]
    fn no_fd_needs_an_explicit_pin_fresh_boundary_and_non_exiting_slot() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        fs::write(&p, header(ID, serde_json::json!("vscode"))).unwrap();
        let begin = br#"{"type":"event_msg","payload":{"type":"turn_started"}}"#;
        append(&p, begin);
        append(&p, b"\n");
        let mut slots = Slots::from([(
            ID.into(),
            Slot {
                state: VivianState::Working,
                child: false,
                live_hook: false,
                exiting: false,
                generation: SystemTime::UNIX_EPOCH,
            },
        )]);
        let mut monitor = Monitor::default();
        let mut step =
            |pin, slots: &Slots| monitor.update(dir.path(), pin, &BTreeSet::new(), slots, vec![]);
        assert_eq!(step(None, &slots), VivianState::Absent);
        assert_eq!(step(Some(ID), &slots), VivianState::Absent);
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
        );
        assert_eq!(
            step(Some(ID), &slots),
            VivianState::Absent,
            "a late end alone cannot admit a disk-only session"
        );
        append(
            &p,
            br#"{"type":"response_item","payload":{"type":"task_started"}}"#,
        );
        append(&p, b"\n");
        assert_eq!(step(Some(ID), &slots), VivianState::Absent);
        append(&p, begin);
        assert_eq!(step(Some(ID), &slots), VivianState::Absent);
        append(&p, b"\n");
        assert_eq!(step(Some(ID), &slots), VivianState::Working);
        slots.get_mut(ID).unwrap().exiting = true;
        assert_eq!(step(Some(ID), &slots), VivianState::Absent);
        slots.get_mut(ID).unwrap().exiting = false;
        assert_eq!(
            step(Some(ID), &slots),
            VivianState::Absent,
            "a later slot cannot reuse its predecessor's proof"
        );
        append(&p, begin);
        append(&p, b"\n");
        assert_eq!(step(Some(ID), &slots), VivianState::Working);
        slots.get_mut(ID).unwrap().generation += Duration::from_secs(1);
        assert_eq!(
            step(Some(ID), &slots),
            VivianState::Absent,
            "even if retirement and re-admission fell between polls"
        );
        assert_eq!(step(None, &slots), VivianState::Absent);
    }

    #[test]
    fn a_whole_new_turn_between_no_fd_polls_can_bind_a_resting_root() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        fs::write(&p, header(ID, serde_json::json!("vscode"))).unwrap();
        let mut journal = Journal::default();
        assert_eq!(journal.read(&p, false), Some(None));
        append(&p, b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n");
        assert_eq!(journal.read(&p, false), Some(Some(VivianState::Idle)));
        assert!(journal.saw_live_start);
    }

    #[test]
    fn cold_attach_recovers_an_open_permission_gate_and_ignores_stale_gates() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        fs::write(&p, header(ID, serde_json::json!("vscode"))).unwrap();
        let mut monitor = Monitor::default();
        let mut step = || {
            monitor.update(
                dir.path(),
                Some(ID),
                &BTreeSet::new(),
                &Slots::new(),
                vec![p.clone()],
            )
        };
        for (outer, inner) in [
            ("event_msg", "task_started"),
            ("response_item", "function_call"),
        ] {
            let row = serde_json::json!({"type":outer,"payload":{"type":inner,"name":"exec_command","arguments":r#"{"sandbox_permissions":"require_escalated"}"#}});
            append(&p, format!("{row}\n").as_bytes());
        }
        assert_eq!(step(), VivianState::Waiting);
        append(
            &p,
            b"{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call_output\"}}\n",
        );
        assert_eq!(step(), VivianState::Working);
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
        );
        assert_eq!(step(), VivianState::Idle);
        assert_eq!(
            Monitor::default().update(
                dir.path(),
                Some(ID),
                &BTreeSet::new(),
                &Slots::new(),
                vec![p]
            ),
            VivianState::Idle
        );
    }

    #[test]
    fn cold_attach_recovers_a_deep_real_turn_but_absence_of_a_boundary_is_not_idle() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(format!("rollout-{ID}.jsonl"));
        fs::write(&p, header(ID, serde_json::json!("vscode"))).unwrap();
        let mut monitor = Monitor::default();
        assert_eq!(
            monitor.update(
                dir.path(),
                Some(ID),
                &BTreeSet::new(),
                &Slots::new(),
                vec![p.clone()]
            ),
            VivianState::Absent
        );
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        );
        let f = fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_len(f.metadata().unwrap().len() + 9 * 1024 * 1024)
            .unwrap();
        append(&p, b"\n");
        let mut journal = Journal::default();
        assert_eq!(journal.read(&p, true), Some(Some(VivianState::Working)));
        append(
            &p,
            b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n",
        );
        assert_eq!(journal.read(&p, true), Some(Some(VivianState::Idle)));
    }
}
