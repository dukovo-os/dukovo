// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a container's linuxd knows of the container (`linuxd serve
//! --container`, ADR 0631, 0632 and 0634): the numbers its processes have
//! in the container's number space, its user map, its host name, the
//! figures of its resource domain, and how far its CLOCK_BOOTTIME is from
//! the machine's (ADR 0956).
//!
//! The filesystem works through [`Container`], so that the host's tests
//! run it against [`Fake`], a container in memory. [`Inside`] is the real
//! one: it reads the objects the launcher gave linuxd in SLOT_NUMBERS,
//! SLOT_USERS, SLOT_HOST and SLOT_DOMAIN (radix-startup(2)).
//!
//! linuxd itself runs in the machine's number space, so none of its own
//! numbers is in the container's and nothing in the container shows one
//! (radix-number-space(2)). When `/proc` shows a number that is not the
//! container's, or a limit that is not the domain's, look here first.

use std::io;

use radix_abi::{host_name, number_space, resource_domain, startup, user_map};

use crate::sys::{SYS, errno_of};

/// One range of a user or group map: the first inside id, the first
/// outside id and how many ids, as a line of `uid_map` gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The first id inside the container.
    pub inside: u32,
    /// The first id outside, which the range stands for.
    pub outside: u32,
    /// How many ids the range holds.
    pub count: u32,
}

/// The ranges of a map of users, or of groups, in the order of their
/// inside ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IdMap {
    ranges: Vec<Range>,
}

impl IdMap {
    /// The map of `ranges`.
    pub fn new(ranges: Vec<Range>) -> IdMap {
        IdMap { ranges }
    }

    /// The map `count` triples of little-endian u32s in `bytes` give, as
    /// radix-user-map(2)'s `info` writes them: inside, outside, count.
    pub fn parse(bytes: &[u8], count: usize) -> IdMap {
        let word = |at: usize| {
            let field = bytes.get(at..at + 4).and_then(|field| <[u8; 4]>::try_from(field).ok());
            field.map_or(0, u32::from_le_bytes)
        };
        let ranges = (0..count.min(bytes.len() / 12))
            .map(|index| Range {
                inside: word(index * 12),
                outside: word(index * 12 + 4),
                count: word(index * 12 + 8),
            })
            .collect();
        IdMap { ranges }
    }

    /// The id inside that stands for `outside`, if the map holds it.
    pub fn inside_of(&self, outside: u32) -> Option<u32> {
        self.ranges.iter().find_map(|range| {
            let offset = outside.checked_sub(range.outside)?;
            if offset >= range.count {
                return None;
            }
            range.inside.checked_add(offset)
        })
    }

    /// The text of `uid_map` or `gid_map`: each range on a line, its
    /// three numbers in fields of 10 columns, as Linux's `map_show`
    /// writes them.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for range in &self.ranges {
            text.push_str(&format!(
                "{:>10} {:>10} {:>10}\n",
                range.inside, range.outside, range.count
            ));
        }
        text
    }
}

/// A container's user map: its ranges of users and of groups, and the
/// user who made it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserMap {
    /// The ranges of users.
    pub users: IdMap,
    /// The ranges of groups.
    pub groups: IdMap,
    /// The real user who made the map: the only user the container's
    /// processes truly are.
    pub owner: u32,
}

impl UserMap {
    /// The user a file or process of the real user `outside` shows as
    /// inside: the id the map gives its maker, and the overflow id for
    /// anyone else, as a file of another user shows in a container
    /// (radix-user-map(2)).
    pub fn user(&self, outside: u32) -> u32 {
        if outside != self.owner {
            return user_map::OVERFLOW_ID;
        }
        self.users.inside_of(outside).unwrap_or(user_map::OVERFLOW_ID)
    }

    /// The group a real group `outside` shows as inside, the overflow id
    /// if the map holds none for it.
    pub fn group(&self, outside: u32) -> u32 {
        self.groups.inside_of(outside).unwrap_or(user_map::OVERFLOW_ID)
    }

    /// The text of `setgroups`: Linux lets a process drop its groups only
    /// where the container's map has groups (the Linux table refuses
    /// `setgroups` until it does, ADR 0632).
    pub fn setgroups(&self) -> &'static str {
        if self.groups.ranges.is_empty() { "deny\n" } else { "allow\n" }
    }
}

