use super::*;
use pixtuoid_core::{
    source::{AgentEvent, Transport},
    Reducer,
};
use std::collections::HashSet;
use std::time::Duration;

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

fn stage() -> Stage {
    Stage::new(
        BTreeMap::new(),
        vec![Pet::defaulted(PetKind::Cat)],
        pixtuoid_scene::embedded_pack::load_sprite_pack(None).unwrap(),
    )
}

fn real(scene: &mut SceneState, reducer: &mut Reducer, source: &str, token: &str) -> AgentId {
    let id = AgentId::from_parts(source, token);
    reducer.apply(
        scene,
        AgentEvent::SessionStart {
            agent_id: id,
            source: source.into(),
            session_id: token.into(),
            cwd: format!("/fixtures/{token}").into(),
            parent_id: None,
        },
        now() - Duration::from_secs(90),
        Transport::Hook,
    );
    id
}

#[test]
fn mixed_real_sessions_remain_reachable_even_over_the_idle_cast_cap() {
    let mut scene = SceneState::uniform(32);
    let mut reducer = Reducer::new();
    let mut stage = stage();
    let ids: Vec<_> = (0..17)
        .map(|i| {
            real(
                &mut scene,
                &mut reducer,
                if i % 2 == 0 { "codex" } else { "claude-code" },
                &format!("agent-{i}"),
            )
        })
        .collect();
    scene.agents.get_mut(&ids[0]).unwrap().label = "Vivian".into();
    let waiting = ids[1];
    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: waiting,
            reason: "fixture".into(),
        },
        now(),
        Transport::Hook,
    );
    // Permit the ordinary visual coworkers' idle departures to finish.
    stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    let settled = now() + Duration::from_secs(60);
    let mut seen = HashSet::new();
    let mut saw_waiting = false;
    let mut saw_vivian = false;
    let mut saw_standard = false;
    for _ in 0..8 {
        let frame = stage.frame(&scene, settled, &pixtuoid_scene::theme::GOLDMAN);
        assert!(frame.actors.len() <= 8);
        for actor in &frame.actors {
            if ids.contains(&actor.id) {
                assert!(!actor.resident);
                seen.insert(actor.id);
            }
            if actor.id == waiting {
                saw_waiting |= actor.state == State::Waiting;
            }
            if actor.id == ids[0] {
                saw_vivian |= frame.role == DisplayFloorRole::Vivian;
            }
        }
        saw_standard |= matches!(frame.role, DisplayFloorRole::Standard { .. });
        stage.navigate(true);
    }
    assert_eq!(seen.len(), ids.len());
    assert!(saw_waiting && saw_vivian && saw_standard);
    assert_eq!(scene.agents.len(), ids.len());
}

#[test]
fn eighth_idle_keeps_the_same_desk_on_a_reachable_overflow_page() {
    let mut scene = SceneState::uniform(16);
    let mut reducer = Reducer::new();
    let mut stage = stage();
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let chairs = Room::Trading.stations().len();
    let ids: Vec<_> = (0..chairs)
        .map(|i| real(&mut scene, &mut reducer, "codex", &format!("idle-{i}")))
        .collect();
    let last = ids[chairs - 1];
    let first = stage.frame(&scene, now(), theme);
    assert_eq!(first.pages, 2);
    assert_eq!(first.actors.len(), 7);
    assert!(first
        .actors
        .iter()
        .all(|a| a.state == State::Idle && !a.resident));
    stage.navigate(true);
    let second = stage.frame(&scene, now(), theme);
    assert_eq!(second.role, DisplayFloorRole::Trading);
    assert_eq!(second.page, 1);
    assert_eq!(second.actors.len(), 1);
    let actor = &second.actors[0];
    assert_eq!(
        (actor.id, actor.desk, actor.state),
        (last, chairs - 1, State::Idle)
    );
    assert!(!actor.resident);

    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: last,
            reason: "approval".into(),
        },
        now(),
        Transport::Hook,
    );
    let reunited = stage.frame(&scene, now(), theme);
    assert_eq!((reunited.page, reunited.pages), (0, 1));
    assert_eq!(reunited.actors.len(), chairs);
    assert!(reunited
        .actors
        .iter()
        .any(|a| a.id == last && a.state == State::Waiting));
}

#[test]
fn collapsing_a_later_overflow_keeps_the_view_with_its_own_desk_block() {
    let chairs = Room::Trading.stations().len();
    let mut scene = SceneState::uniform(2 * chairs);
    let mut reducer = Reducer::new();
    let ids: Vec<_> = (0..2 * chairs)
        .map(|i| real(&mut scene, &mut reducer, "codex", &format!("idle-{i}")))
        .collect();
    let last = ids[2 * chairs - 1];
    let mut stage = stage();
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let first = stage.frame(&scene, now(), theme);
    assert_eq!(first.pages, 4);
    for _ in 1..first.pages {
        stage.navigate(true);
    }
    let overflow = stage.frame(&scene, now(), theme);
    assert_eq!(
        (overflow.role, overflow.page),
        (DisplayFloorRole::Trading, 3)
    );
    assert!(overflow.actors.iter().any(|a| a.id == last));

    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: last,
            reason: "approval".into(),
        },
        now(),
        Transport::Hook,
    );
    let working_room = stage.frame(&scene, now(), theme);
    assert_eq!(
        (working_room.role, working_room.page),
        (DisplayFloorRole::Trading, 2)
    );
    assert!(working_room
        .actors
        .iter()
        .any(|a| a.id == last && a.state == State::Waiting && a.desk == chairs - 1));
}

