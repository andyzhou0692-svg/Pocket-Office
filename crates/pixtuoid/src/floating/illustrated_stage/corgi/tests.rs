use super::super::{Pt, StagePetKind};
use super::*;
use crate::floating::illustrated_cast::Look;

fn walker(id: &str, at: Pt) -> Actor {
    Actor {
        id: AgentId::from_parts("codex", id),
        look: Look::Named("Alex"),
        label: id.into(),
        desk: 0,
        at,
        action: Action::Walk {
            left: false,
            back: false,
        },
        state: State::Idle,
        resident: false,
        speech: None,
    }
}

fn dog(at: Pt) -> StagePet {
    StagePet {
        kind: StagePetKind::Dog,
        name: "Corgi".into(),
        at,
        moving: true,
        left: false,
        corgi: CorgiPose::Normal,
        action_ms: 0,
    }
}

#[test]
fn forty_aisle_stops_have_more_smiles_than_sniffs_and_only_one_belly_roll() {
    let choices: Vec<_> = (0..STOP_DECK).map(|i| Corgi::stop_pose(i, 7)).collect();
    let count = |p| choices.iter().filter(|&&q| q == p).count();
    assert!(count(CorgiPose::SitWag) > count(CorgiPose::SitSmile));
    assert!(count(CorgiPose::SitSmile) > count(CorgiPose::Sniff));
    assert!(count(CorgiPose::Sniff) > count(CorgiPose::BellyRoll));
    assert_eq!(count(CorgiPose::BellyRoll), 1);
    assert_ne!(
        choices,
        (0..STOP_DECK)
            .map(|i| Corgi::stop_pose(i, 8))
            .collect::<Vec<_>>()
    );
}

#[test]
fn greetings_roll_once_per_close_pass_and_only_for_idle_walkers_in_reach() {
    let now = SystemTime::UNIX_EPOCH;
    let at = Pt { x: 300, y: 400 };
    let beside = Pt {
        x: at.x + CONTACT_NEAR,
        y: at.y,
    };
    for (state, action, pos) in [
        (
            State::Active,
            Action::Walk {
                left: false,
                back: false,
            },
            beside,
        ),
        (State::Waiting, Action::Stand, beside),
        (
            State::Exiting,
            Action::Walk {
                left: false,
                back: false,
            },
            beside,
        ),
        (State::Idle, Action::Sit, beside),
        (
            State::Idle,
            Action::Walk {
                left: false,
                back: false,
            },
            Pt {
                y: at.y + CONTACT_DEPTH + 1,
                ..beside
            },
        ),
    ] {
        let mut c = Corgi::default();
        let mut a = walker("no", pos);
        a.state = state;
        a.action = action;
        c.encounter(&mut dog(at), std::slice::from_mut(&mut a), now, 2);
        assert_eq!(c.passes, 0);
    }
    let mut accepted = 0;
    for i in 0..100 {
        let mut c = Corgi::default();
        let mut a = walker(&format!("visitor-{i}"), beside);
        let mut p = dog(at);
        c.encounter(&mut p, std::slice::from_mut(&mut a), now, 0);
        let opted_in = c.greeting.is_some();
        accepted += usize::from(opted_in);
        assert_eq!(opted_in, matches!(a.action, Action::Pet { .. }));
        assert_eq!(opted_in, p.corgi == CorgiPose::BeingPetted);
        for f in 1..12 {
            a.action = Action::Walk {
                left: false,
                back: false,
            };
            c.encounter(
                &mut p,
                std::slice::from_mut(&mut a),
                now + Duration::from_millis(f * 30),
                0,
            );
        }
        assert_eq!(c.passes, 1, "standing nearby is one encounter, not twelve");
        a.state = State::Active;
        a.action = Action::Work;
        c.encounter(
            &mut dog(at),
            std::slice::from_mut(&mut a),
            now + Duration::from_secs(1),
            0,
        );
        assert!(c.greeting.is_none());
        assert_eq!(a.action, Action::Work);
    }
    assert!(
        (12..40).contains(&accepted),
        "only some passersby pet the dog: {accepted}"
    );
}

#[test]
fn crossing_past_the_nose_is_one_pass_not_a_second_lottery_at_the_tail() {
    let now = SystemTime::UNIX_EPOCH;
    let at = Pt { x: 300, y: 400 };
    let mut c = Corgi {
        next_greeting: now.checked_add(COOLDOWN),
        ..Default::default()
    };
    let mut a = walker("one-pass", at);
    for dx in [
        CONTACT_FAR,
        CONTACT_NEAR,
        0,
        -CONTACT_NEAR,
        -CONTACT_FAR,
        -CONTACT_FAR - 1,
    ] {
        a.at.x = at.x + dx;
        c.encounter(&mut dog(at), std::slice::from_mut(&mut a), now, 0);
    }
    assert_eq!(c.passes, 1);
    a.at.x += 1;
    c.encounter(&mut dog(at), std::slice::from_mut(&mut a), now, 0);
    assert_eq!(c.passes, 2, "walking back after leaving is a new encounter");
    assert!(
        c.greeting.is_none(),
        "a genuine new encounter must still honor the cooldown"
    );
}

