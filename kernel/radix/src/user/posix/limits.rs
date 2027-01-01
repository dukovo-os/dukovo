// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Resource limits and the file mode mask (Phase 8, radix-process(2)'s
//! `limits` and `file_mask`): what `setrlimit` and `umask` set, kept in
//! each process's POSIX state, copied by `fork` and kept by `exec`.
//! `limits_of` is `prlimit`: the same limits of any process the caller
//! may signal.
//!
//! The kernel enforces RLIMIT_STACK (the size of a new program's stack),
//! RLIMIT_NICE and RLIMIT_RTPRIO (`priority`), and RLIMIT_FSIZE, for
//! writes and for growing a file (`crate::user::files`); the C library
//! enforces RLIMIT_NOFILE, which counts file descriptors, its own. The
//! others are kept for programs to read (radix-posix(7)). A hard limit is
//! only ever lowered: raising one needs privileges, which come with users
//! in Phase 13.

use radix_abi::errors::Kernel;
use radix_abi::process::{self, LimitKind, UNLIMITED};
use radix_checkpoint::Writer;
use radix_checkpoint::process as checkpoint;
use radix_linux::credentials::Reach;
use radix_posix::signal::QUEUE_MAX;
use radix_sync::nospec;

use super::{find, finds, join, may_reach, with_tree};
use crate::user::methods::{Answer, answer};
use crate::user::process::{ProcessObject, ProcessRef};
use crate::user::{Result, UserRef, error};

/// One resource limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// The soft limit, which counts.
    pub current: u64,
    /// The hard limit, the most the soft one may be raised to.
    pub max: u64,
}

impl Limit {
    /// No limit.
    const NONE: Limit = Limit { current: UNLIMITED, max: UNLIMITED };

    /// `current` and `max`.
    const fn of(current: u64, max: u64) -> Limit {
        Limit { current, max }
    }
}

/// How many limits there are.
const COUNT: usize = LimitKind::RealtimeTime as usize + 1;

/// A process's resource limits, by LimitKind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits([Limit; COUNT]);

impl Limits {
    /// The limits of a process that no other gave its own: Linux's
    /// defaults, with this system's for pending signals. Files have
    /// Linux's classic 1024 and 4096; the C library allows no more
    /// descriptors than a capability space has slots for, whatever the
    /// limit says (radix-posix(7)).
    pub const DEFAULT: Limits = Limits([
        Limit::NONE,                                   // cpu
        Limit::NONE,                                   // file_size
        Limit::NONE,                                   // data
        Limit::of(8 << 20, UNLIMITED),                 // stack
        Limit::of(0, UNLIMITED),                       // core
        Limit::NONE,                                   // resident
        Limit::NONE,                                   // processes
        Limit::of(1024, 4096),                         // files
        Limit::of(8 << 20, 8 << 20),                   // locked_memory
        Limit::NONE,                                   // address_space
        Limit::NONE,                                   // locks
        Limit::of(QUEUE_MAX as u64, QUEUE_MAX as u64), // pending_signals
        Limit::of(819_200, 819_200),                   // message_queues
        Limit::of(0, 0),                               // nice
        Limit::of(0, 0),                               // realtime_priority
        Limit::NONE,                                   // realtime_time
    ]);

    /// Limit `kind`.
    pub fn get(&self, kind: LimitKind) -> Limit {
        self.0[kind as usize]
    }

    /// Takes `parent`'s limits, as a child does, but for those `kept`
    /// names, a bit for each LimitKind, which stay as they are.
    pub fn inherit(&mut self, parent: &Limits, kept: u32) {
        for (kind, (mine, theirs)) in self.0.iter_mut().zip(&parent.0).enumerate() {
            if kept & (1 << kind) == 0 {
                *mine = *theirs;
            }
        }
    }
}

// A checkpoint record holds as many limits as a process has.
const _: () = assert!(COUNT == checkpoint::LIMITS);

impl Limits {
    /// Writes them as a checkpoint record's limits.
    pub fn save(&self, writer: &mut Writer<'_>) {
        let Limits(limits) = self;
        let saved = limits.map(|Limit { current, max }| checkpoint::Limit { current, max });
        checkpoint::write_limits(writer, &saved);
    }

    /// Takes a record's limits, each as `setrlimit` would set it: none
    /// with a hard limit above the one it has now, which is what the
    /// process was started with ([`start_limit`]). Changes nothing on a
    /// failure.
    ///
    /// # Errors
    ///
    /// not_permitted for a hard limit raised.
    pub fn load(&mut self, saved: &[checkpoint::Limit; COUNT]) -> Result<()> {
        let Limits(limits) = self;
        if limits.iter().zip(saved).any(|(now, saved)| saved.max > now.max) {
            return Err(error(Kernel::NotPermitted));
        }
        for (limit, &checkpoint::Limit { current, max }) in limits.iter_mut().zip(saved) {
            *limit = Limit { current, max };
        }
        Ok(())
    }
}

/// The smallest stack a new program gets, whatever RLIMIT_STACK says.
const STACK_MIN: u64 = 128 << 10;
/// The largest.
const STACK_MAX: u64 = 1 << 30;

