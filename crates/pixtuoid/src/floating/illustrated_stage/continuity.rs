use super::*;
use pixtuoid_core::{
    source::{AgentEvent, Transport},
    Reducer,
};
use pixtuoid_scene::theme::GOLDMAN;

fn stage() -> Stage {
    Stage::new(
        BTreeMap::new(),
        vec![],
        pixtuoid_scene::embedded_pack::load_sprite_pack(None).unwrap(),
    )
}

fn join(scene: &mut SceneState, token: &str, at: SystemTime) -> AgentId {
    let id = AgentId::from_parts("codex", token);
    Reducer::new().apply(
        scene,
        AgentEvent::SessionStart {
            agent_id: id,
            source: "codex".into(),
            session_id: token.into(),
            cwd: "/fixtures/office".into(),
            parent_id: None,
        },
        at,
        Transport::Hook,
    );
    id
}

fn actor(frame: &StageFrame, id: AgentId) -> &Actor {
    frame.actors.iter().find(|a| a.id == id).unwrap()
}

fn distance(a: Pt, b: Pt) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

#[test]
fn resident_chairs_survive_real_session_churn_without_stealing_a_live_desk() {
    let mut stage = stage();
    let mut scene = SceneState::uniform(16);
    let first = stage.frame(&scene, now(), &GOLDMAN);
    let tick = Duration::from_millis(33);
    let visitor = join(&mut scene, "one", now() + tick);
    let second = stage.frame(&scene, now() + tick, &GOLDMAN);
    assert_eq!(
        actor(&second, visitor).desk,
        scene.agents[&visitor].desk_index.0
    );
    let mut compared = 0;
    for a in second.actors.iter().filter(|a| a.resident) {
        let old = actor(&first, a.id);
        assert_eq!(a.desk, old.desk, "{} lost a free chair", a.label);
        assert_eq!(a.at, old.at);
        compared += 1;
    }
    assert!(compared >= 5);
    let other = join(&mut scene, "two", now() + tick * 2);
    let third = stage.frame(&scene, now() + tick * 2, &GOLDMAN);
    assert_eq!(actor(&third, other).desk, scene.agents[&other].desk_index.0);
    for a in third.actors.iter().filter(|a| a.resident) {
        assert!(
            distance(actor(&second, a.id).at, a.at) <= 5,
            "displacement jumped: {}",
            a.label
        );
    }
    scene.agents.remove(&visitor);
    let fourth = stage.frame(&scene, now() + tick * 3, &GOLDMAN);
    for a in third.actors.iter().filter(|a| a.resident) {
        assert!(
            distance(actor(&fourth, a.id).at, a.at) <= 5,
            "departure jumped: {}",
            a.label
        );
    }
}

#[test]
fn delegated_resident_starts_at_the_last_shown_position() {
    let mut stage = stage();
    let mut scene = SceneState::uniform(16);
    let first = stage.frame(&scene, now(), &GOLDMAN);
    let old = first
        .actors
        .iter()
        .find(|a| a.look == Look::Named("Tom"))
        .unwrap();
    let next = now() + Duration::from_millis(33);
    let real = join(&mut scene, "live-task", next);
    scene.agents.get_mut(&real).unwrap().label = old.label.as_str().into();
    let second = stage.frame(&scene, next, &GOLDMAN);
    let new = actor(&second, real);
    assert!(!new.resident);
    assert_eq!(old.look, new.look);
    assert!(
        distance(old.at, new.at) <= 5,
        "a visible resident must not reappear at the door"
    );
}

