// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a process that confined itself may still ask of radix-process(2)
//! (ADR 1400).
//!
//! A program that reads what strangers wrote, as a web page's does, lets go
//! of every capability it can do without. It cannot let go of the one to its
//! own process, which starts its threads and waits for its files, and which
//! forks, runs programs and reaches other processes by their numbers too.
//! `confine` parts the two for good: this is the list of what is left.
//!
//! The list says what is allowed, so that a method added later is refused
//! until somebody has thought about it. The tests hold it to the interface's
//! own definition: every method stands on one side of it.

use radix_abi::process;

/// How a process is confined. It only ever gets stricter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confinement(u32);

/// Set in every confined process.
const CONFINED: u32 = 1 << 0;
/// It may go on making its memory executable.
const CODE: u32 = 1 << 1;
/// It may go on making sockets.
const SOCKETS: u32 = 1 << 2;

impl Confinement {
    /// A process that is not confined, as every process starts.
    pub const NONE: Self = Confinement(0);

    /// The confinement that `confine` is asked for.
    pub const fn new(keep_code: bool, keep_sockets: bool) -> Self {
        let mut bits = CONFINED;
        if keep_code {
            bits |= CODE;
        }
        if keep_sockets {
            bits |= SOCKETS;
        }
        Confinement(bits)
    }

    /// The confinement that `bits` say, if they say one.
    pub const fn from_bits(bits: u32) -> Option<Self> {
        let known = bits & !(CONFINED | CODE | SOCKETS) == 0;
        if known && (bits == 0 || bits & CONFINED != 0) { Some(Confinement(bits)) } else { None }
    }

    /// It as a number, 0 for none.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Both this confinement and `other`: what either refuses is refused.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        if !self.confined() {
            return other;
        }
        if !other.confined() {
            return self;
        }
        Confinement(self.0 & other.0)
    }

    /// Whether the process is confined at all.
    pub const fn confined(self) -> bool {
        self.0 & CONFINED != 0
    }

    /// Whether the process may make memory of its own executable.
    pub const fn makes_code(self) -> bool {
        !self.confined() || self.0 & CODE != 0
    }

    /// Whether it keeps `socket` and `datagram_socket`.
    pub const fn makes_sockets(self) -> bool {
        !self.confined() || self.0 & SOCKETS != 0
    }

    /// Whether the process may call the method of radix-process(2) with
    /// the label `label`.
    pub fn allows(self, label: u32) -> bool {
        if !self.confined() {
            return true;
        }
        match label {
            process::SOCKET | process::DATAGRAM_SOCKET => self.makes_sockets(),
            _ => ALLOWED.binary_search(&label).is_ok(),
        }
    }
}

