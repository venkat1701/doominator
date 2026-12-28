//! Measures reopening a log: `restart PATH [EVENTS]`. Creates it when missing.

use doom_core::event::{Payload, SpaceId};
use doom_core::log::Log;
use doom_store::{FileDisk, Replica, Store};
use ed25519_dalek::SigningKey;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().expect("usage: restart PATH [EVENTS]"));
    let count: usize = args
        .next()
        .map_or(100_000, |n| n.parse().expect("EVENTS is a number"));
    let (space, key) = (SpaceId([1; 32]), |n: usize| {
        SigningKey::from_bytes(&[n as u8 + 1; 32])
    });
    if !path.exists() {
        let (mut store, _) = Store::open(FileDisk::open(&path).unwrap(), 7).unwrap();
        let mut log = Log::new(space);
        let mut batch = vec![];
        for n in 0..count {
            let text = format!("edited src/module_{}/file_{n}.rs", n % 97);
            let event = log.next(&key(n % 10), Payload::Activity { text }).unwrap();
            batch.push(event.to_bytes());
            log.insert(event).unwrap();
            if batch.len() == 5_000 || n + 1 == count {
                store.append(&batch).unwrap();
                batch.clear();
            }
        }
    }
    let start = Instant::now();
    let (mut replica, _) = Replica::open(FileDisk::open(&path).unwrap(), 7, space, key(0)).unwrap();
    println!(
        "reopened {} events in {:.2?}",
        replica.log().len(),
        start.elapsed()
    );
    let start = Instant::now();
    replica
        .record(Payload::Activity {
            text: "one more".into(),
        })
        .unwrap();
    println!("recorded and synced one event in {:.2?}", start.elapsed());
}
