// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app captures of the screen (ADR 1274, dukovo-capture(7)): how a
//! platform is asked for it, and what it tells of it.
//!
//! The app asks with [`crate::Platform::capture`], and the window server has
//! the person pick, if they did something in the app a moment ago. What comes
//! of it arrives as [`Event::Capture`](crate::Event::Capture) until
//! [`Told::Ended`]. The app gives each frame back through its [`Link`], from
//! whatever thread read it: one that keeps two is given no more.

use std::fmt::{self, Debug};
use std::io;
use std::sync::Arc;

pub mod pretend;

pub use window_protocols::capture::{Asks, How, Kind, Pointer, RATE_MOST, Reason, is_token};

/// What an app wants captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wants {
    /// What the person picks.
    Pick(Asks),
    /// What they picked before, streamed again.
    Again {
        /// What stands for it, which has the form of a token.
        token: String,
        /// Where the pointer is.
        pointer: Pointer,
        /// How many frames a second it wants at the most, or 0 for as many
        /// as the screen shows.
        max_rate: u32,
    },
}

/// What a platform tells of one capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The person picked.
    Chosen {
        /// What kind they picked.
        source: Kind,
        /// What has the same streamed again: empty for a picture.
        token: String,
    },
    /// The frames are in this memory from now on.
    Memory(SharedMemory),
    /// The next frame has changed in this area: x, y, width, height.
    Changed([u32; 4]),
    /// The pointer is there in the next frame, or not in it.
    Pointer(Option<(i32, i32)>),
    /// A frame, which is given back with [`Link::release`].
    Frame(Frame),
    /// There are no more frames, and nothing more is told.
    Ended(Reason),
}

/// Where a frame is in the memory, and when it showed: rows of blue, green,
/// red and cover, a byte each, in sRGB, the colors multiplied by the cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its number, to give it back.
    pub number: u32,
    /// Where it begins in the memory, in bytes.
    pub offset: u32,
    /// Its width and height in pixels.
    pub size: (u32, u32),
    /// How many bytes a row has.
    pub stride: u32,
    /// The time it shows, in nanoseconds of the monotonic clock.
    pub time_ns: u64,
}

/// Memory that the window server draws in and the app reads.
pub trait Memory: Debug + Send + Sync {
    /// Reads the bytes from `from` on until `into` is full.
    ///
    /// # Errors
    ///
    /// When the memory has no such bytes.
    fn read(&self, into: &mut [u8], from: u64) -> io::Result<()>;
}

#[cfg(unix)]
impl Memory for std::fs::File {
    fn read(&self, into: &mut [u8], from: u64) -> io::Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(self, into, from)
    }
}

/// The memory of a capture, as its frames share it.
#[derive(Clone)]
pub struct SharedMemory(pub Arc<dyn Memory>);

impl Debug for SharedMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl PartialEq for SharedMemory {
    /// Whether they are the same memory.
    fn eq(&self, other: &SharedMemory) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SharedMemory {}

/// The app's end of a capture, for any of its threads. What it asks of a
/// window server that is gone goes nowhere.
pub trait Link: Debug + Send + Sync {
    /// Gives the frame `number` back, which the app reads no more.
    fn release(&self, number: u32);

    /// Ends the capture, or takes back the question what to capture.
    fn stop(&self);
}
