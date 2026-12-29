//! What the events mean: agreed memory, open proposals and provisional claims.
//! A pure function of the log, so equal logs always give equal answers.

use crate::area::Area;
use crate::event::{DeviceId, EventId, Payload};
use crate::log::Log;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub author: DeviceId,
    /// Empty when it takes the versions it replaces out of memory.
    pub text: String,
    pub replaces: BTreeSet<EventId>,
    pub agreed: BTreeSet<DeviceId>,
    /// People whose agreement is still missing.
    pub awaiting: BTreeSet<DeviceId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub owner: DeviceId,
    pub area: Area,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Agreed versions that no other agreed version replaces.
    pub memory: BTreeMap<EventId, Version>,
    /// Versions still waiting for someone, unless already replaced or declined.
    pub proposals: BTreeMap<EventId, Version>,
    /// Agreed versions that compete: each replaces the same earlier version
    /// without having replaced the other. All stay until people settle it.
    pub conflicts: Vec<BTreeSet<EventId>>,
    /// Provisional claims that win their area.
    pub claims: BTreeMap<EventId, Claim>,
    /// Losing claims, with the winner each one gave way to.
    pub outranked: BTreeMap<EventId, EventId>,
}

impl State {
    pub fn of(log: &Log) -> Self {
        let mut state = State::default();
        state.read_memory(log);
        state.read_claims(log);
        state
    }

    fn read_memory(&mut self, log: &Log) {
        let mut versions = BTreeMap::new();
        let mut agreed_by: BTreeMap<EventId, BTreeSet<DeviceId>> = BTreeMap::new();
        let mut declined = BTreeSet::new();
        for (id, author, payload) in facts(log) {
            match payload {
                Payload::Decline { version } => {
                    declined.insert((*version, author));
                }
                Payload::Memory {
                    replaces,
                    needs,
                    text,
                } => {
                    agreed_by.entry(id).or_default().insert(author);
                    versions.insert(id, (author, replaces, needs, text));
                }
                Payload::Approve { version } => {
                    agreed_by.entry(*version).or_default().insert(author);
                }
                _ => {}
            }
        }
        // Everything a version builds on, directly or not.
        let history = |id: &EventId| {
            let mut found = BTreeSet::new();
            let mut todo = vec![*id];
            while let Some(id) = todo.pop() {
                for older in versions.get(&id).into_iter().flat_map(|v| v.1) {
                    if versions.contains_key(older) && found.insert(*older) {
                        todo.push(*older);
                    }
                }
            }
            found
        };
        let others = |id: &EventId| {
            let (author, _, needs, _) = &versions[id];
            needs.iter().copied().filter(move |who| who != author)
        };
        let settled = |id: &EventId| {
            others(id).next().is_none() || others(id).any(|who| agreed_by[id].contains(&who))
        };
        let replaced: BTreeSet<EventId> = versions
            .keys()
            .filter(|id| settled(id))
            .flat_map(&history)
            .collect();
        for (&id, &(author, replaces, _, text)) in
            versions.iter().filter(|(id, _)| !replaced.contains(id))
        {
            let settled = settled(&id);
            let no = |who: &DeviceId| declined.contains(&(id, *who));
            let awaiting: BTreeSet<DeviceId> = if settled {
                BTreeSet::new()
            } else {
                others(&id).filter(|who| !no(who)).collect()
            };
            if !settled && (no(&author) || awaiting.is_empty()) {
                continue;
            }
            let version = Version {
                author,
                text: text.clone(),
                replaces: replaces.clone(),
                agreed: agreed_by[&id].clone(),
                awaiting,
            };
            let place = if settled {
                &mut self.memory
            } else {
                &mut self.proposals
            };
            place.insert(id, version);
        }
        // Current versions compete when they grew from a common ancestor.
        let mut groups: Vec<(BTreeSet<EventId>, BTreeSet<EventId>)> = vec![];
        for &id in self.memory.keys() {
            let mut group = (BTreeSet::from([id]), history(&id));
            groups.retain(|(members, ancestors)| {
                let separate = ancestors.is_disjoint(&group.1);
                if !separate {
                    group.0.extend(members);
                    group.1.extend(ancestors);
                }
                separate
            });
            groups.push(group);
        }
        self.conflicts = groups
            .into_iter()
            .map(|(members, _)| members)
            .filter(|m| m.len() > 1)
            .collect();
        self.conflicts.sort();
    }

