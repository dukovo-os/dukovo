//! The scheduler's calls the pool makes, on Linux and on Radix: a
//! thread's nice level and policy, its CPU mask, and the limits on asking
//! for more of the CPU. Radix takes Linux's numbers and rules for all of
//! them (radix-process(2) `priority`, `scheduling`, `set_affinity` and
//! `affinity`; ADR 0074), so one set of calls serves both, through sysapi
//! where it has a wrapper and the C library where it has none.
//!
//! The `unsafe` here is what sysapi would hold for DukUI, which has none
//! (fact 48's rule, section 4.5): the spike shows which wrappers sysapi
//! lacks (`scheduling`, the affinity calls).

use std::io;

use sysapi::process::{self as process, Who};

/// A fair-class policy (radix-scheduling(7)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// The fair class at the thread's nice level (SCHED_OTHER).
    Other,
    /// The fair class, for work that is not interactive (SCHED_BATCH).
    Batch,
    /// The fair class at its smallest share (SCHED_IDLE).
    Idle,
}

impl Policy {
    fn number(self) -> libc::c_int {
        match self {
            Policy::Other => libc::SCHED_OTHER,
            Policy::Batch => libc::SCHED_BATCH,
            Policy::Idle => libc::SCHED_IDLE,
        }
    }
}

/// Sets the calling thread's nice level. On Linux as on Radix, a
/// process number of 0 names the calling thread alone.
pub fn set_nice(nice: i32) -> io::Result<()> {
    process::set_priority(Who::Process(0), nice)
}

/// The calling thread's nice level.
pub fn nice() -> io::Result<i32> {
    process::priority(Who::Process(0))
}

/// Puts the calling thread in `policy`, at real-time priority 0.
pub fn set_policy(policy: Policy) -> io::Result<()> {
    // SAFETY: sched_param is plain integers, for which zero is a value.
    let mut param: libc::sched_param = unsafe { std::mem::zeroed() };
    param.sched_priority = 0;
    // SAFETY: sched_setscheduler reads the parameter it is given; thread
    // 0 is the calling one.
    if unsafe { libc::sched_setscheduler(0, policy.number(), &raw const param) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The calling thread's kernel thread number, which the affinity calls
/// take.
pub fn thread_id() -> u64 {
    // SAFETY: gettid takes nothing and cannot fail.
    let id = unsafe { libc::gettid() };
    u64::try_from(id).unwrap_or(0)
}

/// The most CPUs a mask names here: glibc's and mlibc's `cpu_set_t`.
const CPU_SET_SIZE: usize = 1024;

#[cfg(target_os = "radix")]
unsafe extern "C" {
    // mlibc exports both with its glibc option (mlibc patch 0043), but
    // the libc crate's Radix module does not declare them.
    fn sched_getaffinity(
        pid: libc::pid_t,
        size: libc::size_t,
        mask: *mut libc::cpu_set_t,
    ) -> libc::c_int;
    fn sched_setaffinity(
        pid: libc::pid_t,
        size: libc::size_t,
        mask: *const libc::cpu_set_t,
    ) -> libc::c_int;
}

#[cfg(not(target_os = "radix"))]
use libc::{sched_getaffinity, sched_setaffinity};

/// The CPUs thread `thread` may run on (0: the calling one), in order.
pub fn affinity(thread: u64) -> io::Result<Vec<usize>> {
    let pid = libc::pid_t::try_from(thread).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: cpu_set_t is a bit array, for which zero is the empty set.
    let mut mask: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    // SAFETY: the call writes at most the size it is given into `mask`.
    let status =
        unsafe { sched_getaffinity(pid, size_of::<libc::cpu_set_t>(), &raw mut mask) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    // The CPU_ macros are safe functions in the libc crate on Linux and
    // unsafe ones on Radix.
    #[allow(unused_unsafe)]
    let cpus = (0..CPU_SET_SIZE)
        // SAFETY: CPU_ISSET reads one bit of the set, for a CPU number
        // below the set's size.
        .filter(|&cpu| unsafe { libc::CPU_ISSET(cpu, &mask) })
        .collect();
    Ok(cpus)
}

/// Lets thread `thread` (0: the calling one) run only on `cpus`.
pub fn set_affinity(thread: u64, cpus: &[usize]) -> io::Result<()> {
    let pid = libc::pid_t::try_from(thread).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: cpu_set_t is a bit array, for which zero is the empty set.
    let mut mask: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    for &cpu in cpus.iter().filter(|&&cpu| cpu < CPU_SET_SIZE) {
        // SAFETY: CPU_SET writes one bit of the set, for a CPU number
        // below the set's size (safe on Linux, unsafe on Radix).
        #[allow(unused_unsafe)]
        unsafe {
            libc::CPU_SET(cpu, &mut mask);
        }
    }
    // SAFETY: the call reads the set it is given, of the size it is told.
    let status = unsafe { sched_setaffinity(pid, size_of::<libc::cpu_set_t>(), &raw const mask) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A limit on asking for more of the CPU (ADR 0074, getrlimit(2)).
#[derive(Clone, Copy)]
pub enum Limit {
    /// RLIMIT_NICE: a thread may go down to nice 20 less it.
    Nice,
    /// RLIMIT_RTPRIO: the highest real-time priority it may take.
    RealTimePriority,
}

/// The soft and hard values of `limit`; `u64::MAX` is no limit.
pub fn limit(limit: Limit) -> io::Result<(u64, u64)> {
    let resource = match limit {
        Limit::Nice => libc::RLIMIT_NICE,
        Limit::RealTimePriority => libc::RLIMIT_RTPRIO,
    };
    // glibc's type for a resource is unsigned, mlibc's an int; both hold
    // the same small numbers.
    #[allow(clippy::cast_possible_wrap, clippy::unnecessary_cast)]
    process::limit(resource as libc::c_int)
}

/// The user the process acts for.
pub fn effective_user() -> u32 {
    // SAFETY: geteuid takes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

/// The processor's name, where the system shows one: Linux's
/// /proc/cpuinfo. Radix's /processes has no such file, so the lab's
/// machine file names it there.
pub fn cpu_model() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.split_once(':'))
                .map(|(_, name)| name.trim().to_string())
        })
        .unwrap_or_else(|| "unknown".to_string())
}
