// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the files of a resource domain's `/processes` say of its processes
//! (radix-proc(5)): the `key: value` lines of a process's `status`, and
//! the CPU time the processes of a domain have used. linuxd's `cpu.stat`
//! and Hull's `events --stats` both sum it, so that a container's cgroup
//! and Podman's `stats` give the same figure.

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
