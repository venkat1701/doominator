//! An append-only file that keeps every confirmed record through crashes.
//!
//! Layout: a header (`MAGIC`, then a random salt), then one frame per batch.
//! A frame is its payload length, a checksum, and the payload. The payload is
//! a list of length-prefixed records.
//!
//! A batch is confirmed when [`Store::append`] returns. The next batch is not
//! written before that, so a crash can only damage the last frame. A damaged
//! frame with an intact one after it is therefore real corruption, and is
//! reported rather than cut off. Damage to the very last confirmed frame looks
//! the same as an unfinished write; `dropped_bytes` makes it visible.

mod disk;
mod replica;

pub use disk::{Disk, FileDisk};
pub use replica::{Replica, ReplicaError};
use std::io;

const MAGIC: &[u8; 8] = b"DOOMLOG1";
const HEADER: usize = MAGIC.len() + 4;
const FRAME_HEADER: usize = 8;

/// Largest batch, in bytes.
pub const MAX_BATCH: usize = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("disk error: {0}")]
    Io(#[from] io::Error),
    #[error("this file is not a doominator log")]
    NotALog,
    #[error("saved data is damaged at byte {offset}")]
    Corrupt { offset: u64 },
    #[error("batch is larger than {MAX_BATCH} bytes")]
    TooLarge,
    #[error("an earlier write failed, so the log must be reopened")]
    MustReopen,
}

#[derive(Debug)]
pub struct Store<D> {
    disk: D,
    salt: u32,
    failed: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Recovered {
    /// Every confirmed record, in the order it was written.
    pub records: Vec<Vec<u8>>,
    /// Size of the unfinished write that was cut off, if any.
    pub dropped_bytes: u64,
}

impl<D: Disk> Store<D> {
    /// Open a log, repairing an unfinished last write. `new_salt` should be
    /// random; it is used only when the log is new. It keeps record contents
    /// from posing as frames during recovery.
    pub fn open(mut disk: D, new_salt: u32) -> Result<(Self, Recovered), StoreError> {
        let bytes = disk.read_all()?;
        let Some((header, _)) = bytes.split_first_chunk::<HEADER>() else {
            // Too short to hold a record, so creating it was interrupted.
            disk.truncate(0)?;
            disk.append(&[&MAGIC[..], &new_salt.to_le_bytes()].concat())?;
            disk.sync()?;
            let dropped_bytes = bytes.len() as u64;
            let recovered = Recovered {
                dropped_bytes,
                ..Recovered::default()
            };
            return Ok((
                Self {
                    disk,
                    salt: new_salt,
                    failed: false,
                },
                recovered,
            ));
        };
        let (magic, salt) = header.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(StoreError::NotALog);
        }
        let salt = u32::from_le_bytes(salt.try_into().expect("header size is fixed"));

        let mut records = vec![];
        let mut at = HEADER;
        while let Some(payload) = frame_at(&bytes, at, salt) {
            records
                .extend(split_records(payload).ok_or(StoreError::Corrupt { offset: at as u64 })?);
            at += FRAME_HEADER + payload.len();
        }
        if (at + 1..bytes.len()).any(|later| frame_at(&bytes, later, salt).is_some()) {
            return Err(StoreError::Corrupt { offset: at as u64 });
        }
        let dropped_bytes = (bytes.len() - at) as u64;
        if dropped_bytes > 0 {
            disk.truncate(at as u64)?;
        }
        // What was just read may exist only in memory if the last save failed.
        disk.sync()?;
        Ok((
            Self {
                disk,
                salt,
                failed: false,
            },
            Recovered {
                records,
                dropped_bytes,
            },
        ))
    }

