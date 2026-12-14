//! Office chitchat — short speech-bubble conversations between agents who
//! share a social venue. A venue is either a single social waypoint (pantry,
//! couch, vending machine, printer) or a whole meeting room (all its sofa +
//! standing slots), so a meeting room hosts one GROUP conversation rather than
//! a pile of independent pairs. Conversations are N-way: each turn the current
//! speaker rotates round-robin through whoever is present.

use std::collections::HashMap;
use std::time::SystemTime;

use pixtuoid_core::AgentId;

use crate::layout::{Point, WaypointKind};
use crate::pose::{IdleBehavior, DEFAULT_IDLE_BEHAVIOR};

/// Static, zero-token avatar behavior selected by the visible office theme.
/// Motion mechanics remain in `pose`/`motion`; this pack contains only their
/// deterministic idle policy plus the dialogue data chitchat consumes.
pub(crate) struct BehaviorPack {
    pub(crate) idle: IdleBehavior,
    pub(crate) character_habits: bool,
    dialogue: &'static [&'static str],
    nepo_dialogue: Option<&'static [&'static str]>,
}

impl BehaviorPack {
    #[cfg(test)]
    fn dialogue_for_label(&self, label: &str) -> &'static [&'static str] {
        self.dialogue_for_role(DialogueRole::for_label(label))
    }

    fn dialogue_for_role(&self, role: DialogueRole) -> &'static [&'static str] {
        if role == DialogueRole::Nepo {
            self.nepo_dialogue.unwrap_or(self.dialogue)
        } else {
            self.dialogue
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogueRole {
    Standard,
    Nepo,
}

impl DialogueRole {
    pub(crate) fn for_label(label: &str) -> Self {
        if label == NEPO_ANALYST_NAME {
            Self::Nepo
        } else {
            Self::Standard
        }
    }
}

/// Total duration of a single chitchat exchange — the speaking turns fill it
/// exactly (`= TURNS × TURN_MS` = 12 s). There is NO separate trailing silent gap:
/// `current_bubble`'s `turn >= TURNS` guard is a defensive bound that only bites
/// if these constants are later changed to make `CHITCHAT_TOTAL_MS` exceed the
/// speaking turns; at the current values the `elapsed >= CHITCHAT_TOTAL_MS` guard
/// ends the exchange first.
pub const CHITCHAT_TOTAL_MS: u64 = TURNS * TURN_MS;

/// Each speaker gets 3 s per turn.
const TURN_MS: u64 = 3_000;

/// Number of speaking turns.
const TURNS: u64 = 4;

/// Default pool of short speech-bubble quips — mostly dev humor, with a few
/// office/watercooler lines that fit the social venues (pantry, couch, meeting
/// room) where these conversations happen. Order doesn't matter: `current_bubble`
/// indexes `% CHITCHAT_LINES.len()`, so the pool can grow freely. Keep each line
/// short so the default bubble stays compact at half-block scale. Theme packs
/// may use longer lines; the terminal painter wraps them within the scene.
pub const CHITCHAT_LINES: &[&str] = &[
    "git push -f",
    "// TODO",
    "LGTM!",
    "works on my",
    "ship it!",
    "npm install",
    "sudo !!",
    "404",
    "seg fault",
    "it compiled!",
    "rebase time",
    "merge pls",
    "async await",
    "rm -rf node_",
    "NaN === NaN",
    "overflow",
    "undefined?",
    "coffee++",
    "looks good",
    "trust me",
    "no tests?",
    "WONTFIX",
    "type: any",
    "blame git",
    "it's DNS",
    "flaky test",
    "force push",
    "cherry-pick",
    "off by one",
    "heisenbug",
    "rubber duck",
    "stash pop",
    "bisect bad",
    "hotfix!",
    "revert?",
    "memory leak",
    "cache miss",
    "deadlock",
    "panic!()",
    "unwrap()",
    "borrow chk",
    "CI is red",
    "rollback!",
    "vibe coding",
    "needs rebase",
    // Watercooler — fit the pantry/couch/meeting venues.
    "more coffee?",
    "standup?",
    "lunch?",
    "ship friday",
];

const GOLDMAN_DIALOGUE: &[&str] = &[
    "Nobody has a monopoly on a good idea. But at Goldman, we certainly have a monopoly on executing them",
    "Working 3:00 a.m. pitch books is my cardio.",
    "If I could choose between world peace and a reasonable fortune, my first Lambo would be orange.",
    "If you can't dazzle them with brilliance, baffle them with bullshit.",
    "Almost time for children to learn a valuable life lesson. Santa loves rich kids more.",
    "Getting laid off from Goldman is like being traded by the Yankees. You’ll probably still make millions, but it’s just not the same.",
    "Money might not buy happiness, but I'll take my chances!",
    "I never give money to homeless people. I can't reward failure in good conscience.",
    "Groupon... Food stamps for the middle class.",
    "I don’t have hobbies. I have interview talking points.",
    "My bonus is discretionary. My arrogance is guaranteed.",
    "I’m not toxic. I’m performance-driven.",
    "You call it alcoholism. I call it relationship management.",
    "I don’t need work-life balance. I need a bigger bonus.",
    "My biggest weakness? Sometimes I care too much about shareholder value.",
    "I don’t gossip. I conduct informal due diligence.",
    "It’s not nepotism if his dad is accretive.",
    // The README meeting fixture selects index 17 on its opening turn.
    "I don’t have a personality. I have a Goldman Sachs email address.",
    "My MD knows my name. Unfortunately.",
    "Money can’t buy happiness, but neither can happiness buy a Tribeca apartment.",
];

const TOKYO_NIGHT_DIALOGUE: &[&str] = &[
    "Last train or taxi?",
    "One more quiet pass.",
    "Konbini run?",
    "Neon is still on.",
    "City never really sleeps.",
    "Ramen after this?",
    "Keep the lights low.",
    "Catch the 12:10.",
];

const SUCCESSION_DIALOGUE: &[&str] = &[
    "Who owns the room?",
    "Control the story.",
    "Numbers first.",
    "Call the board.",
    "No surprises.",
    "Keep it tight.",
    "Who signed off?",
    "Optics matter.",
    "Move before noon.",
    "This stays inside.",
];

const NEW_YORK_DIALOGUE: &[&str] = &[
    "Walk faster.",
    "Uptown in ten.",
    "Coffee to go.",
    "Send it now.",
    "What’s the ETA?",
    "Beat the traffic.",
    "Next train is here.",
    "Grab a cab.",
    "Keep it moving.",
    "Need it yesterday.",
];

const NEPO_ANALYST_NAME: &str = "Tristan Pembroke";
const NEPO_DIALOGUE: &[&str] = &[
    "My father will hear of this..",
    "My dad said doing an internship at Goldman is good for me",
    "Yeah my dad is MD at another bank",
];

pub(crate) static DEFAULT_BEHAVIOR: BehaviorPack = BehaviorPack {
    idle: DEFAULT_IDLE_BEHAVIOR,
    character_habits: false,
    dialogue: CHITCHAT_LINES,
    nepo_dialogue: None,
};

/// The 200West visual theme opts into this pack through its canonical theme
/// name; no layout or color-model field is required. The more social idle
/// policy is deterministic and display-only.
pub(crate) static GOLDMAN_BEHAVIOR: BehaviorPack = BehaviorPack {
    idle: IdleBehavior::fixed(70, 10),
    character_habits: true,
    dialogue: GOLDMAN_DIALOGUE,
    nepo_dialogue: Some(NEPO_DIALOGUE),
};

pub(crate) static TOKYO_NIGHT_BEHAVIOR: BehaviorPack = BehaviorPack {
    idle: IdleBehavior::fixed(25, 5),
    character_habits: false,
    dialogue: TOKYO_NIGHT_DIALOGUE,
    nepo_dialogue: None,
};

pub(crate) static SUCCESSION_BEHAVIOR: BehaviorPack = BehaviorPack {
    idle: IdleBehavior::fixed(48, 0),
    character_habits: false,
    dialogue: SUCCESSION_DIALOGUE,
    nepo_dialogue: None,
};

pub(crate) static NEW_YORK_BEHAVIOR: BehaviorPack = BehaviorPack {
    idle: IdleBehavior::fixed(60, 50),
    character_habits: false,
    dialogue: NEW_YORK_DIALOGUE,
    nepo_dialogue: None,
};

use crate::theme::{
    GOLDMAN_THEME_NAME, NEW_YORK_THEME_NAME, SUCCESSION_THEME_NAME, TOKYO_NIGHT_THEME_NAME,
};

pub(crate) fn behavior_pack_for_theme(theme_name: &str) -> &'static BehaviorPack {
    match theme_name {
        GOLDMAN_THEME_NAME => &GOLDMAN_BEHAVIOR,
        TOKYO_NIGHT_THEME_NAME => &TOKYO_NIGHT_BEHAVIOR,
        SUCCESSION_THEME_NAME => &SUCCESSION_BEHAVIOR,
        NEW_YORK_THEME_NAME => &NEW_YORK_BEHAVIOR,
        _ => &DEFAULT_BEHAVIOR,
    }
}

/// A social venue that hosts at most one conversation at a time. Meeting-room
/// slots all map to the same `Room` so the room hosts a single group chat;
/// every other social waypoint is its own `Waypoint` venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VenueKey {
    Room { floor_idx: usize, room_id: usize },
    Waypoint { floor_idx: usize, wp_idx: usize },
}

