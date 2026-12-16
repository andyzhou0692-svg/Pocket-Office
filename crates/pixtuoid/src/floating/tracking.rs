use pixtuoid_core::source::{
    manager::SourceDeath,
    registry::{descriptor_for, VisualLiveTransport},
};
use std::collections::HashSet;
use tokio::sync::watch;

pub(super) type CoverageFeed = watch::Receiver<Coverage>;

// This infrastructure id is private to core, not a registered CLI. The test
// below pins this consumer to the actual worker's Source::name.
const HOOK_WORKER: &str = "hook-router";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Coverage {
    observable: HashSet<String>,
    pub(super) can_confirm_idle: bool,
}

impl Coverage {
    pub(super) fn for_sources(connected: &HashSet<String>, deaths: &[SourceDeath]) -> Self {
        let dead = |worker: &str| deaths.iter().any(|d| d.source == worker);
        let mut observable = HashSet::new();
        let mut complete = true;
        for source in connected
            .iter()
            .filter_map(|name| descriptor_for(name))
            .filter(|s| !s.is_daemon())
        {
            // Same authority that proves a slot generation live in the reducer. A
            // dead secondary transcript watcher can lose events, but cannot
            // invalidate positive evidence from a still-working hook.
            let primary = match source.caps().visual_live_transport {
                VisualLiveTransport::Hook => HOOK_WORKER,
                VisualLiveTransport::Jsonl => source.name,
            };
            if !dead(primary) {
                observable.insert(source.name.to_owned());
            }
            complete &= !dead(primary) && !dead(source.name);
        }
        Self {
            can_confirm_idle: complete && !observable.is_empty(),
            observable,
        }
    }

    pub(super) fn observes(&self, source: &str) -> bool {
        self.observable.contains(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_worker_key_matches_the_actual_router() {
        use pixtuoid_core::source::{hook::HookRouter, Source};
        assert_eq!(HookRouter::new(Default::default()).name(), HOOK_WORKER);
    }

    #[test]
    fn partial_failure_keeps_other_sources_and_cannot_confirm_everyone_idle() {
        let connected = ["codex".to_owned(), "copilot".to_owned()]
            .into_iter()
            .collect();
        let covered =
            Coverage::for_sources(&connected, &[SourceDeath::new("copilot", "watch failed")]);
        assert!(!covered.can_confirm_idle);
        assert!(!covered.observes("copilot"));
        assert!(covered.observes("codex"));
        let covered = Coverage::for_sources(
            &connected,
            &[SourceDeath::new(HOOK_WORKER, "router failed")],
        );
        assert!(!covered.can_confirm_idle);
        assert!(!covered.observes("codex"));
        assert!(covered.observes("copilot"));
        let covered =
            Coverage::for_sources(&connected, &[SourceDeath::new("codex", "watch failed")]);
        assert!(!covered.can_confirm_idle);
        assert!(
            covered.observes("codex"),
            "the hook can still report real work"
        );
    }
}
