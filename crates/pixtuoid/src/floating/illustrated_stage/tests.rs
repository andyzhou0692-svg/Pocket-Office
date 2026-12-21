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
        PetKind::ALL.iter().copied().map(Pet::defaulted).collect(),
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
        if stage.navigate(Nav::NextRoom).is_none() {
            stage.navigate(Nav::Up);
        }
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
    stage.navigate(Nav::NextRoom);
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
fn residents_walk_to_lunch_and_return_without_moving_any_live_worker() {
    let mut stage = stage();
    let scene = SceneState::uniform(16);
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(300);
    let mut last = stage.frame(&scene, start, &pixtuoid_scene::theme::GOLDMAN);
    let mut gathered = false;
    for n in 1..=600 {
        let frame = stage.frame(
            &scene,
            start + Duration::from_millis(n * 100),
            &pixtuoid_scene::theme::GOLDMAN,
        );
        for a in &frame.actors {
            let b = last.actors.iter().find(|p| p.id == a.id).unwrap();
            assert!(
                (a.at.x - b.at.x).abs() + (a.at.y - b.at.y).abs() <= 12,
                "a break teleported {}",
                a.label
            );
        }
        let guests = frame
            .actors
            .iter()
            .filter(|a| {
                a.resident
                    && a.action == Action::Stand
                    && a.at.x > 900
                    && a.at.y > 390
                    && a.at.y < 480
            })
            .count();
        if guests >= 2
            && !gathered
            && frame
                .actors
                .iter()
                .any(|a| a.at.x > 900 && a.speech.is_some())
        {
            if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
                super::super::illustrated::render(&frame, n * 100, false)
                    .unwrap()
                    .save(std::path::PathBuf::from(dir).join("pizza-break.png"))
                    .unwrap();
            }
            gathered = true;
        }
        if n == 600 {
            assert_eq!(guests, 0);
        }
        last = frame;
    }
    assert!(gathered, "the lunch guests never spoke at the counter");
    assert!(scene.agents.is_empty());
}

#[test]
fn pizza_lunch_stays_on_the_trading_sideboard_without_adding_people() {
    use super::super::illustrated;
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let mut stage = stage();
    let scene = SceneState::uniform(16);
    let render = |stage: &mut Stage, millis| {
        let t = SystemTime::UNIX_EPOCH + Duration::from_millis(millis);
        let mut f = stage.frame(&scene, t, theme);
        f.actors.clear();
        f.pets.clear();
        illustrated::render(&f, 0, false).unwrap()
    };
    let off = render(&mut stage, 60_000);
    let lunch = render(&mut stage, 5_500);
    let mut changed = 0;
    for (x, y, p) in lunch.enumerate_pixels() {
        if p != off.get_pixel(x, y) {
            assert!(
                (1020..1120).contains(&x) && (330..390).contains(&y),
                "the lunch must never put spectators on the carpet or at desks: ({x},{y})"
            );
            changed += 1;
        }
    }
    assert!(changed > 350, "no open pizza box on the sideboard");
    assert!(
        lunch == render(&mut stage, 305_500),
        "actual five-minute recurrence"
    );
    let late = render(&mut stage, 40_000);
    assert!(late != lunch && late != off, "late lunch still has slices");
    if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        off.save(dir.join("trading-refreshments.png")).unwrap();
        lunch.save(dir.join("trading-pizza-lunch.png")).unwrap();
        let lunch_time = SystemTime::UNIX_EPOCH + Duration::from_millis(5_500);
        // Art proof gets a fresh monotonic scene clock, not the deliberately
        // scrambled point-in-time samples used for the comparison above.
        let mut preview = self::stage();
        preview.frame(&scene, SystemTime::UNIX_EPOCH, theme);
        illustrated::render(&preview.frame(&scene, lunch_time, theme), 0, false)
            .unwrap()
            .save(dir.join("trading-lunch-with-coworkers.png"))
            .unwrap();
        image::imageops::crop_imm(&lunch, 1008, 295, 112, 132)
            .to_image()
            .save(dir.join("trading-pizza-detail.png"))
            .unwrap();
    }
    for _ in 0..2 {
        stage.navigate(Nav::Up).unwrap();
        assert!(
            render(&mut stage, 5_500) == render(&mut stage, 60_000),
            "only the trading floor hosts the event"
        );
    }
}

