// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull events --stats ID` (ADR 0635): the one line of JSON that runc's
//! command prints and Podman's `stats` reads, made from what the
//! container's resource domain keeps.
//!
//! The keeper holds the domain, so it reads the figures ([`Figures`]) and
//! `events` asks it for them. The CPU time is the sum of what the domain's
//! processes have used, without linuxd's own, which linuxd's `cpu.stat`
//! leaves out too; both sum it with `sysapi::domain::CpuTime`.
//!
//! The sum covers the processes that are alive when it is made, so it falls
//! when a process ends: the kernel keeps no counter that holds the time of
//! processes that have ended. Podman reads a total that falls as a restart of
//! the container, so a container that starts and ends short processes shows
//! odd CPU figures in `podman stats`. docs/deferred.md lists the counter that
//! would fix it.
//!
//! The statistics have no `network_interfaces`: a network space keeps no
//! counters yet, and Podman shows 0 for a container that lists none.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sysapi::domain::{CpuTime, PAGE_BYTES};

use radix_abi::resource_domain::{NO_LIMIT, NO_THREAD_LIMIT};

/// What the domain keeps, as the keeper reads it and sends it to `events`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figures {
    /// The CPU time its processes ran in user mode, in nanoseconds.
    pub user_ns: u64,
    /// The CPU time its processes ran in the kernel, in nanoseconds.
    pub system_ns: u64,
    /// The pages charged to it and the domains below it.
    pub usage_pages: u64,
    /// The most pages that were charged at once.
    pub peak_pages: u64,
    /// Its memory limit in pages, `resource_domain::NO_LIMIT` for none.
    pub limit_pages: u64,
    /// Its threads and those of the domains below it.
    pub threads: u32,
    /// Its thread limit, `resource_domain::NO_THREAD_LIMIT` for none.
    pub thread_limit: u32,
    /// The bytes it has read from disks.
    pub read_bytes: u64,
    /// The bytes it has written to disks.
    pub written_bytes: u64,
}

/// The CPU time of the processes of a domain whose numbers are `names`, but
/// the one numbered `skip` (linuxd, which linuxd's `cpu.stat` leaves out as
/// well). `status_of` gives the `status` file of the process of a name, and
/// `None` for a process that ended since the list was read.
pub fn cpu_time<N: AsRef<str>>(
    names: impl IntoIterator<Item = N>,
    skip: u64,
    mut status_of: impl FnMut(&str) -> Option<Vec<u8>>,
) -> CpuTime {
    let mut cpu = CpuTime::default();
    for name in names {
        let name = name.as_ref();
        if name.parse() == Ok(skip) {
            continue;
        }
        if let Some(status) = status_of(name) {
            cpu.add_status(&status);
        }
    }
    cpu
}

#[derive(Serialize)]
struct Event<'a> {
    r#type: &'static str,
    id: &'a str,
    data: Data,
}

#[derive(Serialize)]
struct Data {
    cpu: Cpu,
    memory: Memory,
    pids: Pids,
    blkio: Blkio,
}

#[derive(Serialize)]
struct Cpu {
    usage: CpuUsage,
}

#[derive(Serialize)]
struct CpuUsage {
    total: u64,
    user: u64,
    kernel: u64,
}

#[derive(Serialize)]
struct Memory {
    usage: MemoryUsage,
    raw: BTreeMap<String, u64>,
}

#[derive(Serialize)]
struct MemoryUsage {
    usage: u64,
    max: u64,
    limit: u64,
}

#[derive(Serialize)]
struct Pids {
    current: u64,
    limit: u64,
}

#[derive(Serialize)]
struct Blkio {
    #[serde(rename = "ioServiceBytesRecursive")]
    io_service_bytes_recursive: [Transfer; 2],
}

#[derive(Serialize)]
struct Transfer {
    op: &'static str,
    value: u64,
}

