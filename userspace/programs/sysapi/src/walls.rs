// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A process that lets go of all that it could reach others by, before it
//! reads what a stranger wrote (ADR 1229).
//!
//! On Radix a process can do what its capabilities let it do and nothing
//! else. [`keep_only`] deletes each but those of the process's own thread
//! and memory, of random numbers, and of the descriptors it is told to
//! keep. What is left can read and write those, compute, and end: it has
//! no root for a path to begin at, no network, no clock to set and no
//! control of itself, by which it would start a program or a thread, make
//! a pipe or a socket, or signal somebody.
//!
//! It has no way back, and much of the C library fails after it: open(2),
//! poll(2), fork(2), and exit(3) too, whose place [`end`] takes. What a
//! descriptor that is kept brings along (SCM_RIGHTS) still comes.
//!
//! [`keep_internet`] is for a program that a stranger's bytes come to over
//! the network. It keeps two things more. One is its right to send, narrowed
//! to the internet: not to the machines of the network this one is on, and
//! to take no connection. The other is the control of itself, without which
//! the C library cannot wait for a connection (poll(2)) or read the clock.
//! With that it can still fork, and signal its person's programs in its own
//! domain. There is no path, so no file and no program of the system's, no
//! window and none of the other rights it was given.

use std::io;
use std::os::fd::BorrowedFd;

use radix_abi::capability::{ObjectKind, Rights};
use radix_abi::startup::{
    NETWORK_SLOTS, SLOT_LOG, SLOT_NETWORK, SLOT_PROCESS, SLOT_RANDOM, SLOT_SPACE, SLOT_THREAD,
};
use radix_abi::{Status, Syscalls, capability, network, process, thread};

use crate::kernel::{SYS, io_error, slot_of};

/// The capabilities that any code needs to run, and that reach nobody: its
/// thread, its memory, and random numbers for the standard library's maps.
const ITS_OWN: [u32; 3] = [SLOT_THREAD, SLOT_SPACE, SLOT_RANDOM];

/// How many slots the kernel tells of at a time.
const AT_A_TIME: u32 = u64::BITS;

