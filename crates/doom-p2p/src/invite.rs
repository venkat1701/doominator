//! The link one person sends another.

use serde::{Deserialize, Serialize};

const START: &str = "doom1-";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    /// The device that made it. Dialling a device also proves it is that one.
    pub host: [u8; 32],
    pub secret: [u8; 16],
    /// The team's own relay, when it has one.
    pub relay: Option<String>,
}

impl Invite {
    pub fn link(&self) -> String {
        let bytes = postcard::to_stdvec(self).expect("plain data always encodes");
        START.to_owned() + &crate::hex(&bytes)
    }

    pub fn read(link: &str) -> Option<Self> {
        let text = link.trim().strip_prefix(START)?;
        postcard::from_bytes(&crate::unhex(text)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_survives_being_sent_and_a_cut_one_is_refused() {
        let invite = Invite {
            host: [9; 32],
            secret: [7; 16],
            relay: Some("https://relay.example".into()),
        };
        let link = invite.link();
        assert_eq!(Invite::read(&format!(" {link}\n")), Some(invite));
        assert_eq!(Invite::read(&link[..link.len() - 3]), None);
        assert_eq!(Invite::read("doom1-é"), None);
        assert_eq!(Invite::read("https://example.com"), None);
    }
}
