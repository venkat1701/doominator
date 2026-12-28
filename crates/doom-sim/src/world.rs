//! The simulated team, its network and its claim server.

use crate::disk::SimDisk;
use crate::rng::Rng;
use crate::{Config, Report, Sabotage, Violation};
use doom_core::area::Area;
use doom_core::claim::{Claimant, Swap, Table, Timing};
use doom_core::event::{DeviceId, Event, EventId, Payload, SpaceId};
use doom_core::log::{Log, Summary};
use doom_core::state::State;
use doom_store::Replica;
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;

const SPACE: SpaceId = SpaceId([1; 32]);
/// Clocks may run up to 10% fast or slow, which this gap more than covers.
const TIMING: Timing = Timing {
    hold: 200,
    takeover: 300,
};
const AREAS: [&str; 4] = ["src", "src/auth.rs", "src/auth.rs#login", "docs"];

struct Device {
    key: SigningKey,
    disk: SimDisk,
    /// Nothing while the machine is off.
    running: Option<Running>,
    /// Everything this device has been told is saved.
    saved: BTreeSet<EventId>,
    clock_start: u64,
    /// Thousandths of real time.
    clock_speed: u64,
}

struct Running {
    replica: Replica<SimDisk>,
    claimant: Claimant<DeviceId>,
    /// The claim update still waiting for an answer.
    request: Option<u64>,
}

#[derive(Clone)]
enum Message {
    Summary {
        from: usize,
        summary: Summary,
    },
    Events(Vec<Vec<u8>>),
    ReadClaims {
        from: usize,
    },
    Claims(Table<DeviceId>),
    Swap {
        from: usize,
        request: u64,
        swap: Swap<DeviceId>,
    },
    SwapAnswer {
        request: u64,
        accepted: bool,
    },
}

struct Envelope {
    /// Either end may be the server, which is numbered after the devices.
    from: usize,
    to: usize,
    message: Message,
}

pub struct World {
    config: Config,
    rng: Rng,
    now: u64,
    step: usize,
    devices: Vec<Device>,
    table: Table<DeviceId>,
    network: Vec<Envelope>,
    cut: BTreeSet<(usize, usize)>,
    next_request: u64,
    report: Report,
    history: blake3::Hasher,
}

type Outcome = Result<(), Violation>;

impl World {
    pub fn new(config: Config) -> Result<Self, Violation> {
        let mut rng = Rng::new(config.seed);
        let devices = (0..3 + rng.below(3))
            .map(|n| Device {
                key: SigningKey::from_bytes(&[n as u8 + 1; 32]),
                disk: SimDisk::new(config.sabotage == Sabotage::LyingDisks),
                running: None,
                saved: BTreeSet::new(),
                clock_start: rng.below(1_000_000) as u64,
                clock_speed: 900 + rng.below(201) as u64,
            })
            .collect();
        let mut world = Self {
            config,
            rng,
            now: 0,
            step: 0,
            devices,
            table: Table::default(),
            network: vec![],
            cut: BTreeSet::new(),
            next_request: 0,
            report: Report::default(),
            history: blake3::Hasher::new(),
        };
        for d in 0..world.devices.len() {
            world.start(d)?;
        }
        Ok(world)
    }

    pub fn run(mut self) -> Result<Report, Violation> {
        for step in 0..self.config.steps {
            self.step = step;
            self.now += self.rng.below(12) as u64;
            self.act()?;
            self.check_owners()?;
        }
        self.settle()?;
        let digest = self.history.finalize();
        self.report.fingerprint =
            u64::from_le_bytes(*digest.as_bytes().first_chunk().expect("digest is longer"));
        Ok(self.report)
    }

    fn act(&mut self) -> Outcome {
        let d = self.rng.below(self.devices.len());
        match self.rng.below(100) {
            0..40 => self.deliver(),
            40..52 => self.record(d),
            52..64 => self.offer_sync(d),
            64..88 => self.use_claims(d),
            88..91 => self.toggle_link(),
            91..94 => {
                self.crash(d);
                Ok(())
            }
            94..96 => {
                let operations = self.rng.below(4);
                self.devices[d].disk.fail_after(operations);
                Ok(())
            }
            _ => self.start(d),
        }
    }

