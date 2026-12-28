//! Exhaustively checks the claim protocol within stated bounds: every ordering
//! of stale reads, writes, lost answers, late writes, restarts and clock ticks.
//!
//! The network is modelled at its worst rather than message by message:
//! - a read may return any version that ever existed, however old;
//! - a write lands at any later moment or never, even after its sender gave up;
//! - an answer arrives at any later moment or never.
//!
//! Time is unbounded. The clock stands still at `NOW` and a tick makes every
//! remembered moment one step older, until being older changes nothing.

use super::{Claimant, Millis, Swap, Table, Timing};
use crate::area::Area;
use stateright::{Checker, Model, Property};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

type Id = usize;

const TIMING: Timing = Timing {
    hold: 1,
    takeover: 2,
};
const NOW: Millis = 10;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct World {
    /// Every version the server has stored, oldest first.
    history: Vec<Table<Id>>,
    devices: Vec<Claimant<Id>>,
    /// Each device's unanswered write, and whether the server applied it.
    awaited: Vec<Option<(Swap<Id>, bool)>>,
    /// Writes whose senders gave up but which could still land.
    orphans: Vec<Swap<Id>>,
    fence_fell: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Act {
    Tick,
    Read(Id, usize),
    Acquire(Id),
    Refresh(Id),
    Release(Id),
    Land(Id),
    OrphanLands(usize),
    Answer(Id),
    GiveUp(Id),
    Restart(Id),
}

struct Claims {
    devices: usize,
    max_version: u64,
    /// Deliberately broken server, to prove the checker can find a violation.
    ignore_versions: bool,
}

fn area() -> Area {
    Area::new("a")
}

/// Let one step of time pass for a device.
fn age(device: &mut Claimant<Id>) {
    let waiting = device.waiting.iter_mut().flat_map(|p| p.held.values_mut());
    for (_, until) in device.held.values_mut().chain(waiting) {
        *until = (*until - 1).max(NOW);
    }
    for (_, _, since) in device.seen.values_mut() {
        *since = (*since - 1).max(NOW - TIMING.takeover);
    }
}

impl World {
    fn shared(&self) -> &Table<Id> {
        self.history.last().expect("starts with one version")
    }

    fn holders(&self) -> usize {
        self.devices
            .iter()
            .filter(|d| d.holds(&area(), NOW).is_some())
            .count()
    }

    fn top_fence(&self) -> u64 {
        self.history
            .iter()
            .filter_map(|t| t.entries.get(&area()))
            .map(|e| e.fence)
            .max()
            .unwrap_or(0)
    }

    fn land(&mut self, swap: &Swap<Id>) {
        let fence = swap.new.entries.get(&area()).map(|e| e.fence);
        self.fence_fell |= fence.is_some_and(|f| f < self.top_fence());
        self.history.push(swap.new.clone());
        // Everything else in flight now has an old version and can only fail.
        self.orphans.clear();
    }

    /// An unapplied write with an old version is certain to be refused, so
    /// what it would have done no longer matters.
    fn forget_refused_writes(&mut self) {
        let version = self.shared().version;
        for (device, awaited) in self.devices.iter_mut().zip(&mut self.awaited) {
            if let (Some(pending), Some((swap, false))) = (&mut device.waiting, awaited)
                && swap.expected != version
            {
                pending.held.clear();
                pending.table.entries.clear();
                pending.table.next_fence = 0;
                swap.new = pending.table.clone();
            }
        }
    }

    /// Devices differ only in name. Naming them in a fixed order, based on
    /// what each one knows and owns, merges worlds that are mirror images.
    fn order_devices(&mut self) {
        let mut order: Vec<Id> = (0..self.devices.len()).collect();
        order.sort_by_cached_key(|&d| self.signature(d));
        if order.is_sorted() {
            return;
        }
        let mut name = vec![0; order.len()];
        order
            .iter()
            .enumerate()
            .for_each(|(new, &old)| name[old] = new);
        let rename = |table: &mut Table<Id>| {
            table
                .entries
                .values_mut()
                .for_each(|e| e.owner = name[e.owner])
        };
        self.history.iter_mut().for_each(rename);
        self.orphans
            .iter_mut()
            .for_each(|swap| rename(&mut swap.new));
        self.awaited
            .iter_mut()
            .flatten()
            .for_each(|(swap, _)| rename(&mut swap.new));
        for device in &mut self.devices {
            device.me = name[device.me];
            device.latest.iter_mut().for_each(rename);
            device.waiting.iter_mut().for_each(|p| rename(&mut p.table));
        }
        self.devices.sort_by_key(|d| d.me);
        self.awaited = order.iter().map(|&old| self.awaited[old].take()).collect();
        self.sort_orphans();
    }

    fn signature(&self, d: Id) -> u64 {
        let device = &self.devices[d];
        let owns = |t: &Table<Id>| t.entries.get(&area()).is_some_and(|e| e.owner == d);
        let mut h = DefaultHasher::new();
        self.history.iter().for_each(|t| owns(t).hash(&mut h));
        self.orphans.iter().for_each(|s| owns(&s.new).hash(&mut h));
        (
            &device.held,
            &device.seen,
            device.latest.as_ref().map(|t| t.version),
        )
            .hash(&mut h);
        device
            .waiting
            .as_ref()
            .map(|p| (p.table.version, owns(&p.table), &p.held))
            .hash(&mut h);
        self.awaited[d]
            .as_ref()
            .map(|(_, applied)| applied)
            .hash(&mut h);
        h.finish()
    }

    fn sort_orphans(&mut self) {
        self.orphans.sort_by_key(|s| {
            s.new
                .entries
                .get(&area())
                .map(|e| (e.owner, e.fence, e.beat))
        });
    }

    /// The sender stops waiting. Its write can still land if it has not yet.
    fn abandon(&mut self, d: Id) {
        if let Some((swap, false)) = self.awaited[d].take()
            && swap.expected == self.shared().version
            && !self.orphans.contains(&swap)
        {
            self.orphans.push(swap);
            self.sort_orphans();
        }
    }
}

impl Model for Claims {
    type State = World;
    type Action = Act;

    fn init_states(&self) -> Vec<World> {
        vec![World {
            history: vec![Table::default()],
            devices: (0..self.devices)
                .map(|d| Claimant::new(d, TIMING))
                .collect(),
            awaited: vec![None; self.devices],
            orphans: vec![],
            fence_fell: false,
        }]
    }

    fn actions(&self, s: &World, out: &mut Vec<Act>) {
        out.push(Act::Tick);
        for d in 0..self.devices {
            out.extend((0..s.history.len()).map(|v| Act::Read(d, v)));
            out.extend([
                Act::Acquire(d),
                Act::Refresh(d),
                Act::Release(d),
                Act::Restart(d),
            ]);
            if let Some((swap, applied)) = &s.awaited[d] {
                let current = swap.expected == s.shared().version;
                if !applied && (current || self.ignore_versions) {
                    out.push(Act::Land(d));
                }
                if *applied || !current {
                    out.push(Act::Answer(d));
                }
                out.push(Act::GiveUp(d));
            }
        }
        out.extend((0..s.orphans.len()).map(Act::OrphanLands));
    }

    fn next_state(&self, s: &World, act: Act) -> Option<World> {
        let mut n = s.clone();
        match act {
            Act::Tick => n.devices.iter_mut().for_each(age),
            Act::Read(d, v) => {
                n.devices[d].observe(s.history[v].clone(), NOW);
            }
            Act::Acquire(d) => {
                n.awaited[d] = Some((n.devices[d].acquire(area(), NOW).ok()?, false))
            }
            Act::Refresh(d) => n.awaited[d] = Some((n.devices[d].refresh(NOW).ok()?, false)),
            Act::Release(d) => {
                // Even a refused release must stop this device trusting its claim.
                if let Ok(swap) = n.devices[d].release(&area(), NOW) {
                    n.awaited[d] = Some((swap, false));
                }
            }
            Act::Land(d) => {
                let (swap, applied) = n.awaited[d].as_mut()?;
                *applied = true;
                let swap = swap.clone();
                n.land(&swap);
            }
            Act::OrphanLands(i) => {
                let swap = n.orphans.remove(i);
                n.land(&swap);
            }
            Act::Answer(d) => {
                let (_, applied) = n.awaited[d].take()?;
                n.devices[d].answered(Some(applied));
            }
            Act::GiveUp(d) => {
                n.devices[d].answered(None);
                n.abandon(d);
            }
            Act::Restart(d) => {
                n.devices[d] = Claimant::new(d, TIMING);
                n.abandon(d);
            }
        }
        if !self.ignore_versions {
            n.forget_refused_writes();
        }
        n.order_devices();
        (n != *s).then_some(n)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always("never two confirmed owners", |_: &Claims, s: &World| {
                s.holders() <= 1
            }),
            Property::always("fences only rise", |_: &Claims, s: &World| !s.fence_fell),
            Property::sometimes("a claim can be confirmed", |_: &Claims, s: &World| {
                s.holders() == 1
            }),
            Property::sometimes("a silent owner is replaced", |_: &Claims, s: &World| {
                s.top_fence() >= 2 && s.holders() == 1
            }),
        ]
    }

    fn within_boundary(&self, s: &World) -> bool {
        s.shared().version <= self.max_version
    }
}

