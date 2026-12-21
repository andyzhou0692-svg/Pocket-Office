//! A desk-side exchange bridges the long dwell before two coworkers meet at a venue.
use super::{
    Action, Actor, AgentId, Duration, Room, State, SystemTime, Theme, READING_TIME as TURN,
};
mod personality;
use super::Pt;
use personality::{Topic, Voice};
use pixtuoid_core::id::splitmix64;
use pixtuoid_scene::pixel_painter::TradingEventPhase as Phase;

// Two clear places alongside the cabinet, off the through route by the elevator.
const BREAK_SPOTS: [Pt; 2] = [Pt { x: 990, y: 450 }, Pt { x: 927, y: 430 }];

const SETTLE: Duration = Duration::from_secs(3);
const QUIET: Duration = Duration::from_secs(14);
const EXCHANGES: &[[&str; 2]] = &[
    ["Where's my red pen?", "Behind your ear."],
    ["Coffee run?", "Yes. The good place this time."],
    ["Is that the final deck?", "Depends who's asking."],
    ["Rain on the river again.", "Good day to take the tunnel."],
    ["Lunch downstairs?", "Save me a seat."],
    ["Is the big room free?", "Only if you beat the partners."],
];
const JESS: &[[&str; 2]] = &[
    [
        "That price assumes a perfect exit.",
        "I'll run the downside.",
    ],
    [
        "Who signed off on that add-back?",
        "Nobody. I'll take it out.",
    ],
    [
        "Skip the deck. What's the risk?",
        "One customer, half the revenue.",
    ],
];

struct Exchange {
    started: SystemTime,
    pair: [AgentId; 2],
    lines: [String; 2],
    topic: Topic,
}

#[derive(Default)]
pub(super) struct DeskChat {
    lunch: bool,
    dog_nearby: bool,
    next: Option<SystemTime>,
    exchange: Option<Exchange>,
    sequence: usize,
    previous: Option<Topic>,
    lunch_discussed: bool,
    guests: Option<Vec<AgentId>>,
    counter: Option<Exchange>,
}

fn at_rest(room: Room, a: &Actor) -> bool {
    a.state == State::Idle
        && matches!(a.action, Action::Sit | Action::Sleep | Action::Coffee)
        && room
            .stations()
            .get(a.desk)
            .is_some_and(|s| a.at == s.feet())
}

impl DeskChat {
    pub(super) fn lunch_stop(&self, phase: Phase, id: AgentId) -> Option<Pt> {
        if !matches!(phase, Phase::Impact | Phase::Bow | Phase::Dispersal) {
            return None;
        }
        let index = self
            .guests
            .as_ref()?
            .iter()
            .position(|&guest| guest == id)?;
        BREAK_SPOTS.get(index).copied()
    }

    pub(super) fn invite(&mut self, actors: &[Actor], phase: Phase, now: SystemTime) {
        if phase == Phase::Dispersal {
            return;
        }
        if !matches!(phase, Phase::Impact | Phase::Bow) {
            self.guests = None;
            self.counter = None;
            return;
        }
        // One invitation per break, not one roll per frame. Only background
        // coworkers can volunteer. A live session never inherits the outing.
        if self.guests.is_some() {
            return;
        }
        let stamp = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut volunteers: Vec<_> = actors
            .iter()
            .filter(|a| a.resident && at_rest(Room::Trading, a) && a.speech.is_none())
            .map(|a| {
                let priority = match Voice::of(a) {
                    Voice::Host | Voice::Insider => 3,
                    Voice::Stylist | Voice::Dry => 2,
                    Voice::Closer | Voice::Quant => 1,
                };
                let draw = splitmix64(stamp ^ a.id.raw()) % 100;
                (std::cmp::Reverse(draw * priority), a.id)
            })
            .collect();
        volunteers.sort_unstable();
        self.guests = Some(
            volunteers
                .into_iter()
                .take(BREAK_SPOTS.len())
                .map(|(_, id)| id)
                .collect(),
        );
    }