    // --- machines ---

    fn start(&mut self, d: usize) -> Outcome {
        if self.devices[d].running.is_some() {
            return Ok(());
        }
        let salt = self.rng.next() as u32;
        let device = &mut self.devices[d];
        let (replica, dropped) =
            match Replica::open(device.disk.clone(), salt, SPACE, device.key.clone()) {
                Ok(opened) => opened,
                Err(doom_store::ReplicaError::Store(doom_store::StoreError::Io(_))) => {
                    self.crash(d); // the power failed again during startup
                    return Ok(());
                }
                Err(e) => return self.broken(format!("device {d} could not reopen its log: {e}")),
            };
        if let Some(id) = device
            .saved
            .iter()
            .find(|id| replica.log().get(id).is_none())
        {
            let what = format!("device {d} lost a saved event, {id:?}");
            return self.broken(what);
        }
        // Whatever was recovered was synced again while opening.
        device.saved = replica.log().ids().copied().collect();
        let me = DeviceId(device.key.verifying_key().to_bytes());
        let claimant = Claimant::new(me, TIMING);
        device.running = Some(Running {
            replica,
            claimant,
            request: None,
        });
        self.report.torn_writes += usize::from(dropped > 0);
        self.note(|| format!("device {d} starts, {dropped} bytes dropped"));
        Ok(())
    }

    fn crash(&mut self, d: usize) {
        self.devices[d].running = None;
        self.devices[d].disk.crash(&mut self.rng);
        self.report.crashes += 1;
        self.note(|| format!("device {d} crashes"));
    }

    fn clock(&self, d: usize) -> u64 {
        self.devices[d].clock_start + self.now * self.devices[d].clock_speed / 1000
    }

    // --- shared facts ---

    fn record(&mut self, d: usize) -> Outcome {
        let Some(payload) = self.something_to_say(d) else {
            return Ok(());
        };
        self.note(|| format!("device {d} records {payload:?}"));
        let device = &mut self.devices[d];
        let running = device
            .running
            .as_mut()
            .expect("checked while choosing what to say");
        match running.replica.record(payload) {
            Ok(event) => {
                device.saved.insert(event.id());
                self.report.events += 1;
            }
            Err(_) => self.crash(d),
        }
        Ok(())
    }

    fn something_to_say(&mut self, d: usize) -> Option<Payload> {
        let log = self.devices[d].running.as_ref()?.replica.log();
        let me = DeviceId(self.devices[d].key.verifying_key().to_bytes());
        let state = State::of(log);
        let rng = &mut self.rng;
        let memory: Vec<EventId> = state.memory.keys().copied().collect();
        let proposals: Vec<EventId> = state.proposals.keys().copied().collect();
        Some(match rng.below(6) {
            0 => Payload::Activity {
                text: format!("note {}", rng.below(1000)),
            },
            1 => Payload::Approve {
                version: *rng.pick(&proposals)?,
            },
            2 | 3 => {
                let other = rng.below(self.devices.len());
                let other = DeviceId(self.devices[other].key.verifying_key().to_bytes());
                let needs = if rng.chance(50) {
                    BTreeSet::from([me])
                } else {
                    BTreeSet::from([me, other])
                };
                let replaces = rng.pick(&memory).copied().into_iter().collect();
                Payload::Memory {
                    replaces,
                    needs,
                    text: format!("rule {}", rng.below(1000)),
                }
            }
            4 => Payload::Claim {
                area: Area::new(*rng.pick(&AREAS)?),
            },
            _ => {
                let mine: Vec<EventId> = state
                    .claims
                    .iter()
                    .filter(|(_, c)| c.owner == me)
                    .map(|(&id, _)| id)
                    .collect();
                Payload::Release {
                    claim: *rng.pick(&mine)?,
                }
            }
        })
    }