/// A container's host name and NIS domain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostName {
    /// The name, which `uname -n` shows.
    pub name: String,
    /// The NIS domain.
    pub domain: String,
}

/// How many 64-bit words hold a bit for each of the kernel's CPUs
/// (`MAX_CPUS`, 256).
pub const CPU_WORDS: usize = 4;

/// A set of CPUs as the kernel keeps one: bit n % 64 of word n / 64 for
/// CPU n, which is also the byte order of radix-process(2)'s masks on a
/// little-endian machine.
pub type CpuMask = [u64; CPU_WORDS];

/// What the container's resource domain keeps: the figures of
/// radix-resource-domain(2)'s `info`, `usage`, `io`, `cpu`, `cpu_usage`,
/// `freezing` and `cpus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    /// The CPU weight.
    pub weight: u32,
    /// How many times the out-of-memory policy has stopped the domain.
    pub oom_stops: u32,
    /// The pages charged to it and the domains below it.
    pub usage_pages: u64,
    /// The most pages that were charged at once.
    pub peak_pages: u64,
    /// Its memory limit in pages, `resource_domain::NO_LIMIT` for none.
    pub limit_pages: u64,
    /// How many charges its limit refused.
    pub refused: u64,
    /// Its threads and those of the domains below it.
    pub threads: u32,
    /// Its thread limit, `resource_domain::NO_THREAD_LIMIT` for none.
    pub thread_limit: u32,
    /// The bytes it has read from disks.
    pub read_bytes: u64,
    /// The bytes it has written to disks.
    pub written_bytes: u64,
    /// The read requests.
    pub reads: u64,
    /// The write requests.
    pub writes: u64,
    /// Its disk I/O weight.
    pub io_weight: u32,
    /// The bytes it may read each second, `NO_LIMIT` for no rate.
    pub read_bps: u64,
    /// The bytes it may write each second, `NO_LIMIT` for no rate.
    pub write_bps: u64,
    /// The read requests it may make each second, `NO_LIMIT` for none.
    pub read_iops: u64,
    /// The write requests it may make each second, `NO_LIMIT` for none.
    pub write_iops: u64,
    /// Its CPU quota in nanoseconds each period, `resource_domain::NO_QUOTA`
    /// for none.
    pub cpu_quota_ns: u64,
    /// The length of its CPU quota's period in nanoseconds.
    pub cpu_period_ns: u64,
    /// The unused quota in nanoseconds that carries over to later periods.
    pub cpu_burst_ns: u64,
    /// Whether it shares the CPUs as a SCHED_IDLE task does.
    pub idle: bool,
    /// The time its threads ran in user mode, those that have ended
    /// included.
    pub user_ns: u64,
    /// The time its threads ran in the kernel, those that have ended
    /// included.
    pub system_ns: u64,
    /// The periods in which it ran, while it has a quota.
    pub periods: u64,
    /// The periods in which its quota held it.
    pub throttled_periods: u64,
    /// How long its quota held it, in nanoseconds.
    pub throttled_ns: u64,
    /// The periods in which it used more than its quota.
    pub bursts: u64,
    /// By how much it used more than its quota, in nanoseconds.
    pub burst_ns: u64,
    /// Whether it is frozen by its own setting.
    pub freeze_asked: bool,
    /// Whether every thread of it waits, because it or a domain above it
    /// is frozen.
    pub frozen: bool,
    /// The CPUs it names itself, none for its parent's.
    pub cpus: CpuMask,
    /// The CPUs its threads run on.
    pub effective_cpus: CpuMask,
    /// The memory nodes it names itself, a bit for each, 0 for its
    /// parent's.
    pub nodes: u64,
    /// The memory nodes its threads take memory from.
    pub effective_nodes: u64,
}

/// What one process is to another, by the container's user map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The effective user and group of the one looked at, which own its
    /// files in `/proc`.
    pub user: u32,
    /// The group.
    pub group: u32,
    /// Whether the other may look into it: Linux's ptrace access check, by
    /// the ids it opens files as (proc(5), PTRACE_MODE_READ_FSCREDS).
    pub may_look: bool,
}

/// The container a linuxd serves.
pub trait Container: Send + Sync {
    /// The number in the container's space of the process or thread whose
    /// machine number is `machine`; `None` if it is not in the space.
    fn local(&self, machine: u64) -> Option<u64>;

