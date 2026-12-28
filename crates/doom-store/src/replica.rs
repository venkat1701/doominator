//! One device's copy of the shared state, saved to disk before it is shown to
//! anyone.

use crate::{Disk, Store, StoreError};
use doom_core::event::{Event, EventId, Invalid, Payload, SpaceId};
use doom_core::log::{Inserted, Log};
use ed25519_dalek::SigningKey;

#[derive(Debug, thiserror::Error)]
pub enum ReplicaError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("invalid event: {0}")]
    Invalid(#[from] Invalid),
}

pub struct Replica<D> {
    key: SigningKey,
    log: Log,
    store: Store<D>,
}

impl<D: Disk> Replica<D> {
    /// Open the saved copy. Also returns how many bytes of an unfinished last
    /// write were cut off.
    pub fn open(
        disk: D,
        new_salt: u32,
        space: SpaceId,
        key: SigningKey,
    ) -> Result<(Self, u64), ReplicaError> {
        let (store, recovered) = Store::open(disk, new_salt)?;
        let mut log = Log::new(space);
        for bytes in &recovered.records {
            log.insert(Event::from_saved_bytes(bytes)?)?;
        }
        Ok((Self { key, log, store }, recovered.dropped_bytes))
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    /// Sign and save a new event. If this fails, the event is in no one's log,
    /// and this copy must be reopened before it can record anything else.
    pub fn record(&mut self, payload: Payload) -> Result<Event, ReplicaError> {
        let event = self.log.next(&self.key, payload)?;
        self.store.append(&[event.to_bytes()])?;
        self.log.insert(event.clone())?;
        Ok(event)
    }

    /// Take in events from someone else. Returns the ids that are new, which
    /// are saved by the time this returns.
    pub fn receive(&mut self, events: Vec<Event>) -> Result<Vec<EventId>, ReplicaError> {
        let mut added = vec![];
        for event in events {
            // An invalid event is its sender's problem. The rest still count.
            if let Ok(Inserted::Added(ids)) = self.log.insert(event) {
                added.extend(ids);
            }
        }
        let saved = |id: &EventId| self.log.get(id).expect("just added").event.to_bytes();
        let records: Vec<Vec<u8>> = added.iter().map(saved).collect();
        self.store.append(&records)?;
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::MemDisk;

    const SPACE: SpaceId = SpaceId([1; 32]);

    fn open(disk: &MemDisk, who: u8) -> Replica<MemDisk> {
        Replica::open(disk.clone(), 7, SPACE, SigningKey::from_bytes(&[who; 32]))
            .unwrap()
            .0
    }

    fn note(text: &str) -> Payload {
        Payload::Activity { text: text.into() }
    }

    #[test]
    fn recorded_events_survive_a_restart() {
        let disk = MemDisk::default();
        let event = open(&disk, 1).record(note("x")).unwrap();
        let mut again = open(&disk, 1);
        assert!(again.log().get(&event.id()).is_some());
        assert_eq!(again.record(note("y")).unwrap().body().seq, 2);
    }

    #[test]
    fn an_event_that_could_not_be_saved_is_never_visible() {
        let disk = MemDisk::default();
        let mut replica = open(&disk, 1);
        *disk.fail_sync.borrow_mut() = true;
        assert!(replica.record(note("x")).is_err());
        assert!(replica.log().is_empty());
    }

    #[test]
    fn received_events_survive_a_restart_even_when_they_arrive_backwards() {
        let mut maya = open(&MemDisk::default(), 1);
        let (first, second) = (
            maya.record(note("1")).unwrap(),
            maya.record(note("2")).unwrap(),
        );
        let disk = MemDisk::default();
        let mut arjun = open(&disk, 2);
        assert_eq!(arjun.receive(vec![second.clone()]).unwrap(), vec![]);
        assert_eq!(
            arjun.receive(vec![first.clone()]).unwrap(),
            vec![first.id(), second.id()]
        );
        assert_eq!(open(&disk, 2).log().len(), 2);
    }

    #[test]
    fn one_bad_event_does_not_block_the_good_ones() {
        let mut stranger = Replica::open(
            MemDisk::default(),
            7,
            SpaceId([9; 32]),
            SigningKey::from_bytes(&[3; 32]),
        )
        .unwrap()
        .0;
        let bad = stranger.record(note("elsewhere")).unwrap();
        let good = open(&MemDisk::default(), 1).record(note("x")).unwrap();
        let mut arjun = open(&MemDisk::default(), 2);
        assert_eq!(
            arjun.receive(vec![bad, good.clone()]).unwrap(),
            vec![good.id()]
        );
    }
}
