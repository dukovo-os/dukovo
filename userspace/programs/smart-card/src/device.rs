// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of the card readers, `/devices/keys/cardN`. The kernel passes a
//! reader's messages through them and knows nothing of what they say: one
//! `read` or `write` is one bulk transfer, and the requests are those of a
//! phone's file (radix-image(4)) with one more for the class descriptor.
//!
//! A file is root's alone and one program at a time has it open. Its holder
//! polls it: it is readable while a packet of the interrupt pipe waits, which
//! [`Device::slot_change`] takes.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use radix_abi::still_image::{CLASS_DESCRIPTOR, PACKET_MAX, TAKE_EVENT, TIME_LIMIT};
use sysapi::kernel;

use crate::Error;
use crate::ccid::{Pipe, Reader, SlotChange, slot_change};

/// Where the readers' files are.
pub const FOLDER: &str = "/devices/keys";

/// The most bytes that [`CLASS_DESCRIPTOR`] gives.
const DESCRIPTOR_MAX: usize = 72;

/// The longest a reader takes to accept a message.
const WRITE_LIMIT: Duration = Duration::from_secs(5);
/// The most events taken at once. The kernel holds 16.
const EVENTS_MAX: usize = 64;

/// The number of the reader that the file `name` is.
fn number(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("card")?;
    digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse().ok())?
}

/// The files of the readers that are plugged in, by their numbers.
///
/// # Errors
///
/// Why the folder could not be read. No folder means no readers.
pub fn list() -> io::Result<Vec<PathBuf>> {
    list_in(Path::new(FOLDER))
}

fn list_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut readers = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Some(number) = entry.file_name().to_str().and_then(number) {
            readers.push((number, entry.path()));
        }
    }
    readers.sort();
    Ok(readers.into_iter().map(|(_, path)| path).collect())
}

/// A reader's file, open.
#[derive(Debug)]
pub struct Device {
    file: File,
}

/// Opens the reader whose file is `path`.
///
/// # Errors
///
/// Why the file did not open (another program may have it), and what
/// [`Reader::new`] says of the reader.
pub fn open(path: &Path) -> Result<Reader<Device>, Error> {
    let (device, descriptor) = Device::open(path)?;
    Reader::new(device, &descriptor)
}

impl Device {
    /// Opens the file `path` and asks for the reader's class descriptor, for
    /// a caller that puts something of its own between it and the
    /// [`Reader`].
    ///
    /// # Errors
    ///
    /// Why the file did not open or did not say.
    pub fn open(path: &Path) -> io::Result<(Device, Vec<u8>)> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let device = Device { file };
        let mut descriptor = vec![0; DESCRIPTOR_MAX];
        let length = device.ask(CLASS_DESCRIPTOR, 0, &mut descriptor)?;
        descriptor.truncate(length);
        Ok((device, descriptor))
    }

    fn ask(&self, request: u32, argument: u64, bytes: &mut [u8]) -> io::Result<usize> {
        let count =
            kernel::control(&self.file, request, argument, bytes).map_err(kernel::io_error)?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    fn limit(&self, time: Duration) -> io::Result<()> {
        // A limit of 0 would be none.
        let milliseconds = u32::try_from(time.as_millis()).unwrap_or(u32::MAX).max(1);
        self.ask(TIME_LIMIT, milliseconds.into(), &mut []).map(drop)
    }

    /// What the interrupt pipe has said about the slot since it was last
    /// asked: the latest word, and whether any of it said the card changed.
    ///
    /// # Errors
    ///
    /// ENXIO once the reader is unplugged.
    pub fn slot_change(&self) -> io::Result<Option<SlotChange>> {
        let mut latest: Option<SlotChange> = None;
        let mut packet = [0; PACKET_MAX as usize];
        for _ in 0..EVENTS_MAX {
            let count = match self.ask(TAKE_EVENT, 0, &mut packet) {
                Ok(count) => count.min(packet.len()),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            };
            if let Some(mut change) = slot_change(&packet[..count]) {
                // A card that went out and in again is a changed card.
                change.changed |= latest.is_some_and(|earlier| earlier.changed);
                latest = Some(change);
            }
        }
        Ok(latest)
    }
}

impl AsFd for Device {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Pipe for Device {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        self.limit(WRITE_LIMIT)?;
        // The kernel takes a longer message in parts of whole packets, which
        // the reader sees as one.
        self.file.write_all(message)
    }

    fn read(&mut self, into: &mut [u8], until: Instant) -> io::Result<usize> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        self.limit(left)?;
        self.file.read(into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_are_the_card_files_in_the_order_of_their_numbers() {
        let folder = std::env::temp_dir().join(format!("smart-card-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["card10", "card2", "fido0", "card", "card+1", "cards"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        assert_eq!(list_in(&folder).unwrap(), [folder.join("card2"), folder.join("card10")]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(list_in(&folder).unwrap().is_empty());
    }
}