/// A live conversation among the agents currently at a venue.
pub struct ActiveChitchat {
    pub venue: VenueKey,
    /// Current attendees, sorted ascending by raw id for a stable speaker
    /// rotation. Refreshed each frame so agents joining/leaving the venue are
    /// folded into / out of the rotation.
    pub participants: Vec<AgentId>,
    pub started_at: SystemTime,
    seed: u64,
}

impl ActiveChitchat {
    pub fn new(venue: VenueKey, participants: Vec<AgentId>, now: SystemTime) -> Self {
        // Direct call to the model-layer `anim::elapsed_ms` (NOT the render-layer
        // `pixel_painter::epoch_ms` forwarder — chitchat is a model module and
        // must not depend on the render layer).
        let ms = crate::anim::elapsed_ms(now, SystemTime::UNIX_EPOCH);
        let mut chat = Self {
            venue,
            participants: Vec::new(),
            started_at: now,
            seed: 0,
        };
        chat.set_participants(participants);
        // Seed from the SORTED participant set (set_participants sorts) + start
        // time, so the line choice is independent of the HashMap iteration order
        // the `present` vec was built in — restarting the same group never flips
        // the line just because agents were enumerated in a different order.
        chat.seed = chat
            .participants
            .iter()
            .fold(ms.wrapping_mul(0x9e37_79b9_7f4a_7c15), |acc, a| {
                acc.rotate_left(7) ^ a.raw()
            });
        chat
    }

