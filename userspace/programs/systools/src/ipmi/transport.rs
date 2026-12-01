// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The BMC through `/devices/ipmi0`, with Linux's IPMI ABI, which the
//! kernel serves as Linux does and `sysapi::ipmi` speaks: a send does the
//! exchange and queues the response on the open file, `poll` says when it
//! can be received, and a receive takes it.

use std::fs::{File, OpenOptions};
use std::io;
use std::time::Duration;

use sysapi::ipmi;

use super::Transport;

/// Where the kernel shows the BMC's interface.
pub(crate) const PATH: &str = "/devices/ipmi0";

/// How long a response is waited for. The kernel sends a request within
/// 5 seconds or fails it.
const WAIT: Duration = Duration::from_secs(10);

/// An open `/devices/ipmi0`.
pub(crate) struct Device {
    file: File,
    next_id: i64,
}

impl Device {
    /// Opens the BMC's interface.
    ///
    /// # Errors
    ///
    /// If the file is missing (the machine has no BMC Dukovo reaches) or
    /// the caller may not open it.
    pub(crate) fn open() -> io::Result<Device> {
        Device::open_path(PATH)
    }

    /// Opens the BMC's interface for a program that shows the BMC when it
    /// may: `None` for a machine with no BMC that Dukovo reaches and for a
    /// caller the interface is not open to, which look alike to a person
    /// who is not an administrator.
    ///
    /// # Errors
    ///
    /// If the file is there and openable but the open fails otherwise.
    pub(crate) fn open_if_allowed() -> io::Result<Option<Device>> {
        match Device::open() {
            Ok(device) => Ok(Some(device)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn open_path(path: &str) -> io::Result<Device> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Device { file, next_id: 1 })
    }

    /// Waits for the response to be readable.
    fn wait(&self) -> io::Result<()> {
        if sysapi::poll::wait_readable(&self.file, WAIT)? {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::TimedOut, "the BMC did not answer"))
        }
    }
}

impl Transport for Device {
    fn request(&mut self, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<Vec<u8>> {
        if data.len() > ipmi::MESSAGE_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the request is too long"));
        }
        let id = self.next_id;
        self.next_id += 1;
        ipmi::send(&self.file, id, netfn, cmd, data)?;
        // Responses to requests that timed out earlier may be queued first.
        for _ in 0..16 {
            self.wait()?;
            let answer = ipmi::receive(&self.file)?;
            if answer.id == id {
                return Ok(answer.data);
            }
        }
        Err(io::Error::new(io::ErrorKind::InvalidData, "the BMC's answer never came"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_device_is_not_found() {
        let error = Device::open_path("/devices/no-such-ipmi").err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