#[test]
fn completed_worker_walks_out_stays_out_and_returns_on_live_work() {
    let mut scene = SceneState::uniform(16);
    let id = real(&mut scene, &mut Reducer::new(), "codex", "finishes");
    let mut stage = stage();
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let work = ActivityState::Waiting {
        reason: "approval".into(),
    };
    scene.agents.get_mut(&id).unwrap().state = work.clone();
    let state = |frame: StageFrame| {
        frame
            .actors
            .into_iter()
            .find(|a| a.id == id)
            .map(|a| a.state)
    };
    assert_eq!(
        state(stage.frame(&scene, now(), theme)),
        Some(State::Waiting)
    );

    let finished = now() + Duration::from_secs(1);
    scene.agents.get_mut(&id).unwrap().state = ActivityState::Idle;
    assert_eq!(
        state(stage.frame(&scene, finished, theme)),
        Some(State::Exiting)
    );
    let gone =
        finished + pixtuoid_core::state::reducer::EXIT_GRACE_WINDOW + Duration::from_millis(1);
    assert_eq!(state(stage.frame(&scene, gone, theme)), None);
    assert_eq!(
        state(stage.frame(&scene, gone + Duration::from_secs(1), theme)),
        None
    );
    assert!(scene.agents[&id].exiting_at.is_none());
    scene.agents.get_mut(&id).unwrap().state = work;
    assert_eq!(
        state(stage.frame(&scene, gone + Duration::from_secs(2), theme)),
        Some(State::Waiting)
    );
}

#[test]
fn background_residents_are_labeled_and_never_report_tool_activity() {
    let mut stage = stage();
    let scene = SceneState::uniform(16);
    let frame = stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    assert_eq!(frame.role, DisplayFloorRole::Trading);
    assert!(!frame.actors.is_empty());
    assert!(frame
        .actors
        .iter()
        .all(|a| a.resident && a.state == State::Idle));
    assert!(frame.pets.iter().any(|p| p.kind == StagePetKind::Cat));
    assert!(!frame.pets.iter().any(|p| p.kind == StagePetKind::Lobster));
    stage.navigate(false);
    let executive = stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    assert_eq!(executive.role, DisplayFloorRole::Vivian);
    assert_eq!(executive.actors.len(), 1);
    assert!(executive.actors[0].resident);
    assert_eq!(executive.actors[0].state, State::Idle);
}

#[test]
fn cold_office_residents_start_in_their_own_chairs_then_wander() {
    let mut stage = stage();
    let scene = SceneState::uniform(16);
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let opened = now();
    let first = stage.frame(&scene, opened, theme);
    let seats: HashSet<_> = first.actors.iter().map(|a| a.desk).collect();
    assert_eq!(seats.len(), IDLE_PER_PAGE);
    assert_eq!(first.actors.len(), seats.len());
    for a in &first.actors {
        assert!(a.resident && a.state == State::Idle);
        assert_eq!(a.at, Room::Trading.stations()[a.desk].feet());
        assert!(matches!(
            a.action,
            Action::Sit | Action::Coffee | Action::Sleep
        ));
    }
    let cycle = first
        .actors
        .iter()
        .map(|a| pixtuoid_scene::pose::est_wander_cycle_ms(a.id))
        .max()
        .unwrap();
    let walks = (1..=Duration::from_millis(2 * cycle).as_secs()).any(|s| {
        let frame = stage.frame(&scene, opened + Duration::from_secs(s), theme);
        frame.actors.iter().any(|a| {
            a.resident
                && matches!(a.action, Action::Walk { .. })
                && a.at != Room::Trading.stations()[a.desk].feet()
        })
    });
    assert!(
        walks,
        "residents still take their ordinary staggered breaks"
    );
}

#[test]
fn a_real_new_session_walks_in_without_becoming_active() {
    let mut scene = SceneState::uniform(16);
    let id = real(&mut scene, &mut Reducer::new(), "codex", "arrival");
    let arrival = scene.agents[&id].created_at;
    let mut stage = stage();
    let mut observe = |ms| {
        let f = stage.frame(
            &scene,
            arrival + Duration::from_millis(ms),
            &pixtuoid_scene::theme::GOLDMAN,
        );
        let actor = f.actors.iter().find(|a| a.id == id).unwrap();
        assert_eq!(actor.state, State::Idle);
        assert!(!actor.resident);
        assert!(matches!(actor.action, Action::Walk { .. }));
        actor.at
    };
    assert_ne!(observe(120), observe(1200));
}