    fn offer_sync(&mut self, d: usize) -> Outcome {
        let to = self.rng.below(self.devices.len());
        if let Some(running) = &self.devices[d].running
            && to != d
        {
            let summary = running.replica.log().summary();
            self.send(d, to, Message::Summary { from: d, summary });
        }
        Ok(())
    }

    // --- claims ---

    fn use_claims(&mut self, d: usize) -> Outcome {
        let server = self.devices.len();
        let now = self.clock(d);
        let area = Area::new(AREAS[self.rng.below(AREAS.len())]);
        let choice = self.rng.below(12);
        let Some(running) = &mut self.devices[d].running else {
            return Ok(());
        };
        let swap = match choice {
            0..5 => {
                self.send(d, server, Message::ReadClaims { from: d });
                return Ok(());
            }
            5 => {
                running.request = None;
                running.claimant.answered(None);
                return Ok(());
            }
            6..9 => running.claimant.acquire(area, now),
            9..11 => running.claimant.refresh(now),
            _ => running.claimant.release(&area, now),
        };
        if let Ok(swap) = swap {
            let request = self.next_request;
            self.next_request += 1;
            running.request = Some(request);
            self.send(
                d,
                server,
                Message::Swap {
                    from: d,
                    request,
                    swap,
                },
            );
        }
        Ok(())
    }

    fn check_owners(&mut self) -> Outcome {
        let mut owners: Vec<(usize, Area)> = vec![];
        for (d, device) in self.devices.iter().enumerate() {
            let Some(running) = &device.running else {
                continue;
            };
            let now = self.clock(d);
            for area in AREAS.map(Area::new) {
                if running.claimant.holds(&area, now).is_none() {
                    continue;
                }
                if let Some((other, theirs)) =
                    owners.iter().find(|(o, a)| *o != d && a.overlaps(&area))
                {
                    let what = format!(
                        "devices {other} and {d} both own {} / {}",
                        theirs.as_str(),
                        area.as_str()
                    );
                    return self.broken(what);
                }
                owners.push((d, area));
            }
        }
        Ok(())
    }

    // --- network ---

    fn send(&mut self, from: usize, to: usize, message: Message) {
        self.network.push(Envelope { from, to, message });
    }

    fn toggle_link(&mut self) -> Outcome {
        let ends = self.devices.len() + 1;
        let (a, b) = (self.rng.below(ends), self.rng.below(ends));
        let link = (a.min(b), a.max(b));
        if a != b && !self.cut.remove(&link) {
            self.cut.insert(link);
            self.report.cut_links += 1;
        }
        Ok(())
    }

    /// Deliver any waiting message, not the oldest, so order is arbitrary.
    fn deliver(&mut self) -> Outcome {
        if self.network.is_empty() {
            return Ok(());
        }
        let i = self.rng.below(self.network.len());
        let link = (
            self.network[i].from.min(self.network[i].to),
            self.network[i].from.max(self.network[i].to),
        );
        if self.cut.contains(&link) || self.rng.chance(10) {
            self.network.swap_remove(i);
            self.report.lost_messages += 1;
            return Ok(());
        }
        let repeated = self.rng.chance(10);
        let Envelope { from, to, message } = self.network.swap_remove(i);
        if repeated {
            self.network.push(Envelope {
                from,
                to,
                message: message.clone(),
            });
        }
        if to == self.devices.len() {
            self.serve(message)
        } else {
            self.arrive(to, message)
        }
    }