    /// The machine number of the process or thread whose number in the
    /// container's space is `local`; `None` if none has it.
    fn machine(&self, local: u64) -> Option<u64>;

    /// What the process `at` is to the process `from`, both machine
    /// numbers; `None` if `at` has gone or is not in the container's map.
    fn look(&self, from: u64, at: u64) -> Option<Look>;

    /// The container's user map.
    fn users(&self) -> &UserMap;

    /// The container's host name and domain as they are now.
    ///
    /// # Errors
    ///
    /// If the kernel does not answer for the host name object.
    fn host_name(&self) -> io::Result<HostName>;

    /// The figures of the container's resource domain as they are now.
    ///
    /// # Errors
    ///
    /// If the kernel does not answer for the domain.
    fn figures(&self) -> io::Result<Figures>;

    /// How far the container's CLOCK_BOOTTIME is from the machine's, in
    /// nanoseconds: what its uptime and its processes' start times add.
    fn boottime_offset_ns(&self) -> i64;
}

/// The kernel's buffer for a CPU mask, which holds a bit for each of its
/// CPUs.
const CPU_BYTES: usize = CPU_WORDS * 8;

/// The mask the first `size` of `bytes` hold, little-endian words.
fn cpu_mask(bytes: &[u8; CPU_BYTES], size: u64) -> CpuMask {
    let size = usize::try_from(size).map_or(CPU_BYTES, |size| size.min(CPU_BYTES));
    let mut mask = CpuMask::default();
    for (word, chunk) in mask.iter_mut().zip(bytes[..size].chunks(8)) {
        let mut padded = [0u8; 8];
        padded[..chunk.len()].copy_from_slice(chunk);
        *word = u64::from_le_bytes(padded);
    }
    mask
}

/// A failed call of the kernel's, as the error it is.
fn failed(status: radix_abi::Status) -> io::Error {
    io::Error::from_raw_os_error(errno_of(status))
}

/// The container linuxd was started in: the objects in its startup slots.
#[derive(Clone)]
pub struct Inside {
    users: UserMap,
    /// The number space's boot time offset, which never changes once a
    /// process is in the space.
    boottime_ns: i64,
}

impl Inside {
    /// The container of the objects in SLOT_NUMBERS, SLOT_USERS, SLOT_HOST
    /// and SLOT_DOMAIN, whose user map and clock offsets are read now:
    /// neither changes.
    ///
    /// # Errors
    ///
    /// If a slot is empty or holds an object of another kind, which means
    /// the launcher did not start linuxd for a container.
    pub fn open() -> io::Result<Inside> {
        let ranges = user_map::RANGES_MAX as usize;
        let (mut users, mut groups) = (vec![0u8; ranges * 12], vec![0u8; ranges * 12]);
        let info =
            user_map::info(&SYS, startup::SLOT_USERS, &mut users, &mut groups).map_err(failed)?;
        number_space::info(&SYS, startup::SLOT_NUMBERS).map_err(failed)?;
        let offsets = number_space::clock_offsets(&SYS, startup::SLOT_NUMBERS).map_err(failed)?;
        host_name::get(&SYS, startup::SLOT_HOST, &mut [0u8; 64], &mut [0u8; 64]).map_err(failed)?;
        resource_domain::info(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        Ok(Inside {
            users: UserMap {
                users: IdMap::parse(&users, info.user_ranges as usize),
                groups: IdMap::parse(&groups, info.group_ranges as usize),
                owner: info.owner,
            },
            boottime_ns: offsets.boottime_ns,
        })
    }
}

impl Container for Inside {
    fn local(&self, machine: u64) -> Option<u64> {
        number_space::local(&SYS, startup::SLOT_NUMBERS, machine).ok().map(|found| found.number)
    }

    fn machine(&self, local: u64) -> Option<u64> {
        number_space::machine(&SYS, startup::SLOT_NUMBERS, local).ok().map(|found| found.machine)
    }

    fn look(&self, from: u64, at: u64) -> Option<Look> {
        let found = user_map::look(&SYS, startup::SLOT_USERS, from, at).ok()?;
        Some(Look { user: found.user, group: found.group, may_look: found.may_look })
    }

    fn users(&self) -> &UserMap {
        &self.users
    }

