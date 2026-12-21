use std::time::Duration;

use pixtuoid_core::source::codex::SOURCE_NAME;
use pixtuoid_core::{AgentEvent, AgentId, Reducer, SceneState, ToolDetail, Transport};

const UUID: &str = "test-turn";

#[test]
fn codex_work_preserves_approvals_and_expires_if_proof_disappears() {
    use pixtuoid_core::state::{
        reducer::{ACTIVE_GRACE_WINDOW, PROOF_OF_LIFE_TTL},
        ActivityState,
    };
    let now = std::time::SystemTime::UNIX_EPOCH;
    let mut scene = SceneState::uniform(1);
    let mut reducer = Reducer::new();
    let id = AgentId::from_parts(SOURCE_NAME, UUID);
    let verified = || AgentEvent::VerifiedRunningTurn {
        agent_id: id,
        fresh_start: false,
    };
    reducer.apply(&mut scene, verified(), now, Transport::Jsonl);
    assert!(scene.agents.is_empty());
    reducer.apply(
        &mut scene,
        AgentEvent::SessionStart {
            agent_id: id,
            source: SOURCE_NAME.into(),
            session_id: UUID.into(),
            cwd: "/repo".into(),
            parent_id: None,
        },
        now,
        Transport::Jsonl,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::ProofOfLife { agent_id: id },
        now,
        Transport::Jsonl,
    );
    assert!(!scene.is_live_generation(id, now));
    reducer.apply(&mut scene, verified(), now, Transport::Jsonl);
    let expires = now + PROOF_OF_LIFE_TTL;
    reducer.tick(&mut scene, expires - Duration::from_millis(1));
    assert!(matches!(
        scene.agents[&id].state,
        ActivityState::Active { .. }
    ));
    reducer.tick(&mut scene, expires);
    assert!(matches!(scene.agents[&id].state, ActivityState::Idle));
    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: id,
            reason: "permission".into(),
        },
        expires,
        Transport::Hook,
    );
    reducer.apply(&mut scene, verified(), expires, Transport::Jsonl);
    reducer.apply(
        &mut scene,
        AgentEvent::CodexToolFinished {
            agent_id: id,
            tool_use_id: None,
        },
        expires,
        Transport::Hook,
    );
    let stop = expires + ACTIVE_GRACE_WINDOW;
    reducer.tick(&mut scene, stop);
    assert!(matches!(
        scene.agents[&id].state,
        ActivityState::Waiting { .. }
    ));
    reducer.apply(
        &mut scene,
        AgentEvent::ActivityEnd {
            agent_id: id,
            tool_use_id: None,
        },
        stop,
        Transport::Hook,
    );
    reducer.apply(&mut scene, verified(), stop, Transport::Jsonl);
    reducer.tick(&mut scene, stop + ACTIVE_GRACE_WINDOW);
    assert!(matches!(scene.agents[&id].state, ActivityState::Idle));
    let later = stop + PROOF_OF_LIFE_TTL;
    reducer.apply(&mut scene, verified(), later, Transport::Jsonl);
    assert!(matches!(scene.agents[&id].state, ActivityState::Idle));

    reducer.apply(
        &mut scene,
        AgentEvent::ActivityStart {
            agent_id: id,
            tool_use_id: None,
            detail: None,
        },
        later,
        Transport::Jsonl,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::CodexToolFinished {
            agent_id: id,
            tool_use_id: None,
        },
        later,
        Transport::Hook,
    );
    let end = later + ACTIVE_GRACE_WINDOW;
    reducer.tick(&mut scene, end);
    assert!(matches!(
        scene.agents[&id].state,
        ActivityState::Active { .. }
    ));
    reducer.apply(
        &mut scene,
        AgentEvent::ActivityEnd {
            agent_id: id,
            tool_use_id: None,
        },
        end,
        Transport::Hook,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::SessionEnd {
            agent_id: id,
            as_child: false,
        },
        end,
        Transport::Jsonl,
    );
    let next = end + pixtuoid_core::state::reducer::EXIT_GRACE_WINDOW + Duration::from_millis(1);
    reducer.tick(&mut scene, next);
    assert!(scene.agents.is_empty());
    reducer.apply(
        &mut scene,
        AgentEvent::SessionStart {
            agent_id: id,
            source: SOURCE_NAME.into(),
            session_id: UUID.into(),
            cwd: "/repo".into(),
            parent_id: None,
        },
        next,
        Transport::Jsonl,
    );
    reducer.apply(&mut scene, verified(), next, Transport::Jsonl);
    assert!(matches!(
        scene.agents[&id].state,
        ActivityState::Active { .. }
    ));
}

