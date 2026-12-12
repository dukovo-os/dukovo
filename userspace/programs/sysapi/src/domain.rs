// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the files of a resource domain's `/processes` say of its processes
//! (radix-proc(5)): the `key: value` lines of a process's `status`, and
//! the CPU time the processes of a domain have used. linuxd's `cpu.stat`
//! and Hull's `events --stats` both sum it, so that a container's cgroup
//! and Podman's `stats` give the same figure.
//!
//! [`value`] and [`number`] read any `key: value` file under `/processes`
//! (radix-proc(5)): linuxd reads a process's `status`, and the machine's
//! `stat`, `meminfo`, `uptime` and `load`, through them, and
//! [`CpuTime`] reads `user_ns` and `system_ns` of a `status`. They check no
//! file's name, so a caller names the file it means.
//!
//! The CPU time is the sum over the processes that exist when the files are
//! read. The time of a process that has ended leaves the sum, so the total
//! falls when one ends, which a counter of CPU time must not do.
//!
//! A container's domain also runs its linuxd, whose threads are none of
//! the container's: [`domain_thread_limit`] gives them room above the
//! container's own limit, and [`container_threads`] leaves them out of
//! what the container and Podman are shown, as Linux's pids controller
//! counts no task of the runtime's or of conmon's, which run outside the
//! container's cgroup.

/// The bytes of memory a page of the kernel's accounting is.
pub const PAGE_BYTES: u64 = 4096;

/// The value of the line `key: value` of `text`, a file of such lines.
/// The key is matched whole, so `user` finds `user: 0` and not
/// `user_ns: 5`.
#[must_use]
pub fn value<'a>(text: &'a [u8], key: &str) -> Option<&'a [u8]> {
    text.split(|&byte| byte == b'\n')
        .find_map(|line| line.strip_prefix(key.as_bytes())?.strip_prefix(b": "))
}

/// The number that starts the value of `key`: 1024 for `total: 1024 KiB`.
#[must_use]
pub fn number(text: &[u8], key: &str) -> Option<u64> {
    let value = value(text, key)?;
    let digits = value.split(|&byte| byte == b' ').next()?;
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The threads a container's linuxd runs in the container's domain: the
/// one that serves its filesystem, the one that serves its control socket
/// (Hull's `describe` and `adopt`), and the three that answer its calls.
pub const LINUXD_THREADS: u32 = 5;

/// The domain's thread limit for a container whose own limit is `limit`
/// threads: room for linuxd's as well.
#[must_use]
pub fn domain_thread_limit(limit: u32) -> u32 {
    limit.saturating_add(LINUXD_THREADS)
}

/// The container's own threads and thread limit, from the `threads` its
/// domain counts and the domain's `limit`, which is `none` for no limit:
/// linuxd's are left out of both.
#[must_use]
pub fn container_threads(threads: u32, limit: u32, none: u32) -> (u32, u32) {
    let limit = if limit == none { none } else { limit.saturating_sub(LINUXD_THREADS) };
    (threads.saturating_sub(LINUXD_THREADS), limit)
}

/// The CPU time of some processes, in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTime {
    /// The time their threads ran in user mode.
    pub user_ns: u64,
    /// The time their threads ran in the kernel.
    pub system_ns: u64,
}

impl CpuTime {
    /// Adds the times of the process whose `status` file is `status`. A
    /// file without the lines adds nothing: the kernel writes them for
    /// every process, so one without is a process that is gone.
    pub fn add_status(&mut self, status: &[u8]) {
        let count = |key| number(status, key).unwrap_or(0);
        self.user_ns = self.user_ns.saturating_add(count("user_ns"));
        self.system_ns = self.system_ns.saturating_add(count("system_ns"));
    }

    /// The user and system time together.
    #[must_use]
    pub fn total_ns(self) -> u64 {
        self.user_ns.saturating_add(self.system_ns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linuxds_threads_have_room_above_a_containers_limit_and_are_not_shown() {
        const NONE: u32 = u32::MAX;
        assert_eq!(domain_thread_limit(16), 16 + LINUXD_THREADS);
        assert_eq!(domain_thread_limit(u32::MAX), u32::MAX);
        let domain = domain_thread_limit(16);
        assert_eq!(container_threads(LINUXD_THREADS + 11, domain, NONE), (11, 16));
        assert_eq!(container_threads(LINUXD_THREADS, NONE, NONE), (0, NONE));
        // While linuxd starts, the domain may count fewer than its threads.
        assert_eq!(container_threads(1, 0, NONE), (0, 0));
    }

    #[test]
    fn a_key_is_matched_whole() {
        let text = b"user_ns: 5\nuser: 7\nname: a b\n";
        assert_eq!(value(text, "user"), Some(&b"7"[..]));
        assert_eq!(number(text, "user_ns"), Some(5));
        assert_eq!(value(text, "use"), None);
    }

    #[test]
    fn a_number_stops_at_its_unit() {
        assert_eq!(number(b"total: 1024 KiB\n", "total"), Some(1024));
        assert_eq!(number(b"total: many\n", "total"), None);
    }

    #[test]
    fn the_time_of_each_process_is_added() {
        let mut time = CpuTime::default();
        time.add_status(b"name: a\nuser_ns: 3000000000\nsystem_ns: 1500000\nuser: 0\n");
        time.add_status(b"user_ns: 500\nsystem_ns: 250\n");
        // A process that has gone adds nothing.
        time.add_status(b"");
        assert_eq!(time, CpuTime { user_ns: 3_000_000_500, system_ns: 1_500_250 });
        assert_eq!(time.total_ns(), 3_001_500_750);
    }

    #[test]
    fn the_time_stops_at_the_most_a_counter_holds() {
        let mut time = CpuTime { user_ns: u64::MAX - 1, system_ns: 0 };
        time.add_status(b"user_ns: 5\nsystem_ns: 7\n");
        assert_eq!(time, CpuTime { user_ns: u64::MAX, system_ns: 7 });
        assert_eq!(time.total_ns(), u64::MAX);
    }
}
