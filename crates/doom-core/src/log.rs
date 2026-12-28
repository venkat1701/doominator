//! The set of events a device knows. Merging two logs is a set union, so any
//! order, repetition or grouping of deliveries ends in the same log.

use crate::event::{Body, DeviceId, Event, EventId, Invalid, Payload, SpaceId};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};

/// Events held back until the events they depend on arrive. More than this
/// are dropped; the next sync brings them again.
pub const MAX_WAITING: usize = 10_000;

/// What a device has from each author: how many events, and a digest of them.
pub type Summary = BTreeMap<DeviceId, (u64, [u8; 32])>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inserted {
    /// These events are now in the log, in an order that respects causality.
    Added(Vec<EventId>),
    AlreadyKnown,
    /// Held back until its missing dependencies arrive.
    Waiting,
}

#[derive(Clone, Debug)]
pub struct Log {
    space: SpaceId,
    events: BTreeMap<EventId, Entry>,
    by_author: BTreeMap<DeviceId, BTreeSet<(u64, EventId)>>,
    heads: BTreeSet<EventId>,
    waiting: BTreeMap<EventId, Event>,
    /// For each missing event, the waiting events to retry when it arrives.
    blocked_on: BTreeMap<EventId, BTreeSet<EventId>>,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub event: Event,
    /// One more than the highest rank among everything it had seen.
    pub rank: u64,
}