    fn counter_chat(&mut self, actors: &mut [Actor], now: SystemTime) -> bool {
        let Some([one, two]) = self.guests.as_deref() else {
            return false;
        };
        let [Some(a), Some(b)] = [*one, *two].map(|id| {
            actors.iter().position(|p| {
                p.id == id && p.resident && p.state == State::Idle && p.action == Action::Stand
            })
        }) else {
            return false;
        };
        if actors[a].at != BREAK_SPOTS[0] || actors[b].at != BREAK_SPOTS[1] {
            return false;
        }
        let talk = self.counter.get_or_insert_with(|| {
            let seed = splitmix64(
                one.raw()
                    ^ two.raw()
                    ^ now
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs(),
            );
            Exchange {
                started: now,
                pair: [*one, *two],
                topic: Topic::Pizza,
                lines: personality::compose(
                    Topic::Pizza,
                    Voice::of(&actors[a]),
                    Voice::of(&actors[b]),
                    seed,
                ),
            }
        });
        let elapsed = now.duration_since(talk.started).unwrap_or_default();
        if elapsed >= TURN * 2 {
            return false;
        }
        let turn = usize::from(elapsed >= TURN);
        actors[[a, b][turn]].speech = Some(talk.lines[turn].clone().into());
        true
    }

    pub(super) fn observe_room(&mut self, lunch: bool, dog_nearby: bool) {
        if !lunch {
            self.lunch_discussed = false;
        }
        self.lunch = lunch;
        self.dog_nearby = dog_nearby;
    }
    pub(super) fn update(
        &mut self,
        actors: &mut [Actor],
        room: Room,
        now: SystemTime,
        theme: &Theme,
    ) {
        if theme.name != pixtuoid_scene::theme::GOLDMAN.name || room == Room::Vivian {
            self.exchange = None;
            return;
        }
        for actor in actors.iter_mut().filter(|a| a.resident && at_rest(room, a)) {
            actor.action = Voice::of(actor).habit(actor, now, self.lunch);
        }
        if actors.iter().any(|a| a.speech.is_some()) || self.counter_chat(actors, now) {
            // A real venue encounter takes priority, including a quiet beat after it.
            self.exchange = None;
            self.next = now.checked_add(QUIET);
            return;
        }
        let Some(next) = self.next else {
            self.next = now.checked_add(SETTLE);
            return;
        };
        if now >= next {
            self.exchange = self.choose(actors, room, now);
            if let Some(talk) = &self.exchange {
                self.previous = Some(talk.topic);
                self.lunch_discussed |= talk.topic == Topic::Pizza;
                self.sequence = self.sequence.wrapping_add(1);
                self.next = now.checked_add(TURN * 2 + QUIET);
            } else {
                self.next = now.checked_add(SETTLE);
            }
        }
        let Some(chat) = &self.exchange else { return };
        let elapsed = now.duration_since(chat.started).unwrap_or_default();
        if elapsed >= TURN * 2
            || !chat
                .pair
                .iter()
                .all(|id| actors.iter().any(|a| a.id == *id && at_rest(room, a)))
        {
            self.exchange = None;
            return;
        }
        let turn = usize::from(elapsed >= TURN);
        for a in actors.iter_mut().filter(|a| chat.pair.contains(&a.id)) {
            // Sleeping is the underlying engine's default idle illustration.
            // Give conversational partners an awake desk cel, never a fabricated work state.
            if chat.topic == Topic::Coffee {
                a.action = Action::Coffee;
            } else if a.action == Action::Sleep || a.id == chat.pair[turn] {
                a.action = Action::Sit;
            }
            if a.id == chat.pair[turn] {
                a.speech = Some(chat.lines[turn].clone().into());
            }
        }
    }