#[test]
fn a_crossing_walker_or_a_belly_roll_has_priority_over_a_lucky_greeting() {
    let time = SystemTime::UNIX_EPOCH;
    let at = Pt { x: 350, y: 400 };
    let beside = Pt {
        x: at.x + CONTACT_NEAR,
        ..at
    };
    let visitor = walker("available", beside);
    let lucky_seed = (0..1000)
        .find(|s| splitmix64(visitor.id.raw() ^ 1 ^ s).is_multiple_of(GREET_ODDS))
        .unwrap();
    let crossing = Pt {
        x: at.x - WALKER_CLEARANCE + 1,
        ..at
    };
    for (pose, crossing_y, should_greet) in [
        (CorgiPose::Normal, crossing.y, false),
        (CorgiPose::BellyRoll, crossing.y + SHOULDER_CLEARANCE, false),
        (CorgiPose::Normal, crossing.y + SHOULDER_CLEARANCE, true),
    ] {
        let mut c = Corgi::default();
        let mut p = dog(at);
        p.corgi = pose;
        let mut actors = [
            walker("available", beside),
            walker(
                "passing",
                Pt {
                    y: crossing_y,
                    ..crossing
                },
            ),
        ];
        c.encounter(&mut p, &mut actors, time, lucky_seed);
        assert_eq!(c.greeting.is_some(), should_greet);
    }
}

#[test]
fn a_real_aisle_greeting_holds_both_feet_then_walks_on() {
    use super::super::{Pet, PetKind, Stage};
    use crate::floating::illustrated;
    use pixtuoid_core::SceneState;
    use std::collections::{BTreeMap, VecDeque};

    let begin = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let mut stage = Stage::new(
        BTreeMap::new(),
        vec![Pet::defaulted(PetKind::Dog)],
        pixtuoid_scene::embedded_pack::load_sprite_pack(None).unwrap(),
    );
    let scene = SceneState::uniform(16);
    let output = std::env::var_os("POCKET_OFFICE_GREETING_PROOF").map(std::path::PathBuf::from);
    let mut previous = VecDeque::new();
    let mut first = None;
    let mut resumed = false;
    let mut samples = 0;
    let mut count = 0;
    for ms in (0..600_000).step_by(100) {
        let frame = stage.frame(
            &scene,
            begin + Duration::from_millis(ms),
            &pixtuoid_scene::theme::GOLDMAN,
        );
        let dog = frame
            .pets
            .iter()
            .find(|p| p.kind == StagePetKind::Dog)
            .unwrap();
        let person = frame
            .actors
            .iter()
            .find(|a| matches!(a.action, Action::Pet { .. }));
        if let Some(a) = person {
            let (id, _, actor_at, dog_at) = *first.get_or_insert((a.id, ms, a.at, dog.at));
            assert_eq!((a.id, a.at, dog.at), (id, actor_at, dog_at));
            assert_eq!(dog.corgi, CorgiPose::BeingPetted);
            assert!(!dog.moving);
            count += 1;
        }
        let Some((id, start, actor_at, dog_at)) = first else {
            if output.is_some() {
                previous.push_back((ms, frame));
                if previous.len() > 15 {
                    previous.pop_front();
                }
            }
            continue;
        };
        if ms >= start + CorgiPose::BeingPetted.duration_ms() {
            let actor = frame.actors.iter().find(|a| a.id == id).unwrap();
            resumed |= matches!(actor.action, Action::Walk { .. }) && actor.at != actor_at;
        }
        if let Some(dir) = &output {
            previous.push_back((ms, frame));
            for (t, f) in previous.drain(..) {
                let image = illustrated::render(&f, t, false).unwrap();
                let cx = ((actor_at.x + dog_at.x) / 2).clamp(210, 910);
                let cy = (actor_at.y - 60).clamp(125, 595);
                image::imageops::crop_imm(&image, (cx - 210) as u32, (cy - 125) as u32, 420, 250)
                    .to_image()
                    .save(dir.join(format!("greet-{samples:03}.png")))
                    .unwrap();
                if t == start + 500 {
                    image.save(dir.join("greeting-office.png")).unwrap();
                }
                samples += 1;
            }
        }
        if ms > start + CorgiPose::BeingPetted.duration_ms() + 1600 {
            break;
        }
    }
    assert!(resumed);
    assert_eq!(count, CorgiPose::BeingPetted.duration_ms() / 100);
}
