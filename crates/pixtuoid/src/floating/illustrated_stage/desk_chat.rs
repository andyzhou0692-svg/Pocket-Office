//! A desk-side exchange bridges the long dwell before two coworkers meet at a venue.
use super::{
    Action, Actor, AgentId, Duration, Room, State, SystemTime, Theme, READING_TIME as TURN,
};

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
    lines: [&'static str; 2],
}

#[derive(Default)]
pub(super) struct DeskChat {
    next: Option<SystemTime>,
    exchange: Option<Exchange>,
    sequence: usize,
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
        if actors.iter().any(|a| a.speech.is_some()) {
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
            if self.exchange.is_some() {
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
            if a.action == Action::Sleep {
                a.action = Action::Coffee;
            }
            if a.id == chat.pair[turn] {
                a.speech = Some(chat.lines[turn]);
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
        let is_jess = |a: &Actor| a.look == super::Look::Named("Jess");
        let (pair, pool) = if is_jess(left) {
            ([left.id, right.id], JESS)
        } else if is_jess(right) {
            ([right.id, left.id], JESS)
        } else {
            ([left.id, right.id], EXCHANGES)
        };
        Some(Exchange {
            started: now,
            pair,
            lines: pool[self.sequence % pool.len()],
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
                .filter_map(|a| Some((a.label.as_str(), a.speech?)))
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
        cast[0].speech = Some("venue");
        chat.update(&mut cast, Room::Trading, start + SETTLE, &GOLDMAN);
        assert_eq!(cast[0].speech, Some("venue"));
        assert_eq!(cast[1].speech, None);
        cast[0].speech = None;
        chat.update(&mut cast, Room::Trading, start + SETTLE + QUIET, &GOLDMAN);
        assert_eq!(cast[0].speech, Some(EXCHANGES[0][0]));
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