#[test]
fn elevator_stops_at_both_ends_and_does_not_treat_a_room_as_a_floor() {
    let mut scene = SceneState::uniform(16);
    let mut reducer = Reducer::new();
    for i in 0..Room::Trading.stations().len() {
        real(&mut scene, &mut reducer, "codex", &format!("floor-{i}"));
    }
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let mut stage = stage();
    let first = stage.frame(&scene, now(), theme);
    assert_eq!((first.floor, first.page, first.pages), (0, 0, 2));
    assert!(stage.navigate(Nav::Down).is_none());
    assert!(stage.navigate(Nav::PrevRoom).is_none());
    assert_eq!(stage.navigate(Nav::NextRoom), Some((0, 0)));
    assert!(stage.navigate(Nav::NextRoom).is_none());
    assert_eq!(stage.navigate(Nav::Up), Some((0, 1)));
    assert_eq!(stage.frame(&scene, now(), theme).floor, 1);
    stage.navigate(Nav::Up);
    assert_eq!(
        stage.frame(&scene, now(), theme).role,
        DisplayFloorRole::Vivian
    );
    assert!(stage.navigate(Nav::Up).is_none());
    stage.navigate(Nav::Down);
    stage.navigate(Nav::Down);
    let ground = stage.frame(&scene, now(), theme);
    assert_eq!((ground.floor, ground.page), (0, 0));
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
        stage.navigate(Nav::NextRoom);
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
    assert!(frame.pets.iter().any(|p| p.kind == StagePetKind::Dog));
    assert!(!frame.pets.iter().any(|p| p.kind == StagePetKind::Lobster));
    stage.navigate(Nav::Up);
    stage.navigate(Nav::Up);
    let executive = stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    assert_eq!(executive.role, DisplayFloorRole::Vivian);
    assert_eq!(executive.actors.len(), 1);
    assert!(executive.actors[0].resident);
    assert_eq!(executive.actors[0].state, State::Idle);
}

#[test]
fn pet_species_follow_the_room_even_on_overflow_pages_and_respect_opt_out() {
    let mut stage = stage();
    let state = SceneState::uniform(16);
    for (room, expected) in [
        (Room::Trading, StagePetKind::Dog),
        (Room::Standard, StagePetKind::Dog),
        (Room::Vivian, StagePetKind::Cat),
    ] {
        for page in [0, 1] {
            let pets = stage.pets_on_floor(room, &state, 0, page, now());
            assert_eq!(pets.len(), 1);
            assert_eq!(pets[0].kind, expected);
        }
    }
    stage.pets.retain(|p| p.kind == PetKind::Cat);
    assert!(stage
        .pets_on_floor(Room::Trading, &state, 0, 0, now())
        .is_empty());
    stage.pets.clear();
    assert!(stage
        .pets_on_floor(Room::Vivian, &state, 2, 0, now())
        .is_empty());
}

#[test]
fn readable_venue_turn_starts_at_arrival_and_ends_when_the_partner_leaves() {
    let start = now();
    let mut actors = stage()
        .frame(
            &SceneState::uniform(16),
            start,
            &pixtuoid_scene::theme::GOLDMAN,
        )
        .actors;
    actors.truncate(2);
    let place = Room::Trading.landmarks().meeting;
    let mut page = PageEngine::default();
    for actor in &mut actors {
        actor.action = Action::Stand;
        page.visits.insert(actor.id, (place, actor.at));
    }
    let mut show = |offset, listener_action, lines: [Option<&'static str>; 2]| {
        let [first, second] = lines;
        actors[0].speech = first.map(std::borrow::Cow::Borrowed);
        actors[1].speech = second.map(std::borrow::Cow::Borrowed);
        actors[1].action = listener_action;
        page.retain_conversations_in_earshot(&mut actors, start + Duration::from_secs(offset));
        [0, 1].map(|i| match actors[i].speech.as_ref() {
            Some(std::borrow::Cow::Borrowed(text)) => Some(*text),
            _ => None,
        })
    };
    let walking = Action::Walk {
        left: true,
        back: false,
    };
    let a = Some("The opener.");
    let b = Some("The reply.");
    assert_eq!(show(0, walking, [a, None]), [None, None]);
    assert_eq!(show(2, Action::Stand, [a, None]), [a, None]);
    assert_eq!(show(9, Action::Stand, [None, b]), [a, None]);
    // The engine may have finished this faster turn before the reader has.
    assert_eq!(show(10, Action::Stand, [None, None]), [None, b]);
    assert_eq!(show(11, walking, [None, b]), [None, None]);
}