    /// Replace the attendee set (sorted + de-duplicated) — called each frame so
    /// the rotation tracks who is actually present.
    pub fn set_participants(&mut self, mut participants: Vec<AgentId>) {
        participants.sort_by_key(|a| a.raw());
        participants.dedup();
        self.participants = participants;
    }

    pub fn is_expired(&self, now: SystemTime) -> bool {
        self.elapsed_ms(now) >= CHITCHAT_TOTAL_MS
    }

    fn elapsed_ms(&self, now: SystemTime) -> u64 {
        now.duration_since(self.started_at)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(CHITCHAT_TOTAL_MS)
    }

    /// The agent speaking this turn and their line, or `None` in the silent
    /// gap / once expired / if nobody is present. The speaker rotates
    /// round-robin through `participants`.
    pub fn current_bubble(&self, now: SystemTime) -> Option<(AgentId, &'static str)> {
        self.current_bubble_with_dialogue(now, DEFAULT_BEHAVIOR.dialogue)
    }

    fn current_speaker(&self, now: SystemTime) -> Option<AgentId> {
        let elapsed = self.elapsed_ms(now);
        let turn = elapsed / TURN_MS;
        if elapsed >= CHITCHAT_TOTAL_MS || turn >= TURNS || self.participants.is_empty() {
            return None;
        }
        Some(self.participants[(turn as usize) % self.participants.len()])
    }

    fn current_bubble_with_dialogue(
        &self,
        now: SystemTime,
        dialogue: &'static [&'static str],
    ) -> Option<(AgentId, &'static str)> {
        let elapsed = self.elapsed_ms(now);
        let turn = elapsed / TURN_MS;
        let speaker = self.current_speaker(now)?;
        let line_idx = (self.seed.wrapping_add(turn) as usize) % dialogue.len();
        Some((speaker, dialogue[line_idx]))
    }
}

/// The chitchat `wp_idx` a waypoint visitor groups under. Multi-slot venues
/// (the 3 lounge-couch seats, the kitchen island's stands) collapse to ONE
/// venue — the first waypoint OF THAT KIND — so each hosts a single group
/// conversation like the meeting room, WITHOUT overloading the meeting-only
/// `room_id` field (which indexes `meeting_rooms`). Every other waypoint
/// keys on its own index. Takes the waypoint slice and finds the group
/// anchor ITSELF: the old shape took a caller-computed `group_idx`, and the
/// one caller passed the COUCH's index for every kind — which silently
/// merged island standers into the couch's conversation the moment a second
/// collapsible kind existed.
pub fn venue_wp_idx(
    kind: WaypointKind,
    wp_idx: usize,
    waypoints: &[crate::layout::Waypoint],
) -> usize {
    match kind {
        WaypointKind::Couch | WaypointKind::Island => waypoints
            .iter()
            .position(|w| w.kind == kind)
            .unwrap_or(wp_idx),
        _ => wp_idx,
    }
}

/// Whether agents at this waypoint kind can start a chitchat.
pub fn supports_chitchat(kind: WaypointKind) -> bool {
    matches!(
        kind,
        WaypointKind::Pantry
            | WaypointKind::Couch
            | WaypointKind::VendingMachine
            | WaypointKind::Printer
            | WaypointKind::MeetingSofa
            | WaypointKind::MeetingStand
            | WaypointKind::Island
            | WaypointKind::SnackShelf
    )
}

/// A single speech bubble ready for the widget layer to render.
pub struct ChitchatBubble {
    pub text: &'static str,
    /// Pixel coords of the speaking agent's anchor.
    pub anchor: Point,
}

/// A chitchat-eligible agent present at a venue this frame. `room_id` is
/// `Some` for meeting slots (they group by room) and `None` for single-point
/// waypoints (which group by `wp_idx`). Named (not a tuple) so the producer
/// and consumer can't transpose the two `usize`-ish fields.
#[derive(Debug, Clone, Copy)]
pub struct Visitor {
    pub wp_idx: usize,
    pub agent_id: AgentId,
    pub anchor: Point,
    pub room_id: Option<usize>,
    pub(crate) dialogue_role: DialogueRole,
}

