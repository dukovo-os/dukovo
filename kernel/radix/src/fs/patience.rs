// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long a call on a pipe or a Unix socket may wait: not at all on a
//! non-blocking description, as long as it takes, or as long as the
//! socket's own limits for receives and sends say (SO_RCVTIMEO and
//! SO_SNDTIMEO, ADR 1449). One limit holds for a whole call, however
//! often it waits again, as its end is a time on the clock.

use radix_abi::Status;
use radix_abi::errors::Kernel;

use crate::sched::{
    self,
    wait::{self, WaitCount},
};
use crate::user::posix::signal::{Restart, interrupted};

/// How long a call may wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patience {
    /// Not at all.
    Never,
    /// As long as it takes.
    Always,
    /// Until this time on the kernel's clock.
    Until(u64),
}

impl Patience {
    /// A call's on a description that is `non_blocking` or not.
    pub fn of(non_blocking: bool) -> Patience {
        if non_blocking { Patience::Never } else { Patience::Always }
    }

    /// As [`Patience::of`], with `limit_ns` nanoseconds from now at most;
    /// 0 is no limit, as in a `struct timeval` of SO_RCVTIMEO.
    pub fn within(non_blocking: bool, limit_ns: u64) -> Patience {
        if non_blocking || limit_ns == 0 {
            return Patience::of(non_blocking);
        }
        Patience::Until(sched::now_ns().saturating_add(limit_ns))
    }

    /// Whether it waits at all.
    pub fn waits(self) -> bool {
        self != Patience::Never
    }

    /// Waits on `key` until `condition` holds (`sched::wait`), for
    /// `reason`. Fails with would_block if it may not wait, and once its
    /// time has passed with the condition still false.
    pub fn wait(
        self,
        key: usize,
        reason: &'static str,
        condition: impl Fn() -> bool,
    ) -> Result<(), Status> {
        self.waited(
            || wait::wait_until(key, reason, &condition),
            |end| wait::wait_until_or_timeout(key, reason, end, &condition),
        )
    }

    /// [`Patience::wait`], counted in `waits`, whose wakes look at the
    /// count first.
    pub fn wait_counted(
        self,
        waits: &WaitCount,
        key: usize,
        reason: &'static str,
        condition: impl Fn() -> bool,
    ) -> Result<(), Status> {
        self.waited(
            || waits.wait_until(key, reason, &condition),
            |end| waits.wait_until_or_timeout(key, reason, end, &condition),
        )
    }

    /// Waits by the one of the two that it asks for, if it waits:
    /// `until` says whether what it waited for came in time.
    fn waited(self, always: impl FnOnce(), until: impl FnOnce(u64) -> bool) -> Result<(), Status> {
        let came = match self {
            Patience::Never => false,
            Patience::Always => {
                always();
                true
            }
            Patience::Until(end) => until(end),
        };
        if came { Ok(()) } else { Err(Kernel::WouldBlock.status(0)) }
    }

    /// The status of a call that a signal interrupted while it waited: as
    /// on Linux, one with a limit is not made again, which would start its
    /// time over.
    pub fn interrupted(self) -> Status {
        interrupted(if self == Patience::Always { Restart::Always } else { Restart::Never })
    }
}
