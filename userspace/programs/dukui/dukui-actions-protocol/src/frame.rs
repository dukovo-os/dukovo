// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Messages on a stream: each is four bytes of length, the lowest first,
//! and that many bytes of JSON.
//!
//! [`Frames`] takes the stream's bytes as they come and gives the messages
//! they hold. It keeps no more than one frame's worth beyond them, and
//! nothing after a [`Fault`]: what is read then is of no known place in
//! the stream, so the connection ends.

use std::fmt;
use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The most bytes of one message. A longer answer is the app's to refuse,
/// in words the client can act on.
pub const FRAME_MAX: usize = 4 << 20;

/// How many bytes say a message's length.
const LENGTH: usize = 4;

/// What ends a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A message is longer than [`FRAME_MAX`]: this many bytes.
    Long(usize),
    /// A message does not read, and why.
    Unread(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Long(bytes) => {
                write!(f, "a message of {bytes} bytes, and at most {FRAME_MAX} are taken")
            }
            Fault::Unread(why) => write!(f, "a message that does not read: {why}"),
        }
    }
}

impl std::error::Error for Fault {}

/// The bytes of `message`, to be written as they are.
///
/// # Errors
///
/// [`Fault::Long`] for one longer than the other side takes.
pub fn frame(message: &impl Serialize) -> Result<Vec<u8>, Fault> {
    let mut bytes = vec![0; LENGTH];
    serde_json::to_writer(&mut bytes, message).map_err(|err| Fault::Unread(err.to_string()))?;
    let length = bytes.len() - LENGTH;
    let said = u32::try_from(length).ok().filter(|_| length <= FRAME_MAX);
    bytes[..LENGTH].copy_from_slice(&said.ok_or(Fault::Long(length))?.to_le_bytes());
    Ok(bytes)
}

/// The messages of type `M` in a stream's bytes.
#[derive(Debug)]
pub struct Frames<M> {
    /// What was read and not given yet.
    kept: Vec<u8>,
    /// How much of the start of `kept` was given already.
    given: usize,
    of: PhantomData<fn() -> M>,
}

impl<M> Default for Frames<M> {
    fn default() -> Frames<M> {
        Frames { kept: Vec::new(), given: 0, of: PhantomData }
    }
}

impl<M: DeserializeOwned> Frames<M> {
    /// Takes the next bytes of the stream.
    pub fn take(&mut self, bytes: &[u8]) {
        self.kept.drain(..self.given);
        self.given = 0;
        self.kept.extend_from_slice(bytes);
    }

    /// The next whole message, if it is there.
    ///
    /// # Errors
    ///
    /// A [`Fault`], after which there is no next one.
    pub fn message(&mut self) -> Result<Option<M>, Fault> {
        let rest = &self.kept[self.given..];
        let Some((length, rest)) = rest.split_first_chunk::<LENGTH>() else { return Ok(None) };
        let length = u32::from_le_bytes(*length) as usize;
        if length > FRAME_MAX {
            return Err(Fault::Long(length));
        }
        let Some(message) = rest.get(..length) else { return Ok(None) };
        let read = serde_json::from_slice(message).map_err(|err| Fault::Unread(err.to_string()))?;
        self.given += LENGTH + length;
        Ok(Some(read))
    }
}