    fn choose(&self, actors: &[Actor], room: Room, now: SystemTime) -> Option<Exchange> {
        let mut pairs = room
            .stations()
            .windows(2)
            .enumerate()
            .filter_map(|(i, seats)| {
                if seats[0].top != seats[1].top {
                    return None;
                }
                let at = |desk| actors.iter().find(|a| a.desk == desk && at_rest(room, a));
                Some([at(i)?, at(i + 1)?])
            });
        let total = pairs.clone().count();
        let [left, right] = pairs.nth(self.sequence.checked_rem(total)?)?;
        let jess = |a: &Actor| a.look == super::Look::Named("Jess");
        // Rotate the first word after each pass down the row. A closing
        // question belongs to Jess, but the reply belongs to her neighbor.
        let minute = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 60;
        let seed = splitmix64(
            left.id.raw() ^ right.id.raw().rotate_left(1) ^ minute ^ self.sequence as u64,
        );
        let lunch = self.lunch && !self.lunch_discussed;
        let classic = !lunch && !self.dog_nearby && (minute + self.sequence as u64) % 8 < 2;
        let reverse = if jess(left) || jess(right) {
            jess(right)
        } else {
            !classic && !lunch && seed.is_multiple_of(2)
        };
        let (from, to) = if reverse {
            (right, left)
        } else {
            (left, right)
        };
        let pair = [from.id, to.id];
        let voice = Voice::of(from);
        let topic = if lunch {
            Topic::Pizza
        } else if classic {
            Topic::Seed
        } else {
            voice.topic(seed, self.dog_nearby, self.previous)
        };
        let lines = if topic == Topic::Seed {
            let pool = if jess(from) { JESS } else { EXCHANGES };
            pool[self.sequence % pool.len()].map(String::from)
        } else {
            personality::compose(topic, voice, Voice::of(to), seed)
        };
        Some(Exchange {
            started: now,
            pair,
            lines,
            topic,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixtuoid_scene::theme::{GOLDMAN, NORMAL};

    fn desk(i: usize, label: &str) -> Actor {
        Actor {
            id: AgentId::from_parts("fixture", label),
            look: super::super::Look::from(label),
            label: label.into(),
            desk: i,
            at: Room::Trading.stations()[i].feet(),
            state: State::Idle,
            action: Action::Sleep,
            resident: true,
            speech: None,
        }
    }

    #[test]
    fn lunch_is_a_coherent_exchange_between_two_present_people() {
        let mut chat = DeskChat::default();
        let mut cast = [desk(0, "Jess"), desk(1, "Tom")];
        let now = SystemTime::UNIX_EPOCH;
        chat.observe_room(true, false);
        chat.update(&mut cast, Room::Trading, now, &GOLDMAN);
        chat.update(&mut cast, Room::Trading, now + SETTLE, &GOLDMAN);
        assert!(cast[0]
            .speech
            .as_deref()
            .is_some_and(|s| s.contains("slice") || s.contains("pizza")));
        cast[0].speech = None;
        chat.update(&mut cast, Room::Trading, now + SETTLE + TURN, &GOLDMAN);
        assert!(cast[1]
            .speech
            .as_deref()
            .is_some_and(|s| s.contains("slice") || s.contains("box")));
    }

    #[test]
    fn personalities_act_on_the_same_event_differently_and_keep_the_reply_on_topic() {
        let mut chat = DeskChat::default();
        chat.observe_room(true, false);
        let at = SystemTime::UNIX_EPOCH;
        let jess = [desk(0, "Jess"), desk(1, "Tom")];
        let amy = [desk(0, "Amy"), desk(1, "Tom")];
        let other = [desk(0, "Jess"), desk(1, "Tristan Pembroke")];
        let first = chat.choose(&jess, Room::Trading, at).unwrap();
        assert_ne!(
            first.lines[0],
            chat.choose(&amy, Room::Trading, at).unwrap().lines[0]
        );
        assert_ne!(
            first.lines[1],
            chat.choose(&other, Room::Trading, at).unwrap().lines[1]
        );
        let mut openings = std::collections::HashSet::new();
        for n in 0..30 {
            chat.sequence = n;
            openings.insert(chat.choose(&jess, Room::Trading, at).unwrap().lines[0].clone());
        }
        assert!(openings.len() >= 6);
    }

    #[test]
    fn lunch_does_not_recruit_live_agents_even_if_they_are_idle() {
        let mut cast = [desk(0, "Amy"), desk(1, "Alex"), desk(2, "Jess")];
        cast[0].resident = false;
        cast[1].state = State::Active;
        cast[2].state = State::Waiting;
        let mut chat = DeskChat::default();
        chat.invite(&cast, Phase::Impact, SystemTime::UNIX_EPOCH);
        for a in cast {
            assert!(chat.lunch_stop(Phase::Impact, a.id).is_none());
        }
    }

    #[test]
    fn personal_habits_leave_live_work_and_walks_alone() {
        let mut chat = DeskChat::default();
        let mut cast = [
            desk(0, "Jess"),
            desk(1, "Alex"),
            desk(2, "Tom"),
            desk(3, "Amy"),
        ];
        cast[2].state = State::Active;
        cast[2].action = Action::Work;
        cast[3].action = Action::Walk {
            left: true,
            back: false,
        };
        let mut diff = false;
        for seconds in 0..180 {
            for a in &mut cast[..2] {
                a.action = Action::Sleep;
                a.speech = None;
            }
            chat.update(
                &mut cast,
                Room::Trading,
                SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
                &GOLDMAN,
            );
            diff |= cast[0].action != cast[1].action;
            assert_eq!(cast[2].action, Action::Work);
            assert!(matches!(cast[3].action, Action::Walk { .. }));
        }
        assert!(diff);
    }

    #[test]
    fn jess_dialogue_belongs_to_the_named_cast_member() {
        let chat = DeskChat::default();
        for guest in ["Jess Jones", "Jess (Head of Strategy)"] {
            let mut cast = [desk(0, guest), desk(1, "Amy")];
            cast[0].look = super::super::Look::Guest(0);
            let exchange = chat
                .choose(&cast, Room::Trading, SystemTime::UNIX_EPOCH)
                .unwrap();
            assert_eq!(exchange.lines, EXCHANGES[0]);
        }
    }

    #[test]
    fn exchange_rotates_sides_and_leaves_a_quiet_gap() {
        let mut chat = DeskChat::default();
        let mut cast = [
            desk(0, "Tom"),
            desk(1, "Jess (Head of Strategy)"),
            desk(2, "Amy"),
        ];
        let start = SystemTime::UNIX_EPOCH;
        let mut run = |time, expected: Option<(&str, &str)>| {
            for actor in &mut cast {
                actor.speech = None;
            }
            chat.update(&mut cast, Room::Trading, time, &GOLDMAN);
            let did_speak: Vec<_> = cast
                .iter()
                .filter_map(|a| Some((a.label.as_str(), a.speech.as_deref()?)))
                .collect();
            assert_eq!(did_speak, expected.into_iter().collect::<Vec<_>>());
        };
        let talk = start + SETTLE;
        run(start, None);
        run(talk - Duration::from_millis(1), None);
        run(talk, Some(("Jess (Head of Strategy)", JESS[0][0])));
        run(
            talk + TURN - Duration::from_millis(1),
            Some(("Jess (Head of Strategy)", JESS[0][0])),
        );
        run(talk + TURN, Some(("Tom", JESS[0][1])));
        run(talk + TURN * 2, None);
        run(talk + TURN * 2 + QUIET - Duration::from_millis(1), None);
        run(
            talk + TURN * 2 + QUIET + TURN,
            Some(("Jess (Head of Strategy)", JESS[1][0])),
        );
        run(
            talk + TURN * 2 + QUIET + TURN * 2,
            Some(("Amy", JESS[1][1])),
        );
    }

    #[test]
    fn refuses_busy_distant_solo_other_theme_and_existing_venue_chatter() {
        let start = SystemTime::UNIX_EPOCH;
        let mut cast = [desk(0, "Tom"), desk(1, "Amy")];
        let mut chat = DeskChat::default();
        chat.update(&mut cast, Room::Trading, start, &NORMAL);
        chat.update(&mut cast, Room::Trading, start + SETTLE, &NORMAL);
        assert!(cast.iter().all(|a| a.speech.is_none()));
        assert!(chat.choose(&cast[..1], Room::Trading, start).is_none());
        for state in [State::Active, State::Waiting, State::Exiting] {
            cast[1].state = state;
            assert!(chat.choose(&cast, Room::Trading, start).is_none());
        }
        cast[1] = desk(4, "Amy");
        assert!(chat.choose(&cast, Room::Trading, start).is_none());
        cast[1] = desk(1, "Amy");
        chat.update(&mut cast, Room::Trading, start, &GOLDMAN);
        cast[0].speech = Some("venue".into());
        chat.update(&mut cast, Room::Trading, start + SETTLE, &GOLDMAN);
        assert_eq!(cast[0].speech.as_deref(), Some("venue"));
        assert_eq!(cast[1].speech, None);
        cast[0].speech = None;
        chat.update(&mut cast, Room::Trading, start + SETTLE + QUIET, &GOLDMAN);
        assert_eq!(cast[0].speech.as_deref(), Some(EXCHANGES[0][0]));
        cast[0].speech = None;
        cast[1].state = State::Waiting;
        chat.update(
            &mut cast,
            Room::Trading,
            start + SETTLE + QUIET + TURN,
            &GOLDMAN,
        );
        assert!(cast.iter().all(|a| a.speech.is_none()));
    }
}
