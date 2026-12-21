use super::{Action, Actor, AgentId, PageEngine, Pt, State, SystemTime, READING_TIME};

pub(super) struct Line {
    venue: Pt,
    speaker: AgentId,
    text: &'static str,
    first_shown: SystemTime,
    reply: Option<(AgentId, &'static str)>,
}

impl PageEngine {
    pub(super) fn retain_conversations_in_earshot(
        &mut self,
        actors: &mut [Actor],
        now: SystemTime,
    ) {
        if self.venue_lines.is_empty() && actors.iter().all(|a| a.speech.is_none()) {
            return;
        }
        // Source turns run on a smaller floor. Start reading time only once
        // the speaker and a listener have visibly reached the illustrated venue.
        let visits = &self.visits;
        let arrived = |a: &Actor| {
            let &(place, spot) = visits.get(&a.id)?;
            (a.at == spot
                && a.state == State::Idle
                && matches!(a.action, Action::Stand | Action::Coffee))
            .then_some(place)
        };
        let in_earshot = |actor: &Actor, cast: &[Actor]| {
            let place = arrived(actor)?;
            cast.iter()
                .any(|a| a.id != actor.id && arrived(a) == Some(place))
                .then_some(place)
        };
        let present = |id, venue| {
            actors
                .iter()
                .find(|a| a.id == id)
                .and_then(|a| in_earshot(a, actors))
                == Some(venue)
        };
        self.venue_lines.retain_mut(|line| {
            let Ok(age) = now.duration_since(line.first_shown) else {
                return false;
            };
            if !present(line.speaker, line.venue) {
                return false;
            }
            line.reply = line.reply.filter(|&(id, _)| present(id, line.venue));
            if age < READING_TIME {
                return true;
            }
            // After tabbing away, don't replay a whole missed exchange.
            if age < READING_TIME * 2 {
                if let Some((id, text)) = line.reply.take() {
                    line.speaker = id;
                    line.text = text;
                    line.first_shown = now;
                    return true;
                }
            }
            false
        });
        for i in 0..actors.len() {
            let Some(std::borrow::Cow::Borrowed(text)) = actors[i].speech.take() else {
                continue;
            };
            let Some(venue) = in_earshot(&actors[i], actors) else {
                continue;
            };
            if let Some(line) = self.venue_lines.iter_mut().find(|l| l.venue == venue) {
                // Preserve the first eligible reply, not a backlog of stale quips.
                if line.speaker != actors[i].id && line.reply.is_none() {
                    line.reply = Some((actors[i].id, text));
                }
            } else {
                self.venue_lines.push(Line {
                    venue,
                    speaker: actors[i].id,
                    text,
                    first_shown: now,
                    reply: None,
                });
            }
        }
        for line in &self.venue_lines {
            if let Some(actor) = actors.iter_mut().find(|a| a.id == line.speaker) {
                actor.speech = Some(line.text.into());
            }
        }
    }
}
