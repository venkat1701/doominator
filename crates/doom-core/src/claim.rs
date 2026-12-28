//! Confirmed claims: at most one owner per area, across machines that crash,
//! sleep and lose messages.
//!
//! All claims for a team live in one shared [`Table`], replaced only by
//! compare-and-swap on its `version`. A holder trusts its claim for `hold`
//! after it *sent* its last accepted write. Others wait `takeover` after they
//! first *saw* that write. Because `hold < takeover`, the old holder always
//! stops first, and no two clocks are ever compared.

use crate::area::Area;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Milliseconds on one device's own clock. The clock must keep counting while
/// the machine sleeps.
pub type Millis = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timing {
    pub hold: Millis,
    pub takeover: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entry<O> {
    pub owner: O,
    /// Rises with every change of ownership, so stale owners can be rejected.
    pub fence: u64,
    /// Rises with every refresh, as a sign of life.
    pub beat: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Table<O> {
    pub version: u64,
    pub next_fence: u64,
    pub entries: BTreeMap<Area, Entry<O>>,
}

impl<O> Default for Table<O> {
    fn default() -> Self {
        Self {
            version: 0,
            next_fence: 1,
            entries: BTreeMap::new(),
        }
    }
}

/// Replace the shared table with `new` only if its version is still `expected`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Swap<O> {
    pub expected: u64,
    pub new: Table<O>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denied<O> {
    /// Someone else holds an overlapping area and is still alive.
    HeldBy(O),
    /// The table has not been read since the last write or failure.
    NeedsRead,
    /// A write is already waiting for its answer.
    Busy,
    /// There is nothing of this device's to refresh or release.
    NothingHeld,
}

/// One device's view of the claim table.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Claimant<O> {
    me: O,
    timing: Timing,
    latest: Option<Table<O>>,
    /// When each other owner's current (fence, beat) was first seen here.
    seen: BTreeMap<Area, (u64, u64, Millis)>,
    /// Areas this device may act on, with their fence and local deadline.
    held: BTreeMap<Area, (u64, Millis)>,
    waiting: Option<Pending<O>>,
}

/// A write whose answer has not arrived, and what it confirms if accepted.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Pending<O> {
    table: Table<O>,
    held: BTreeMap<Area, (u64, Millis)>,
}

impl<O: Clone + Eq> Claimant<O> {
    pub fn new(me: O, timing: Timing) -> Self {
        assert!(
            timing.hold < timing.takeover,
            "a holder must stop before others take over"
        );
        Self {
            me,
            timing,
            latest: None,
            seen: BTreeMap::new(),
            held: BTreeMap::new(),
            waiting: None,
        }
    }

    /// Record a read of the shared table. Reads older than what is already
    /// known are ignored, since messages can arrive out of order.
    pub fn observe(&mut self, table: Table<O>, now: Millis) {
        if self
            .latest
            .as_ref()
            .is_some_and(|known| table.version < known.version)
        {
            return;
        }
        self.seen = table
            .entries
            .iter()
            .filter(|(_, e)| e.owner != self.me)
            .map(|(area, e)| {
                let since = match self.seen.get(area) {
                    Some(&(fence, beat, since)) if (fence, beat) == (e.fence, e.beat) => since,
                    _ => now,
                };
                (area.clone(), (e.fence, e.beat, since))
            })
            .collect();
        self.latest = Some(table);
        self.forget_lost_claims();
    }

    /// Claim an area, taking over overlapping claims whose owners went silent.
    pub fn acquire(&mut self, area: Area, now: Millis) -> Result<Swap<O>, Denied<O>> {
        let mut table = self.ready()?.clone();
        for (other, entry) in &self.ready()?.entries {
            if entry.owner == self.me || !other.overlaps(&area) {
                continue;
            }
            let since = self.seen.get(other).map_or(now, |&(_, _, since)| since);
            if now.saturating_sub(since) < self.timing.takeover {
                return Err(Denied::HeldBy(entry.owner.clone()));
            }
            table.entries.remove(other);
        }
        if !table.entries.contains_key(&area) {
            let entry = Entry {
                owner: self.me.clone(),
                fence: table.next_fence,
                beat: 0,
            };
            table.next_fence += 1;
            table.entries.insert(area.clone(), entry);
        }
        let mut areas: Vec<Area> = self.held.keys().cloned().collect();
        areas.push(area);
        Ok(self.send(table, areas, now))
    }