#[test]
fn late_work_from_a_visited_venue_walks_back_even_without_a_simulated_snap_back() {
    let mut scene = SceneState::uniform(16);
    let id = join(&mut scene, "interrupted", now() - Duration::from_secs(60));
    let mut stage = stage();
    let mut visited = false;
    for step in 0..6000 {
        let t = now() + Duration::from_millis(100 * step);
        let frame = stage.frame(&scene, t, &GOLDMAN);
        let a = actor(&frame, id);
        if matches!(a.action, Action::Stand | Action::Coffee)
            && distance(a.at, Room::Trading.stations()[a.desk].feet()) > 100
        {
            let slot = scene.agents.get_mut(&id).unwrap();
            slot.state = ActivityState::Waiting {
                reason: "approval".into(),
            };
            slot.state_started_at = t - Duration::from_secs(5);
            let next = stage.frame(&scene, t + Duration::from_millis(33), &GOLDMAN);
            let b = actor(&next, id);
            assert_eq!(b.state, State::Waiting);
            assert!(distance(a.at, b.at) <= 5, "{:?} → {:?}", a.at, b.at);
            assert!(matches!(b.action, Action::Walk { .. }));
            visited = true;
            break;
        }
    }
    assert!(visited, "fixture never reached a venue");
}

#[test]
fn a_long_pause_does_not_spend_the_whole_remaining_route_in_one_redraw() {
    let mut scene = SceneState::uniform(16);
    let id = join(&mut scene, "paused", now());
    let mut stage = stage();
    let first = stage.frame(&scene, now(), &GOLDMAN);
    let resume = now() + Duration::from_secs(6);
    let second = stage.frame(&scene, resume, &GOLDMAN);
    let walked = distance(actor(&first, id).at, actor(&second, id).at);
    assert!((1..=32).contains(&walked), "moved {walked}px on resume");
    let repeated = stage.frame(&scene, resume, &GOLDMAN);
    assert_eq!(actor(&second, id).at, actor(&repeated, id).at);
}

#[test]
fn working_and_quiet_cast_stay_continuous_through_a_busy_room() {
    let mut stage = stage();
    let mut scene = SceneState::uniform(16);
    let proof =
        std::env::var_os("POCKET_OFFICE_CONTINUITY_PROOF_DIR").map(std::path::PathBuf::from);
    let mut previous = stage.frame(&scene, now(), &GOLDMAN);
    let mut ids = Vec::new();
    let mut walks = 0;
    let mut peak = 0;
    let mut exit_peak = 0;
    for step in 1..=1200 {
        let ms = step * 100;
        let t = now() + Duration::from_millis(ms);
        match step {
            10 | 20 | 30 => ids.push(join(&mut scene, &format!("task-{step}"), t)),
            45 => {
                let slot = scene.agents.get_mut(&ids[1]).unwrap();
                slot.state = ActivityState::Waiting {
                    reason: "review".into(),
                };
                slot.state_started_at = t;
            }
            65 => {
                let slot = scene.agents.get_mut(&ids[1]).unwrap();
                slot.state = ActivityState::Idle;
                slot.state_started_at = t;
            }
            180 => {
                scene.agents.remove(&ids[0]);
            }
            240 => {
                scene.agents.remove(&ids[2]);
            }
            _ => {}
        }
        let frame = stage.frame(&scene, t, &GOLDMAN);
        if let Some(dir) = &proof {
            if matches!(step, 9..=11|19..=21) || (step <= 200 && step % 5 == 0) {
                super::super::illustrated::render(&frame, ms, false)
                    .unwrap()
                    .save(dir.join(format!("churn-{step:04}.png")))
                    .unwrap();
            }
        }
        let mut desks = HashSet::new();
        for a in &frame.actors {
            assert!(desks.insert(a.desk));
            if !a.resident {
                assert_eq!(scene.agents[&a.id].desk_index.0, a.desk);
            }
            let Some(b) = previous.actors.iter().find(|b| a.id == b.id) else {
                continue;
            };
            let delta = distance(a.at, b.at);
            if a.state == State::Exiting {
                exit_peak = exit_peak.max(delta);
            } else {
                peak = peak.max(delta);
                assert!(
                    delta <= 12,
                    "{} jumped {:?} → {:?} at {ms}",
                    a.label,
                    b.at,
                    a.at
                );
                if matches!(a.action, Action::Walk { .. }) && delta > 0 {
                    walks += 1;
                }
            }
        }
        previous = frame;
    }
    assert!(walks > 200);
    assert!(
        (1..=50).contains(&exit_peak),
        "departure jumped {exit_peak} px"
    );
    eprintln!(
        "2 min of office activity: {walks} foreground walking steps; peak {peak} px per 100ms, exits {exit_peak} px"
    );
}
