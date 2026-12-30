//! The link one person sends another.

/// Enough of a project's id to find a copy of it.
pub type Mark = [u8; 4];

const START: &str = "doom1-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// The device that made it. Dialling a device also proves it is that one.
    pub host: [u8; 32],
    pub secret: [u8; 16],
    /// The team's own relay, when it has one.
    pub relay: Option<String>,
    /// Which project it is for. Links from before 0.1.3 don't say.
    pub project: Option<Mark>,
}

/// What every version reads. The mark follows it, where older ones don't look.
type First = ([u8; 32], [u8; 16], Option<String>);

impl Invite {
    pub fn link(&self) -> String {
        let first: First = (self.host, self.secret, self.relay.clone());
        let mut bytes = postcard::to_stdvec(&first).expect("plain data always encodes");
        bytes.extend(self.project.iter().flatten());
        START.to_owned() + &crate::hex(&bytes)
    }

    pub fn read(link: &str) -> Option<Self> {
        let text = link.trim().strip_prefix(START)?;
        let bytes = crate::unhex(text)?;
        let ((host, secret, relay), rest): (First, _) = postcard::take_from_bytes(&bytes).ok()?;
        let project = match rest {
            [] => None,
            rest => Some(rest.try_into().ok()?),
        };
        Some(Self {
            host,
            secret,
            relay,
            project,
        })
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
            project: Some([1, 2, 3, 4]),
        };
        let link = invite.link();
        assert_eq!(Invite::read(&format!(" {link}\n")), Some(invite.clone()));
        // Older versions stop before the mark, and their links have none.
        let old = &link[..link.len() - 8];
        let known = Invite::read(old).unwrap();
        assert_eq!((known.project, known.secret), (None, invite.secret));
        assert_eq!(Invite::read(&link[..link.len() - 2]), None);
        assert_eq!(Invite::read(&link[..link.len() - 3]), None);
        assert_eq!(Invite::read("doom1-é"), None);
        assert_eq!(Invite::read("https://example.com"), None);
    }
}
