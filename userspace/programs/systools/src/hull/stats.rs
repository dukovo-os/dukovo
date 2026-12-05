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
//! The statistics have no `network_interfaces`: a network space keeps no
//! counters yet, and Podman shows 0 for a container that lists none.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The bytes of memory a page of the kernel's accounting is.
const PAGE_BYTES: u64 = 4096;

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
    let limit = if figures.limit_pages == u64::MAX { u64::MAX } else { pages(figures.limit_pages) };
    let thread_limit =
        if figures.thread_limit == u32::MAX { 0 } else { u64::from(figures.thread_limit) };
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

    #[test]
    fn the_line_has_the_fields_podman_reads_in_runcs_shape() {
        assert_eq!(
            event("web", &figures()).unwrap(),
            r#"{"type":"stats","id":"web","data":{"cpu":{"usage":{"total":3001500000,"user":3000000000,"kernel":1500000}},"memory":{"usage":{"usage":1228800,"max":2097152,"limit":134217728},"raw":{}},"pids":{"current":5,"limit":64},"blkio":{"ioServiceBytesRecursive":[{"op":"read","value":4096},{"op":"write","value":8192}]}}}"#
        );
    }

    #[test]
    fn a_domain_without_limits_gives_runcs_numbers_for_none() {
        let free = Figures { limit_pages: u64::MAX, thread_limit: u32::MAX, ..figures() };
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
}