#[test]
fn quiet_neighbors_exchange_two_readable_turns_soon_after_launch() {
    let mut stage = stage();
    let scene = SceneState::uniform(16);
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let mut turns = Vec::new();
    let mut seen = std::collections::HashMap::new();
    for sec in 0..21 {
        let frame = stage.frame(&scene, now() + Duration::from_secs(sec), theme);
        let mut speaking = frame.actors.iter().filter(|a| a.speech.is_some());
        if let Some(actor) = speaking.next() {
            assert!(speaking.next().is_none());
            assert_eq!(actor.state, State::Idle);
            assert!(actor.resident);
            assert_ne!(actor.action, Action::Sleep, "wake before speaking");
            let turn = (actor.id, actor.speech.clone().unwrap());
            *seen.entry(turn.clone()).or_insert(0) += 1;
            if turns.last() != Some(&turn) {
                turns.push(turn);
                if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
                    super::super::illustrated::render(&frame, sec * 1000, false)
                        .unwrap()
                        .save(
                            std::path::PathBuf::from(dir)
                                .join(format!("desk-talk-{}.png", turns.len())),
                        )
                        .unwrap();
                }
            }
        }
    }
    assert_eq!(
        turns.len(),
        2,
        "a readable exchange before the first wander"
    );
    assert_ne!(turns[0].0, turns[1].0);
    assert_ne!(turns[0].1, turns[1].1);
    assert_eq!(seen[&turns[0]], 8, "full reading time for the opener");
    assert_eq!(seen[&turns[1]], 8, "full reading time for the reply");
    assert!(scene.agents.is_empty(), "dialogue is strictly display-only");
}

#[test]
fn ambient_dialogue_appears_above_its_speaker_with_the_office_theme() {
    use super::super::illustrated_room::CANVAS;
    let mut stage = stage();
    let scene = SceneState::uniform(16);
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    // Observe the normal resident walk cycle until a pair really meets.
    for seconds in 0..900 {
        let mut frame = stage.frame(&scene, now() + Duration::from_secs(seconds), theme);
        let Some(speaker) = frame
            .actors
            .iter()
            .find(|a| a.speech.is_some() && a.at != room(frame.role).stations()[a.desk].feet())
        else {
            continue;
        };
        let text = speaker.speech.as_deref().unwrap();
        let visits = &stage.engines[&stage.current].visits;
        let (venue, spot) = visits[&speaker.id];
        assert_eq!(speaker.at, spot, "don't speak before reaching the room");
        assert!(!matches!(speaker.action, Action::Walk { .. }));
        assert!(
            frame.actors.iter().any(|a| a.id != speaker.id
                && !matches!(a.action, Action::Walk { .. })
                && visits.get(&a.id) == Some(&(venue, a.at))),
            "don't talk to someone still crossing the floor"
        );
        assert!(
            !pixtuoid_scene::chitchat::CHITCHAT_LINES.contains(&text),
            "{text}"
        );
        assert!(frame
            .actors
            .iter()
            .all(|other| other.id == speaker.id || other.at != speaker.at));
        let painted = super::super::illustrated::render(&frame, 0, false).unwrap();
        let (x, y) = (speaker.at.x as u32, speaker.at.y as u32);
        for actor in &mut frame.actors {
            actor.speech = None;
        }
        let silent = super::super::illustrated::render(&frame, 0, false).unwrap();
        let canopy = (0..y).any(|row| silent.get_pixel(x, row) != painted.get_pixel(x, row));
        assert!(canopy, "speech must be painted above the speaker");
        assert_eq!(
            image::imageops::crop_imm(&painted, 0, CANVAS.1, CANVAS.0, painted.height() - CANVAS.1)
                .to_image(),
            image::imageops::crop_imm(&silent, 0, CANVAS.1, CANVAS.0, silent.height() - CANVAS.1)
                .to_image(),
            "a conversation must not replace the status or controls"
        );
        if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
            painted
                .save(std::path::PathBuf::from(dir).join("office-dialogue.png"))
                .unwrap();
        }
        return;
    }
    panic!("the office had no social encounter during the observed period");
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
fn real_tom_suppresses_only_his_ambient_standin_across_titles_and_lineage() {
    for (label, child, ambient, standin_expected) in [
        ("Tom", false, "Tom (Head of IBD)", false),
        ("Tom (ops)", true, "Tom (Head of IBD)", false),
        ("Tom Jacobs", false, "Tom (Head of IBD)", true),
        ("Tom", false, "Kai", true),
    ] {
        let mut scene = SceneState::uniform(16);
        let mut reducer = Reducer::new();
        let id = real(&mut scene, &mut reducer, "codex", "live-tom");
        let parent = if child {
            Some(real(&mut scene, &mut reducer, "codex", "other-root"))
        } else {
            None
        };
        let slot = scene.agents.get_mut(&id).unwrap();
        slot.label = label.into();
        slot.parent_id = parent;
        let mut stage = Stage::new(
            BTreeMap::from([("tom".into(), ambient.into())]),
            vec![],
            pixtuoid_scene::embedded_pack::load_sprite_pack(None).unwrap(),
        );
        let frame = stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
        assert!(frame
            .actors
            .iter()
            .any(|a| a.id == id && !a.resident && a.label == label));
        assert_eq!(
            frame
                .actors
                .iter()
                .any(|a| a.resident && a.label == ambient),
            standin_expected,
            "real {label:?}, child={child}, ambient {ambient:?}"
        );
    }
}