/// Lets go of every capability of this process but those it needs to run
/// and those of `descriptors`. It must have one thread, since another could
/// be about to use what goes.
///
/// Built for another system, where the unit tests run, it does nothing.
///
/// # Errors
///
/// What the kernel fails with. The process then still holds something it
/// was to let go of, and must not go on.
pub fn keep_only(descriptors: &[BorrowedFd<'_>]) -> io::Result<()> {
    if !cfg!(target_os = "radix") {
        return Ok(());
    }
    let kept: Vec<u32> = ITS_OWN.into_iter().chain(descriptors.iter().map(slot_of)).collect();
    keep_slots(&SYS, &kept).map_err(io_error)
}

/// As [`keep_only`], and keeps what sending to the internet takes: the
/// process's network capabilities with the send right alone, and the control
/// of itself.
///
/// # Errors
///
/// As [`keep_only`], and if a network capability cannot be narrowed.
pub fn keep_internet(descriptors: &[BorrowedFd<'_>]) -> io::Result<()> {
    if !cfg!(target_os = "radix") {
        return Ok(());
    }
    let mut kept: Vec<u32> = ITS_OWN.into_iter().chain(descriptors.iter().map(slot_of)).collect();
    kept.push(SLOT_PROCESS);
    kept.extend(only_send(&SYS).map_err(io_error)?);
    keep_slots(&SYS, &kept).map_err(io_error)
}

/// Narrows each network capability of the process that has the send right to
/// that right, in its place, and gives their slots.
fn only_send(sys: &impl Syscalls) -> Result<Vec<u32>, Status> {
    // The kernel's log is written by nobody from here on, so its slot is
    // free for what is on its way. One that is empty already is no failure.
    const SPARE: u32 = SLOT_LOG;
    let _ = capability::delete(sys, SPARE);
    let mut sending = Vec::new();
    for slot in SLOT_NETWORK..SLOT_NETWORK + NETWORK_SLOTS {
        // An empty slot has nothing to tell of.
        let Ok(info) = capability::info(sys, slot) else { continue };
        if info.kind != ObjectKind::Network || !info.rights.contains(Rights::SEND) {
            continue;
        }
        let ports = network::ports(sys, slot)?;
        let narrow = |from, to, rights| {
            network::restrict(sys, from, to, ports.first, ports.count, rights)?;
            capability::delete(sys, from)
        };
        narrow(slot, SPARE, Rights::SEND.union(Rights::COPY))?;
        narrow(SPARE, slot, Rights::SEND)?;
        sending.push(slot);
    }
    Ok(sending)
}

/// Deletes what is in every slot but those `kept`.
fn keep_slots(sys: &impl Syscalls, kept: &[u32]) -> Result<(), Status> {
    let mut first = 0;
    loop {
        let found = process::slots_used(sys, SLOT_PROCESS, first)?;
        let used = (0..AT_A_TIME).filter(|bit| found.used & (1 << bit) != 0);
        for slot in used.map(|bit| first + bit) {
            if slot != SLOT_PROCESS && !kept.contains(&slot) {
                capability::delete(sys, slot)?;
            }
        }
        first += AT_A_TIME;
        if first >= found.slots {
            break;
        }
    }
    if kept.contains(&SLOT_PROCESS) {
        return Ok(());
    }
    // The last, for it told which there are. Without a capability to it a
    // process ends, so this one goes where nobody can use it.
    process::keep(sys, SLOT_PROCESS, SLOT_PROCESS)
}

/// Ends the process, if this is its one thread, as [`keep_only`] left it:
/// at once, and nothing that was to be done at the end is.
pub fn end() -> ! {
    // It does not return for a thread's own capability. For another system
    // there is none.
    let _ = thread::exit(&SYS, SLOT_THREAD, 0);
    // SAFETY: _exit ends the process, and touches no memory of it.
    unsafe { libc::_exit(0) }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use radix_abi::capability::{InfoResults, ObjectKind, Rights};
    use radix_abi::errors::Kernel;
    use radix_abi::network::{PortsResults, RestrictArgs};
    use radix_abi::startup::{SLOT_PROCESS, SLOT_ROOT};
    use radix_abi::{Status, Syscalls, capability, network, process};

    use super::{ITS_OWN, keep_slots, only_send};

    /// A kernel that knows the methods that are needed.
    struct Played {
        slots: u32,
        used: RefCell<BTreeSet<u32>>,
        /// The rights and ports of the network capabilities among them.
        networks: RefCell<BTreeMap<u32, (Rights, u32, u32)>>,
    }

    impl Played {
        fn new(slots: u32, used: &[u32]) -> Played {
            let used = RefCell::new(used.iter().copied().collect());
            Played { slots, used, networks: RefCell::default() }
        }
    }

    impl Syscalls for Played {
        fn syscall(&self, _number: u64, mut args: [u64; 10]) -> (u64, [u64; 10]) {
            let (slot, method) = (args[0] as u32, args[1] as u32);
            let words: [u64; 8] = args[2..].try_into().unwrap();
            let mut used = self.used.borrow_mut();
            let mut networks = self.networks.borrow_mut();
            let status = if !used.contains(&slot) {
                Kernel::EmptySlot.status(0)
            } else if method == capability::DELETE {
                assert_ne!(slot, SLOT_PROCESS, "it would end there");
                used.remove(&slot);
                networks.remove(&slot);
                Status(0)
            } else if method == capability::INFO {
                let network = networks.get(&slot);
                let kind = if network.is_some() { ObjectKind::Network } else { ObjectKind::Clock };
                let rights = network.map_or(Rights::ALL, |found| found.0);
                let told = InfoResults { kind, rights, badge: 0, version: 1 };
                args[2..].copy_from_slice(&told.encode());
                Status(0)
            } else if method == network::PORTS {
                let (_, first, count) = networks[&slot];
                args[2..].copy_from_slice(&PortsResults { first, count }.encode());
                Status(0)
            } else if method == network::RESTRICT {
                let asked = RestrictArgs::decode(&words).unwrap();
                let (has, ..) = networks[&slot];
                assert!(used.insert(asked.to), "the slot is taken");
                networks.insert(asked.to, (asked.rights, asked.first, asked.count));
                if has.contains(Rights::COPY) && has.contains(asked.rights) {
                    Status(0)
                } else {
                    Kernel::MissingRights.status(0)
                }
            } else if method == process::KEEP && [slot, args[2] as u32] == [SLOT_PROCESS; 2] {
                used.remove(&slot);
                Status(0)
            } else if method == process::SLOTS_USED && slot == SLOT_PROCESS {
                let first = args[2] as u32;
                let bits = used.range(first..first + 64).map(|slot| 1 << (slot - first));
                (args[2], args[3]) = (bits.fold(0, |all, bit: u64| all | bit), self.slots.into());
                Status(0)
            } else {
                Kernel::InvalidArgument.status(0)
            };
            (status.0, args)
        }
    }

    #[test]
    fn nothing_is_left_but_what_is_kept() {
        let used = [0, 1, 2, 3, 4, 5, 6, SLOT_ROOT, 24, 47, 63, 64, 65, 66, 127, 128, 300, 511];
        let played = Played::new(512, &used);
        let kept: Vec<u32> = ITS_OWN.into_iter().chain([65, 300]).collect();
        keep_slots(&played, &kept).unwrap();
        assert_eq!(played.used.into_inner(), BTreeSet::from([1, 2, 4, 65, 300]));
    }

    #[test]
    fn of_the_network_only_sending_to_the_internet_is_left() {
        let given = Rights::COPY.union(Rights::TRANSFER);
        let everything = given.union(Rights::SEND).union(Rights::LOCAL).union(Rights::RECEIVE);
        let networks = [
            (24, (everything, 0, 1 << 16)),
            (25, (given.union(Rights::RECEIVE), 8080, 1)),
            (26, (given.union(Rights::LOCAL), 0, 1 << 16)),
            (27, (given.union(Rights::SEND), 0, 1024)),
        ];
        // 28 has something that is no network.
        let played = Played::new(256, &[1, 2, 3, 4, 5, 6, SLOT_ROOT, 24, 25, 26, 27, 28, 64, 65]);
        played.networks.borrow_mut().extend(networks);
        let mut kept: Vec<u32> = ITS_OWN.into_iter().chain([SLOT_PROCESS, 64]).collect();
        kept.extend(only_send(&played).unwrap());
        keep_slots(&played, &kept).unwrap();
        assert_eq!(played.used.into_inner(), BTreeSet::from([1, 2, 4, 6, 24, 27, 64]));
        let left =
            BTreeMap::from([(24, (Rights::SEND, 0, 1 << 16)), (27, (Rights::SEND, 0, 1024))]);
        assert_eq!(played.networks.into_inner(), left);
    }

    #[test]
    fn a_process_that_may_not_look_is_told() {
        let played = Played::new(64, &[SLOT_ROOT]);
        assert!(keep_slots(&played, &ITS_OWN).is_err());
    }
}
