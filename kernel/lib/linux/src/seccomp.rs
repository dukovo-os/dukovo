// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of `seccomp(2)` and of `prctl`'s seccomp options
//! (linux/seccomp.h, linux/prctl.h): the operations, the flags a filter
//! is installed with, the modes, `struct sock_fprog`, and the `si_code`
//! of the SIGSYS a filter's TRAP sends, and the table of the filters
//! radix-process(2)'s `exec_filter` keeps waiting ([`ExecFilters`], ADR
//! 0634). The kernel's Linux table keeps the filters
//! (`kernel/radix/src/user/linux/seccomp.rs`, ADR 0623); radix-bpf checks
//! and runs them.

use crate::errno::EINVAL;

/// `seccomp`'s operation: strict mode.
pub const SECCOMP_SET_MODE_STRICT: u32 = 0;
/// `seccomp`'s operation: add a filter.
pub const SECCOMP_SET_MODE_FILTER: u32 = 1;
/// `seccomp`'s operation: whether the kernel knows an action.
pub const SECCOMP_GET_ACTION_AVAIL: u32 = 2;
/// `seccomp`'s operation: the sizes of the user-notification records.
pub const SECCOMP_GET_NOTIF_SIZES: u32 = 3;

/// The mode of a thread no filter or strict mode limits.
pub const SECCOMP_MODE_DISABLED: u8 = 0;
/// Strict mode: `read`, `write`, `exit` and `rt_sigreturn` only.
pub const SECCOMP_MODE_STRICT: u8 = 1;
/// Filter mode: each call is judged by the thread's filters.
pub const SECCOMP_MODE_FILTER: u8 = 2;

/// The calls strict mode allows, by x86-64's numbers: `read`, `write`,
/// `exit` and `rt_sigreturn`. `exit_group` is not one of them.
pub const STRICT_CALLS: [u64; 4] = [0, 1, 60, 15];

/// `prctl`'s `PR_GET_SECCOMP`.
pub const PR_GET_SECCOMP: u32 = 21;
/// `prctl`'s `PR_SET_SECCOMP`.
pub const PR_SET_SECCOMP: u32 = 22;
/// `prctl`'s `PR_SET_NO_NEW_PRIVS`.
pub const PR_SET_NO_NEW_PRIVS: u32 = 38;
/// `prctl`'s `PR_GET_NO_NEW_PRIVS`.
pub const PR_GET_NO_NEW_PRIVS: u32 = 39;

/// The `si_code` of the SIGSYS a filter's TRAP sends.
pub const SYS_SECCOMP: i32 = 1;

/// The most instructions along a thread's chain of filters, as Linux
/// counts them: those of each filter's conversion to eBPF, and 4 more for
/// each filter before the newest. Linux's `MAX_INSNS_PER_PATH`.
pub const MAX_INSTRUCTIONS_PER_PATH: u32 = 32_768;
/// What each filter adds to the length of a chain besides its
/// instructions.
pub const FILTER_PENALTY: u32 = 4;

/// The size of `struct sock_fprog`: a `u16` count, padding, and the
/// address of the instructions.
pub const SOCK_FPROG_SIZE: usize = 16;

/// A filter's program as `seccomp` and `prctl` are given it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SockFprog {
    /// How many instructions it has.
    pub len: u16,
    /// Where they are, 8 bytes each.
    pub filter: u64,
}

impl SockFprog {
    /// The record in `bytes`.
    pub fn read(bytes: &[u8; SOCK_FPROG_SIZE]) -> SockFprog {
        let mut filter = [0u8; 8];
        filter.copy_from_slice(&bytes[8..16]);
        SockFprog {
            len: u16::from_le_bytes([bytes[0], bytes[1]]),
            filter: u64::from_le_bytes(filter),
        }
    }
}

/// SECCOMP_FILTER_FLAG_TSYNC: every thread of the process gets the chain.
pub const FLAG_TSYNC: u32 = 1 << 0;
/// SECCOMP_FILTER_FLAG_LOG: the calls the filter refuses are logged.
pub const FLAG_LOG: u32 = 1 << 1;
/// SECCOMP_FILTER_FLAG_SPEC_ALLOW: leave speculation mitigations as they
/// are. Dukovo's are the same for every thread, so it changes nothing.
pub const FLAG_SPEC_ALLOW: u32 = 1 << 2;
/// SECCOMP_FILTER_FLAG_NEW_LISTENER: a listener for USER_NOTIF.
pub const FLAG_NEW_LISTENER: u32 = 1 << 3;
/// SECCOMP_FILTER_FLAG_TSYNC_ESRCH: a failed TSYNC answers ESRCH.
pub const FLAG_TSYNC_ESRCH: u32 = 1 << 4;
/// SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV: a listener's wait.
pub const FLAG_WAIT_KILLABLE_RECV: u32 = 1 << 5;