#[test]
fn simultaneous_namesakes_keep_their_labels_but_only_one_has_the_named_art() {
    let mut scene = SceneState::uniform(16);
    let mut reducer = Reducer::new();
    let ids = ["Alex", "Alex (ops)", "visiting analyst", "visiting analyst"].map(|label| {
        let token = format!("guest-{}", scene.agents.len());
        let id = real(&mut scene, &mut reducer, "codex", &token);
        scene.agents.get_mut(&id).unwrap().label = label.into();
        id
    });
    let frame = stage().frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    let ours = ids.map(|id| frame.actors.iter().find(|a| a.id == id).unwrap());
    assert_eq!(
        ours.iter()
            .filter(|a| a.look == Look::Named("Alex"))
            .count(),
        1
    );
    assert_eq!(
        ours.map(|a| a.label.as_str()),
        ["Alex", "Alex (ops)", "visiting analyst", "visiting analyst"]
    );
    assert_eq!(
        ours.into_iter()
            .map(|a| a.look)
            .collect::<HashSet<_>>()
            .len(),
        ids.len()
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
fn real_entry_crosses_the_illustrated_floor_at_a_stroll_all_the_way_to_the_chair() {
    let mut scene = SceneState::uniform(16);
    let id = real(&mut scene, &mut Reducer::new(), "codex", "paced-arrival");
    scene.agents.get_mut(&id).unwrap().label = "Tom (Head of IBD)".into();
    let start = scene.agents[&id].created_at;
    let theme = &pixtuoid_scene::theme::GOLDMAN;
    let mut stage = stage();
    let step_ms = 100;
    let mut last = Room::Trading.landmarks().door;
    let mut peak = 0;
    let mut arrival = None;
    let mut distance = 0;
    let proof = std::env::var_os("POCKET_OFFICE_WALK_PROOF_DIR").map(std::path::PathBuf::from);
    for ms in (0..=24_000).step_by(step_ms) {
        let frame = stage.frame(&scene, start + Duration::from_millis(ms), theme);
        if let Some(dir) = &proof {
            let pixels = super::super::illustrated::render(&frame, ms, false).unwrap();
            pixels.save(dir.join(format!("walk-{ms:05}.png"))).unwrap();
        }
        let actor = frame.actors.iter().find(|a| a.id == id).unwrap();
        let travelled = (last.x - actor.at.x).abs() + (last.y - actor.at.y).abs();
        peak = peak.max(travelled);
        distance += travelled;
        last = actor.at;
        assert_eq!(actor.state, State::Idle);
        if !matches!(actor.action, Action::Walk { .. })
            && actor.at == Room::Trading.stations()[actor.desk].feet()
        {
            arrival = Some(ms);
            break;
        }
    }
    let ms = arrival.expect("arrival must finish even after the engine stops walking");
    eprintln!("illustrated entrance: {distance}px in {ms}ms, peak {peak}px/{step_ms}ms");
    // One adult (about 150 px tall) should not cover its own height in a second.
    // The cap applies at engine arrival too; a slowed walk that teleports there fails.
    assert!(peak <= 15, "{peak}px in one tenth of a second");
    assert!(ms >= 8_000, "long entrance took only {ms}ms");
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
    stage.navigate(Nav::Up);
    stage.navigate(Nav::Up);
    let executive = stage.frame(&scene, now(), &pixtuoid_scene::theme::GOLDMAN);
    let a = &executive.actors[0];
    assert!(a.resident);
    assert_eq!(a.state, State::Idle);
    assert_ne!(a.action, Action::Work);
}
