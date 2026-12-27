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

use std::io;
use std::os::fd::BorrowedFd;

use radix_abi::startup::{SLOT_PROCESS, SLOT_RANDOM, SLOT_SPACE, SLOT_THREAD};
use radix_abi::{Status, Syscalls, capability, process, thread};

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
    use std::collections::BTreeSet;

    use radix_abi::errors::Kernel;
    use radix_abi::startup::{SLOT_PROCESS, SLOT_ROOT};
    use radix_abi::{Status, Syscalls, capability, process};

    use super::{ITS_OWN, keep_slots};

    /// A kernel that knows the three methods that are needed.
    struct Played {
        slots: u32,
        used: RefCell<BTreeSet<u32>>,
    }

    impl Syscalls for Played {
        fn syscall(&self, _number: u64, mut args: [u64; 10]) -> (u64, [u64; 10]) {
            let (slot, method) = (args[0] as u32, args[1] as u32);
            let mut used = self.used.borrow_mut();
            let status = if !used.contains(&slot) {
                Kernel::EmptySlot.status(0)
            } else if method == capability::DELETE {
                assert_ne!(slot, SLOT_PROCESS, "it would end there");
                used.remove(&slot);
                Status(0)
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
        let played = Played { slots: 512, used: RefCell::new(used.into()) };
        let kept: Vec<u32> = ITS_OWN.into_iter().chain([65, 300]).collect();
        keep_slots(&played, &kept).unwrap();
        assert_eq!(played.used.into_inner(), BTreeSet::from([1, 2, 4, 65, 300]));
    }

    #[test]
    fn a_process_that_may_not_look_is_told() {
        let played = Played { slots: 64, used: RefCell::new([SLOT_ROOT].into()) };
        assert!(keep_slots(&played, &ITS_OWN).is_err());
    }
}
