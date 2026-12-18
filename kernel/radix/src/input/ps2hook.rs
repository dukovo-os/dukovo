// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The PS/2 touchpad test hook: `/kernel/test/ps2-pad`, a file of a
//! kernel started with `selftest=ps2-pad`, which only boot tests do
//! (ADR 1138).
//!
//! QEMU has no Synaptics or Elantech touchpad, so the `input-ps2-pads`
//! boot test puts one of `radix_input::ps2pad::sim`'s simulated pads
//! behind the i8042's second port in place of QEMU's mouse, and the
//! thread that reads the port probes and reads it as it would a real one
//! (`super::ps2mouse`). What is written to the file:
//!
//! - a kind's name, as `synaptics-image` or `elantech-4`: that simulated
//!   pad stands in for the device and is probed;
//! - `play` and a stream's name, as `play two-fingers`: the simulated pad
//!   sends the stream, as its packets would come;
//! - `device`: the port is the device's again, and it is probed.
//!
//! A write ends once the thread has done it: a simulated pad's probe has
//! ended (its answers come at once), its stream has been read, or the
//! device has been asked its first question again, whose answers come
//! later. It fails with not_found for a kind or stream
//! that has no such name, with invalid_argument for `play` before a
//! simulated pad stands in, with not_supported when no thread reads the
//! port, and with an I/O error when the thread does not answer in
//! [`ANSWER_WAIT_NS`]. The file is the root's: mode 0200.

use core::any::Any;
use core::sync::atomic::{AtomicBool, Ordering};

use radix_input::ps2pad::sim::Kind;
use radix_klog::TextBuf;
use radix_vfs::{
    Access, Error, In, Kind as NodeKind, Node, NodeRef, Out, Result, Stat, mem, next_id,
};

use super::ps2mouse::{self, Answered, Ask, STREAM_NAME_MAX};

/// Whether `selftest=ps2-pad` asked for the file.
static ALLOWED: AtomicBool = AtomicBool::new(false);
/// How long a write waits for the thread: a probe, which waits for the
/// pad's answers, is far shorter.
const ANSWER_WAIT_NS: u64 = 5_000_000_000;
/// The longest thing written: `play` and a stream's name.
const WRITTEN_MAX: usize = "play ".len() + STREAM_NAME_MAX;

/// Allows the file, for `/kernel/test` to hold it: `selftest=ps2-pad`.
pub fn allow() {
    ALLOWED.store(true, Ordering::Release);
}

/// Whether the file is allowed.
pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Acquire)
}

/// The node of the file.
pub fn node() -> radix_vfs::Result<NodeRef> {
    Ok(mem::arc(Hook { id: next_id() })?)
}

struct Hook {
    id: u64,
}

impl Node for Hook {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o200 }
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: NodeKind::File,
            size: 0,
            allocated: 0,
            id: self.id,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn read(&self, _offset: u64, _out: &mut dyn Out) -> Result<usize> {
        Ok(0)
    }

    /// It holds nothing, so a cut to nothing, as a shell's `>` asks, is
    /// done at once, as on Linux's sysfs.
    fn set_size(&self, size: u64) -> Result<()> {
        if size == 0 { Ok(()) } else { Err(Error::NotSupported) }
    }

    fn write(&self, _offset: u64, data: &dyn In) -> Result<usize> {
        let len = data.len();
        // A line's end is allowed after the words, as `echo` writes it.
        let mut bytes = [0u8; WRITTEN_MAX + 1];
        let text = bytes.get_mut(..len).ok_or(Error::NameTooLong)?;
        data.get(0, text)?;
        let words = core::str::from_utf8(text).map_err(|_| Error::BadName)?;
        let ask = asked(words.strip_suffix('\n').unwrap_or(words))?;
        match ps2mouse::ask(ask, ANSWER_WAIT_NS) {
            Some(Answered::Done) => Ok(len),
            Some(Answered::NoSuchStream) => Err(Error::NotFound),
            Some(Answered::NotSimulating) => Err(Error::InvalidArgument),
            None if ps2mouse::reading() => Err(Error::Io),
            None => Err(Error::NotSupported),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// What `words` ask the thread to do.
fn asked(words: &str) -> Result<Ask> {
    if words == "device" {
        return Ok(Ask::GiveBack);
    }
    if let Some(name) = words.strip_prefix("play ") {
        if name.len() > STREAM_NAME_MAX {
            return Err(Error::NameTooLong);
        }
        let mut stream = TextBuf::<STREAM_NAME_MAX>::new();
        stream.push_str(name);
        return Ok(Ask::Play(stream));
    }
    Kind::named(words).map(Ask::Simulate).ok_or(Error::NotFound)
}
