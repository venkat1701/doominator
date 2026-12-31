//! Direct, encrypted links between teammates' computers.

mod background;
mod folder;
mod invite;
mod node;
mod program;
mod seal;
mod wire;

pub use background::{alone, erase, pipe, serve};
pub use folder::{Asking, Folder, NOT_OURS};
pub use invite::{Invite, Mark};
pub use node::{Contact, Join, Status, run};
pub use program::git;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Res<T> = Result<T, Error>;

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: &u8| char::from(*b).to_digit(16);
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let byte = |[a, b]: &[u8; 2]| u8::try_from(digit(a)? * 16 + digit(b)?).ok();
    rest.is_empty().then(|| pairs.iter().map(byte).collect())?
}