/// The methods a confined process may call, lowest first. Each acts on the
/// caller, one of its threads, or new things that only the caller holds.
/// Those that take a thread's or a process's number find no other there, and
/// `limits` tells but does not set.
const ALLOWED: [u32; 38] = [
    process::KEEP,
    process::START,
    process::EXIT,
    process::INFO,
    process::IDS,
    process::SIGNAL_ACTION,
    process::TIMES,
    process::PIPE,
    process::POLL,
    process::CLOCK,
    process::SLOTS_USED,
    process::GROW,
    process::SIGNAL_RETURN,
    process::SIGNAL_MASK,
    process::SIGNAL_PENDING,
    process::SIGNAL_STACK,
    process::SIGNAL_SUSPEND,
    process::SIGNAL_WAIT,
    process::SIGNAL_THREAD,
    process::EXIT_THREAD,
    process::SET_THREAD_POINTER,
    process::THREAD_ID,
    process::PRIORITY,
    process::SCHEDULING,
    process::LIMITS,
    process::SET_THREAD_NAME,
    process::THREAD_NAME,
    process::SOCKET_PAIR,
    process::AFFINITY,
    process::IDENTITY,
    process::CPU_TIME,
    process::DATAGRAM_PAIR,
    process::EXIT_THREAD_WAKING,
    process::EVENT_COUNTER,
    process::TIMER_FILE,
    process::MEMORY_FILE,
    process::EVENT_QUEUE,
    process::CONFINE,
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// What a confined process is refused, each for its reason.
    const REFUSED: &[u32] = &[
        // They make processes, or act on ones the caller holds.
        process::CREATE,
        process::GIVE,
        process::SHARE,
        process::NOTIFY_EXIT,
        process::FORK,
        process::EXEC,
        process::START_LIMIT,
        process::START_BESIDE,
        // They reach processes by their numbers.
        process::KILL,
        process::SIGNAL_QUEUE,
        process::IO_PRIORITY,
        process::TRACE,
        process::LIMITS_OF,
        process::PROCESS_FILE,
        process::NAMESPACE_OF,
        // Children, groups and sessions.
        process::WAIT,
        process::SET_GROUP,
        process::NEW_SESSION,
        process::NOTIFY_CHILDREN,
        process::ADOPT_ORPHANS,
        process::NEW_LOGIN,
        process::JOIN_LOGIN,
        process::SIGNAL_LOGIN,
        // What it is called, whose it is and what it counts as.
        process::SET_NAME,
        process::SET_CREDENTIALS,
        process::MAKE_USER_MAP,
        process::USER_MAP_PENDING,
        process::MAKE_HOST_NAME,
        process::MAKE_NUMBER_SPACE,
        process::JOIN,
        process::EXEC_FILTER,
        process::FORWARDED_CALL,
        // They save and restore other processes, and see into them.
        process::TRACE_NEW,
        process::SAVE,
        process::SAVE_THREAD,
        process::DESCRIBE,
        process::COPY_OUT,
        process::RESTORE,
        process::RESTORE_THREAD,
        // Nothing that needs a file of its own by name.
        process::FILE_MASK,
        process::SET_DIRECTORY,
        process::WATCH_FILE,
        // Not needed so far, and so not there to be attacked.
        process::ADDRESS_SPACE,
        process::SET_TIMER,
        process::TIMER_CREATE,
        process::TIMER_SET,
        process::TIMER_GET,
        process::TIMER_DELETE,
        process::SET_AFFINITY,
        process::SIGNAL_FILE,
        // Allowed with `keep_sockets` alone.
        process::SOCKET,
        process::DATAGRAM_SOCKET,
    ];

    /// The label of every method that abi/process.ridl defines.
    fn defined() -> Vec<u32> {
        include_str!("../../../../abi/process.ridl")
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("method "))
            .map(|rest| {
                let number = rest.split(['=', '(']).nth(1).expect("a number").trim();
                u32::from(process::INTERFACE) << 16 | number.parse::<u32>().expect("a number")
            })
            .collect()
    }

    #[test]
    fn every_method_stands_on_one_side() {
        let strict = Confinement::new(false, false);
        let labels = defined();
        assert!(labels.len() > 80 && labels.contains(&process::CONFINE));
        for &label in &labels {
            let refused = REFUSED.contains(&label);
            assert_ne!(
                strict.allows(label),
                refused,
                "method {} of radix-process(2) stands on both sides of `confine` or on neither",
                label & 0xffff
            );
        }
        assert_eq!(ALLOWED.len() + REFUSED.len(), labels.len());
        assert!(ALLOWED.is_sorted());
    }

    #[test]
    fn a_method_nobody_defined_is_refused() {
        let strict = Confinement::new(true, true);
        for label in [0, u32::from(process::INTERFACE) << 16, 0x000a_ffff, u32::MAX] {
            assert!(!strict.allows(label));
            assert!(Confinement::NONE.allows(label));
        }
    }

    #[test]
    fn sockets_are_made_with_their_flag_alone() {
        for label in [process::SOCKET, process::DATAGRAM_SOCKET] {
            assert!(Confinement::NONE.allows(label));
            assert!(Confinement::new(false, true).allows(label));
            assert!(!Confinement::new(true, false).allows(label));
        }
    }

    /// Every confinement there is.
    fn all() -> [Confinement; 5] {
        [
            Confinement::NONE,
            Confinement::new(false, false),
            Confinement::new(true, false),
            Confinement::new(false, true),
            Confinement::new(true, true),
        ]
    }

    #[test]
    fn it_never_loosens() {
        let mut labels = defined();
        labels.push(u32::MAX);
        for was in all() {
            for asked in all() {
                let now = was.and(asked);
                assert_eq!(now, asked.and(was));
                assert_eq!(now.confined(), was.confined() || asked.confined());
                assert_eq!(now.makes_code(), was.makes_code() && asked.makes_code());
                for &label in &labels {
                    assert_eq!(now.allows(label), was.allows(label) && asked.allows(label));
                }
            }
        }
    }

    #[test]
    fn its_number_says_all_of_it() {
        for confinement in all() {
            assert_eq!(Confinement::from_bits(confinement.bits()), Some(confinement));
        }
        for bits in [CODE, SOCKETS, CODE | SOCKETS, 1 << 3, CONFINED | 1 << 3, u32::MAX] {
            assert_eq!(Confinement::from_bits(bits), None);
        }
    }
}
