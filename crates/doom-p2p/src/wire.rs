//! What two computers say to each other. One question and its answer to a stream.

use crate::Res;
use doom_core::event::DeviceId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MOST: u32 = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    /// I have your link. May I join?
    Join {
        secret: [u8; 16],
        name: String,
        space: [u8; 32],
        /// Answer only once someone has decided, or after a while.
        patient: bool,
    },
    /// Tell me when you have something newer than this.
    Newer { than: BTreeMap<DeviceId, u64> },
    /// The rest of this stream is Git's.
    Fetch,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Answer {
    /// Nobody has said yes or no yet.
    Wait,
    Welcome,
    Same,
    News,
    No(NoReason),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum NoReason {
    BadLink,
    OtherProject,
    NotInTeam,
}

pub async fn tell(to: &mut (impl AsyncWrite + Unpin), what: &impl Serialize) -> Res<()> {
    let bytes = postcard::to_stdvec(what)?;
    to.write_u32(u32::try_from(bytes.len())?).await?;
    Ok(to.write_all(&bytes).await?)
}

pub async fn hear<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin)) -> Res<T> {
    let size = from.read_u32().await?;
    if size > MOST {
        return Err("a message that is too long".into());
    }
    let mut bytes = vec![0; usize::try_from(size)?];
    from.read_exact(&mut bytes).await?;
    Ok(postcard::from_bytes(&bytes)?)
}
