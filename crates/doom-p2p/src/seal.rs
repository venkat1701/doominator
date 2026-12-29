//! What one device says is its latest, signed. Whoever hands it over, a
//! changed copy is refused, so teammates can pass each other's work along.

use doom_core::event::DeviceId;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const CONTEXT: &str = "doominator 2026-12 seal v1";
const SIGNATURE: usize = 64;
/// More than any team needs, and a limit on what one member can make others keep.
pub const MOST_PEOPLE: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seal {
    /// The project, so it cannot be replayed into another one.
    pub space: [u8; 32],
    pub device: DeviceId,
    /// Higher is newer. Only ever compared with the same device's.
    pub at: u64,
    /// The commits `log` and `work` point at.
    pub log: Option<String>,
    pub work: Option<String>,
    /// Everyone this device counts as the team, and everyone taken out of it.
    /// Both only grow, so all devices end up with the same team in any order.
    pub team: BTreeSet<DeviceId>,
    pub removed: BTreeSet<DeviceId>,
}

impl Seal {
    pub fn sign(&self, key: &SigningKey) -> Vec<u8> {
        let body = postcard::to_stdvec(self).expect("plain data always encodes");
        let signature = key.sign(&blake3::derive_key(CONTEXT, &body)).to_bytes();
        [&signature[..], &body].concat()
    }

    /// Nothing unless the device it names signed exactly this, for this project.
    pub fn open(bytes: &[u8], space: &[u8; 32]) -> Option<Self> {
        let (signature, body) = bytes.split_first_chunk::<SIGNATURE>()?;
        let seal: Self = postcard::from_bytes(body).ok()?;
        let small = seal.team.len() <= MOST_PEOPLE && seal.removed.len() <= MOST_PEOPLE;
        VerifyingKey::from_bytes(&seal.device.0)
            .ok()?
            .verify_strict(
                &blake3::derive_key(CONTEXT, body),
                &Signature::from_bytes(signature),
            )
            .ok()?;
        (small && seal.space == *space).then_some(seal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(key: &SigningKey) -> Seal {
        Seal {
            space: [1; 32],
            device: DeviceId(key.verifying_key().to_bytes()),
            at: 7,
            log: Some("aa".into()),
            work: None,
            team: BTreeSet::new(),
            removed: BTreeSet::new(),
        }
    }

    #[test]
    fn only_what_the_device_itself_signed_is_believed() {
        let (maya, arjun) = ([3, 4]).map(|n| SigningKey::from_bytes(&[n; 32])).into();
        let good = seal(&maya).sign(&maya);
        assert_eq!(Seal::open(&good, &[1; 32]), Some(seal(&maya)));
        // Passed on by someone who changed it, or made it up.
        let mut changed = good.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(Seal::open(&changed, &[1; 32]), None);
        assert_eq!(Seal::open(&seal(&maya).sign(&arjun), &[1; 32]), None);
        // Taken from another project.
        assert_eq!(Seal::open(&good, &[2; 32]), None);
        assert_eq!(Seal::open(&good[..40], &[1; 32]), None);
    }
}