/// The bytes of stack a new program gets under `limits`: RLIMIT_STACK's
/// soft limit, in whole pages, from STACK_MIN to STACK_MAX.
pub fn stack_bytes(limits: &Limits, page: u64) -> u64 {
    let wanted = limits.get(LimitKind::Stack).current.clamp(STACK_MIN, STACK_MAX);
    wanted / page * page
}

/// The place of `resource` in [`Limits`]: a number the program chose, so
/// the processor that guesses it in range meanwhile reads place 0 (Spectre
/// v1, ADR 0790).
fn slot(resource: LimitKind) -> usize {
    nospec::index(resource as usize, COUNT)
}

/// The bits of a file mode mask.
const MODE_BITS: u32 = 0o777;

/// Reads `process`'s limit `resource`, and with `new` sets it, as
/// `setrlimit` does; returns it as it was. `argument` is the position of
/// the soft limit among the call's arguments, which an invalid pair names.
///
/// The soft limit of RLIMIT_FSIZE is copied for writes, which read it
/// without the POSIX lock, before that lock is let go.
fn change(
    process: &ProcessObject,
    resource: LimitKind,
    new: Option<Limit>,
    argument: u32,
) -> Result<Limit> {
    let mut posix = process.posix.lock();
    let limit = &mut posix.limits.0[slot(resource)];
    let old = *limit;
    if let Some(new) = new {
        if new.current > new.max {
            return Err(Kernel::InvalidArgument.status(argument));
        }
        if new.max > old.max {
            return Err(error(Kernel::NotPermitted));
        }
        *limit = new;
        if resource == LimitKind::FileSize {
            process.set_file_size_limit(new.current);
        }
    }
    Ok(old)
}

/// Sets `target`'s limit as radix-process(2)'s `start_limit` asks: before
/// it starts, as its maker sets it up, with the hard limit raised if
/// asked, RLIMIT_NOFILE's to at most FILES_MAX. The C library has not
/// read it yet, so the program it starts takes it as its own, and its
/// `exec` keeps it where it takes the maker's others ([`Limits::inherit`]).
pub fn start_limit(target: &ProcessObject, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = process::StartLimitArgs::decode(args)?;
    if a.current > a.max {
        return Err(Kernel::InvalidArgument.status(1));
    }
    if a.resource == LimitKind::Files && a.max > process::FILES_MAX {
        return Err(Kernel::InvalidArgument.status(2));
    }
    // Its POSIX state, then its state: it does not start meanwhile.
    let mut posix = target.posix.lock();
    if !target.not_started() {
        return Err(error(Kernel::NotPermitted));
    }
    posix.limits.0[slot(a.resource)] = Limit::of(a.current, a.max);
    posix.started_limits |= 1 << a.resource as u32;
    if a.resource == LimitKind::FileSize {
        target.set_file_size_limit(a.current);
    }
    drop(posix);
    answer(label, 0, [0; 8])
}

/// The live process `pid`, if `me` may signal it and, in user maps, has the
/// ids or the capability Linux's `prlimit` asks to read or set another
/// process's limits.
fn other_process(me: &ProcessRef, pid: u64) -> Result<ProcessRef> {
    with_tree(|tree| {
        join(tree, me)?;
        let target = find(tree, pid).ok_or(error(Kernel::NoSuchProcess))?;
        finds(me, &target)?;
        if !may_reach(tree, me.number(), pid, Reach::Limits) {
            return Err(error(Kernel::NotPermitted));
        }
        Ok(target)
    })
}

/// The limit and file mask methods of radix-process(2), called by
/// `user`'s thread.
#[inline(never)]
pub fn method(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let process = &user.process;
    match label {
        process::LIMITS => {
            let a = process::LimitsArgs::decode(args)?;
            if a.set && process.confinement().confined() {
                return Err(error(Kernel::NotPermitted));
            }
            let new = a.set.then_some(Limit::of(a.current, a.max));
            let old = change(process, a.resource, new, 2)?;
            let results = process::LimitsResults { current: old.current, max: old.max };
            answer(label, process::LimitsResults::WORDS, results.encode())
        }
        process::LIMITS_OF => {
            let a = process::LimitsOfArgs::decode(args)?;
            let new = a.set.then_some(Limit::of(a.current, a.max));
            let old = if a.pid == 0 || a.pid == process.number() {
                change(process, a.resource, new, 3)?
            } else {
                let target = other_process(process, a.pid)?;
                // The C library keeps that limit in its own process, which
                // a change from outside would not reach.
                if new.is_some() && a.resource == LimitKind::Files {
                    return Err(error(Kernel::NotPermitted));
                }
                change(&target, a.resource, new, 3)?
            };
            let results = process::LimitsOfResults { current: old.current, max: old.max };
            answer(label, process::LimitsOfResults::WORDS, results.encode())
        }
        process::FILE_MASK => {
            let a = process::FileMaskArgs::decode(args)?;
            if a.mask & !MODE_BITS != 0 {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let mut posix = process.posix.lock();
            let old = posix.file_mask;
            if a.set {
                posix.file_mask = a.mask;
            }
            drop(posix);
            answer(
                label,
                process::FileMaskResults::WORDS,
                process::FileMaskResults { mask: old }.encode(),
            )
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}