#[test]
fn only_an_observed_gateway_moves_across_the_carpet_and_pauses() {
    use pixtuoid_core::source::{
        daemon::{apply_presence, DaemonPresenceUpdate::*},
        openclaw::SOURCE_NAME,
    };
    let mut scene = SceneState::uniform(16);
    let mut stage = stage();
    let mut lobster = |scene: &SceneState, seconds: u64| {
        stage
            .frame(
                scene,
                now() + Duration::from_secs(seconds),
                &pixtuoid_scene::theme::GOLDMAN,
            )
            .pets
            .into_iter()
            .find(|p| p.kind == StagePetKind::Lobster)
            .map(|p| (p.at, p.moving))
    };
    assert!(lobster(&scene, 1).is_none());
    apply_presence(&mut scene, SOURCE_NAME, GatewayUp { pid: None }, now());
    let a = lobster(&scene, 1).unwrap();
    let b = lobster(&scene, 3).unwrap();
    assert!(a.1 && b.1);
    assert_ne!(a.0, b.0);
    let stop = lobster(&scene, 15).unwrap();
    assert!(!stop.1);
    assert_eq!(Some(stop), lobster(&scene, 17));
    apply_presence(
        &mut scene,
        SOURCE_NAME,
        GatewayDown,
        now() + Duration::from_secs(18),
    );
    assert!(lobster(&scene, 19).is_none());
}

#[test]
fn regular_office_frame_paints_work_permission_and_drink_at_their_own_desks() {
    use super::super::illustrated::render;

    let mut stage = stage();
    let mut scene = SceneState::uniform(16);
    let mut reducer = Reducer::new();
    let worker = real(&mut scene, &mut reducer, "claude-code", "worker");
    let waiter = real(&mut scene, &mut reducer, "codex", "waiting");
    let alex = real(&mut scene, &mut reducer, "claude-code", "alex");
    let tick = now() + Duration::from_millis(32_400); // 52.4s: authored Alex swig.
    reducer.apply(
        &mut scene,
        AgentEvent::ActivityStart {
            agent_id: worker,
            tool_use_id: Some("t".into()),
            detail: None,
        },
        tick,
        Transport::Hook,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::Waiting {
            agent_id: waiter,
            reason: "fixture".into(),
        },
        tick,
        Transport::Hook,
    );
    let slot = scene.agents.get_mut(&alex).unwrap();
    slot.label = "Alex".into();
    slot.state_started_at = tick;
    let mut f = stage.frame(&scene, tick, &pixtuoid_scene::theme::GOLDMAN);
    assert_eq!(f.role, DisplayFloorRole::Trading);
    let occupied = render(&f, 0, false).unwrap();
    let mut desks = Vec::new();
    for (id, state, action) in [
        (worker, State::Active, Action::Work),
        (waiter, State::Waiting, Action::Sit),
        (alex, State::Idle, Action::Coffee),
    ] {
        let a = f.actors.iter().find(|a| a.id == id).unwrap();
        assert_eq!((a.state, a.action), (state, action));
        let desk = Room::Trading.stations()[a.desk];
        assert_eq!(a.at, desk.feet());
        assert!(!a.resident);
        desks.push(desk);
    }
    f.actors.clear();
    let vacant = render(&f, 0, false).unwrap();
    for desk in desks {
        let left = desk.left as u32;
        let top = desk.top as u32;
        let changed = (top..top + desk.height)
            .flat_map(|y| (left..left + desk.width).map(move |x| (x, y)))
            .filter(|&(x, y)| occupied.get_pixel(x, y) != vacant.get_pixel(x, y))
            .count();
        assert!(
            changed > 1000,
            "the occupied desk must show a figure, not just its badge"
        );
    }
    if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
        occupied
            .save(std::path::PathBuf::from(dir).join("regular-office.png"))
            .unwrap();
    }
}

#[test]
fn unconfirmed_named_history_does_not_manufacture_a_working_vivian() {
    let mut stage = stage();
    let mut scene = SceneState::uniform(16);
    let mut reducer = Reducer::new();
    let id = AgentId::from_parts("claude-code", "old");
    let t = now() - Duration::from_secs(60);
    reducer.apply(
        &mut scene,
        AgentEvent::SessionStart {
            agent_id: id,
            source: "claude-code".into(),
            session_id: "old".into(),
            cwd: "/archived".into(),
            parent_id: None,
        },
        t,
        Transport::Jsonl,
    );
    reducer.apply(
        &mut scene,
        AgentEvent::ActivityStart {
            agent_id: id,
            tool_use_id: None,
            detail: None,
        },
        t,
        Transport::Jsonl,
    );
    scene.agents.get_mut(&id).unwrap().label = "Vivian".into();
    assert!(!scene.is_live_generation(id, t));
    stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    stage.navigate(false);
    let executive = stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    let a = &executive.actors[0];
    assert!(a.resident);
    assert_eq!(a.state, State::Idle);
    assert_ne!(a.action, Action::Work);
}
