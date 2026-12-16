use crate::floating::illustrated::title;
use crate::floating::tracking::Coverage;
use pixtuoid_core::{state::ActivityState, SceneState};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Activity {
    pub(super) working: Vec<String>,
    pub(super) waiting: Vec<String>,
    pub(super) tracking_unavailable: bool,
}

impl Activity {
    pub(super) fn from_scene(scene: &SceneState, coverage: &Coverage) -> Self {
        let mut summary = Self {
            tracking_unavailable: !coverage.can_confirm_idle,
            ..Self::default()
        };
        for (&id, slot) in &scene.agents {
            // A replayed transcript may say "active" even when that lifetime ended.
            if slot.exiting_at.is_some()
                || !scene.is_live_generation(id, slot.created_at)
                || !coverage.observes(&slot.source)
            {
                continue;
            }
            let names = match slot.state {
                ActivityState::Active { .. } => &mut summary.working,
                ActivityState::Waiting { .. } => &mut summary.waiting,
                ActivityState::Idle => continue,
            };
            let name: String = title(&slot.label)
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            let name = name.trim();
            names.push(
                if name.is_empty() {
                    "Unnamed agent"
                } else {
                    name
                }
                .to_owned(),
            );
        }
        summary.working.sort_unstable();
        summary.waiting.sort_unstable();
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixtuoid_core::{
        state::{ActivityState, ToolKind},
        AgentEvent, AgentId, Reducer, Transport,
    };
    use std::time::{Duration, SystemTime};

    fn activity(scene: &SceneState) -> Activity {
        Activity::from_scene(
            scene,
            &Coverage::for_sources(&["codex".to_owned()].into_iter().collect(), &[]),
        )
    }

    fn enter(
        scene: &mut SceneState,
        reducer: &mut Reducer,
        key: &str,
        parent_id: Option<AgentId>,
        name: &str,
        state: ActivityState,
        transport: Transport,
    ) -> AgentId {
        let agent_id = AgentId::from_parts("codex", key);
        reducer.apply(
            scene,
            AgentEvent::SessionStart {
                agent_id,
                parent_id,
                source: "codex".into(),
                session_id: key.into(),
                cwd: "/private/fixture".into(),
            },
            SystemTime::UNIX_EPOCH,
            transport,
        );
        let slot = scene.agents.get_mut(&agent_id).unwrap();
        slot.label = name.into();
        slot.state = state;
        agent_id
    }

    fn working() -> ActivityState {
        ActivityState::Active {
            detail: Some("private tool details".into()),
            tool_use_id: None,
            kind: ToolKind::Other,
        }
    }

    fn waiting() -> ActivityState {
        ActivityState::Waiting {
            reason: "private approval details".into(),
        }
    }

    #[test]
    fn a_dead_watchers_stale_wait_does_not_hide_a_healthy_workers_name() {
        use pixtuoid_core::source::manager::SourceDeath;
        let now = SystemTime::UNIX_EPOCH;
        let mut scene = SceneState::uniform(2);
        let mut reducer = Reducer::new();
        enter(
            &mut scene,
            &mut reducer,
            "1",
            None,
            "Vivian",
            working(),
            Transport::Hook,
        );
        let copilot = AgentId::from_parts("copilot", "2");
        reducer.apply(
            &mut scene,
            AgentEvent::SessionStart {
                agent_id: copilot,
                parent_id: None,
                source: "copilot".into(),
                session_id: "2".into(),
                cwd: "/test".into(),
            },
            now,
            Transport::Jsonl,
        );
        reducer.apply(
            &mut scene,
            AgentEvent::Waiting {
                agent_id: copilot,
                reason: "input".into(),
            },
            now,
            Transport::Jsonl,
        );
        let sources = ["codex".to_owned(), "copilot".to_owned()]
            .into_iter()
            .collect();
        let before = Activity::from_scene(&scene, &Coverage::for_sources(&sources, &[]));
        assert_eq!(before.waiting.len(), 1);
        let covered = Coverage::for_sources(&sources, &[SourceDeath::new("copilot", "failed")]);
        let after = Activity::from_scene(&scene, &covered);
        assert!(after.waiting.is_empty());
        assert_eq!(after.working, ["Vivian"]);
        assert!(after.tracking_unavailable);
    }

    #[test]
    fn ordered_badge_names_cover_root_and_delegates_on_every_floor() {
        let mut scene = SceneState::uniform(1);
        let mut reducer = Reducer::new();
        let vivian = enter(
            &mut scene,
            &mut reducer,
            "1",
            None,
            "Vivian",
            working(),
            Transport::Hook,
        );
        let alison = enter(
            &mut scene,
            &mut reducer,
            "2",
            Some(vivian),
            "Alison (Research)",
            working(),
            Transport::Hook,
        );
        let tom = enter(
            &mut scene,
            &mut reducer,
            "3",
            Some(vivian),
            "Tao Chen",
            waiting(),
            Transport::Hook,
        );
        assert_ne!(
            scene.agents[&vivian].floor_idx,
            scene.agents[&tom].floor_idx
        );
        let summary = activity(&scene);
        assert_eq!(summary.working, ["Alison", "Vivian"]);
        assert_eq!(summary.waiting, ["Tao Chen"]);

        scene.agents.get_mut(&tom).unwrap().state = working();
        scene.agents.get_mut(&alison).unwrap().exiting_at = Some(SystemTime::UNIX_EPOCH);
        scene.agents.get_mut(&vivian).unwrap().state = ActivityState::Idle;
        let summary = activity(&scene);
        assert_eq!(summary.working, ["Tao Chen"]);
        assert!(summary.waiting.is_empty());
        scene.agents.remove(&tom);
        assert_eq!(activity(&scene), Activity::default());
    }

    #[test]
    fn historical_or_reused_slots_never_advertise_work() {
        let mut scene = SceneState::uniform(8);
        let mut reducer = Reducer::new();
        enter(
            &mut scene,
            &mut reducer,
            "1",
            None,
            "Old worker",
            working(),
            Transport::Jsonl,
        );
        enter(
            &mut scene,
            &mut reducer,
            "2",
            None,
            "Old approval",
            waiting(),
            Transport::Jsonl,
        );
        let id = enter(
            &mut scene,
            &mut reducer,
            "3",
            None,
            "Reused slot",
            working(),
            Transport::Hook,
        );
        scene.agents.get_mut(&id).unwrap().created_at += Duration::from_secs(1);
        assert_eq!(activity(&scene), Activity::default());
    }

    #[test]
    fn empty_badge_names_still_count_and_never_fall_back_to_session_details() {
        let mut scene = SceneState::uniform(8);
        let mut reducer = Reducer::new();
        enter(
            &mut scene,
            &mut reducer,
            "private-session",
            None,
            " (Guest)",
            working(),
            Transport::Hook,
        );
        let summary = activity(&scene);
        assert_eq!(summary.working, ["Unnamed agent"]);
    }
}
