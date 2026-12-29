//! Signed, immutable facts. An [`Event`] value always has a valid signature:
//! it was signed here, verified on arrival, or verified before it was saved.

use crate::area::Area;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Keeps these hashes apart from any other use of BLAKE3, and versions them.
const ID_CONTEXT: &str = "doominator 2026-12 event id v1";
const SIGNATURE_SIZE: usize = 64;

/// Largest accepted event, in bytes.
pub const MAX_SIZE: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EventId(pub [u8; 32]);

/// A device's public key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub [u8; 32]);

/// The team space an event belongs to, so it cannot be replayed into another.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SpaceId(pub [u8; 32]);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Payload {
    /// Something that happened, for others to read.
    Activity { text: String },
    /// The author agrees to a memory version.
    Approve { version: EventId },
    /// A proposed memory. `replaces` names the versions it builds on; none
    /// means a new item. It takes effect once someone in `needs` other
    /// than the author agrees, or at once when there is nobody else.
    Memory {
        replaces: BTreeSet<EventId>,
        needs: BTreeSet<DeviceId>,
        text: String,
    },
    /// A claim made without asking the server, so it is only provisional.
    Claim { area: Area },
    /// The author gives up one of their provisional claims.
    Release { claim: EventId },
    /// A device joined; `who` is the name of the person using it.
    Hello { who: String },
    /// One agent's message to another about code they both touch.
    Say {
        to: DeviceId,
        act: Act,
        /// The pieces of code it is about, as `path#name`.
        about: BTreeSet<String>,
        text: String,
    },
    /// The author does not agree to a proposed memory. Someone else who was
    /// asked still can, unless it is the proposer taking it back.
    Decline { version: EventId },
}

/// What a message does. Replies name the message they answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    /// "I have finished my side." Needs no answer.
    Tell,
    /// One side writes the shared code for both; `mine` when the author does.
    Propose {
        mine: bool,
    },
    Accept(EventId),
    Counter {
        of: EventId,
        mine: bool,
    },
    /// A question that needs no clash, and its one answer.
    Ask,
    Answer(EventId),
    /// Agents should not settle this: the people decide.
    People(Option<EventId>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub space: SpaceId,
    pub author: DeviceId,
    /// The author's previous event, and this event's place in their sequence.
    pub prev: Option<EventId>,
    pub seq: u64,
    /// The newest events the author had seen.
    pub parents: BTreeSet<EventId>,
    pub payload: Payload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    id: EventId,
    body: Body,
    signature: [u8; SIGNATURE_SIZE],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    #[error("event is larger than {MAX_SIZE} bytes")]
    TooLarge,
    #[error("event bytes are malformed or not in canonical form")]
    Malformed,
    #[error("signature does not match the author and content")]
    BadSignature,
    #[error("event belongs to a different space")]
    WrongSpace,
    #[error("event does not follow its author's previous event")]
    BrokenChain,
}

impl Event {
    pub fn sign(key: &SigningKey, body: Body) -> Result<Self, Invalid> {
        if key.verifying_key().to_bytes() != body.author.0 {
            return Err(Invalid::BadSignature);
        }
        let encoded = encode(&body);
        if SIGNATURE_SIZE + encoded.len() > MAX_SIZE {
            return Err(Invalid::TooLarge);
        }
        let id = id_of(&encoded);
        let signature = key.sign(&id.0).to_bytes();
        Ok(Self {
            id,
            body,
            signature,
        })
    }

    /// Decode and verify bytes from another device.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Invalid> {
        let event = Self::from_saved_bytes(bytes)?;
        VerifyingKey::from_bytes(&event.body.author.0)
            .and_then(|key| {
                key.verify_strict(&event.id.0, &Signature::from_bytes(&event.signature))
            })
            .map_err(|_| Invalid::BadSignature)?;
        Ok(event)
    }

    /// Decode bytes this device verified before saving them. Skips only the
    /// signature check, which would dominate the time it takes to restart.
    /// Never use it for bytes from anywhere else.
    pub fn from_saved_bytes(bytes: &[u8]) -> Result<Self, Invalid> {
        if bytes.len() > MAX_SIZE {
            return Err(Invalid::TooLarge);
        }
        let (signature, encoded) = bytes
            .split_first_chunk::<SIGNATURE_SIZE>()
            .ok_or(Invalid::Malformed)?;
        let body: Body = postcard::from_bytes(encoded).map_err(|_| Invalid::Malformed)?;
        // One event must have one encoding, or its id would not be unique.
        if encode(&body) != encoded {
            return Err(Invalid::Malformed);
        }
        Ok(Self {
            id: id_of(encoded),
            body,
            signature: *signature,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        [&self.signature[..], &encode(&self.body)].concat()
    }

    pub fn id(&self) -> EventId {
        self.id
    }

    pub fn body(&self) -> &Body {
        &self.body
    }
}

fn encode(body: &Body) -> Vec<u8> {
    postcard::to_stdvec(body).expect("encoding to memory cannot fail")
}

fn id_of(encoded: &[u8]) -> EventId {
    EventId(blake3::derive_key(ID_CONTEXT, encoded))
}

fn short_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    bytes[..4].iter().try_for_each(|b| write!(f, "{b:02x}"))
}

impl fmt::Debug for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        short_hex(f, &self.0)
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        short_hex(f, &self.0)
    }
}

impl fmt::Debug for SpaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        short_hex(f, &self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    fn body(text: &str) -> Body {
        Body {
            space: SpaceId([1; 32]),
            author: DeviceId(key().verifying_key().to_bytes()),
            prev: None,
            seq: 1,
            parents: BTreeSet::new(),
            payload: Payload::Activity { text: text.into() },
        }
    }

    #[test]
    fn an_event_survives_encoding() {
        let event = Event::sign(&key(), body("hello")).unwrap();
        assert_eq!(Event::from_bytes(&event.to_bytes()), Ok(event));
    }

    #[test]
    fn changing_any_byte_is_detected() {
        let bytes = Event::sign(&key(), body("hi")).unwrap().to_bytes();
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 1;
            assert!(
                Event::from_bytes(&bad).is_err(),
                "byte {i} was not protected"
            );
        }
    }

    #[test]
    fn signing_as_someone_else_is_refused() {
        let other = SigningKey::from_bytes(&[8; 32]);
        assert_eq!(Event::sign(&other, body("hi")), Err(Invalid::BadSignature));
    }

    #[test]
    fn extra_bytes_are_refused_so_one_event_has_one_encoding() {
        let mut bytes = Event::sign(&key(), body("hi")).unwrap().to_bytes();
        bytes.push(0);
        assert_eq!(Event::from_bytes(&bytes), Err(Invalid::Malformed));
    }

    #[test]
    fn oversized_events_are_refused() {
        assert_eq!(
            Event::sign(&key(), body(&"x".repeat(MAX_SIZE))),
            Err(Invalid::TooLarge)
        );
        assert_eq!(
            Event::from_bytes(&vec![0; MAX_SIZE + 1]),
            Err(Invalid::TooLarge)
        );
    }
}
