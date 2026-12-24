// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd itself answers on the FUSE connection of a served folder:
//! the kernel's first questions, before there is a server, and the calls
//! that a server left behind, or that come while none is to be started.
//!
//! The folder stands in the root of the person's view, and much looks at
//! what is there: `ls -l /`, a path being completed, a file manager. The
//! kernel keeps what it is told of the folder itself for good, so none of
//! that starts the server: a look into the folder does.
//!
//! The kernel's side of the protocol is `kernel/fs/fuse`. All numbers are
//! little-endian.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use file_work::served::DATA_MAX;
use radix_abi::directory::{self, FileStatus, PathFlags};
use sysapi::poll;

use crate::sys::SYS;

/// The bytes read at once, the fewest the kernel takes a read with. It
/// fails a call with more than that itself.
const REQUEST_MAX: usize = 8192;

/// A request's header: its length, its operation, its number, the node, and
/// who asks.
const HEADER: usize = 40;

/// The bit in the number of a request that a server read and did not answer.
const RESENT: u64 = 1 << 63;

/// The notification that asks for such requests once more.
const NOTIFY_RESEND: i32 = 7;

/// The most requests failed in one go, so that somebody who asks without
/// end holds up nobody else.
const FAILED_AT_ONCE: usize = 64;

/// How long the kernel's first questions may take. Nothing but the kernel
/// takes part in them.
const FIRST_WAIT: Duration = Duration::from_secs(5);

/// The operations that matter here.
mod op {
    pub const FORGET: u32 = 2;
    pub const GETATTR: u32 = 3;
    pub const INIT: u32 = 26;
    pub const INTERRUPT: u32 = 36;
    pub const BATCH_FORGET: u32 = 42;
}

/// A request, as far as authd reads one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Request {
    operation: u32,
    number: u64,
}

impl Request {
    fn read(bytes: &[u8]) -> Option<Request> {
        let header = bytes.get(..HEADER)?;
        let operation = u32::from_le_bytes(header[4..8].try_into().ok()?);
        let number = u64::from_le_bytes(header[8..16].try_into().ok()?);
        Some(Request { operation, number })
    }

    /// Whether somebody waits for its answer.
    fn is_answered(self) -> bool {
        !matches!(self.operation, op::FORGET | op::BATCH_FORGET | op::INTERRUPT)
    }
}