    fn host_name(&self) -> io::Result<HostName> {
        let (mut name, mut domain) = (vec![0u8; 64], vec![0u8; 64]);
        let got =
            host_name::get(&SYS, startup::SLOT_HOST, &mut name, &mut domain).map_err(failed)?;
        let text = |bytes: &[u8], len: u32| {
            String::from_utf8_lossy(&bytes[..(len as usize).min(bytes.len())]).into_owned()
        };
        Ok(HostName { name: text(&name, got.name_len), domain: text(&domain, got.domain_len) })
    }

    fn figures(&self) -> io::Result<Figures> {
        let info = resource_domain::info(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        let usage = resource_domain::usage(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        let io = resource_domain::io(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        let cap = resource_domain::cpu(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        let cpu = resource_domain::cpu_usage(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        let freezing = resource_domain::freezing(&SYS, startup::SLOT_DOMAIN).map_err(failed)?;
        let (mut own, mut effective) = ([0u8; CPU_BYTES], [0u8; CPU_BYTES]);
        let sets = resource_domain::cpus(&SYS, startup::SLOT_DOMAIN, &mut own, &mut effective)
            .map_err(failed)?;
        // This linuxd's own threads are none of the container's.
        let (threads, thread_limit) = sysapi::domain::container_threads(
            usage.threads,
            usage.thread_limit,
            resource_domain::NO_THREAD_LIMIT,
        );
        Ok(Figures {
            weight: info.weight,
            oom_stops: info.oom_stops,
            usage_pages: info.usage_pages,
            peak_pages: info.peak_pages,
            limit_pages: info.limit_pages,
            refused: info.refused,
            threads,
            thread_limit,
            read_bytes: usage.read_bytes,
            written_bytes: usage.written_bytes,
            reads: usage.reads,
            writes: usage.writes,
            io_weight: io.weight,
            read_bps: io.read_bps,
            write_bps: io.write_bps,
            read_iops: io.read_iops,
            write_iops: io.write_iops,
            cpu_quota_ns: cap.quota_ns,
            cpu_period_ns: cap.period_ns,
            cpu_burst_ns: cap.burst_ns,
            idle: cap.idle,
            user_ns: cpu.user_ns,
            system_ns: cpu.system_ns,
            periods: cpu.periods,
            throttled_periods: cpu.throttled_periods,
            throttled_ns: cpu.throttled_ns,
            bursts: cpu.bursts,
            burst_ns: cpu.burst_ns,
            freeze_asked: freezing.asked,
            frozen: freezing.frozen,
            cpus: cpu_mask(&own, sets.size),
            effective_cpus: cpu_mask(&effective, sets.size),
            nodes: sets.nodes,
            effective_nodes: sets.effective_nodes,
        })
    }

    fn boottime_offset_ns(&self) -> i64 {
        self.boottime_ns
    }
}

/// A container in memory, for the host's tests: a table of numbers, a
/// user map, a host name and the domain's figures.
#[cfg(test)]
#[derive(Clone)]
pub struct Fake {
    /// Each process or thread of the space: its number there and its
    /// machine number.
    pub numbers: Vec<(u64, u64)>,
    /// The user map.
    pub map: UserMap,
    /// The user and group inside of each process, by its machine number,
    /// that is not the container's root.
    pub owners: std::collections::BTreeMap<u64, (u32, u32)>,
    /// The processes, by machine number, that have CAP_SYS_PTRACE.
    pub tracers: Vec<u64>,
    /// The processes, by machine number, that have not taken the map.
    pub unmapped: Vec<u64>,
    /// The host name.
    pub host: HostName,
    /// The domain's figures.
    pub figures: Figures,
    /// The boot time offset.
    pub boottime_ns: i64,
}

#[cfg(test)]
impl Fake {
    /// A container whose numbers are `numbers` (local, machine), with the
    /// map `0 1000 1` for users and `0 100 1` for groups made by user
    /// 1000, the name `box`, and a domain with no limits that runs on CPUs
    /// 0 to 3 and memory node 0.
    pub fn new(numbers: &[(u64, u64)]) -> Fake {
        let one = |inside, outside| IdMap::new(vec![Range { inside, outside, count: 1 }]);
        Fake {
            numbers: numbers.to_vec(),
            map: UserMap { users: one(0, 1000), groups: one(0, 100), owner: 1000 },
            owners: std::collections::BTreeMap::new(),
            tracers: Vec::new(),
            unmapped: Vec::new(),
            host: HostName { name: "box".into(), domain: "(none)".into() },
            figures: Figures {
                weight: 100,
                limit_pages: resource_domain::NO_LIMIT,
                thread_limit: resource_domain::NO_THREAD_LIMIT,
                io_weight: 100,
                read_bps: resource_domain::NO_LIMIT,
                write_bps: resource_domain::NO_LIMIT,
                read_iops: resource_domain::NO_LIMIT,
                write_iops: resource_domain::NO_LIMIT,
                cpu_quota_ns: resource_domain::NO_QUOTA,
                cpu_period_ns: resource_domain::PERIOD_DEFAULT_NS,
                effective_cpus: [0b1111, 0, 0, 0],
                effective_nodes: 1,
                ..Figures::default()
            },
            boottime_ns: 0,
        }
    }
}

#[cfg(test)]
impl Container for Fake {
    fn local(&self, machine: u64) -> Option<u64> {
        self.numbers.iter().find(|(_, found)| *found == machine).map(|(local, _)| *local)
    }

    fn machine(&self, local: u64) -> Option<u64> {
        self.numbers.iter().find(|(found, _)| *found == local).map(|(_, machine)| *machine)
    }

    fn look(&self, from: u64, at: u64) -> Option<Look> {
        self.local(at).filter(|_| !self.unmapped.contains(&at))?;
        let owner = |machine| self.owners.get(&machine).copied().unwrap_or((0, 0));
        let ((user, group), known) = (owner(at), self.local(from).is_some());
        let may_look =
            from == at || known && (owner(from) == (user, group) || self.tracers.contains(&from));
        Some(Look { user, group, may_look })
    }

    fn users(&self) -> &UserMap {
        &self.map
    }

    fn host_name(&self) -> io::Result<HostName> {
        Ok(self.host.clone())
    }

    fn figures(&self) -> io::Result<Figures> {
        Ok(self.figures)
    }

    fn boottime_offset_ns(&self) -> i64 {
        self.boottime_ns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(triples: &[[u32; 3]]) -> Vec<u8> {
        triples.iter().flatten().flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn a_cpu_mask_is_read_from_little_endian_words() {
        let mut bytes = [0u8; CPU_BYTES];
        bytes[0] = 0b101;
        bytes[8] = 1;
        bytes[24] = 0x80;
        assert_eq!(cpu_mask(&bytes, 32), [0b101, 1, 0, 0x80]);
        // Bytes past the size the kernel gave are not part of the mask.
        assert_eq!(cpu_mask(&bytes, 8), [0b101, 0, 0, 0]);
        assert_eq!(cpu_mask(&bytes, 3), [0b101, 0, 0, 0]);
    }

    #[test]
    fn a_map_is_read_from_the_kernels_triples() {
        let map = IdMap::parse(&bytes(&[[0, 1000, 1], [1, 100000, 65536]]), 2);
        assert_eq!(map.inside_of(1000), Some(0));
        assert_eq!(map.inside_of(100000), Some(1));
        assert_eq!(map.inside_of(100005), Some(6));
        assert_eq!(map.inside_of(100000 + 65536), None);
        assert_eq!(map.inside_of(999), None);
        // A count the buffer cannot hold reads the ranges it has.
        assert_eq!(IdMap::parse(&bytes(&[[0, 1000, 1]]), 5).text().lines().count(), 1);
    }

    #[test]
    fn the_map_text_is_linuxs_ten_column_fields() {
        let map = IdMap::parse(&bytes(&[[0, 1000, 1], [1, 100000, 65536]]), 2);
        assert_eq!(
            map.text(),
            "         0       1000          1\n         1     100000      65536\n"
        );
        assert_eq!(IdMap::default().text(), "");
    }

    #[test]
    fn only_the_maker_has_an_inside_user() {
        let container = Fake::new(&[]);
        assert_eq!(container.map.user(1000), 0);
        assert_eq!(container.map.user(1001), user_map::OVERFLOW_ID);
        assert_eq!(container.map.group(100), 0);
        assert_eq!(container.map.group(101), user_map::OVERFLOW_ID);
    }

    #[test]
    fn setgroups_is_allowed_where_the_map_has_groups() {
        let mut container = Fake::new(&[]);
        assert_eq!(container.map.setgroups(), "allow\n");
        container.map.groups = IdMap::default();
        assert_eq!(container.map.setgroups(), "deny\n");
    }
}
