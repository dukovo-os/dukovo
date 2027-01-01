// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the programs have in common that authd starts for a person once one
//! of theirs connects to a socket: docd(8), the servers of their served
//! folders and their SSH agent.

use std::io;
use std::os::unix::fs::{PermissionsExt as _, lchown};
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

use accounts::User;

/// A program that ended sooner than this after its start did nothing.
pub(super) const SOON: Duration = Duration::from_secs(10);

/// The longest rest after such an end: the first is a second, and each next
/// one in a row twice as long.
const REST_MAX: Duration = Duration::from_secs(30);

/// The rests of a program that keeps ending soon after its start.
#[derive(Debug, Default)]
pub(super) struct Rests {
    /// How many such ends there were in a row.
    short: u32,
    /// Until when it is not started again.
    until: Option<Instant>,
}

impl Rests {
    /// Until when it is not started, if that is after `now`.
    pub(super) fn until(&self, now: Instant) -> Option<Instant> {
        self.until.filter(|&until| until > now)
    }

    /// It ended, or could not be started, after it ran for `ran`.
    pub(super) fn ended(&mut self, ran: Duration, now: Instant) {
        if ran >= SOON {
            self.forget();
            return;
        }
        let rest = Duration::from_secs(1 << self.short.min(5)).min(REST_MAX);
        *self = Rests { short: self.short + 1, until: Some(now + rest) };
    }

    /// It ended as it was to.
    pub(super) fn forget(&mut self) {
        *self = Rests::default();
    }

    /// Its socket could not be made, which is tried again after the longest
    /// rest. Returns when that is.
    pub(super) fn no_socket(&mut self, now: Instant) -> Instant {
        *self.until.insert(now + REST_MAX)
    }
}

/// Makes the socket of `user`'s at `path`, in a folder of root's, in place
/// of one that is there: theirs alone, and nobody can put another there.
pub(super) fn bind(path: &str, user: &User) -> io::Result<UnixListener> {
    remove_socket(path)?;
    let listener = UnixListener::bind(path)?;
    // Root's alone until here, as nobody else may write to it.
    lchown(path, Some(user.uid), Some(user.gid))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Removes the socket at `path`, if there is one.
pub(super) fn remove_socket(path: &str) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_keeps_ending_rests_longer_each_time() {
        let now = Instant::now();
        let mut rests = Rests::default();
        assert_eq!(rests.until(now), None);
        let lengths: Vec<u64> = (0..7)
            .map(|_| {
                rests.ended(Duration::ZERO, now);
                (rests.until(now).unwrap() - now).as_secs()
            })
            .collect();
        assert_eq!(lengths, [1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(rests.until(now + REST_MAX), None);
        // One that did its work starts over.
        rests.ended(SOON, now);
        assert_eq!(rests.until(now), None);
        rests.ended(Duration::ZERO, now);
        assert_eq!(rests.until(now), Some(now + Duration::from_secs(1)));
    }
}
