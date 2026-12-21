//! Fictional cast traits only. No session names, prompts or task text enter a line.
use super::super::{Action, Actor, Look};
use pixtuoid_core::id::splitmix64;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Topic {
    Pizza,
    Dog,
    Review,
    Coffee,
    Pitch,
    Seed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Voice {
    Closer,
    Quant,
    Host,
    Insider,
    Stylist,
    Dry,
}

impl Voice {
    pub(super) fn of(actor: &Actor) -> Self {
        match actor.look {
            Look::Named("Jess") => Self::Closer,
            Look::Named("Tom") => Self::Quant,
            Look::Named("Amy" | "Maya") => Self::Host,
            Look::Named("Tristan") => Self::Insider,
            Look::Named("Alison") => Self::Stylist,
            Look::Named("Alex") => Self::Dry,
            _ => {
                // Additional cast members have stable inclinations but no named person's backstory.
                const OTHER: [Voice; 4] = [Voice::Quant, Voice::Host, Voice::Stylist, Voice::Dry];
                OTHER[splitmix64(actor.id.raw()) as usize % OTHER.len()]
            }
        }
    }

    pub(super) fn habit(self, actor: &Actor, now: SystemTime, lunch: bool) -> Action {
        // Different attention spans and phases keep a whole row from lifting cups together.
        let (span, coffee, nap) = match self {
            Self::Closer => (17, 15, 0),
            Self::Quant => (14, 36, 3),
            Self::Host => (9, 27, 2),
            Self::Insider => (16, 24, 16),
            Self::Stylist => (12, 38, 4),
            Self::Dry => (11, 46, 9),
        };
        let seconds = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let period = seconds.saturating_add(actor.id.raw() % span) / span;
        let draw = splitmix64(actor.id.raw() ^ period) % 100;
        if !lunch && draw < nap && actor.action == Action::Sleep {
            Action::Sleep
        } else if draw < coffee + nap {
            Action::Coffee
        } else {
            Action::Sit
        }
    }

    pub(super) fn topic(self, seed: u64, dog: bool, last: Option<Topic>) -> Topic {
        use Topic::*;
        let preferences = match self {
            Self::Closer => [Review, Review, Pitch, Coffee],
            Self::Quant => [Review, Coffee, Review, Pitch],
            Self::Host => [Coffee, Pitch, Coffee, Review],
            Self::Insider => [Pitch, Coffee, Pitch, Review],
            Self::Stylist => [Pitch, Pitch, Review, Coffee],
            Self::Dry => [Coffee, Review, Coffee, Pitch],
        };
        if dog
            && last != Some(Dog)
            && (matches!(self, Self::Host | Self::Dry) || seed.is_multiple_of(3))
        {
            return Dog;
        }
        let index = seed as usize % preferences.len();
        preferences
            .into_iter()
            .cycle()
            .skip(index)
            .find(|&t| Some(t) != last)
            .unwrap_or(Coffee)
    }
}

// Both turns share a concrete referent. The listener supplies the answer in
// their own voice, rather than inheriting a canned reply from the speaker.
pub(super) fn compose(topic: Topic, speaker: Voice, listener: Voice, seed: u64) -> [String; 2] {
    use Voice::*;
    let pick = |choices: &[&'static str]| choices[seed as usize % choices.len()];
    let (question, answer) = match topic {
        Topic::Pizza => {
            let slice = pick(&[
                "corner",
                "crispiest",
                "biggest",
                "last full",
                "extra-cheesy",
                "thin-crust",
            ]);
            let opener = match speaker {
                Closer => format!("Who called dibs on the {slice} slice?"),
                Quant => format!("If we split the {slice} slice, everyone gets one."),
                Host => format!("Should I save you the {slice} slice?"),
                Insider => format!("Dad would call the {slice} slice a perk."),
                Stylist => format!("The {slice} slice belongs on the menu photo."),
                Dry => format!("The {slice} slice has a waiting list."),
            };
            let reply = match listener {
                Closer => "Cut it in two. Deal done.",
                Quant => "Half a slice each. That balances the box.",
                Host => "Let's split it with the late crew.",
                Insider => "I can get us a second box. I know a guy.",
                Stylist => "Leave the basil on. It's doing a lot.",
                Dry => "My bonus finally has a crust.",
            };
            (opener, reply)
        }
        Topic::Dog => {
            let title = pick(&[
                "head of morale",
                "chief snack officer",
                "new associate",
                "floor supervisor",
            ]);
            let opener = match speaker {
                Closer => format!("Who approved the {title}'s bonus?"),
                Quant => format!("Is the {title} paid in treats?"),
                Host => format!("Have you met our {title}? Four paws."),
                Insider => format!("The {title} got in on charm alone."),
                Stylist => format!("That tail! Our {title} needs a headshot."),
                Dry => format!("Our {title} just sat on the job."),
            };
            (
                opener,
                match listener {
                    Closer => "Strong retention. Zero meetings.",
                    Quant => "Four paws, one collar. Checks out.",
                    Host => "A very good dog. I'll get the water bowl.",
                    Insider => "Dad's Labrador went to the same school.",
                    Stylist => "That coat will photograph beautifully.",
                    Dry => "Still the best listener here.",
                },
            )
        }
        Topic::Review => {
            let item = pick(&[
                "growth rate",
                "margin lift",
                "valuation",
                "exit multiple",
                "sales forecast",
            ]);
            let ask = match speaker {
                Closer => format!("What breaks first if we cut the {item}?"),
                Quant => format!("Can we defend that {item} without rounding?"),
                Host => format!("Can we explain the {item} in plain English?"),
                Insider => format!("Dad has opinions on that {item}. Want them?"),
                Stylist => format!("Is the {item} really the headline?"),
                Dry => format!("That {item} looks brave before coffee."),
            };
            (
                ask,
                match listener {
                    Closer => "Start with the downside. Then we talk.",
                    Quant => "I ran the numbers with half the budget.",
                    Host => "Let's walk the team through it together.",
                    Insider => "My dad would round up. I wouldn't.",
                    Stylist => "One clean chart would settle this.",
                    Dry => "The footnote is doing all the work.",
                },
            )
        }
        Topic::Coffee => {
            let place = pick(&[
                "the lobby",
                "the good cart",
                "the corner cafe",
                "the place by the river",
            ]);
            let order = match speaker {
                Closer => "Five minutes. Coffee at",
                Quant => "Better coffee per dollar at",
                Host => "Anyone want something from",
                Insider => "Can we put it on Dad's tab at",
                Stylist => "Have you seen the cups at",
                Dry => "Does the espresso still fight back at",
            };
            (
                format!("{order} {place}?"),
                match listener {
                    Closer => "Double espresso. No committee.",
                    Quant => "One flat white. I'll split the bill.",
                    Host => "Grab the cups. I'll get the lids.",
                    Insider => "Ask for the off-menu blend.",
                    Stylist => "Oat latte. Save me the sleeve.",
                    Dry => "Black. Like the ink on my revisions.",
                },
            )
        }
        Topic::Pitch => {
            let prop = pick(&[
                "first slide",
                "title page",
                "opening chart",
                "last slide",
                "appendix",
            ]);
            let ask = match speaker {
                Closer => format!("Does the {prop} change the decision?"),
                Quant => format!("Does the {prop} match the model?"),
                Host => format!("Who's taking the {prop} in the meeting?"),
                Insider => format!("Dad says the {prop} needs more blue."),
                Stylist => format!("Can we lose the gradient on the {prop}?"),
                Dry => format!("The {prop} has survived nine 'finals'."),
            };
            (
                ask,
                match listener {
                    Closer => "Keep the point. Cut the decoration.",
                    Quant => "I want the source under that number.",
                    Host => "I'll take a pass before we present.",
                    Insider => "I'll ask Dad. On second thought, no.",
                    Stylist => "Bigger type. Half the words.",
                    Dry => "Save it as final. Again.",
                },
            )
        }
        Topic::Seed => unreachable!("authored exchanges stay paired"),
    };
    [question, answer.to_owned()]
}
