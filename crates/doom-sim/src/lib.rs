//! Runs a whole team in one thread, with every source of chance drawn from one
//! seed: crashes, half-written disks, cut links, lost, repeated and reordered
//! messages, and clocks that run at different speeds. A failing seed replays
//! exactly.

mod disk;
mod rng;
mod world;

use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sabotage {
    #[default]
    None,
    /// Disks claim to have saved data that they have not.
    LyingDisks,
    /// The server accepts claim updates based on old versions.
    CarelessServer,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub seed: u64,
    pub steps: usize,
    pub sabotage: Sabotage,
    /// Print every step.
    pub trace: bool,
}

impl Config {
    pub fn seed(seed: u64) -> Self {
        Self {
            seed,
            steps: 400,
            sabotage: Sabotage::None,
            trace: false,
        }
    }
}

/// What happened in a run, to show that the hard cases really occurred.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub events: usize,
    pub crashes: usize,
    pub torn_writes: usize,
    pub cut_links: usize,
    pub lost_messages: usize,
    pub confirmed_claims: usize,
    pub takeovers: usize,
    pub memory_conflicts: usize,
    /// Digest of everything that happened, for comparing two runs.
    pub fingerprint: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub seed: u64,
    pub step: usize,
    pub what: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "seed {} broke a promise at step {}: {}",
            self.seed, self.step, self.what
        )
    }
}

pub fn run(config: Config) -> Result<Report, Violation> {
    world::World::new(config)?.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(sabotage: Sabotage) -> Vec<Violation> {
        (0..300)
            .filter_map(|seed| {
                run(Config {
                    sabotage,
                    ..Config::seed(seed)
                })
                .err()
            })
            .collect()
    }

    #[test]
    fn the_same_seed_gives_the_same_run() {
        assert_eq!(run(Config::seed(42)), run(Config::seed(42)));
        assert_ne!(run(Config::seed(42)), run(Config::seed(43)));
    }

    #[test]
    fn every_promise_holds_and_the_hard_cases_occur() {
        let mut total = Report::default();
        for seed in 0..500 {
            let r = run(Config::seed(seed)).unwrap_or_else(|v| panic!("{v}"));
            total.crashes += r.crashes;
            total.torn_writes += r.torn_writes;
            total.cut_links += r.cut_links;
            total.lost_messages += r.lost_messages;
            total.confirmed_claims += r.confirmed_claims;
            total.takeovers += r.takeovers;
            total.memory_conflicts += r.memory_conflicts;
        }
        println!("{total:?}");
        for count in [
            total.crashes,
            total.torn_writes,
            total.cut_links,
            total.lost_messages,
            total.confirmed_claims,
            total.takeovers,
            total.memory_conflicts,
        ] {
            assert!(count > 100, "too rare to prove anything: {total:?}");
        }
    }

    #[test]
    fn lost_data_is_noticed() {
        let found = failures(Sabotage::LyingDisks);
        assert!(
            found.iter().any(|v| v.what.contains("lost a saved event")),
            "{found:?}"
        );
    }

    #[test]
    fn double_ownership_is_noticed() {
        let found = failures(Sabotage::CarelessServer);
        assert!(
            found.iter().any(|v| v.what.contains("both own")),
            "{found:?}"
        );
    }
}