    /// Save a batch. When this returns `Ok`, it survives a power cut. After an
    /// error the batch may or may not be saved, and the log must be reopened.
    pub fn append<R: AsRef<[u8]>>(&mut self, records: &[R]) -> Result<(), StoreError> {
        if self.failed {
            return Err(StoreError::MustReopen);
        }
        if records.is_empty() {
            return Ok(());
        }
        let size: usize = records.iter().map(|r| 4 + r.as_ref().len()).sum();
        if size > MAX_BATCH {
            return Err(StoreError::TooLarge);
        }
        let mut frame = Vec::with_capacity(FRAME_HEADER + size);
        frame.extend((size as u32).to_le_bytes());
        frame.extend([0; 4]);
        for record in records {
            frame.extend((record.as_ref().len() as u32).to_le_bytes());
            frame.extend(record.as_ref());
        }
        let checksum = checksum(self.salt, &frame[FRAME_HEADER..]);
        frame[4..FRAME_HEADER].copy_from_slice(&checksum.to_le_bytes());

        // After a failed write or sync, the file's real contents are unknown.
        self.failed = true;
        self.disk.append(&frame)?;
        self.disk.sync()?;
        self.failed = false;
        Ok(())
    }
}

/// The payload of the intact frame starting at `at`, if there is one.
fn frame_at(bytes: &[u8], at: usize, salt: u32) -> Option<&[u8]> {
    let (size, rest) = bytes.get(at..)?.split_first_chunk::<4>()?;
    let (expected, rest) = rest.split_first_chunk::<4>()?;
    let size = u32::from_le_bytes(*size) as usize;
    if size == 0 || size > MAX_BATCH {
        return None;
    }
    let payload = rest.get(..size)?;
    (checksum(salt, payload) == u32::from_le_bytes(*expected)).then_some(payload)
}

fn checksum(salt: u32, payload: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new_with_initial(salt);
    hasher.update(&(payload.len() as u32).to_le_bytes());
    hasher.update(payload);
    hasher.finalize()
}