    fn read_claims(&mut self, log: &Log) {
        let released: BTreeSet<(EventId, DeviceId)> = facts(log)
            .filter_map(|(_, author, payload)| match payload {
                Payload::Release { claim } => Some((*claim, author)),
                _ => None,
            })
            .collect();
        let mut open: Vec<(u64, EventId, Claim)> = facts(log)
            .filter_map(|(id, owner, payload)| match payload {
                Payload::Claim { area } if !released.contains(&(id, owner)) => Some((
                    log.get(&id)?.rank,
                    id,
                    Claim {
                        owner,
                        area: area.clone(),
                    },
                )),
                _ => None,
            })
            .collect();
        // Rank puts a claim after every claim its author had seen. The id
        // settles the rest the same way everywhere, without comparing clocks.
        open.sort_by_key(|&(rank, id, _)| (rank, id));
        for (_, id, claim) in open {
            let winner = self
                .claims
                .iter()
                .find(|(_, held)| held.owner != claim.owner && held.area.overlaps(&claim.area))
                .map(|(&winner, _)| winner);
            match winner {
                Some(winner) => {
                    self.outranked.insert(id, winner);
                }
                None => {
                    self.claims.insert(id, claim);
                }
            }
        }
    }
}

fn facts(log: &Log) -> impl Iterator<Item = (EventId, DeviceId, &Payload)> {
    log.ids().filter_map(|id| {
        let body = log.get(id)?.event.body();
        Some((*id, body.author, &body.payload))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::tests::{SPACE, add, device, sync};

    fn memory(replaces: &[EventId], needs: &[u8], text: &str) -> Payload {
        Payload::Memory {
            replaces: replaces.iter().copied().collect(),
            needs: needs.iter().map(|&n| device(n)).collect(),
            text: text.into(),
        }
    }

    fn claim(area: &str) -> Payload {
        Payload::Claim {
            area: Area::new(area),
        }
    }

    fn two_synced(log: &Log) -> (Log, Log) {
        (log.clone(), log.clone())
    }

    fn merge(a: &mut Log, b: &mut Log) -> State {
        sync(a, b);
        sync(b, a);
        let state = State::of(a);
        assert_eq!(state, State::of(b), "equal logs must mean the same");
        state
    }

    #[test]
    fn memory_takes_effect_only_when_everyone_needed_agrees() {
        let mut log = Log::new(SPACE);
        let v = add(&mut log, 0, memory(&[], &[0, 1], "use tabs")).id();
        assert!(State::of(&log).memory.is_empty());
        assert_eq!(
            State::of(&log).proposals[&v].awaiting,
            BTreeSet::from([device(1)])
        );
        add(&mut log, 2, Payload::Approve { version: v });
        assert!(
            State::of(&log).memory.is_empty(),
            "someone else's approval does not count"
        );
        add(&mut log, 1, Payload::Approve { version: v });
        assert_eq!(State::of(&log).memory[&v].text, "use tabs");
        assert!(State::of(&log).proposals.is_empty());
    }

    #[test]
    fn the_last_agreed_version_stays_while_a_change_is_proposed() {
        let mut log = Log::new(SPACE);
        let old = add(&mut log, 0, memory(&[], &[0], "old")).id();
        let new = add(&mut log, 0, memory(&[old], &[0, 1], "new")).id();
        assert!(State::of(&log).memory.contains_key(&old));
        add(&mut log, 1, Payload::Approve { version: new });
        assert_eq!(
            State::of(&log).memory.keys().collect::<Vec<_>>(),
            vec![&new]
        );
    }

    #[test]
    fn competing_versions_are_both_kept_until_someone_settles_them() {
        let mut log = Log::new(SPACE);
        let base = add(&mut log, 0, memory(&[], &[0], "base")).id();
        let (mut a, mut b) = two_synced(&log);
        let left = add(&mut a, 0, memory(&[base], &[0], "left")).id();
        let right = add(&mut b, 1, memory(&[base], &[1], "right")).id();
        let state = merge(&mut a, &mut b);
        assert_eq!(state.conflicts, vec![BTreeSet::from([left, right])]);
        assert_eq!(state.memory.len(), 2);
        let settled = add(&mut a, 0, memory(&[left, right], &[0], "both")).id();
        let state = State::of(&a);
        assert!(state.conflicts.is_empty());
        assert_eq!(state.memory.keys().collect::<Vec<_>>(), vec![&settled]);
    }

    #[test]
    fn one_yes_from_someone_asked_is_enough() {
        let mut log = Log::new(SPACE);
        let id = add(&mut log, 0, memory(&[], &[1, 2], "use cents")).id();
        assert_eq!(State::of(&log).proposals[&id].awaiting.len(), 2);
        add(&mut log, 0, Payload::Approve { version: id });
        add(&mut log, 3, Payload::Approve { version: id });
        assert!(
            State::of(&log).memory.is_empty(),
            "neither the author nor someone who was not asked can settle it"
        );
        add(&mut log, 2, Payload::Approve { version: id });
        let state = State::of(&log);
        assert!(state.memory[&id].awaiting.is_empty() && state.proposals.is_empty());
    }

    #[test]
    fn a_no_leaves_it_to_the_others_who_were_asked() {
        let mut log = Log::new(SPACE);
        let id = add(&mut log, 0, memory(&[], &[1, 2], "use cents")).id();
        add(&mut log, 3, Payload::Decline { version: id });
        add(&mut log, 1, Payload::Decline { version: id });
        let left = State::of(&log).proposals[&id].awaiting.clone();
        assert_eq!(left, BTreeSet::from([device(2)]));
        let mut both = log.clone();
        add(&mut log, 2, Payload::Decline { version: id });
        assert_eq!(State::of(&log), State::default(), "nobody is left to agree");
        add(&mut both, 2, Payload::Approve { version: id });
        assert!(State::of(&both).memory.contains_key(&id));
        // The author can take it back only before that.
        add(&mut both, 0, Payload::Decline { version: id });
        assert!(State::of(&both).memory.contains_key(&id));
        let id = add(&mut both, 0, memory(&[], &[1], "use euros")).id();
        add(&mut both, 0, Payload::Decline { version: id });
        assert!(State::of(&both).proposals.is_empty());
    }

    #[test]
    fn separate_items_do_not_conflict() {
        let mut log = Log::new(SPACE);
        add(&mut log, 0, memory(&[], &[0], "one"));
        add(&mut log, 0, memory(&[], &[0], "two"));
        assert_eq!(State::of(&log).memory.len(), 2);
        assert!(State::of(&log).conflicts.is_empty());
    }

    #[test]
    fn a_claim_made_after_seeing_another_loses_to_it() {
        let mut a = Log::new(SPACE);
        let first = add(&mut a, 0, claim("src/auth.rs")).id();
        let mut b = a.clone();
        let second = add(&mut b, 1, claim("src/auth.rs#login")).id();
        let state = merge(&mut a, &mut b);
        assert_eq!(state.claims.keys().collect::<Vec<_>>(), vec![&first]);
        assert_eq!(state.outranked, BTreeMap::from([(second, first)]));
    }

    #[test]
    fn everyone_picks_the_same_winner_for_claims_made_apart() {
        let (mut a, mut b) = two_synced(&Log::new(SPACE));
        add(&mut a, 0, claim("x"));
        add(&mut b, 1, claim("x"));
        assert_eq!(merge(&mut a, &mut b).claims.len(), 1);
    }

    #[test]
    fn releasing_a_claim_lets_the_next_one_win() {
        let mut log = Log::new(SPACE);
        let first = add(&mut log, 0, claim("x")).id();
        let second = add(&mut log, 1, claim("x")).id();
        add(&mut log, 1, Payload::Release { claim: first });
        assert!(
            State::of(&log).claims.contains_key(&first),
            "only its owner can release it"
        );
        add(&mut log, 0, Payload::Release { claim: first });
        assert_eq!(
            State::of(&log).claims.keys().collect::<Vec<_>>(),
            vec![&second]
        );
    }

    #[test]
    fn one_person_may_claim_overlapping_areas() {
        let mut log = Log::new(SPACE);
        add(&mut log, 0, claim("src"));
        add(&mut log, 0, claim("src/a.rs"));
        assert_eq!(State::of(&log).claims.len(), 2);
    }
}
