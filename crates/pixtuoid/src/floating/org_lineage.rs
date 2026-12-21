//! Chart-only fallback for a Codex SubagentStart that predates attachment.
//! Never feeds the reducer: a recovered relationship is not evidence of activity.
use super::{
    tracking::Coverage,
    waterfront_session::{is_root_source, read_rollout_header},
};
use pixtuoid_core::{
    source::codex::{codex_id_from_path, is_session_uuid, open_codex_rollouts, SOURCE_NAME},
    state::AgentSlot,
    AgentId, SceneState,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

type Generations = BTreeMap<Arc<str>, SystemTime>;
type Roles = BTreeMap<Arc<str>, (SystemTime, Role)>;

enum Role {
    Root,
    Helper(Arc<str>, Option<SystemTime>),
    Unknown,
}

#[derive(Default)]
pub(super) struct Lineage {
    root: Option<PathBuf>,
    roles: Roles,
    worker: Option<JoinHandle<Roles>>,
    last_attempt: Option<Instant>,
}

impl Lineage {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root: Some(root),
            ..Self::default()
        }
    }

    fn role(&self, slot: &AgentSlot) -> Option<&Role> {
        let (at, role) = self.roles.get(&slot.session_id)?;
        (*at == slot.created_at && codex_slot(slot)).then_some(role)
    }

    pub(super) fn can_be_root(&self, slot: &AgentSlot) -> bool {
        slot.parent_id.is_none()
            && (self.root.is_none()
                || !codex_slot(slot)
                || matches!(self.role(slot), Some(Role::Root)))
    }

    pub(super) fn parent(&self, slot: &AgentSlot) -> Option<(AgentId, Option<SystemTime>)> {
        match self.role(slot)? {
            Role::Helper(parent, generation) => {
                Some((AgentId::from_parts(SOURCE_NAME, parent), *generation))
            }
            _ => None,
        }
    }

    pub(super) fn refresh(&mut self, scene: &SceneState, coverage: &Coverage) {
        let Some(root) = &self.root else { return };
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(Ok(batch)) = self.worker.take().map(JoinHandle::join) {
                self.roles.extend(batch);
            }
        }
        let live = generations(scene, coverage);
        self.roles.retain(|id, (at, role)| {
            if let Role::Helper(parent, generation @ None) = role {
                *generation = live.get(parent).copied();
            }
            live.get(id) == Some(at)
        });
        // Bound retries when a new file is not yet open or its first line is incomplete.
        const RETRY: Duration = Duration::from_secs(2);
        if self.worker.is_some() || self.last_attempt.is_some_and(|t| t.elapsed() < RETRY) {
            return;
        }
        let requested = scene
            .agents
            .values()
            .filter(|s| {
                s.parent_id.is_none()
                    && live.contains_key(&s.session_id)
                    && !self.roles.contains_key(&s.session_id)
            })
            .map(|s| s.session_id.clone())
            .collect::<BTreeSet<_>>();
        if requested.is_empty() {
            return;
        }
        let root = root.clone();
        self.last_attempt = Some(Instant::now());
        self.worker = thread::Builder::new()
            .spawn(move || {
                let paths = open_codex_rollouts(&root).unwrap_or_default();
                classify(&live, &requested, paths)
            })
            .ok();
    }

    #[cfg(test)]
    pub(super) fn from_paths(scene: &SceneState, coverage: &Coverage, paths: Vec<PathBuf>) -> Self {
        let live = generations(scene, coverage);
        let roles = classify(&live, &live.keys().cloned().collect(), paths);
        Self {
            roles,
            ..Self::new(PathBuf::new())
        }
    }
}

fn codex_slot(slot: &AgentSlot) -> bool {
    slot.source.as_ref() == SOURCE_NAME
        && is_session_uuid(&slot.session_id)
        && AgentId::from_parts(SOURCE_NAME, &slot.session_id) == slot.agent_id
}

