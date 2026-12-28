//! `doom-sim [RUNS] [FIRST_SEED]` checks many seeds in parallel.
//! `doom-sim replay SEED` prints every step of one.

use doom_sim::{Config, Violation, run};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default: u64| match args.get(i).map(|a| a.parse()) {
        None => Some(default),
        Some(parsed) => parsed.ok(),
    };
    if args.first().is_some_and(|a| a == "replay") {
        let Some(seed) = number(1, 0) else {
            return usage();
        };
        return match run(Config {
            trace: true,
            ..Config::seed(seed)
        }) {
            Ok(report) => {
                println!("every promise held: {report:?}");
                ExitCode::SUCCESS
            }
            Err(violation) => {
                println!("{violation}");
                ExitCode::FAILURE
            }
        };
    }
    let (Some(runs), Some(first)) = (number(0, 10_000), number(1, 0)) else {
        return usage();
    };
    let (start, next) = (Instant::now(), AtomicU64::new(first));
    let failures: Mutex<Vec<Violation>> = Mutex::default();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + runs {
                        break;
                    }
                    if let Err(violation) = run(Config::seed(seed)) {
                        failures
                            .lock()
                            .expect("no thread panics here")
                            .push(violation);
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().expect("no thread panics here");
    println!(
        "{runs} runs in {:.1?}, {} failed",
        start.elapsed(),
        failures.len()
    );
    for violation in failures.iter().take(10) {
        println!(
            "{violation}\n  replay with: doom-sim replay {}",
            violation.seed
        );
    }
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: doom-sim [RUNS] [FIRST_SEED] | doom-sim replay SEED");
    ExitCode::from(2)
}