fn claims(devices: usize, max_version: u64) -> Claims {
    Claims {
        devices,
        max_version,
        ignore_versions: false,
    }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).max(1))
}

/// Check every reachable state. Fails if the search could not finish.
fn check_all(model: Claims) {
    let limit = Duration::from_secs(1500);
    let start = Instant::now();
    let checker = model
        .checker()
        .threads(threads())
        .timeout(limit)
        .spawn_bfs()
        .join();
    println!(
        "checked {} states, depth {}, in {:.1?}",
        checker.unique_state_count(),
        checker.max_depth(),
        start.elapsed()
    );
    assert!(
        start.elapsed() < limit,
        "stopped early, so this proves nothing"
    );
    checker.assert_properties();
}

#[test]
fn two_devices_and_three_writes_never_share_an_area() {
    check_all(claims(2, 3));
}

#[test]
#[ignore = "takes minutes: cargo test -p doom-core three_devices -- --ignored"]
fn three_devices_and_two_writes_never_share_an_area() {
    check_all(claims(3, 2));
}

#[test]
fn the_checker_catches_a_server_that_ignores_versions() {
    let broken = Claims {
        ignore_versions: true,
        ..claims(2, 2)
    };
    let checker = broken.checker().threads(threads()).spawn_bfs().join();
    assert!(checker.discovery("never two confirmed owners").is_some());
}