fn split_records(mut payload: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut records = vec![];
    while !payload.is_empty() {
        let (size, rest) = payload.split_first_chunk::<4>()?;
        let (record, rest) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        records.push(record.to_vec());
        payload = rest;
    }
    Some(records)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Debug, Default)]
    pub(crate) struct MemDisk {
        bytes: Rc<RefCell<Vec<u8>>>,
        pub(crate) fail_sync: Rc<RefCell<bool>>,
    }

    impl Disk for MemDisk {
        fn read_all(&mut self) -> io::Result<Vec<u8>> {
            Ok(self.bytes.borrow().clone())
        }
        fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.bytes.borrow_mut().extend(bytes);
            Ok(())
        }
        fn sync(&mut self) -> io::Result<()> {
            if *self.fail_sync.borrow() {
                Err(io::Error::other("no"))
            } else {
                Ok(())
            }
        }
        fn truncate(&mut self, len: u64) -> io::Result<()> {
            self.bytes.borrow_mut().truncate(len as usize);
            Ok(())
        }
    }

    fn holding(bytes: Vec<u8>) -> MemDisk {
        MemDisk {
            bytes: Rc::new(RefCell::new(bytes)),
            ..MemDisk::default()
        }
    }

    fn records(disk: &MemDisk) -> Vec<Vec<u8>> {
        Store::open(disk.clone(), 9).unwrap().1.records
    }

    /// A log with two batches, and the byte where the second one starts.
    fn two_batches() -> (Vec<u8>, usize) {
        let disk = MemDisk::default();
        let (mut store, _) = Store::open(disk.clone(), 7).unwrap();
        store.append(&["one", "two"]).unwrap();
        let second = disk.bytes.borrow().len();
        store.append(&["three"]).unwrap();
        let bytes = disk.bytes.borrow().clone();
        (bytes, second)
    }

    #[test]
    fn records_come_back_in_order_after_reopening() {
        let (bytes, _) = two_batches();
        let disk = holding(bytes);
        assert_eq!(records(&disk), [&b"one"[..], b"two", b"three"]);
        Store::open(disk.clone(), 1)
            .unwrap()
            .0
            .append(&["four"])
            .unwrap();
        assert_eq!(records(&disk).len(), 4);
    }

    #[test]
    fn a_write_cut_short_anywhere_loses_only_itself() {
        let (bytes, second) = two_batches();
        for len in second..bytes.len() {
            let disk = holding(bytes[..len].to_vec());
            let (mut store, recovered) = Store::open(disk.clone(), 9).unwrap();
            assert_eq!(recovered.records, [b"one", b"two"], "cut at {len}");
            assert_eq!(recovered.dropped_bytes, (len - second) as u64);
            store.append(&["again"]).unwrap();
            assert_eq!(records(&disk), [&b"one"[..], b"two", b"again"]);
        }
    }

    #[test]
    fn damage_before_the_last_batch_is_reported_and_nothing_is_cut() {
        let (bytes, second) = two_batches();
        for at in HEADER..second {
            let mut bad = bytes.clone();
            bad[at] ^= 0x10;
            let disk = holding(bad.clone());
            let error = Store::open(disk.clone(), 9).unwrap_err();
            assert!(
                matches!(error, StoreError::Corrupt { offset } if offset == HEADER as u64),
                "{at}: {error}"
            );
            assert_eq!(*disk.bytes.borrow(), bad);
        }
    }

    #[test]
    fn a_crash_while_creating_the_log_leaves_it_usable() {
        for len in 0..HEADER {
            let disk = holding(two_batches().0[..len].to_vec());
            Store::open(disk.clone(), 9)
                .unwrap()
                .0
                .append(&["x"])
                .unwrap();
            assert_eq!(records(&disk), [b"x"]);
        }
    }

    #[test]
    fn some_other_file_is_left_alone() {
        let disk = holding(b"#!/bin/sh\necho important\n".to_vec());
        assert!(matches!(
            Store::open(disk.clone(), 9),
            Err(StoreError::NotALog)
        ));
        assert!(disk.bytes.borrow().starts_with(b"#!/bin/sh"));
    }

    #[test]
    fn nothing_is_accepted_after_a_failed_save() {
        let disk = MemDisk::default();
        let (mut store, _) = Store::open(disk.clone(), 7).unwrap();
        *disk.fail_sync.borrow_mut() = true;
        assert!(matches!(store.append(&["x"]), Err(StoreError::Io(_))));
        *disk.fail_sync.borrow_mut() = false;
        assert!(matches!(store.append(&["y"]), Err(StoreError::MustReopen)));
    }

    #[test]
    fn an_oversized_batch_is_refused_without_harm() {
        let disk = MemDisk::default();
        let (mut store, _) = Store::open(disk.clone(), 7).unwrap();
        assert!(matches!(
            store.append(&[vec![0; MAX_BATCH]]),
            Err(StoreError::TooLarge)
        ));
        store.append(&["fine"]).unwrap();
        assert_eq!(records(&disk), [b"fine"]);
    }

    #[test]
    fn a_real_file_can_be_reopened_but_not_shared() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log");
        let (mut store, _) = Store::open(FileDisk::open(&path).unwrap(), 7).unwrap();
        store.append(&["kept"]).unwrap();
        assert_eq!(
            FileDisk::open(&path).unwrap_err().kind(),
            io::ErrorKind::ResourceBusy
        );
        drop(store);
        let (_, recovered) = Store::open(FileDisk::open(&path).unwrap(), 7).unwrap();
        assert_eq!(recovered.records, [b"kept"]);
    }

    proptest! {
        #[test]
        fn any_garbage_in_the_unfinished_write_is_dropped(
            batches in prop::collection::vec(prop::collection::vec(prop::collection::vec(any::<u8>(), 0..50), 1..4), 0..5),
            garbage in prop::collection::vec(any::<u8>(), 0..200),
        ) {
            let disk = MemDisk::default();
            let (mut store, _) = Store::open(disk.clone(), 7).unwrap();
            for batch in &batches {
                store.append(batch).unwrap();
            }
            disk.bytes.borrow_mut().extend(&garbage);
            prop_assert_eq!(records(&disk), batches.concat());
        }
    }
}