    /// Show signs of life for everything this device holds.
    pub fn refresh(&mut self, now: Millis) -> Result<Swap<O>, Denied<O>> {
        let table = self.ready()?.clone();
        if self.held.is_empty() {
            return Err(Denied::NothingHeld);
        }
        let areas = self.held.keys().cloned().collect();
        Ok(self.send(table, areas, now))
    }

    /// Give up an area. This device stops trusting it immediately, even when
    /// the write itself has to be retried.
    pub fn release(&mut self, area: &Area, now: Millis) -> Result<Swap<O>, Denied<O>> {
        self.held.remove(area);
        if let Some(pending) = &mut self.waiting {
            pending.held.remove(area);
        }
        let mut table = self.ready()?.clone();
        if table.entries.get(area).is_none_or(|e| e.owner != self.me) {
            return Err(Denied::NothingHeld);
        }
        table.entries.remove(area);
        let areas = self.held.keys().cloned().collect();
        Ok(self.send(table, areas, now))
    }

    /// The answer to the last write. `None` means no answer came: it may or
    /// may not have been applied, and may still be applied later. An answer
    /// that turns up after `None` was reported must be discarded.
    pub fn answered(&mut self, accepted: Option<bool>) {
        let Some(Pending { table, held }) = self.waiting.take() else {
            return;
        };
        let newer = |known: &Table<O>| known.version >= table.version;
        if accepted == Some(true) {
            self.held = held;
            if !self.latest.as_ref().is_some_and(newer) {
                self.latest = Some(table);
            }
            self.forget_lost_claims();
        } else if !self.latest.as_ref().is_some_and(newer) {
            self.latest = None;
        }
    }

    /// The fence for an area this device may act on right now.
    pub fn holds(&self, area: &Area, now: Millis) -> Option<u64> {
        self.held
            .get(area)
            .filter(|&&(_, until)| now < until)
            .map(|&(fence, _)| fence)
    }

    fn ready(&self) -> Result<&Table<O>, Denied<O>> {
        if self.waiting.is_some() {
            return Err(Denied::Busy);
        }
        self.latest.as_ref().ok_or(Denied::NeedsRead)
    }

    /// Stamp a sign of life on `areas` and wait for the server's answer.
    fn send(&mut self, mut table: Table<O>, areas: Vec<Area>, now: Millis) -> Swap<O> {
        let expected = table.version;
        table.version += 1;
        let mut held = BTreeMap::new();
        for area in areas {
            if let Some(entry) = table.entries.get_mut(&area) {
                entry.beat += 1;
                held.insert(area, (entry.fence, now + self.timing.hold));
            }
        }
        self.waiting = Some(Pending {
            table: table.clone(),
            held,
        });
        Swap {
            expected,
            new: table,
        }
    }

    fn forget_lost_claims(&mut self) {
        let (me, latest) = (&self.me, &self.latest);
        self.held.retain(|area, &mut (fence, _)| {
            latest
                .as_ref()
                .and_then(|table| table.entries.get(area))
                .is_some_and(|e| e.owner == *me && e.fence == fence)
        });
    }
}

#[cfg(test)]
mod model;

#[cfg(test)]
mod tests {
    use super::*;

    const T: Timing = Timing {
        hold: 20,
        takeover: 30,
    };

    fn a(name: &str) -> Area {
        Area::new(name)
    }

    /// Send a write to a well-behaved server and deliver its answer.
    fn commit(server: &mut Table<char>, who: &mut Claimant<char>, swap: Swap<char>) -> bool {
        let ok = swap.expected == server.version;
        if ok {
            *server = swap.new;
        }
        who.answered(Some(ok));
        ok
    }