fn generations(scene: &SceneState, coverage: &Coverage) -> Generations {
    scene
        .agents
        .iter()
        .filter(|(id, s)| {
            codex_slot(s)
                && s.exiting_at.is_none()
                && scene.is_live_generation(**id, s.created_at)
                && coverage.observes(SOURCE_NAME)
        })
        .map(|(_, s)| (s.session_id.clone(), s.created_at))
        .collect()
}

fn classify(live: &Generations, requested: &BTreeSet<Arc<str>>, paths: Vec<PathBuf>) -> Roles {
    let mut matching = BTreeMap::<_, BTreeSet<_>>::new();
    for path in paths {
        let key = codex_id_from_path(&path);
        if let Some(id) = requested.get(key.as_str()) {
            matching.entry(id).or_default().insert(path);
        }
    }
    matching
        .into_iter()
        .filter_map(|(id, paths)| {
            let role = if paths.len() == 1 {
                read_role(paths.first()?, live)?
            } else {
                Role::Unknown
            };
            Some((id.clone(), (*live.get(id)?, role)))
        })
        .collect()
}

fn read_role(path: &Path, live: &Generations) -> Option<Role> {
    #[derive(Deserialize)]
    struct Header {
        r#type: String,
        payload: Meta,
    }
    #[derive(Deserialize)]
    struct Meta {
        id: String,
        source: serde_json::Value,
    }
    let h: Header = read_rollout_header(path)?;
    if h.r#type != "session_meta" || h.payload.id != codex_id_from_path(path) {
        return Some(Role::Unknown);
    }
    let source = h.payload.source;
    if is_root_source(&source) {
        return Some(Role::Root);
    }
    let Some(parent) = source
        .pointer("/subagent/thread_spawn/parent_thread_id")
        .and_then(|v| v.as_str())
        .filter(|id| is_session_uuid(id) && *id != h.payload.id)
    else {
        return Some(Role::Unknown);
    };
    Some(Role::Helper(parent.into(), live.get(parent).copied()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    const CHILD: &str = "01234567-1234-1234-1234-000000000001";
    const PARENT: &str = "01234567-1234-1234-1234-000000000002";

    #[test]
    fn never_infer_relationships_from_incomplete_ambiguous_or_mismatched_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join(format!("rollout-2026-03-01T00-00-00-{CHILD}.jsonl"));
        let other = dir
            .path()
            .join(format!("rollout-2026-03-02T00-00-00-{CHILD}.jsonl"));
        let live = [(CHILD.into(), SystemTime::UNIX_EPOCH)]
            .into_iter()
            .collect();
        let requested = [CHILD.into()].into_iter().collect();
        let run = |paths| classify(&live, &requested, paths);
        let spawn = |id| json!({"subagent":{"thread_spawn":{"parent_thread_id":id}}});
        let valid = json!({"type":"session_meta","payload":{"id":CHILD,"source":spawn(PARENT)}});
        fs::write(&path, valid.to_string()).unwrap();
        assert!(run(vec![path.clone()]).is_empty());
        for invalid in [
            json!({"type":"response_item","payload":{"id":CHILD,"source":spawn(PARENT)}}),
            json!({"type":"session_meta","payload":{"id":PARENT,"source":spawn(CHILD)}}),
            json!({"type":"session_meta","payload":{"id":CHILD,"source":spawn("wrong")}}),
            json!({"type":"session_meta","payload":{"id":CHILD,"source":spawn(CHILD)}}),
            json!({"type":"session_meta","payload":{"id":CHILD,"source":{"parent_thread_id":PARENT}}}),
        ] {
            fs::write(&path, format!("{invalid}\n{valid}\n")).unwrap();
            assert!(matches!(run(vec![path.clone()])[CHILD].1, Role::Unknown));
        }
        fs::write(&path, format!("{valid}\n")).unwrap();
        assert!(matches!(
            run(vec![path.clone(), path.clone()])[CHILD].1,
            Role::Helper(_, None)
        ));
        assert!(matches!(
            run(vec![path.clone(), other])[CHILD].1,
            Role::Unknown
        ));
        assert!(classify(&live, &BTreeSet::new(), vec![path]).is_empty());
    }
}