/// The line `events --stats` prints for container `id`, as runc's: a
/// memory limit that is none is the largest number, as runc reads cgroup
/// v2's `max`, and a thread limit that is none is 0, as runc writes it.
///
/// # Errors
///
/// When `id` does not go into JSON, which it always does as text.
pub fn event(id: &str, figures: &Figures) -> serde_json::Result<String> {
    let pages = |count: u64| count.saturating_mul(PAGE_BYTES);
    let limit = if figures.limit_pages == NO_LIMIT { u64::MAX } else { pages(figures.limit_pages) };
    let thread_limit =
        if figures.thread_limit == NO_THREAD_LIMIT { 0 } else { u64::from(figures.thread_limit) };
    let event = Event {
        r#type: "stats",
        id,
        data: Data {
            cpu: Cpu {
                usage: CpuUsage {
                    total: figures.user_ns.saturating_add(figures.system_ns),
                    user: figures.user_ns,
                    kernel: figures.system_ns,
                },
            },
            memory: Memory {
                usage: MemoryUsage {
                    usage: pages(figures.usage_pages),
                    max: pages(figures.peak_pages),
                    limit,
                },
                raw: BTreeMap::new(),
            },
            pids: Pids { current: u64::from(figures.threads), limit: thread_limit },
            blkio: Blkio {
                io_service_bytes_recursive: [
                    Transfer { op: "read", value: figures.read_bytes },
                    Transfer { op: "write", value: figures.written_bytes },
                ],
            },
        },
    };
    serde_json::to_string(&event)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn figures() -> Figures {
        Figures {
            user_ns: 3_000_000_000,
            system_ns: 1_500_000,
            usage_pages: 300,
            peak_pages: 512,
            limit_pages: 32768,
            threads: 5,
            thread_limit: 64,
            read_bytes: 4096,
            written_bytes: 8192,
        }
    }

    /// The line of this test is the text that libpod/runtimestats'
    /// `statsFixture` holds in the patch of Podman's libpod
    /// (ports/podman/patches/0002), which parses it: a field renamed on one
    /// side fails a test on the other.
    #[test]
    fn the_line_has_the_fields_podman_reads_in_runcs_shape() {
        assert_eq!(
            event("web", &figures()).unwrap(),
            r#"{"type":"stats","id":"web","data":{"cpu":{"usage":{"total":3001500000,"user":3000000000,"kernel":1500000}},"memory":{"usage":{"usage":1228800,"max":2097152,"limit":134217728},"raw":{}},"pids":{"current":5,"limit":64},"blkio":{"ioServiceBytesRecursive":[{"op":"read","value":4096},{"op":"write","value":8192}]}}}"#
        );
    }

    #[test]
    fn a_domain_without_limits_gives_runcs_numbers_for_none() {
        let free = Figures { limit_pages: NO_LIMIT, thread_limit: NO_THREAD_LIMIT, ..figures() };
        let line: serde_json::Value = serde_json::from_str(&event("db", &free).unwrap()).unwrap();
        assert_eq!(line["data"]["memory"]["usage"]["limit"], u64::MAX);
        assert_eq!(line["data"]["pids"]["limit"], 0);
        assert_eq!(line["data"]["pids"]["current"], 5);
    }

    #[test]
    fn the_line_leaves_out_the_network_interfaces() {
        let line: serde_json::Value =
            serde_json::from_str(&event("x", &Figures::default()).unwrap()).unwrap();
        assert!(line["data"].get("network_interfaces").is_none());
        assert_eq!(line["data"]["cpu"]["usage"]["total"], 0);
    }

    #[test]
    fn the_keepers_figures_go_to_events_and_come_back_the_same() {
        let sent = serde_json::to_string(&figures()).unwrap();
        assert_eq!(serde_json::from_str::<Figures>(&sent).unwrap(), figures());
    }

    #[test]
    fn a_memory_figure_that_would_overflow_stops_at_the_largest_number() {
        let huge =
            Figures { usage_pages: u64::MAX - 1, user_ns: u64::MAX, system_ns: 9, ..figures() };
        let line: serde_json::Value = serde_json::from_str(&event("x", &huge).unwrap()).unwrap();
        assert_eq!(line["data"]["memory"]["usage"]["usage"], u64::MAX);
        assert_eq!(line["data"]["cpu"]["usage"]["total"], u64::MAX);
    }

    #[test]
    fn the_cpu_time_leaves_out_linuxd_and_the_processes_that_ended() {
        let statuses = |name: &str| match name {
            "7" => Some(b"user_ns: 100\nsystem_ns: 10\n".to_vec()),
            "9" => Some(b"user_ns: 5000\nsystem_ns: 500\n".to_vec()),
            "12" => Some(b"user_ns: 20\nsystem_ns: 2\n".to_vec()),
            _ => None,
        };
        // Process 9 is linuxd; 13 has ended since the list was read.
        let time = cpu_time(["7", "9", "12", "13"], 9, statuses);
        assert_eq!(time, CpuTime { user_ns: 120, system_ns: 12 });
        // A name that is no number is not the skipped one.
        assert_eq!(cpu_time(["x"], 0, |_| Some(b"user_ns: 1\n".to_vec())).user_ns, 1);
    }
}
