//! A name can be shared by several sessions. Assign the art to the session,
//! not the label or chair, across all illustrated floors.
use super::{AgentId, Key};
use crate::floating::illustrated_cast::{canonical, Look, GUEST_LOOKS};
use std::collections::{BTreeMap, HashMap, HashSet};

type Row<'a> = (Key, AgentId, &'a str, bool);

struct Lease {
    page: Key,
    label: Box<str>,
    live: bool,
    look: Look,
}

#[derive(Default)]
pub(super) struct Looks {
    by_id: HashMap<AgentId, Lease>,
    executive: Option<AgentId>,
}

impl Looks {
    pub(super) fn get(&self, id: AgentId) -> Option<Look> {
        self.by_id.get(&id).map(|l| l.look)
    }

    pub(super) fn observe<'a>(
        &mut self,
        rows: impl Iterator<Item = Row<'a>> + Clone,
        executive: Option<AgentId>,
    ) {
        let mut seen = 0;
        if self.executive == executive
            && rows.clone().all(|(page, id, label, live)| {
                seen += 1;
                self.by_id
                    .get(&id)
                    .is_some_and(|l| l.page == page && l.live == live && l.label.as_ref() == label)
            })
            && seen == self.by_id.len()
        {
            return;
        }
        self.executive = executive;
        let rows: BTreeMap<_, _> = rows
            .map(|(page, id, label, live)| (id, (page, label, live)))
            .collect();
        let mut owners = HashMap::new();
        for (&id, &(_, label, live)) in &rows {
            if let Some(name) = canonical(label) {
                // The executive floor chooses its own Vivian. Otherwise a live
                // session beats a background stand-in; retain an equal claimant
                // so a newly arrived namesake doesn't steal the original's face.
                let rank = (
                    Some(id) != executive,
                    !live,
                    self.get(id) != Some(Look::Named(name)),
                    id,
                );
                let slot = owners.entry(name).or_insert(rank);
                *slot = (*slot).min(rank);
            }
        }
        let mut assigned: HashMap<_, _> = owners
            .into_iter()
            .map(|(name, (_, _, _, id))| (id, Look::Named(name)))
            .collect();
        let mut used = HashSet::new();
        // Preserve the outfit across room or seat changes. Store only a small
        // assignment per current ID; additional dyes are drawn on visible cels.
        for &id in rows.keys() {
            let Some(old) = self.by_id.get(&id) else {
                continue;
            };
            let Look::Guest(n) = old.look else {
                continue;
            };
            if !assigned.contains_key(&id) && used.insert(n) {
                assigned.insert(id, old.look);
            }
        }
        self.by_id = rows
            .into_iter()
            .map(|(id, (page, label, live))| {
                let look = assigned.get(&id).copied().unwrap_or_else(|| {
                    let seed = (id.raw() % GUEST_LOOKS as u64) as usize;
                    let mut i = 0;
                    let n = loop {
                        let n =
                            i / GUEST_LOOKS * GUEST_LOOKS + (seed + i % GUEST_LOOKS) % GUEST_LOOKS;
                        if used.insert(n) {
                            break n;
                        }
                        i += 1;
                    };
                    Look::Guest(n)
                });
                (
                    id,
                    Lease {
                        page,
                        label: label.into(),
                        live,
                        look,
                    },
                )
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Floor, Room};
    use super::*;
    use std::collections::HashSet;

    fn id(n: usize) -> AgentId {
        AgentId::from_parts("codex", &n.to_string())
    }

    #[test]
    fn hash_collisions_and_duplicate_names_do_not_lend_each_other_the_same_face() {
        let page = (Floor::Trading, 0);
        let other = (Floor::Standard(0), 0);
        let a = id(0);
        let b = (1..10000)
            .map(id)
            .find(|i| i.raw() % GUEST_LOOKS as u64 == a.raw() % GUEST_LOOKS as u64)
            .unwrap();
        let alex = id(10001);
        let mut looks = Looks::default();
        let mut rows = vec![
            (page, a, "Unknown", true),
            (page, b, "Unknown", true),
            (page, alex, "Alex", true),
        ];
        looks.observe(rows.iter().copied(), None);
        let initial = [a, b, alex].map(|i| looks.get(i).unwrap());
        assert_ne!(initial[0], initial[1]);
        assert_eq!(initial[2], Look::Named("Alex"));
        rows.reverse();
        rows[0].0 = other;
        let duplicate = id(10002);
        rows.push((page, duplicate, "Alex (ops)", true));
        looks.observe(rows.iter().copied(), None);
        assert_eq!(initial, [a, b, alex].map(|i| looks.get(i).unwrap()));
        assert!(matches!(looks.get(duplicate), Some(Look::Guest(_))));
        assert_eq!(
            [a, b, alex, duplicate]
                .into_iter()
                .map(|i| looks.get(i).unwrap())
                .collect::<HashSet<_>>()
                .len(),
            4
        );
        let mut reordered = Looks::default();
        reordered.observe(rows.iter().rev().copied(), None);
        let mut ordered = Looks::default();
        ordered.observe(rows.iter().copied(), None);
        for (_, i, _, _) in rows {
            assert_eq!(ordered.get(i), reordered.get(i));
        }
        looks.observe(std::iter::empty(), None);
        assert!(looks.by_id.is_empty());
    }

    #[test]
    fn overflow_has_unique_looks_across_the_building_even_after_reordering_and_paging() {
        let n = Room::Trading.stations().len();
        assert!([Room::Trading, Room::Standard, Room::Vivian]
            .into_iter()
            .all(|r| r.stations().len() <= GUEST_LOOKS));
        let mut rows: Vec<_> = (0..2 * GUEST_LOOKS)
            .map(|i| ((Floor::Trading, i / n), id(i), "Visitor", true))
            .collect();
        let mut looks = Looks::default();
        for _ in 0..3 {
            looks.observe(rows.iter().copied(), None);
            let mut used = HashSet::<Look>::new();
            for &(_, id, _, _) in &rows {
                assert!(used.insert(looks.get(id).unwrap()));
            }
            rows.reverse();
            for (i, row) in rows.iter_mut().enumerate() {
                row.0 .1 = i / n;
            }
        }
        rows.truncate(GUEST_LOOKS);
        looks.observe(rows.iter().copied(), None);
        assert_eq!(
            rows.iter()
                .map(|r| looks.get(r.1).unwrap())
                .collect::<HashSet<_>>()
                .len(),
            GUEST_LOOKS
        );
    }
}