/// An answer to request `number`: `error` as a negative number, or 0 and
/// what it asked for.
fn answer(number: u64, error: i32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(16 + body.len()).unwrap_or(u32::MAX);
    let mut bytes = length.to_le_bytes().to_vec();
    bytes.extend_from_slice(&error.to_le_bytes());
    bytes.extend_from_slice(&number.to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

/// The answer to `INIT`: protocol 7.31, reads and writes of [`DATA_MAX`],
/// and modes that the kernel has masked.
fn first_answer() -> [u8; 64] {
    const FLAGS: u32 = 1 << 5 | 1 << 6 | 1 << 22;
    const PAGE: u32 = 4096;
    let mut body = [0; 64];
    let words = [(0, 7), (4, 31), (12, FLAGS), (20, DATA_MAX), (24, 1), (28, DATA_MAX / PAGE)];
    for (at, word) in words {
        body[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
    }
    body
}

/// The answer to `GETATTR` of the folder: a directory that only the person
/// may list and nobody may write in, `made` then, for as long as it stands.
fn folder_is((uid, gid): (u32, u32), made: SystemTime) -> [u8; 104] {
    const MODE: u32 = 0o040_500;
    let made = made.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let mut body = [0; 104];
    body[..8].copy_from_slice(&u64::MAX.to_le_bytes());
    // Its number, the root's.
    body[16..24].copy_from_slice(&1_u64.to_le_bytes());
    for at in [40, 48, 56] {
        body[at..at + 8].copy_from_slice(&made.to_le_bytes());
    }
    let words = [(76, MODE), (80, 2), (84, uid), (88, gid), (96, 4096)];
    for (at, word) in words {
        body[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
    }
    body
}

/// Reads the next request, if one is there.
fn next(mut connection: &File) -> io::Result<Option<Request>> {
    if !poll::wait_readable(connection, Duration::ZERO)? {
        return Ok(None);
    }
    let mut buffer = [0; REQUEST_MAX];
    let length = connection.read(&mut buffer)?;
    Ok(Request::read(&buffer[..length]))
}

/// Answers the kernel's first questions about the folder of `owner`, whose
/// root is `root`: `INIT`, what the folder is, and whether its files have
/// extended attributes, which they do not. A connection that this fails
/// with is of no use: the caller lets go of it.
///
/// # Errors
///
/// What the connection fails with, and `ErrorKind::TimedOut` when the
/// kernel asks nothing.
pub(super) fn begin(connection: &File, root: &OwnedFd, owner: (u32, u32)) -> io::Result<()> {
    // A look at the folder waits for its answers, so another thread has it.
    // It ends once it has them, or with the connection.
    let root = root.try_clone()?;
    let look = thread::spawn(move || {
        let slot = sysapi::kernel::slot_of(&root);
        let (mut status, mut value) = ([0; FileStatus::SIZE], [0; 64]);
        let looked = directory::stat(&SYS, slot, b".", PathFlags::NONE, &mut status);
        let name = b"user.none";
        let _ = directory::get_attribute(&SYS, slot, b".", PathFlags::NONE, name, &mut value);
        looked
    });
    let (made, since) = (SystemTime::now(), Instant::now());
    let mut to = connection;
    while !look.is_finished() {
        if since.elapsed() > FIRST_WAIT {
            return Err(io::ErrorKind::TimedOut.into());
        }
        poll::wait_readable(connection, Duration::from_millis(1))?;
        let Some(request) = next(connection)? else { continue };
        let answer = match request.operation {
            op::INIT => answer(request.number, 0, &first_answer()),
            op::GETATTR => answer(request.number, 0, &folder_is(owner, made)),
            _ if !request.is_answered() => continue,
            _ => answer(request.number, -libc::ENOSYS, &[]),
        };
        to.write_all(&answer)?;
    }
    let looked = look.join().map_err(|_| io::Error::other("the look at it ended"))?;
    looked.map_err(sysapi::kernel::io_error)
}

/// Queues the requests that a server read and did not answer once more,
/// before all others, for the next server.
pub(super) fn resend(mut connection: &File) -> io::Result<()> {
    connection.write_all(&answer(0, NOTIFY_RESEND, &[]))
}

/// Fails each call that a server took and did not answer. It may have done
/// any part of them, so none is done again.
pub(super) fn fail_taken(connection: &File) -> io::Result<()> {
    resend(connection)?;
    while let Some(request) = next(connection)? {
        if request.number & RESENT == 0 {
            // The first that no server had: it goes back to its place.
            return resend(connection);
        }
        fail(connection, request)?;
    }
    Ok(())
}

/// Fails the calls that wait, while no server is to be started for them.
pub(super) fn fail_waiting(connection: &File) -> io::Result<()> {
    for _ in 0..FAILED_AT_ONCE {
        let Some(request) = next(connection)? else { break };
        fail(connection, request)?;
    }
    Ok(())
}

fn fail(mut connection: &File, request: Request) -> io::Result<()> {
    if !request.is_answered() {
        return Ok(());
    }
    match connection.write_all(&answer(request.number, -libc::EIO, &[])) {
        // Whoever asked waits no longer.
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(operation: u32, number: u64) -> Vec<u8> {
        let mut bytes = 40_u32.to_le_bytes().to_vec();
        bytes.extend_from_slice(&operation.to_le_bytes());
        bytes.extend_from_slice(&number.to_le_bytes());
        bytes.resize(HEADER, 0);
        bytes
    }

    /// A connection's two ends: authd's, and the kernel's.
    fn pair() -> (File, std::os::unix::net::UnixDatagram) {
        let (ours, kernels) = std::os::unix::net::UnixDatagram::pair().unwrap();
        kernels.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        (File::from(OwnedFd::from(ours)), kernels)
    }

    /// The numbers and errors of what the kernel is answered.
    fn answered(kernels: &std::os::unix::net::UnixDatagram) -> Vec<(u64, i32)> {
        let mut buffer = [0; 256];
        std::iter::from_fn(|| {
            let length = kernels.recv(&mut buffer).ok()?;
            assert_eq!(buffer[..4], u32::try_from(length).unwrap().to_le_bytes());
            let error = i32::from_le_bytes(buffer[4..8].try_into().unwrap());
            Some((u64::from_le_bytes(buffer[8..16].try_into().unwrap()), error))
        })
        .collect()
    }

    #[test]
    fn what_a_server_took_fails_and_what_came_after_waits_for_the_next() {
        let (connection, kernels) = pair();
        for (operation, number) in
            [(op::GETATTR, RESENT | 2), (op::FORGET, RESENT | 4), (15, RESENT | 6), (15, 8)]
        {
            kernels.send(&request(operation, number)).unwrap();
        }
        fail_taken(&connection).unwrap();
        // It asks for them, fails the two that somebody waits for, and
        // gives back the one that it should not have taken.
        assert_eq!(
            answered(&kernels),
            [
                (0, NOTIFY_RESEND),
                (RESENT | 2, -libc::EIO),
                (RESENT | 6, -libc::EIO),
                (0, NOTIFY_RESEND)
            ]
        );
    }

    #[test]
    fn calls_that_no_server_comes_for_fail_and_not_all_in_one_go() {
        let (connection, kernels) = pair();
        for number in 0..3 {
            kernels.send(&request(15, number)).unwrap();
        }
        fail_waiting(&connection).unwrap();
        let failed: Vec<_> = (0..3).map(|number| (number, -libc::EIO)).collect();
        assert_eq!(answered(&kernels), failed);
        assert!(next(&connection).unwrap().is_none());
    }

    #[test]
    fn the_folder_is_the_persons_to_list_and_is_kept_for_good() {
        let body = folder_is((1000, 1001), UNIX_EPOCH + Duration::from_secs(7));
        assert_eq!(body[..8], [0xff; 8]);
        assert_eq!(body[48..56], 7_u64.to_le_bytes());
        assert_eq!(body[76..80], 0o040_500_u32.to_le_bytes());
        assert_eq!(body[84..92], [0xe8, 3, 0, 0, 0xe9, 3, 0, 0]);
    }

    #[test]
    fn the_first_answer_takes_a_mebibyte_at_once() {
        let body = first_answer();
        assert_eq!(body[..8], [7, 0, 0, 0, 31, 0, 0, 0]);
        assert_eq!(body[20..24], (1_u32 << 20).to_le_bytes());
        assert_eq!(body[28..32], [0, 1, 0, 0], "256 pages, and no alignment");
    }
}
