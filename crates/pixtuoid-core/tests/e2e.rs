#![cfg(feature = "test-renderer")]

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use pixtuoid_core::render::test_renderer::TestRenderer;
use pixtuoid_core::sprite::format::load_pack_from_strings;
use pixtuoid_core::state::ActivityState;
use pixtuoid_core::{AgentEvent, AgentId, Reducer, SceneState, Transport};

#[test]
fn codex_work_spans_tool_completions_but_not_a_stop() {
    use pixtuoid_core::source::{
        codex::{decode_codex_line, SOURCE_NAME},
        decoder::decode_hook_payload,
    };
    use pixtuoid_core::state::reducer::ACTIVE_GRACE_WINDOW;
    const UUID: &str = "00000000-0000-4000-8000-000000000001";
    let mut scene = SceneState::uniform(1);
    let mut reducer = Reducer::new();
    let id = AgentId::from_parts(SOURCE_NAME, UUID);
    let mut now = SystemTime::UNIX_EPOCH;
    let mut hook = |event: &str| {
        if event == "task_started" {
            let turn = serde_json::json!({"type":"event_msg","payload":{"type":"task_started"}});
            for event in
                decode_codex_line(&format!("rollout-{UUID}.jsonl"), SOURCE_NAME, turn).unwrap()
            {
                reducer.apply(&mut scene, event, now, Transport::Jsonl);
            }
            return scene.agents[&id].state.clone();
        }
        let mut value = serde_json::json!({
            "session_id": UUID, "_pixtuoid_source": SOURCE_NAME,
            "hook_event_name": event, "cwd": "/repo"
        });
        if event.ends_with("ToolUse") {
            value["tool_name"] = "Shell".into();
            value["tool_use_id"] = "one".into();
        }
        for event in decode_hook_payload(value).unwrap() {
            reducer.apply(&mut scene, event, now, Transport::Hook);
        }
        now += ACTIVE_GRACE_WINDOW + Duration::from_secs(1);
        reducer.tick(&mut scene, now);
        scene.agents[&id].state.clone()
    };
    hook("UserPromptSubmit");
    hook("PreToolUse");
    assert!(
        matches!(hook("PostToolUse"), ActivityState::Idle),
        "without turn evidence a completed tool cannot stay active forever"
    );
    hook("task_started");
    hook("PreToolUse");
    assert!(matches!(
        hook("PostToolUse"),
        ActivityState::Active {
            detail: None,
            tool_use_id: None,
            ..
        }
    ));
    assert!(matches!(hook("Stop"), ActivityState::Idle));
}

#[test]
fn scripted_timeline_drives_scene_through_states() {
    let mut scene = SceneState::uniform(4);
    let mut reducer = Reducer::new();
    let mut renderer = TestRenderer::new();
    let id = AgentId::from_transcript_path("/p/a.jsonl");

    let mut now = SystemTime::now();
    let mut step = |events: Vec<AgentEvent>,
                    dt_ms: u64,
                    r: &mut Reducer,
                    s: &mut SceneState,
                    render: &mut TestRenderer| {
        for ev in events {
            r.apply(s, ev, now, Transport::Hook);
        }
        render.record(s);
        now += Duration::from_millis(dt_ms);
    };

    step(
        vec![AgentEvent::SessionStart {
            agent_id: id,
            source: "claude-code".into(),
            session_id: "abc".into(),
            cwd: PathBuf::from("/repo"),
            parent_id: None,
        }],
        10,
        &mut reducer,
        &mut scene,
        &mut renderer,
    );

    step(
        vec![AgentEvent::ActivityStart {
            agent_id: id,
            tool_use_id: None,
            detail: Some("Bash: ls".into()),
        }],
        200,
        &mut reducer,
        &mut scene,
        &mut renderer,
    );

    step(
        vec![AgentEvent::ActivityEnd {
            agent_id: id,
            tool_use_id: None,
        }],
        50,
        &mut reducer,
        &mut scene,
        &mut renderer,
    );

    step(
        vec![AgentEvent::Waiting {
            agent_id: id,
            reason: "permission?".into(),
        }],
        50,
        &mut reducer,
        &mut scene,
        &mut renderer,
    );

    step(
        vec![AgentEvent::SessionEnd {
            agent_id: id,
            as_child: false,
        }],
        10,
        &mut reducer,
        &mut scene,
        &mut renderer,
    );

    let snaps = renderer.snapshots.lock().unwrap();
    assert_eq!(snaps.len(), 5);
    assert_eq!(snaps[0].agents.get(&id).unwrap().state, ActivityState::Idle);
    assert!(matches!(
        snaps[1].agents.get(&id).unwrap().state,
        ActivityState::Active { .. }
    ));
    // After ActivityEnd the slot is debounced (ACTIVE_GRACE_WINDOW =
    // 1500ms) — it stays visually Active so that rapid CC tool chains
    // (PreToolUse → PostToolUse → PreToolUse) read as continuous work
    // instead of flickering. The transition to Idle is realized later
    // by `reducer.tick` (or by another event arriving past the
    // window). `pending_idle_at` is the signal that the debounce is
    // armed.
    let slot2 = snaps[2].agents.get(&id).unwrap();
    assert!(matches!(slot2.state, ActivityState::Active { .. }));
    assert!(slot2.pending_idle_at.is_some());
    assert!(matches!(
        snaps[3].agents.get(&id).unwrap().state,
        ActivityState::Waiting { .. }
    ));
    // After SessionEnd the slot is marked for exit (renderer plays the
    // walkout animation) and the reducer's sweep removes it ~4.5s later
    // on the next tick / event. The slot is still present in the
    // immediate snapshot but has `exiting_at` set.
    let exit_slot = snaps[4]
        .agents
        .get(&id)
        .expect("slot still present for exit animation");
    assert!(
        exit_slot.exiting_at.is_some(),
        "SessionEnd should mark exiting_at, not drop immediately"
    );
}

/// Exercise the inherent `render()` method + the `count()` convenience wrapper
/// directly — the scripted timeline above records via the inherent `record()`
/// helper, so the pack-taking `render()` path and `count()` are otherwise uncovered.
#[test]
fn test_renderer_render_increments_count() {
    let mut r = TestRenderer::new();
    let scene = SceneState::uniform(4);
    // `render()` ignores the pack, so any in-memory pack satisfies it.
    let pack = load_pack_from_strings(
        "[pack]\nname=\"x\"\nversion=\"1\"\n\
         [palette]\n\"A\"=\"#010203\"\n\
         [animations.idle]\nframes=[\"i.sprite\"]\nframe_ms=100\n",
        &[("i.sprite", "@frame 0\nA")],
    )
    .unwrap();

    assert_eq!(r.count(), 0);
    r.render(&scene, &pack, SystemTime::now()).unwrap();
    assert_eq!(r.count(), 1, "render must record one snapshot");
}