#[test]
fn codex_work_parallel_finish_preserves_the_tool_pending_approval() {
    use pixtuoid_core::state::ActivityState;
    let mut scene = SceneState::uniform(1);
    let mut reducer = Reducer::new();
    let id = AgentId::from_parts(SOURCE_NAME, UUID);
    let now = std::time::SystemTime::UNIX_EPOCH;
    let finish = |tuid: &str| AgentEvent::CodexToolFinished {
        agent_id: id,
        tool_use_id: Some(tuid.into()),
    };
    reducer.apply(
        &mut scene,
        AgentEvent::SessionStart {
            agent_id: id,
            source: SOURCE_NAME.into(),
            session_id: UUID.into(),
            cwd: "/repo".into(),
            parent_id: None,
        },
        now,
        Transport::Jsonl,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::VerifiedRunningTurn {
            agent_id: id,
            fresh_start: false,
        },
        now,
        Transport::Jsonl,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::ActivityStart {
            agent_id: id,
            tool_use_id: Some("B".into()),
            detail: None,
        },
        now,
        Transport::Hook,
    );
    reducer.apply(&mut scene, finish("A"), now, Transport::Hook);
    reducer.apply(
        &mut scene,
        AgentEvent::CodexToolFinished {
            agent_id: id,
            tool_use_id: None,
        },
        now,
        Transport::Hook,
    );
    assert!(
        matches!(&scene.agents[&id].state, ActivityState::Active {tool_use_id: Some(tuid), ..} if &**tuid == "B")
    );
    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: id,
            reason: "permission".into(),
        },
        now,
        Transport::Hook,
    );
    reducer.apply(&mut scene, finish("B"), now, Transport::Hook);
    assert!(matches!(
        scene.agents[&id].state,
        ActivityState::Active {
            tool_use_id: None,
            ..
        }
    ));
}

#[test]
fn codex_work_dispatch_finish_drains_and_deduplicates() {
    use pixtuoid_core::state::{reducer::ACTIVE_GRACE_WINDOW, ActivityState};
    let mut scene = SceneState::uniform(1);
    let mut reducer = Reducer::new();
    let id = AgentId::from_parts(SOURCE_NAME, UUID);
    let now = std::time::SystemTime::UNIX_EPOCH;
    let start = |tuid: &str, detail| AgentEvent::ActivityStart {
        agent_id: id,
        tool_use_id: Some(tuid.into()),
        detail,
    };
    let finish = |tuid: &str| AgentEvent::CodexToolFinished {
        agent_id: id,
        tool_use_id: Some(tuid.into()),
    };
    reducer.apply(
        &mut scene,
        start("task", Some(ToolDetail::Task)),
        now,
        Transport::Hook,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: id,
            reason: "permission".into(),
        },
        now,
        Transport::Hook,
    );
    reducer.apply(&mut scene, finish("child"), now, Transport::Hook);
    assert!(
        matches!(&scene.agents[&id].state, ActivityState::Active {tool_use_id:Some(tuid),..} if &**tuid == "task")
    );
    reducer.apply(&mut scene, finish("task"), now, Transport::Hook);
    reducer.apply(&mut scene, start("ordinary", None), now, Transport::Hook);
    reducer.apply(
        &mut scene,
        AgentEvent::ActivityEnd {
            agent_id: id,
            tool_use_id: Some("task".into()),
        },
        now,
        Transport::Jsonl,
    );
    assert!(scene.agents[&id].pending_idle_at.is_none());
    reducer.apply(&mut scene, finish("ordinary"), now, Transport::Hook);
    reducer.tick(&mut scene, now + ACTIVE_GRACE_WINDOW);
    assert!(matches!(scene.agents[&id].state, ActivityState::Idle));
    reducer.apply(
        &mut scene,
        start("next", None),
        now + ACTIVE_GRACE_WINDOW,
        Transport::Hook,
    );
    assert!(
        matches!(&scene.agents[&id].state, ActivityState::Active {tool_use_id:Some(tuid),..} if &**tuid == "next")
    );
}
