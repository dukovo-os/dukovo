// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the kernel keeps of a Linux program beyond what every process
//! has (ADR 0611): whether its process runs Linux's calls, where its
//! break is, and its threads' Linux words. The rest of what Linux keeps
//! for a program, the kernel keeps for every program already: the
//! working directory (`PosixState::directory`), the file mode mask, the
//! descriptors (slots from SLOT_FD_BASE) with their close-on-exec flags,
//! and each open directory's listing cursor (its description's offset).

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_sync::{Mutex, SpinLock};

use radix_checkpoint::Writer;
use radix_checkpoint::process::ProcessRecord;
use radix_checkpoint::tags;
use radix_checkpoint::thread::{Linux, ThreadRecord};

use super::forward::Forwarding;
use super::seccomp::{RestoredFilters, Seccomp};

/// A process's Linux side.
pub struct LinuxProcess {
    /// Whether its program is a Linux program: what each of its system
    /// calls looks at first. Set by `exec`, before the program's thread
    /// starts, and copied by `fork`.
    on: AtomicBool,
    /// Whether it has run `exec` since it was forked: what the parent of a
    /// `vfork` waits for, unless the child ends first.
    execed: AtomicBool,
    /// Its break, which `brk` moves: taken before any lock of its address
    /// space, and held while the break's memory is mapped.
    pub brk: Mutex<Break>,
    /// Held by each change of a thread's seccomp, so that one thread's
    /// filter and another's TSYNC do not cross (ADR 0623): taken before
    /// the process's list of threads.
    pub installing: Mutex<()>,
    /// The seccomp filters `restore` rebuilt from the process's checkpoint
    /// record, for `restore_thread` to give its threads.
    pub restored_filters: Mutex<Option<RestoredFilters>>,
}

/// Where a Linux program's break starts and where it is: the end of the
/// memory `brk` gives it, which starts empty past the end of its image.
#[derive(Clone, Copy, Debug, Default)]
pub struct Break {
    /// Where it starts: `brk` never moves it below this.
    pub start: u64,
    /// Where it is now.
    pub end: u64,
}

impl LinuxProcess {
    /// A process that runs no Linux program.
    pub const fn new() -> LinuxProcess {
        LinuxProcess {
            on: AtomicBool::new(false),
            execed: AtomicBool::new(false),
            brk: Mutex::new(Break { start: 0, end: 0 }),
            installing: Mutex::new(()),
            restored_filters: Mutex::new(None),
        }
    }

    /// Writes its part of the process's checkpoint record: whether it runs
    /// a Linux program, whether it has run `exec`, and its break.
    pub fn save(&self, writer: &mut Writer<'_>) {
        // The lock is only held while a filter is installed, and the
        // restored filters are only kept until the threads are made.
        let LinuxProcess { on, execed, brk, installing: _, restored_filters: _ } = self;
        let flags = [on.load(Ordering::Relaxed), execed.load(Ordering::Acquire)];
        writer.words(tags::process::LINUX, &flags.map(u64::from));
        let Break { start, end } = *brk.lock();
        writer.words(tags::process::BREAK, &[start, end]);
    }

    /// Takes its part of a process record, which the record checked.
    pub fn load(&self, record: &ProcessRecord<'_>) {
        let (start, end) = record.program_break;
        *self.brk.lock() = Break { start, end };
        self.on.store(record.linux, Ordering::Relaxed);
        self.execed.store(record.execed, Ordering::Release);
    }

    /// Whether its program is a Linux program.
    #[inline(always)]
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Whether it has run `exec` since it was forked.
    pub fn execed(&self) -> bool {
        self.execed.load(Ordering::Acquire)
    }

    /// Its new program is a Linux program if `on`, with its break at
    /// `brk`: set by `exec` while no thread of the process runs.
    pub fn start(&self, on: bool, brk: u64) {
        *self.brk.lock() = Break { start: brk, end: brk };
        self.on.store(on, Ordering::Relaxed);
        self.execed.store(true, Ordering::Release);
    }

    /// A forked child's side is a copy of its parent's: set before the
    /// child's thread starts.
    pub fn copy_from(&self, parent: &LinuxProcess) {
        let brk = *parent.brk.lock();
        *self.brk.lock() = brk;
        self.on.store(parent.on(), Ordering::Relaxed);
    }
}

/// A thread's Linux words: where it writes its thread number when it
/// starts, where the kernel clears that number when it exits, and the
/// head of its robust futex list.
pub struct LinuxThread {
    /// CLONE_CHILD_SETTID's word: 0 for none. The new thread writes its
    /// number there itself before its first instruction, as Linux's does,
    /// so that the write meets its own memory's protection and
    /// copy-on-write as any write of its program would (`starting`).
    pub set_child_tid: AtomicU64,
    /// `set_tid_address`'s and CLONE_CHILD_CLEARTID's word: 0 for none.
    /// When the thread exits, the kernel writes 0 there and wakes a
    /// thread waiting on it, which is how a C library's join waits.
    pub clear_child_tid: AtomicU64,
    /// `set_robust_list`'s head: 0 for none. The kernel walks the list
    /// when the thread ends or runs `exec`, and forgets it (`robust`).
    pub robust_list: AtomicU64,
    /// The length `set_robust_list` was given with the head.
    pub robust_len: AtomicU64,
    /// The timeout, plus 1, in milliseconds that the `poll` a signal
    /// interrupted runs again with, set by that `poll` and taken at once
    /// by the call's end; 0 for none.
    poll_left: AtomicU64,
    /// The call it has forwarded to linuxd and waits for the answer to
    /// (ADR 0618), while it does.
    pub forwarded: SpinLock<Option<Forwarding>>,
    /// Its seccomp mode, filters and `no_new_privs` (ADR 0623).
    pub seccomp: Seccomp,
}

