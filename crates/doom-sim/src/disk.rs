//! A disk that forgets, scrambles or half-keeps whatever was not synced.

use crate::rng::Rng;
use doom_store::Disk;
use std::cell::RefCell;
use std::io;
use std::rc::Rc;

/// Drives write whole sectors, so damage comes in pieces of this size.
const SECTOR: usize = 64;

#[derive(Debug, Default)]
struct Inner {
    /// What a power cut cannot take away.
    safe: Vec<u8>,
    /// What the running program sees.
    seen: Vec<u8>,
    /// The power fails at this many operations from now.
    fuse: Option<usize>,
    /// Sabotage: say that data is safe without saving it.
    lies: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SimDisk(Rc<RefCell<Inner>>);

impl SimDisk {
    pub fn new(lies: bool) -> Self {
        Self(Rc::new(RefCell::new(Inner {
            lies,
            ..Inner::default()
        })))
    }

    pub fn fail_after(&self, operations: usize) {
        self.0.borrow_mut().fuse = Some(operations);
    }

    /// Cut the power: keep what was safe, and some mixture of the rest.
    pub fn crash(&self, rng: &mut Rng) {
        let mut disk = self.0.borrow_mut();
        disk.fuse = None;
        let shared = disk
            .safe
            .iter()
            .zip(&disk.seen)
            .take_while(|(a, b)| a == b)
            .count();
        let shrank = shared < disk.safe.len();
        if shrank && rng.chance(50) {
            disk.seen = disk.safe.clone(); // the cut itself was lost
        } else {
            let extra = disk.seen.len() - shared;
            let kept = if extra == 0 { 0 } else { rng.below(extra + 1) };
            disk.seen.truncate(shared + kept);
            for sector in disk.seen[shared..].chunks_mut(SECTOR) {
                match rng.below(6) {
                    0 => sector.fill(0),
                    1 => sector.iter_mut().for_each(|b| *b = rng.next() as u8),
                    _ => {}
                }
            }
        }
        disk.safe = disk.seen.clone();
    }

    fn step(&self) -> io::Result<()> {
        let mut disk = self.0.borrow_mut();
        match &mut disk.fuse {
            Some(0) => Err(io::Error::other("the power failed")),
            Some(left) => {
                *left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl Disk for SimDisk {
    fn read_all(&mut self) -> io::Result<Vec<u8>> {
        self.step()?;
        Ok(self.0.borrow().seen.clone())
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        // The write may be under way when the power fails.
        self.0.borrow_mut().seen.extend(bytes);
        self.step()
    }

    fn sync(&mut self) -> io::Result<()> {
        self.step()?;
        let mut disk = self.0.borrow_mut();
        if !disk.lies {
            disk.safe = disk.seen.clone();
        }
        Ok(())
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.step()?;
        self.0.borrow_mut().seen.truncate(len as usize);
        Ok(())
    }
}