impl Log {
    pub fn new(space: SpaceId) -> Self {
        Self {
            space,
            events: BTreeMap::new(),
            by_author: BTreeMap::new(),
            heads: BTreeSet::new(),
            waiting: BTreeMap::new(),
            blocked_on: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn get(&self, id: &EventId) -> Option<&Entry> {
        self.events.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &EventId> {
        self.events.keys()
    }

    /// Sign the next event for this device. It is not in the log until it is
    /// inserted, so it can be saved to disk first.
    pub fn next(&self, key: &SigningKey, payload: Payload) -> Result<Event, Invalid> {
        let author = DeviceId(key.verifying_key().to_bytes());
        let last = self.by_author.get(&author).and_then(BTreeSet::last);
        let body = Body {
            space: self.space,
            author,
            prev: last.map(|&(_, id)| id),
            seq: last.map_or(1, |&(seq, _)| seq + 1),
            parents: self.heads.clone(),
            payload,
        };
        Event::sign(key, body)
    }

    pub fn insert(&mut self, event: Event) -> Result<Inserted, Invalid> {
        if event.body().space != self.space {
            return Err(Invalid::WrongSpace);
        }
        let id = event.id();
        if self.events.contains_key(&id) {
            return Ok(Inserted::AlreadyKnown);
        }
        if let Some(missing) = self.first_missing(&event) {
            if self.waiting.len() < MAX_WAITING {
                self.blocked_on.entry(missing).or_default().insert(id);
                self.waiting.insert(id, event);
            }
            return Ok(Inserted::Waiting);
        }
        self.add(event)?;
        let mut added = vec![id];
        let mut next = 0;
        while let Some(done) = added.get(next).copied() {
            next += 1;
            for id in self.blocked_on.remove(&done).unwrap_or_default() {
                let Some(event) = self.waiting.get(&id) else {
                    continue;
                };
                if let Some(missing) = self.first_missing(event) {
                    self.blocked_on.entry(missing).or_default().insert(id);
                    continue;
                }
                let event = self.waiting.remove(&id).expect("looked up above");
                // A broken event is dropped without failing the one that arrived.
                if self.add(event).is_ok() {
                    added.push(id);
                }
            }
        }
        Ok(Inserted::Added(added))
    }

    fn first_missing(&self, event: &Event) -> Option<EventId> {
        let body = event.body();
        body.prev
            .iter()
            .chain(&body.parents)
            .find(|id| !self.events.contains_key(id))
            .copied()
    }

    /// Add an event whose dependencies are all present.
    fn add(&mut self, event: Event) -> Result<(), Invalid> {
        let body = event.body();
        let expected_seq = match body.prev {
            None => 1,
            Some(prev) => {
                let prev = self.events[&prev].event.body();
                if prev.author != body.author {
                    return Err(Invalid::BrokenChain);
                }
                prev.seq + 1
            }
        };
        if body.seq != expected_seq {
            return Err(Invalid::BrokenChain);
        }
        let seen = || body.prev.iter().chain(&body.parents);
        let rank = 1 + seen().map(|id| self.events[id].rank).max().unwrap_or(0);
        for id in seen() {
            self.heads.remove(id);
        }
        self.heads.insert(event.id());
        self.by_author
            .entry(body.author)
            .or_default()
            .insert((body.seq, event.id()));
        self.events.insert(event.id(), Entry { event, rank });
        Ok(())
    }

    pub fn summary(&self) -> Summary {
        self.by_author
            .iter()
            .map(|(&author, events)| (author, (events.len() as u64, digest(events.iter()))))
            .collect()
    }

    /// Every event the other side may lack, dependencies first.
    ///
    /// Two logs agree after one exchange in each direction, or two if an
    /// author's history has forked.
    pub fn missing_from(&self, theirs: &Summary) -> Vec<Event> {
        let mut missing = vec![];
        for (author, events) in &self.by_author {
            let shared = match theirs.get(author) {
                None => 0,
                // They are ahead. If they also lack something of ours, that
                // shows once their events have arrived here.
                Some(&(count, _)) if count > events.len() as u64 => continue,
                Some(&(count, theirs)) => {
                    let count = count as usize;
                    let same_start = digest(events.iter().take(count)) == theirs;
                    if same_start { count } else { 0 }
                }
            };
            missing.extend(events.iter().skip(shared).map(|(_, id)| &self.events[id]));
        }
        missing.sort_by_key(|entry| (entry.rank, entry.event.id()));
        missing
            .into_iter()
            .map(|entry| entry.event.clone())
            .collect()
    }

    /// Authors who signed two different events for the same place in their
    /// sequence, for example after restoring a laptop from a backup.
    pub fn forked_authors(&self) -> BTreeSet<DeviceId> {
        self.by_author
            .iter()
            .filter(|(_, events)| {
                events
                    .last()
                    .is_some_and(|&(seq, _)| seq != events.len() as u64)
            })
            .map(|(&author, _)| author)
            .collect()
    }
}

fn digest<'a>(events: impl Iterator<Item = &'a (u64, EventId)>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    events.for_each(|(_, id)| {
        hasher.update(&id.0);
    });
    *hasher.finalize().as_bytes()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    pub(crate) const SPACE: SpaceId = SpaceId([1; 32]);

    pub(crate) fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n + 1; 32])
    }

    pub(crate) fn device(n: u8) -> DeviceId {
        DeviceId(key(n).verifying_key().to_bytes())
    }

    pub(crate) fn say(log: &mut Log, who: u8, text: &str) -> Event {
        add(log, who, Payload::Activity { text: text.into() })
    }

    pub(crate) fn add(log: &mut Log, who: u8, payload: Payload) -> Event {
        let event = log.next(&key(who), payload).unwrap();
        assert_eq!(
            log.insert(event.clone()),
            Ok(Inserted::Added(vec![event.id()]))
        );
        event
    }

    fn ids(log: &Log) -> Vec<EventId> {
        log.ids().copied().collect()
    }

    pub(crate) fn sync(from: &Log, to: &mut Log) {
        for event in from.missing_from(&to.summary()) {
            to.insert(event).unwrap();
        }
    }

    #[test]
    fn an_event_waits_for_what_it_depends_on() {
        let mut a = Log::new(SPACE);
        let (first, second) = (say(&mut a, 0, "1"), say(&mut a, 0, "2"));
        let mut b = Log::new(SPACE);
        assert_eq!(b.insert(second.clone()), Ok(Inserted::Waiting));
        assert_eq!(b.len(), 0);
        assert_eq!(
            b.insert(first.clone()),
            Ok(Inserted::Added(vec![first.id(), second.id()]))
        );
        assert_eq!(b.insert(first), Ok(Inserted::AlreadyKnown));
    }

    #[test]
    fn events_from_another_space_are_refused() {
        let event = say(&mut Log::new(SpaceId([2; 32])), 0, "x");
        assert_eq!(Log::new(SPACE).insert(event), Err(Invalid::WrongSpace));
    }

    #[test]
    fn a_false_place_in_the_sequence_is_refused() {
        let mut log = Log::new(SPACE);
        say(&mut log, 0, "1");
        let mut body = log
            .next(&key(0), Payload::Activity { text: "2".into() })
            .unwrap()
            .body()
            .clone();
        body.seq = 5;
        assert_eq!(
            log.insert(Event::sign(&key(0), body).unwrap()),
            Err(Invalid::BrokenChain)
        );
    }

    #[test]
    fn rank_rises_along_every_chain_of_cause_and_effect() {
        let mut a = Log::new(SPACE);
        let first = say(&mut a, 0, "1");
        let mut b = Log::new(SPACE);
        sync(&a, &mut b);
        let second = say(&mut b, 1, "2");
        assert!(b.get(&second.id()).unwrap().rank > b.get(&first.id()).unwrap().rank);
    }

    #[test]
    fn a_forked_author_is_reported_and_both_sides_still_converge() {
        let mut a = Log::new(SPACE);
        say(&mut a, 0, "shared");
        let mut restored = a.clone();
        say(&mut a, 0, "before the restore");
        say(&mut restored, 0, "after the restore");
        sync(&a, &mut restored);
        sync(&restored, &mut a);
        assert_eq!(ids(&a), ids(&restored));
        assert_eq!(a.len(), 3);
        assert_eq!(a.forked_authors(), BTreeSet::from([device(0)]));
    }

    #[test]
    fn an_uneven_fork_converges_in_two_exchanges() {
        let mut a = Log::new(SPACE);
        say(&mut a, 0, "shared");
        let mut b = a.clone();
        say(&mut a, 0, "left");
        say(&mut b, 0, "right 1");
        say(&mut b, 0, "right 2");
        for _ in 0..2 {
            sync(&a, &mut b);
            sync(&b, &mut a);
        }
        assert_eq!(a.len(), 4);
        assert_eq!(ids(&a), ids(&b));
    }

    #[test]
    fn a_sync_sends_only_what_is_missing() {
        let mut a = Log::new(SPACE);
        say(&mut a, 0, "1");
        let mut b = Log::new(SPACE);
        sync(&a, &mut b);
        let new = say(&mut a, 0, "2");
        assert_eq!(a.missing_from(&b.summary()), vec![new]);
        assert_eq!(b.missing_from(&a.summary()), vec![]);
    }

    proptest! {
        #[test]
        fn any_delivery_order_gives_the_same_log(
            script in prop::collection::vec((0u8..3, 0u8..3, any::<bool>()), 1..40),
            order in prop::collection::vec(any::<prop::sample::Index>(), 0..120),
        ) {
            let mut logs = vec![Log::new(SPACE); 3];
            let mut all = vec![];
            for (who, peer, talk) in script {
                if talk {
                    all.push(say(&mut logs[who as usize], who, "x"));
                } else {
                    let from = logs[peer as usize].clone();
                    sync(&from, &mut logs[who as usize]);
                }
            }
            // Random picks repeat and reorder; the final pass fills the gaps.
            let mut shuffled = Log::new(SPACE);
            if !all.is_empty() {
                for pick in order {
                    shuffled.insert(pick.get(&all).clone()).unwrap();
                }
            }
            for event in all.iter().rev() {
                shuffled.insert(event.clone()).unwrap();
            }
            let mut synced = Log::new(SPACE);
            for log in &logs {
                sync(log, &mut synced);
            }
            prop_assert_eq!(shuffled.len(), all.len());
            prop_assert_eq!(ids(&shuffled), ids(&synced));
            prop_assert_eq!(shuffled.summary(), synced.summary());
        }
    }
}