/// The flags a filter may be installed with here. A listener for
/// USER_NOTIF is not one Dukovo makes, so NEW_LISTENER and
/// WAIT_KILLABLE_RECV are refused as a kernel without them refuses them,
/// which is how libseccomp and container runtimes find out.
const FLAGS_TAKEN: u32 = FLAG_TSYNC | FLAG_LOG | FLAG_SPEC_ALLOW | FLAG_TSYNC_ESRCH;

/// How a filter is to be installed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterFlags {
    /// Every thread of the process gets the chain.
    pub tsync: bool,
    /// The filter's refusals are logged.
    pub log: bool,
    /// A failed TSYNC answers ESRCH, not the thread's number.
    pub tsync_esrch: bool,
}

/// The flags `SECCOMP_SET_MODE_FILTER` was given, or the errno for them.
///
/// # Errors
///
/// EINVAL for a flag this kernel does not take.
pub fn filter_flags(flags: u32) -> Result<FilterFlags, i32> {
    if flags & !FLAGS_TAKEN != 0 {
        return Err(EINVAL);
    }
    Ok(FilterFlags {
        tsync: flags & FLAG_TSYNC != 0,
        log: flags & FLAG_LOG != 0,
        tsync_esrch: flags & FLAG_TSYNC_ESRCH != 0,
    })
}

/// The most filters radix-process(2)'s `exec_filter` keeps waiting at
/// once (ADR 0634), each for the exec of a process being started: past it
/// the call is would_block until one is taken.
pub const EXEC_FILTERS_MAX: usize = 64;

/// Whether the exec of a process whose filter `exec_filter` set may
/// install it (ADR 0634), where `in_map` says the process is in a user
/// map and `no_new_privs` that it has `no_new_privs`, from the flag or
/// from the thread that calls `exec`.
///
/// Outside any map it is Linux's rule, `no_new_privs` or CAP_SYS_ADMIN,
/// and no process outside a map holds CAP_SYS_ADMIN, so it needs
/// `no_new_privs`. In a map it needs neither: Linux asks for one so that
/// a set-ID program cannot be run under a filter that misleads it, but a
/// set-ID program run in a map changes only ids inside the map, which
/// the filter's setter could give the process itself with
/// `set_credentials`, as it holds the control right on the process.
pub fn exec_filter_permitted(no_new_privs: bool, in_map: bool) -> bool {
    no_new_privs || in_map
}

/// A filter `exec_filter` set, waiting for the exec of its process.
#[derive(Debug, PartialEq, Eq)]
pub struct WaitingFilter<T> {
    /// The machine number of the process it waits for.
    pub process: u64,
    /// The filter.
    pub filter: T,
    /// Whether the process takes `no_new_privs` with it, as OCI's
    /// `process.noNewPrivileges` asks.
    pub no_new_privs: bool,
}

/// The filters waiting for their processes' exec: at most
/// [`EXEC_FILTERS_MAX`], one a process, held in place so that keeping one
/// takes no memory. The kernel takes a process's filter at its exec and
/// drops it at its end.
pub struct ExecFilters<T> {
    waiting: [Option<WaitingFilter<T>>; EXEC_FILTERS_MAX],
    count: usize,
}

impl<T> ExecFilters<T> {
    /// None waiting.
    pub const fn new() -> ExecFilters<T> {
        ExecFilters { waiting: [const { None }; EXEC_FILTERS_MAX], count: 0 }
    }

    /// How many wait.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Keeps `filter` for its process, in place of the one it had, which
    /// it returns.
    ///
    /// # Errors
    ///
    /// `filter`, given back, when [`EXEC_FILTERS_MAX`] other processes
    /// have one waiting.
    pub fn set(
        &mut self,
        filter: WaitingFilter<T>,
    ) -> Result<Option<WaitingFilter<T>>, WaitingFilter<T>> {
        if let Some(held) = self.waiting.iter_mut().flatten().find(|w| w.process == filter.process)
        {
            return Ok(Some(core::mem::replace(held, filter)));
        }
        match self.waiting.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(filter);
                self.count += 1;
                Ok(None)
            }
            None => Err(filter),
        }
    }

    /// The filter waiting for process `process`, if one is.
    pub fn get(&self, process: u64) -> Option<&WaitingFilter<T>> {
        self.waiting.iter().flatten().find(|w| w.process == process)
    }

    /// Takes out the filter waiting for process `process`, if one is: for
    /// its exec, or as it ends.
    pub fn take(&mut self, process: u64) -> Option<WaitingFilter<T>> {
        let slot = self
            .waiting
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(|w| w.process == process))?;
        self.count -= 1;
        slot.take()
    }
}

impl<T> Default for ExecFilters<T> {
    fn default() -> ExecFilters<T> {
        ExecFilters::new()
    }
}