impl LinuxThread {
    /// A thread with no Linux words.
    pub const fn new() -> LinuxThread {
        LinuxThread {
            set_child_tid: AtomicU64::new(0),
            clear_child_tid: AtomicU64::new(0),
            robust_list: AtomicU64::new(0),
            robust_len: AtomicU64::new(0),
            poll_left: AtomicU64::new(0),
            forwarded: SpinLock::new(None),
            seccomp: Seccomp::new(),
        }
    }

    /// Writes its part of the thread's checkpoint record: its Linux
    /// addresses and an interrupted `poll`'s time.
    pub fn save(&self, writer: &mut Writer<'_>) {
        // A forwarded call has ended once the thread settled, and the
        // seccomp is written beside the process's list of filters.
        let LinuxThread {
            set_child_tid,
            clear_child_tid,
            robust_list,
            robust_len,
            poll_left,
            forwarded: _,
            seccomp: _,
        } = self;
        let linux = Linux {
            set_child_tid: set_child_tid.load(Ordering::Relaxed),
            clear_child_tid: clear_child_tid.load(Ordering::Relaxed),
            robust_list: robust_list.load(Ordering::Relaxed),
            robust_len: robust_len.load(Ordering::Relaxed),
        };
        linux.write(writer);
        writer.u64(tags::thread::POLL_LEFT, poll_left.load(Ordering::Relaxed));
    }

    /// Takes its part of a thread record, which the record checked.
    pub fn load(&self, record: &ThreadRecord<'_>) {
        let Linux { set_child_tid, clear_child_tid, robust_list, robust_len } = record.linux;
        self.set_child_tid.store(set_child_tid, Ordering::Relaxed);
        self.clear_child_tid.store(clear_child_tid, Ordering::Relaxed);
        self.robust_list.store(robust_list, Ordering::Relaxed);
        self.robust_len.store(robust_len, Ordering::Relaxed);
        self.poll_left.store(record.poll_left, Ordering::Relaxed);
    }

    /// The `poll` that fails with an interrupt is to run again waiting
    /// `ms` milliseconds.
    pub fn set_poll_left(&self, ms: u64) {
        self.poll_left.store(ms.saturating_add(1), Ordering::Relaxed);
    }

    /// The milliseconds the interrupted `poll` runs again with, if it set
    /// them.
    pub fn take_poll_left(&self) -> Option<u64> {
        self.poll_left.swap(0, Ordering::Relaxed).checked_sub(1)
    }
}

/// Run by a program's thread before its first instruction: writes its
/// thread number at its CLONE_CHILD_SETTID word, if it has one. A word
/// it cannot write is left alone, as Linux leaves it.
pub fn starting(thread: &crate::sched::ThreadRef, user: &crate::user::UserThread) {
    let word = user.linux.set_child_tid.swap(0, Ordering::Relaxed);
    if word != 0 && word.is_multiple_of(4) && radix_ipc::range::user_bytes(word, 4) {
        let _ =
            <crate::Arch as radix_hal::UserMode>::copy_to_user(word, &tid(thread).to_le_bytes());
    }
}

/// A thread's number as Linux gives it: a `pid_t`, its number in its
/// process's number space (ADR 0631), which outside one is its machine
/// number.
pub fn tid(thread: &crate::sched::ThreadRef) -> u32 {
    if let Some(user) = thread.user() {
        let local = user.local.load(Ordering::Acquire);
        if local != 0 {
            return local;
        }
    }
    // 32 bits, as Dukovo's own C library's `pid_t` takes the same
    // numbers (docs/deferred.md: numbers past 2^31).
    thread.id() as u32
}

/// The machine number of the process or thread the caller names `number`
/// in its number space (ADR 0631), as the native methods take it: the same
/// outside a space, ESRCH for a number its space has not given. 0 stays 0.
pub fn machine_number(user: &crate::user::UserRef, number: u64) -> super::Result<u64> {
    crate::user::numbers::named_by(&user.process, number)
        .ok_or(super::Error::Errno(radix_linux::errno::ESRCH))
}

/// `machine`, a process's or thread's machine number, as the caller names
/// it in its number space: the same outside a space, 0 for one outside the
/// caller's space, as Linux's `getppid` gives for a parent there.
pub fn own_number(user: &crate::user::UserRef, machine: u64) -> u64 {
    crate::user::numbers::seen_by(&user.process, machine).unwrap_or(0)
}

/// A `pid_t` of `kill` or `wait` as the native methods take it: a process
/// (above 0) or a process group (below -1) by its machine number, and 0
/// and -1 as they are. ESRCH for a number the caller's space has not
/// given.
pub fn target_number(user: &crate::user::UserRef, pid: i64) -> super::Result<i64> {
    match pid {
        -1 | 0 => Ok(pid),
        _ => {
            let machine = machine_number(user, pid.unsigned_abs())?;
            let machine = i64::try_from(machine)
                .map_err(|_| super::Error::Errno(radix_linux::errno::ESRCH))?;
            Ok(if pid < 0 { -machine } else { machine })
        }
    }
}