    fn serve(&mut self, message: Message) -> Outcome {
        let server = self.devices.len();
        match message {
            Message::ReadClaims { from } => {
                let table = self.table.clone();
                self.send(server, from, Message::Claims(table));
            }
            Message::Swap {
                from,
                request,
                swap,
            } => {
                let careless = self.config.sabotage == Sabotage::CarelessServer;
                let accepted = careless || swap.expected == self.table.version;
                if accepted {
                    let owner_changed =
                        |(area, old): (&Area, &doom_core::claim::Entry<DeviceId>)| {
                            swap.new
                                .entries
                                .iter()
                                .any(|(a, new)| a.overlaps(area) && new.owner != old.owner)
                        };
                    self.report.takeovers += self
                        .table
                        .entries
                        .iter()
                        .filter(|&e| owner_changed(e))
                        .count();
                    self.report.confirmed_claims += 1;
                    self.table = swap.new;
                }
                self.note(|| format!("server answers request {request} from {from}: {accepted}"));
                self.send(server, from, Message::SwapAnswer { request, accepted });
            }
            _ => unreachable!("only claim messages go to the server"),
        }
        Ok(())
    }

    fn arrive(&mut self, d: usize, message: Message) -> Outcome {
        let now = self.clock(d);
        let device = &mut self.devices[d];
        let Some(running) = &mut device.running else {
            return Ok(());
        };
        match message {
            Message::Summary { from, summary } => {
                let events = running.replica.log().missing_from(&summary);
                let events = events.iter().map(Event::to_bytes).collect();
                self.send(d, from, Message::Events(events));
            }
            Message::Events(events) => {
                let events = events
                    .iter()
                    .map(|b| Event::from_bytes(b).expect("sent intact"))
                    .collect();
                match running.replica.receive(events) {
                    Ok(ids) => {
                        self.note(|| format!("device {d} receives {ids:?}"));
                        self.devices[d].saved.extend(ids);
                    }
                    Err(_) => self.crash(d),
                }
            }
            Message::Claims(table) => running.claimant.observe(table, now),
            Message::SwapAnswer { request, accepted } if running.request == Some(request) => {
                running.request = None;
                running.claimant.answered(Some(accepted));
            }
            Message::SwapAnswer { .. } => {} // it had already given up on this one
            Message::ReadClaims { .. } | Message::Swap { .. } => unreachable!("sent to the server"),
        }
        Ok(())
    }

    // --- the end ---

    /// Repair everything, let everyone sync, and compare.
    fn settle(&mut self) -> Outcome {
        self.step = self.config.steps;
        self.network.clear();
        for d in 0..self.devices.len() {
            self.crash(d);
            self.start(d)?;
        }
        let promised: BTreeSet<EventId> =
            self.devices.iter().flat_map(|d| d.saved.clone()).collect();
        let mut logs: Vec<Log> = self
            .devices
            .iter()
            .filter_map(|d| Some(d.running.as_ref()?.replica.log().clone()))
            .collect();
        for to in (0..logs.len()).chain(0..logs.len()) {
            for from in 0..logs.len() {
                for event in logs[from].missing_from(&logs[to].summary()) {
                    if logs[to].insert(event).is_err() {
                        return self.broken("a valid event was refused".into());
                    }
                }
            }
        }
        let state = State::of(&logs[0]);
        for (d, log) in logs.iter().enumerate() {
            if !log.ids().eq(promised.iter()) {
                let what = format!(
                    "device {d} has {} events, not {}",
                    log.len(),
                    promised.len()
                );
                return self.broken(what);
            }
            if State::of(log) != state {
                return self.broken(format!(
                    "device {d} understands the same events differently"
                ));
            }
            if !log.forked_authors().is_empty() {
                return self.broken("a device reused a place in its own history".into());
            }
        }
        self.report.memory_conflicts = state.conflicts.len();
        self.note(|| format!("{state:?}"));
        Ok(())
    }

    fn note(&mut self, line: impl FnOnce() -> String) {
        let line = line();
        self.history.update(line.as_bytes());
        if self.config.trace {
            println!("{:>4} t={:<5} {line}", self.step, self.now);
        }
    }

    fn broken(&self, what: String) -> Outcome {
        Err(Violation {
            seed: self.config.seed,
            step: self.step,
            what,
        })
    }
}