/// Expire old conversations, start/refresh one per venue that has ≥2 agents,
/// and return the active speech bubbles for this frame.
pub fn update_and_collect(
    state: &mut HashMap<VenueKey, ActiveChitchat>,
    floor_idx: usize,
    visitors: &[Visitor],
    now: SystemTime,
) -> Vec<ChitchatBubble> {
    update_and_collect_with_behavior(
        state,
        floor_idx,
        visitors,
        now,
        &DEFAULT_BEHAVIOR,
        |_, _| {},
    )
}

pub(crate) fn update_and_collect_with_behavior(
    state: &mut HashMap<VenueKey, ActiveChitchat>,
    floor_idx: usize,
    visitors: &[Visitor],
    now: SystemTime,
    behavior: &'static BehaviorPack,
    mut on_line: impl FnMut(AgentId, &'static str),
) -> Vec<ChitchatBubble> {
    // Expire old conversations.
    state.retain(|_, chat| !chat.is_expired(now));

    // Group visitors by venue (meeting slots → their room, others → the point).
    let mut by_venue: HashMap<VenueKey, Vec<(AgentId, Point, DialogueRole)>> = HashMap::new();
    for v in visitors {
        let venue = match v.room_id {
            Some(room_id) => VenueKey::Room { floor_idx, room_id },
            None => VenueKey::Waypoint {
                floor_idx,
                wp_idx: v.wp_idx,
            },
        };
        by_venue
            .entry(venue)
            .or_default()
            .push((v.agent_id, v.anchor, v.dialogue_role));
    }

    let mut bubbles = Vec::new();
    for (venue, agents) in &by_venue {
        if agents.len() < 2 {
            continue;
        }
        let present: Vec<AgentId> = agents.iter().map(|(id, _, _)| *id).collect();

        let chat = state
            .entry(*venue)
            .or_insert_with(|| ActiveChitchat::new(*venue, present.clone(), now));
        // Refresh the rotation so joiners/leavers are tracked.
        chat.set_participants(present);

        if let Some(speaker_id) = chat.current_speaker(now) {
            if let Some((_, anchor, role)) = agents.iter().find(|(id, _, _)| *id == speaker_id) {
                let (_, text) = chat
                    .current_bubble_with_dialogue(now, behavior.dialogue_for_role(*role))
                    .expect("current speaker guarantees a current bubble");
                on_line(speaker_id, text);
                bubbles.push(ChitchatBubble {
                    text,
                    anchor: *anchor,
                });
            }
        }
    }

    bubbles
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const GOLDMAN_ORIGINAL_LIST: &str = include_str!("chitchat_goldman_original.txt");

    fn base_time() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
    }

    fn aid(s: &str) -> AgentId {
        AgentId::from_transcript_path(s)
    }

    #[test]
    fn behavior_pack_selection_is_theme_named_and_defaults_safely() {
        assert!(std::ptr::eq(
            behavior_pack_for_theme(GOLDMAN_THEME_NAME),
            &GOLDMAN_BEHAVIOR
        ));
        assert!(std::ptr::eq(
            behavior_pack_for_theme("normal"),
            &DEFAULT_BEHAVIOR
        ));
        assert!(std::ptr::eq(
            behavior_pack_for_theme("future-unknown"),
            &DEFAULT_BEHAVIOR
        ));
    }

    #[test]
    fn location_themes_select_three_distinct_theme_life_packs() {
        let packs = [
            behavior_pack_for_theme(crate::theme::TOKYO_NIGHT.name),
            behavior_pack_for_theme(crate::theme::SUCCESSION.name),
            behavior_pack_for_theme(crate::theme::NEW_YORK.name),
        ];

        for pack in packs {
            assert!(!std::ptr::eq(pack, &DEFAULT_BEHAVIOR));
            assert!(!std::ptr::eq(pack, &GOLDMAN_BEHAVIOR));
        }
        assert!(!std::ptr::eq(packs[0], packs[1]));
        assert!(!std::ptr::eq(packs[0], packs[2]));
        assert!(!std::ptr::eq(packs[1], packs[2]));
    }

    #[test]
    fn location_theme_dialogue_is_original_and_isolated() {
        let tokyo = behavior_pack_for_theme(crate::theme::TOKYO_NIGHT.name);
        let succession = behavior_pack_for_theme(crate::theme::SUCCESSION.name);
        let new_york = behavior_pack_for_theme(crate::theme::NEW_YORK.name);

        assert!(tokyo.dialogue.contains(&"Last train or taxi?"));
        assert!(succession.dialogue.contains(&"Control the story."));
        assert!(new_york.dialogue.contains(&"Need it yesterday."));
        assert_ne!(tokyo.dialogue, succession.dialogue);
        assert_ne!(tokyo.dialogue, new_york.dialogue);
        assert_ne!(succession.dialogue, new_york.dialogue);
        assert!(!DEFAULT_BEHAVIOR.dialogue.contains(&"Last train or taxi?"));
        assert!(!GOLDMAN_BEHAVIOR.dialogue.contains(&"Control the story."));
    }

    #[test]
    fn location_theme_movement_reads_quiet_deliberate_and_fast() {
        let id = aid("/theme-life");
        let counts = |behavior: IdleBehavior| {
            let trips = (0..1_000)
                .filter(|cycle| crate::pose::takes_trip_with_behavior(id, *cycle, behavior))
                .count();
            let aimless = (0..1_000)
                .filter(|cycle| crate::pose::is_aimless_cycle_with_behavior(id, *cycle, behavior))
                .count();
            (trips, aimless)
        };
        let tokyo = counts(behavior_pack_for_theme(crate::theme::TOKYO_NIGHT.name).idle);
        let succession = counts(behavior_pack_for_theme(crate::theme::SUCCESSION.name).idle);
        let new_york = counts(behavior_pack_for_theme(crate::theme::NEW_YORK.name).idle);

        assert!(tokyo.0 < succession.0 && succession.0 < new_york.0);
        assert!(succession.1 < tokyo.1 && tokyo.1 < new_york.1);
    }

    #[test]
    fn selectable_two_hundred_west_theme_activates_the_existing_goldman_behavior() {
        let theme = crate::theme::theme_by_name(GOLDMAN_THEME_NAME)
            .expect("200West visual theme is registered");
        assert!(std::ptr::eq(
            behavior_pack_for_theme(theme.name),
            &GOLDMAN_BEHAVIOR
        ));
    }

    #[test]
    fn every_dialogue_pack_is_nonempty() {
        for pack in [
            &DEFAULT_BEHAVIOR,
            &GOLDMAN_BEHAVIOR,
            &TOKYO_NIGHT_BEHAVIOR,
            &SUCCESSION_BEHAVIOR,
            &NEW_YORK_BEHAVIOR,
        ] {
            assert!(!pack.dialogue.is_empty());
        }
    }

    #[test]
    fn goldman_dialogue_is_distinct_from_default_office_chitchat() {
        assert_ne!(GOLDMAN_BEHAVIOR.dialogue, DEFAULT_BEHAVIOR.dialogue);
        assert!(GOLDMAN_BEHAVIOR
            .dialogue
            .contains(&"Working 3:00 a.m. pitch books is my cardio."));
    }

    #[test]
    fn two_hundred_west_includes_the_approved_banker_satire_only_in_its_pack() {
        const APPROVED_LINES: &[&str] = &[
            "Nobody has a monopoly on a good idea. But at Goldman, we certainly have a monopoly on executing them",
            "Working 3:00 a.m. pitch books is my cardio.",
            "If I could choose between world peace and a reasonable fortune, my first Lambo would be orange.",
            "If you can't dazzle them with brilliance, baffle them with bullshit.",
            "Almost time for children to learn a valuable life lesson. Santa loves rich kids more.",
            "Getting laid off from Goldman is like being traded by the Yankees. You’ll probably still make millions, but it’s just not the same.",
            "Money might not buy happiness, but I'll take my chances!",
            "I never give money to homeless people. I can't reward failure in good conscience.",
            "Groupon... Food stamps for the middle class.",
            "I don’t have a personality. I have a Goldman Sachs email address.",
            "My bonus is discretionary. My arrogance is guaranteed.",
            "I’m not toxic. I’m performance-driven.",
            "You call it alcoholism. I call it relationship management.",
            "I don’t need work-life balance. I need a bigger bonus.",
            "My biggest weakness? Sometimes I care too much about shareholder value.",
            "I don’t gossip. I conduct informal due diligence.",
            "It’s not nepotism if his dad is accretive.",
            "I don’t have hobbies. I have interview talking points.",
            "My MD knows my name. Unfortunately.",
            "Money can’t buy happiness, but neither can happiness buy a Tribeca apartment.",
        ];

        assert_eq!(GOLDMAN_BEHAVIOR.dialogue.len(), APPROVED_LINES.len());
        for line in APPROVED_LINES {
            assert!(GOLDMAN_BEHAVIOR.dialogue.contains(line));
            assert!(!DEFAULT_BEHAVIOR.dialogue.contains(line));
        }
    }

    #[test]
    fn only_tristan_pembroke_receives_the_nepo_dialogue_in_two_hundred_west() {
        const NEPO_LINES: &[&str] = &[
            "My father will hear of this..",
            "My dad said doing an internship at Goldman is good for me",
            "Yeah my dad is MD at another bank",
        ];

        assert_eq!(
            GOLDMAN_BEHAVIOR.dialogue_for_label("Tristan Pembroke"),
            NEPO_LINES
        );
        assert_eq!(
            GOLDMAN_BEHAVIOR.dialogue_for_label("Alex"),
            GOLDMAN_DIALOGUE
        );
        assert_eq!(
            DEFAULT_BEHAVIOR.dialogue_for_label("Tristan Pembroke"),
            CHITCHAT_LINES
        );
    }

    #[test]
    fn goldman_original_research_list_remains_archived() {
        let numbered_entries = GOLDMAN_ORIGINAL_LIST
            .lines()
            .filter(|line| {
                line.split_once(". ")
                    .is_some_and(|(number, _)| number.parse::<usize>().is_ok())
            })
            .count();
        assert_eq!(numbered_entries, 250);
    }

    #[test]
    fn selected_pack_drives_the_emitted_dialogue() {
        let now = base_time();
        let visitors = vec![vis(0, "/a", None), vis(0, "/b", None)];
        let mut state = HashMap::new();
        let bubbles = update_and_collect_with_behavior(
            &mut state,
            0,
            &visitors,
            now,
            &GOLDMAN_BEHAVIOR,
            |_, _| {},
        );
        assert_eq!(bubbles.len(), 1);
        assert!(GOLDMAN_BEHAVIOR.dialogue.contains(&bubbles[0].text));
        assert!(!DEFAULT_BEHAVIOR.dialogue.contains(&bubbles[0].text));
    }

    #[test]
    fn emitted_two_hundred_west_dialogue_uses_the_speakers_visual_role() {
        let now = base_time();
        let nepo = vis_with_role(0, "/nepo", None, DialogueRole::Nepo);
        let mut standard = vis_with_role(0, "/standard", None, DialogueRole::Standard);
        standard.anchor.x += 4;
        let visitors = vec![nepo, standard];
        let mut state = HashMap::new();
        let mut saw_nepo = false;
        let mut saw_standard = false;

        for turn in 0..TURNS {
            let mut spoken = Vec::new();
            let bubbles = update_and_collect_with_behavior(
                &mut state,
                0,
                &visitors,
                now + Duration::from_millis(turn * TURN_MS),
                &GOLDMAN_BEHAVIOR,
                |id, text| spoken.push((id, text)),
            );
            let bubble = &bubbles[0];
            if bubble.anchor == nepo.anchor {
                saw_nepo = true;
                assert_eq!(spoken, [(nepo.agent_id, bubble.text)]);
                assert!(NEPO_DIALOGUE.contains(&bubble.text));
            } else {
                saw_standard = true;
                assert_eq!(spoken, [(standard.agent_id, bubble.text)]);
                assert_eq!(bubble.anchor, standard.anchor);
                assert!(GOLDMAN_DIALOGUE.contains(&bubble.text));
                assert!(!NEPO_DIALOGUE.contains(&bubble.text));
            }
        }

        assert!(saw_nepo && saw_standard);
    }

    #[test]
    fn goldman_pack_changes_idle_trip_decisions_without_agent_metadata() {
        let id = aid("/visual-only");
        assert!((0..100).any(|cycle| {
            crate::pose::takes_trip_with_behavior(id, cycle, DEFAULT_BEHAVIOR.idle)
                != crate::pose::takes_trip_with_behavior(id, cycle, GOLDMAN_BEHAVIOR.idle)
        }));
    }

    fn vk(wp: usize) -> VenueKey {
        VenueKey::Waypoint {
            floor_idx: 0,
            wp_idx: wp,
        }
    }

    fn vis(wp_idx: usize, id: &str, room_id: Option<usize>) -> Visitor {
        Visitor {
            wp_idx,
            agent_id: aid(id),
            anchor: Point {
                x: (wp_idx as u16) * 4 + 10,
                y: 20,
            },
            room_id,
            dialogue_role: DialogueRole::Standard,
        }
    }

    fn vis_with_role(
        wp_idx: usize,
        id: &str,
        room_id: Option<usize>,
        dialogue_role: DialogueRole,
    ) -> Visitor {
        Visitor {
            dialogue_role,
            ..vis(wp_idx, id, room_id)
        }
    }

    #[test]
    fn stored_exchange_cannot_emit_after_its_listeners_leave() {
        let now = base_time();
        let mut state = HashMap::new();
        let guests = [vis(1, "a", None), vis(1, "b", None)];
        let mut spoken = Vec::new();
        update_and_collect_with_behavior(
            &mut state,
            0,
            &guests,
            now,
            &GOLDMAN_BEHAVIOR,
            |id, _| spoken.push(id),
        );
        assert_eq!(spoken.len(), 1);
        spoken.clear();
        let bubbles = update_and_collect_with_behavior(
            &mut state,
            0,
            &guests[..1],
            now + Duration::from_secs(1),
            &GOLDMAN_BEHAVIOR,
            |id, _| spoken.push(id),
        );
        assert!(
            !state.is_empty(),
            "this case exercises an unexpired exchange"
        );
        assert!(bubbles.is_empty() && spoken.is_empty());
    }

    #[test]
    fn test_expires_after_total_ms() {
        let start = base_time();
        let chat = ActiveChitchat::new(vk(0), vec![aid("/a"), aid("/b")], start);
        assert!(chat.is_expired(start + Duration::from_millis(12_000)));
    }

    #[test]
    fn test_not_expired_before_total_ms() {
        let start = base_time();
        let chat = ActiveChitchat::new(vk(0), vec![aid("/a"), aid("/b")], start);
        assert!(!chat.is_expired(start + Duration::from_millis(11_999)));
    }

    #[test]
    fn each_quote_remains_visible_for_three_seconds() {
        let start = base_time();
        let chat = ActiveChitchat::new(vk(0), vec![aid("/a"), aid("/b")], start);
        let first_speaker = chat.current_bubble(start).unwrap().0;

        assert_eq!(TURN_MS, 3_000);
        assert_eq!(CHITCHAT_TOTAL_MS, 12_000);
        assert_eq!(
            chat.current_bubble(start + Duration::from_millis(2_999))
                .unwrap()
                .0,
            first_speaker
        );
        assert_ne!(
            chat.current_bubble(start + Duration::from_millis(3_000))
                .unwrap()
                .0,
            first_speaker
        );
    }

    #[test]
    fn round_robin_two_participants_alternates() {
        let start = base_time();
        let (a, b) = (aid("/a"), aid("/b"));
        let chat = ActiveChitchat::new(vk(0), vec![a, b], start);
        // Sorted ascending: participants[0] speaks turn 0, [1] turn 1, [0] 2...
        let p0 = chat.participants[0];
        let p1 = chat.participants[1];
        assert_eq!(chat.current_bubble(start).unwrap().0, p0);
        assert_eq!(
            chat.current_bubble(start + Duration::from_millis(3_000))
                .unwrap()
                .0,
            p1
        );
        assert_eq!(
            chat.current_bubble(start + Duration::from_millis(6_000))
                .unwrap()
                .0,
            p0
        );
    }

    #[test]
    fn round_robin_cycles_all_participants() {
        let start = base_time();
        let ids: Vec<AgentId> = (0..4).map(|i| aid(&format!("/g{i}"))).collect();
        let chat = ActiveChitchat::new(vk(0), ids.clone(), start);
        // Four turns, four participants → every participant speaks exactly once.
        let mut speakers = std::collections::HashSet::new();
        for turn in 0..4u64 {
            let t = start + Duration::from_millis(turn * 3_000);
            speakers.insert(chat.current_bubble(t).unwrap().0);
        }
        assert_eq!(speakers.len(), 4, "all four should get a turn");
        for id in &ids {
            assert!(speakers.contains(id));
        }
    }

    #[test]
    fn round_robin_three_participants_wraps() {
        let start = base_time();
        let chat = ActiveChitchat::new(vk(0), vec![aid("/x"), aid("/y"), aid("/z")], start);
        let p = chat.participants.clone();
        // turns 0,1,2,3 → p0,p1,p2,p0
        let speaker = |turn: u64| {
            chat.current_bubble(start + Duration::from_millis(turn * 3_000))
                .unwrap()
                .0
        };
        assert_eq!(speaker(0), p[0]);
        assert_eq!(speaker(1), p[1]);
        assert_eq!(speaker(2), p[2]);
        assert_eq!(speaker(3), p[0]);
    }

    #[test]
    fn empty_participants_yields_no_bubble() {
        // The participants.is_empty() short-circuit in current_bubble: a venue
        // with no attendees never speaks even at turn 0.
        let start = base_time();
        let chat = ActiveChitchat::new(vk(0), vec![], start);
        assert!(chat.current_bubble(start).is_none());
    }

    #[test]
    fn no_bubble_after_four_turns() {
        let start = base_time();
        let chat = ActiveChitchat::new(vk(0), vec![aid("/a"), aid("/b")], start);
        assert!(chat
            .current_bubble(start + Duration::from_millis(12_000))
            .is_none());
    }

    #[test]
    fn meeting_slots_in_same_room_form_one_conversation() {
        let now = base_time();
        let mut state = HashMap::new();
        // Two different meeting-room waypoints (wp 4 and 5) in room 0.
        let visitors: Vec<Visitor> = vec![vis(4, "/a", Some(0)), vis(5, "/b", Some(0))];
        let bubbles = update_and_collect(&mut state, 0, &visitors, now);
        assert_eq!(state.len(), 1, "one room conversation, not two");
        assert!(state.contains_key(&VenueKey::Room {
            floor_idx: 0,
            room_id: 0
        }));
        assert_eq!(bubbles.len(), 1);
    }

    #[test]
    fn two_meeting_rooms_host_separate_conversations() {
        // A dual-meeting-room floor: room 0 and room 1 each get a pair. They
        // must NOT merge — `room_id` keys distinct venues.
        let now = base_time();
        let mut state = HashMap::new();
        let visitors: Vec<Visitor> = vec![
            vis(4, "/a", Some(0)),
            vis(5, "/b", Some(0)),
            vis(8, "/c", Some(1)),
            vis(9, "/d", Some(1)),
        ];
        let bubbles = update_and_collect(&mut state, 0, &visitors, now);
        assert_eq!(state.len(), 2, "two rooms → two conversations");
        assert!(state.contains_key(&VenueKey::Room {
            floor_idx: 0,
            room_id: 0
        }));
        assert!(state.contains_key(&VenueKey::Room {
            floor_idx: 0,
            room_id: 1
        }));
        assert_eq!(bubbles.len(), 2);
    }

    #[test]
    fn distinct_waypoints_do_not_merge() {
        let now = base_time();
        let mut state = HashMap::new();
        // Two agents at wp 0 and one agent each at wp 1 — only wp 0 (with 2)
        // chats; wp 1's lone agent does not.
        let visitors: Vec<Visitor> =
            vec![vis(0, "/a", None), vis(0, "/b", None), vis(1, "/c", None)];
        let bubbles = update_and_collect(&mut state, 0, &visitors, now);
        assert_eq!(state.len(), 1, "only the 2-agent waypoint chats");
        assert!(state.contains_key(&VenueKey::Waypoint {
            floor_idx: 0,
            wp_idx: 0
        }));
        assert_eq!(bubbles.len(), 1);
    }

    #[test]
    fn single_visitor_starts_no_conversation() {
        let now = base_time();
        let mut state = HashMap::new();
        let visitors: Vec<Visitor> = vec![vis(0, "/a", None)];
        let bubbles = update_and_collect(&mut state, 0, &visitors, now);
        assert!(state.is_empty());
        assert!(bubbles.is_empty());
    }

    #[test]
    fn participant_join_extends_rotation() {
        let now = base_time();
        let mut state = HashMap::new();
        // Start with two agents in room 0.
        let v2: Vec<Visitor> = vec![vis(4, "/a", Some(0)), vis(5, "/b", Some(0))];
        update_and_collect(&mut state, 0, &v2, now);
        let key = VenueKey::Room {
            floor_idx: 0,
            room_id: 0,
        };
        assert_eq!(state.get(&key).unwrap().participants.len(), 2);

        // A third joins mid-conversation → rotation now includes them.
        let v3: Vec<Visitor> = vec![
            vis(4, "/a", Some(0)),
            vis(5, "/b", Some(0)),
            vis(6, "/c", Some(0)),
        ];
        update_and_collect(&mut state, 0, &v3, now + Duration::from_millis(500));
        assert_eq!(state.get(&key).unwrap().participants.len(), 3);
    }

    #[test]
    fn update_and_collect_expires_old() {
        let start = base_time();
        let mut state = HashMap::new();
        let visitors: Vec<Visitor> = vec![vis(0, "/a", None), vis(0, "/b", None)];
        update_and_collect(&mut state, 0, &visitors, start);
        assert_eq!(state.len(), 1);
        // Past expiry → reaped, then a fresh one created (both still present).
        update_and_collect(
            &mut state,
            0,
            &visitors,
            start + Duration::from_millis(7_000),
        );
        assert_eq!(state.len(), 1);
    }

    #[test]
    fn multi_slot_venues_collapse_to_first_of_their_own_kind() {
        // The 3 couch seats collapse to the first COUCH index; the island's
        // stands collapse to the first ISLAND index — each kind anchors on
        // its OWN first waypoint (the old caller-computed group index passed
        // the couch's index for every kind, which merged island standers
        // into the couch conversation). Other waypoints keep their own index.
        use crate::layout::{Facing, Point, Waypoint};
        let wp = |kind, x| Waypoint {
            pos: Point { x, y: 10 },
            kind,
            facing: Facing::South,
            room_id: None,
        };
        let wps = vec![
            wp(WaypointKind::Pantry, 0),      // 0
            wp(WaypointKind::Couch, 10),      // 1 ← couch anchor
            wp(WaypointKind::Couch, 16),      // 2
            wp(WaypointKind::Couch, 22),      // 3
            wp(WaypointKind::Island, 40),     // 4 ← island anchor
            wp(WaypointKind::Island, 50),     // 5
            wp(WaypointKind::SnackShelf, 60), // 6
        ];
        assert_eq!(venue_wp_idx(WaypointKind::Couch, 1, &wps), 1);
        assert_eq!(venue_wp_idx(WaypointKind::Couch, 3, &wps), 1);
        // Island stands anchor on the ISLAND's first index, never the couch's.
        assert_eq!(venue_wp_idx(WaypointKind::Island, 5, &wps), 4);
        assert_eq!(venue_wp_idx(WaypointKind::Island, 4, &wps), 4);
        // Non-collapsible kinds keep their own index.
        assert_eq!(venue_wp_idx(WaypointKind::Pantry, 0, &wps), 0);
        assert_eq!(venue_wp_idx(WaypointKind::SnackShelf, 6, &wps), 6);
        assert_eq!(venue_wp_idx(WaypointKind::MeetingSofa, 3, &wps), 3);
        // Degenerate: no waypoint of the kind → falls back to self.
        assert_eq!(venue_wp_idx(WaypointKind::Couch, 5, &[]), 5);
    }

    #[test]
    fn supports_chitchat_kinds() {
        assert!(supports_chitchat(WaypointKind::Pantry));
        assert!(supports_chitchat(WaypointKind::Island));
        assert!(supports_chitchat(WaypointKind::SnackShelf));
        assert!(supports_chitchat(WaypointKind::Couch));
        assert!(supports_chitchat(WaypointKind::VendingMachine));
        assert!(supports_chitchat(WaypointKind::Printer));
        assert!(supports_chitchat(WaypointKind::MeetingSofa));
        assert!(supports_chitchat(WaypointKind::MeetingStand));
        assert!(!supports_chitchat(WaypointKind::PhoneBooth));
        assert!(!supports_chitchat(WaypointKind::StandingDesk));
    }
}
