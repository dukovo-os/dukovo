// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys that are plugged in, as their files `/devices/keys/fidoN` pass
//! their reports: a write sends one, and those that come are events, which
//! `poll` tells of. The files are root's, and one program at a time has one
//! open. The kernel knows nothing of CTAP (ADR 0988).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Instant;

use radix_abi::still_image::{ABOUT, PACKET_MAX, StillImageAbout, TAKE_EVENT, TIME_LIMIT};
use sysapi::kernel;
use sysapi::poll::{PollFd, poll_until};

use crate::hid::{PROMPT, REPORT, Reports};

/// The folder of the keys' files.
const FOLDER: &str = "/devices/keys";

/// The names of the keys that are plugged in, such as `fido0`, the lowest
/// number first.
///
/// # Errors
///
/// If the folder cannot be read. A system without it has no keys.
pub fn list() -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(FOLDER) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut keys = Vec::new();
    for entry in entries {
        if let Ok(name) = entry?.file_name().into_string()
            && let Some(number) = number(&name)
        {
            keys.push((number, name));
        }
    }
    keys.sort_unstable();
    Ok(keys.into_iter().map(|(_, name)| name).collect())
}

/// The number of the key called `name`, if that is what a key is called.
fn number(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("fido")?;
    // `parse` would take a sign.
    digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse().ok())?
}

/// A key that is plugged in, and open.
#[derive(Debug)]
pub struct Device {
    file: File,
}

impl Device {
    /// Opens the key called `name`, as [`list`] gives it.
    ///
    /// # Errors
    ///
    /// `NotFound` for what is no key's name or no key that is there, EBUSY
    /// while another program has it, and `InvalidData` for one whose reports
    /// are not of 64 bytes.
    pub fn open(name: &str) -> io::Result<Device> {
        if number(name).is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let file = OpenOptions::new().read(true).write(true).open(format!("{FOLDER}/{name}"))?;
        let mut about = [0; StillImageAbout::SIZE];
        kernel::control(&file, ABOUT, 0, &mut about).map_err(kernel::io_error)?;
        let at = StillImageAbout::OFFSET_PACKET_OUT;
        if usize::from(u16::from_le_bytes([about[at], about[at + 1]])) != REPORT {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "reports are not of 64 bytes"));
        }
        // A key that takes no report must not hold the writer for good.
        let limit = u64::try_from(PROMPT.as_millis()).unwrap_or(u64::MAX);
        kernel::control(&file, TIME_LIMIT, limit, &mut []).map_err(kernel::io_error)?;
        Ok(Device { file })
    }
}

/// For a caller that waits for something else besides the key's reports.
impl AsFd for Device {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Reports for Device {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        // One write is one report, so a short one cannot be made up for.
        if self.file.write(report)? == REPORT {
            Ok(())
        } else {
            Err(io::ErrorKind::WriteZero.into())
        }
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        let mut packet = [0; PACKET_MAX as usize];
        loop {
            match kernel::control(&self.file, TAKE_EVENT, 0, &mut packet).map_err(kernel::io_error)
            {
                Ok(count) => {
                    let report = usize::try_from(count).ok().and_then(|count| packet.get(..count));
                    return match report.and_then(|report| report.try_into().ok()) {
                        Some(report) => Ok(Some(report)),
                        None => Err(io::ErrorKind::InvalidData.into()),
                    };
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(err) => return Err(err),
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            let mut fds = [PollFd::new(self.file.as_fd(), libc::POLLIN)];
            match poll_until(&mut fds, Some(until)) {
                Ok(_) => {}
                // A signal is not the caller's word that the answer is not
                // wanted, which the trait gives the same kind of error.
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_keys_name_opens_a_file() {
        assert_eq!(number("fido0"), Some(0));
        assert_eq!(number("fido12"), Some(12));
        for other in
            ["fido", "fido+1", "fido-1", "fido1/..", "card0", "../fido0", "fido99999999999"]
        {
            assert_eq!(number(other), None, "{other}");
            let err = Device::open(other).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound, "{other}");
        }
    }
}