    fn holding(area: &str) -> (Table<char>, Claimant<char>) {
        let mut server = Table::default();
        let mut maya = Claimant::new('m', T);
        maya.observe(server.clone(), 0);
        let swap = maya.acquire(a(area), 0).unwrap();
        assert!(commit(&mut server, &mut maya, swap));
        (server, maya)
    }

    #[test]
    fn a_claim_counts_only_after_the_server_accepts_it() {
        let mut maya = Claimant::new('m', T);
        maya.observe(Table::default(), 0);
        maya.acquire(a("x"), 0).unwrap();
        assert_eq!(maya.holds(&a("x"), 0), None);
        maya.answered(Some(true));
        assert_eq!(maya.holds(&a("x"), 0), Some(1));
    }

    #[test]
    fn a_claim_lapses_when_it_is_not_refreshed() {
        let (_, maya) = holding("x");
        assert!(maya.holds(&a("x"), 19).is_some());
        assert_eq!(maya.holds(&a("x"), 20), None);
    }

    #[test]
    fn a_live_owner_blocks_overlapping_claims_only() {
        let (server, _) = holding("src/auth.rs");
        let mut arjun = Claimant::new('j', T);
        arjun.observe(server, 5);
        assert_eq!(
            arjun.acquire(a("src/auth.rs#login"), 34),
            Err(Denied::HeldBy('m'))
        );
        assert!(arjun.acquire(a("src/pay.rs"), 34).is_ok());
    }

    #[test]
    fn a_silent_owner_is_replaced_with_a_higher_fence() {
        let (mut server, mut maya) = holding("x");
        let mut arjun = Claimant::new('j', T);
        arjun.observe(server.clone(), 5);
        let swap = arjun.acquire(a("x"), 35).unwrap();
        assert!(commit(&mut server, &mut arjun, swap));
        assert_eq!(arjun.holds(&a("x"), 35), Some(2));
        let stale = maya.refresh(36).unwrap();
        assert!(!commit(&mut server, &mut maya, stale));
        maya.observe(server, 37);
        assert_eq!(maya.refresh(37), Err(Denied::NothingHeld));
    }

    #[test]
    fn a_refresh_restarts_the_wait_for_everyone_else() {
        let (mut server, mut maya) = holding("x");
        let mut arjun = Claimant::new('j', T);
        arjun.observe(server.clone(), 0);
        let swap = maya.refresh(15).unwrap();
        assert!(commit(&mut server, &mut maya, swap));
        assert!(maya.holds(&a("x"), 34).is_some());
        arjun.observe(server, 16);
        assert_eq!(arjun.acquire(a("x"), 45), Err(Denied::HeldBy('m')));
        assert!(arjun.acquire(a("x"), 46).is_ok());
    }

    #[test]
    fn a_lost_release_is_not_undone_by_a_later_refresh() {
        let (server, mut maya) = holding("x");
        maya.release(&a("x"), 1).unwrap();
        maya.answered(None);
        maya.observe(server, 2);
        assert_eq!(maya.refresh(2), Err(Denied::NothingHeld));
        assert!(
            maya.release(&a("x"), 2).is_ok(),
            "the release can be retried"
        );
    }

    #[test]
    fn a_release_during_a_refresh_still_takes_effect() {
        let (_, mut maya) = holding("x");
        maya.refresh(1).unwrap();
        assert_eq!(maya.release(&a("x"), 1), Err(Denied::Busy));
        maya.answered(Some(true));
        assert_eq!(maya.holds(&a("x"), 1), None);
    }

    #[test]
    fn an_old_read_arriving_late_is_ignored() {
        let (_, mut maya) = holding("x");
        maya.observe(Table::default(), 1);
        assert!(maya.holds(&a("x"), 1).is_some());
        assert_eq!(maya.refresh(1).unwrap().expected, 1);
    }
}
