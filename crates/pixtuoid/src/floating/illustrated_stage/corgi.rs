//! A passing greeting pauses only the two illustrations, not their source state.
use super::{movement, Action, Actor, AgentId, Duration, StagePet, State, SystemTime};
use pixtuoid_core::id::splitmix64;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum CorgiPose {
    Normal,
    SitWag,
    SitSmile,
    Sniff,
    BellyRoll,
    BeingPetted,
}

impl CorgiPose {
    pub(in super::super) fn duration_ms(self) -> u64 {
        match self {
            Self::Normal | Self::SitWag | Self::SitSmile => movement::COMPANION_REST_MS,
            Self::Sniff => 4_000,
            Self::BellyRoll => 3_600,
            // A passing scratch is briefer than a player-triggered pet in the TUI.
            Self::BeingPetted => 1_200,
        }
    }
}

// One belly-up in a deck of forty stops (~13 minutes), twelve smiles,
// six sniffs and mostly wagging. A coprime stride interleaves the outcomes.
const STOP_DECK: u64 = 40;
const STRIDE: u64 = 17;
const SNIFF_END: u64 = 6;
const SMILE_END: u64 = SNIFF_END + 12;
const GREET_ODDS: u64 = 4;
const COOLDOWN: Duration = Duration::from_secs(30);
// Relative ankle and paw coordinates; a hand can reach the head without
// either sprite moving sideways or crossing into another aisle.
const CONTACT_NEAR: i32 = 29;
const CONTACT_FAR: i32 = 39;
const CONTACT_DEPTH: i32 = 6;
// A second person walking through the same narrow horizontal lane can cover
// the hand and the dog's face for the entire greeting.
const WALKER_CLEARANCE: i32 = 155;
const SHOULDER_CLEARANCE: i32 = 51;

pub(super) fn page_seed(floor: usize, chunk: usize) -> u64 {
    splitmix64((floor as u64).rotate_left(u64::BITS / 2) ^ chunk as u64)
}

struct Greeting {
    actor: AgentId,
    began: SystemTime,
}

impl Greeting {
    fn duration() -> Duration {
        Duration::from_millis(CorgiPose::BeingPetted.duration_ms())
    }

    fn held(&self, now: SystemTime) -> Duration {
        now.duration_since(self.began)
            .unwrap_or_default()
            .min(Self::duration())
    }
}

#[derive(Default)]
pub(super) struct Corgi {
    greeting: Option<Greeting>,
    delayed: Duration,
    next_greeting: Option<SystemTime>,
    neighbors: HashSet<AgentId>,
    passes: u64,
}

impl Corgi {
    fn stop_pose(leg: u64, seed: u64) -> CorgiPose {
        match ((leg % STOP_DECK) * STRIDE + seed % STOP_DECK) % STOP_DECK {
            0 => CorgiPose::BellyRoll,
            1..=SNIFF_END => CorgiPose::Sniff,
            n if n <= SMILE_END => CorgiPose::SitSmile,
            _ => CorgiPose::SitWag,
        }
    }

    pub(super) fn action(elapsed: Duration, seed: u64) -> (CorgiPose, u64) {
        let (leg, ms) = movement::companion_phase(elapsed);
        let Some(into) = ms.checked_sub(movement::COMPANION_STROLL_MS) else {
            return (CorgiPose::Normal, ms);
        };
        let pose = Self::stop_pose(leg, seed);
        if into < pose.duration_ms() {
            (pose, into)
        } else {
            (CorgiPose::SitWag, into - pose.duration_ms())
        }
    }

    pub(super) fn clock(&self, now: SystemTime) -> Duration {
        let current = self
            .greeting
            .as_ref()
            .map_or(Duration::ZERO, |g| g.held(now));
        now.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .saturating_sub(self.delayed.saturating_add(current))
    }

    pub(super) fn held_until(&self, id: AgentId, now: SystemTime) -> Option<SystemTime> {
        let g = self.greeting.as_ref().filter(|g| g.actor == id)?;
        g.began.checked_add(g.held(now))
    }

    pub(super) fn encounter(
        &mut self,
        dog: &mut StagePet,
        actors: &mut [Actor],
        now: SystemTime,
        seed: u64,
    ) {
        let close = |a: &Actor| {
            let dx = (dog.at.x - a.at.x).abs();
            (CONTACT_NEAR..=CONTACT_FAR).contains(&dx) && (dog.at.y - a.at.y).abs() <= CONTACT_DEPTH
        };
        let passing = |a: &Actor| {
            a.state == State::Idle
                && a.speech.is_none()
                && matches!(a.action, Action::Walk { .. })
                && close(a)
        };
        self.neighbors.retain(|id| {
            actors.iter().any(|a| {
                a.id == *id
                    && (dog.at.x - a.at.x).abs() <= CONTACT_FAR
                    && (dog.at.y - a.at.y).abs() <= CONTACT_DEPTH
            })
        });
        let can_meet = self.greeting.is_none()
            && !matches!(dog.corgi, CorgiPose::BellyRoll)
            && self.next_greeting.is_none_or(|next| now >= next);
        let mut winner = None;
        for a in actors.iter().filter(|a| passing(a)) {
            if self.neighbors.insert(a.id) {
                self.passes = self.passes.wrapping_add(1);
                if can_meet
                    && splitmix64(a.id.raw() ^ self.passes ^ seed).is_multiple_of(GREET_ODDS)
                    && !actors.iter().any(|other| {
                        let dx = other.at.x - dog.at.x;
                        let space = match other.action {
                            Action::Walk { left, .. } if (dx > 0) == left => WALKER_CLEARANCE,
                            _ => SHOULDER_CLEARANCE,
                        };
                        other.id != a.id
                            && dx.abs() < space
                            && (other.at.y - dog.at.y).abs() < SHOULDER_CLEARANCE
                    })
                {
                    winner = Some(winner.map_or(a.id, |id: AgentId| id.min(a.id)));
                }
            }
        }
        if let Some(actor) = winner {
            self.greeting = Some(Greeting { actor, began: now });
            self.next_greeting = now.checked_add(COOLDOWN);
        }
        if let Some(g) = &self.greeting {
            let held = g.held(now);
            if let Some(a) = actors
                .iter_mut()
                .find(|a| a.id == g.actor && passing(a) && held < Greeting::duration())
            {
                let left = dog.at.x < a.at.x;
                let ms = held.as_millis() as u64;
                a.action = Action::Pet {
                    left,
                    elapsed_ms: ms,
                };
                dog.moving = false;
                dog.left = !left;
                dog.corgi = CorgiPose::BeingPetted;
                dog.action_ms = ms;
            } else {
                self.delayed = self.delayed.saturating_add(held);
                self.greeting = None;
            }
        }
    }
}

#[cfg(test)]
mod tests;
