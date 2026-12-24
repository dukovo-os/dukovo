// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull events --stats ID` (ADR 0635): the one line of JSON that runc's
//! command prints and Podman's `stats` reads, made from what the
//! container's resource domain keeps.
//!
//! The keeper holds the domain, so it reads the figures ([`Figures`]) and
//! `events` asks it for them. The CPU time is the domain's own counter
//! (`resource_domain cpu_usage`, ADR 0940), which keeps the time of
//! processes that have ended, so the total never falls as Podman requires.
//! It includes linuxd's time, which the counter cannot tell apart. While the
//! domain has a CPU quota, the line has runc's `throttling` figures too.
//!
//! The line has runc's `network_interfaces`, one for each place of the
//! container's network space, from the counters `places` gives; a container
//! on no network, or on the host's, lists none, and Podman shows 0 for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sysapi::domain::PAGE_BYTES;

use radix_abi::resource_domain::{NO_LIMIT, NO_THREAD_LIMIT};

use super::places::{Counters, Link};

/// The file the keeper leaves in a container's state folder when memory
/// ran short for it, for its monitor to read once process 1 has ended.
pub const MEMORY_END: &str = "memory-end";

/// The domain was stopped by the out-of-memory policy.
const STOPPED: &str = "stopped";
/// Its memory limit refused a charge.
const AT_LIMIT: &str = "limit";

/// What the keeper writes in [`MEMORY_END`], from how often the
/// out-of-memory policy stopped the container's domain and the limit
/// refused it a charge, and whether it was asked to kill the container:
/// the SIGKILL that ends process 1 is then no sign of the limit.
#[must_use]
pub fn memory_end(oom_stops: u32, refused: u64, kill_asked: bool) -> Option<&'static str> {
    if oom_stops > 0 {
        Some(STOPPED)
    } else if refused > 0 && !kill_asked {
        Some(AT_LIMIT)
    } else {
        None
    }
}

/// Whether a container ran out of memory, as `end`, the text of
/// [`MEMORY_END`], and the exit status of process 1 say. A page the limit
/// refuses ends the process with SIGKILL and is counted as a refused
/// charge alone, as an allocation that fails and is handled is, so the
/// limit is taken for the cause only of an end by SIGKILL.
#[must_use]
pub fn ran_out_of_memory(end: &str, status: i32) -> bool {
    end == STOPPED || (end == AT_LIMIT && status == 128 + libc::SIGKILL)
}

/// One interface of the container, as runc's `NetworkInterface`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interface {
    /// Its name in the container: `eth0`.
    pub name: String,
    /// What it has received and sent.
    #[serde(flatten)]
    pub counters: Counters,
}

/// What the domain keeps, as the keeper reads it and sends it to `events`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The periods its CPU quota applied in, 0 for a domain with none.
    pub periods: u64,
    /// The periods it was held back for its quota in.
    pub throttled_periods: u64,
    /// For how long it was held back in all, in nanoseconds.
    pub throttled_ns: u64,
    /// Its interfaces, which the keeper reads from the network space and
    /// the domain does not know.
    #[serde(default)]
    pub interfaces: Vec<Interface>,
}

#[derive(Serialize)]
struct Event<'a> {
    r#type: &'static str,
    id: &'a str,
    data: Data<'a>,
}

#[derive(Serialize)]
struct Data<'a> {
    cpu: Cpu,
    memory: Memory,
    pids: Pids,
    blkio: Blkio,
    #[serde(skip_serializing_if = "<[Interface]>::is_empty")]
    network_interfaces: &'a [Interface],
}

#[derive(Serialize)]
struct Cpu {
    usage: CpuUsage,
    #[serde(skip_serializing_if = "Throttling::is_unset")]
    throttling: Throttling,
}

/// runc's `throttling`: left out for a domain with no quota, and a count of
/// 0 left out of it, as runc's `omitempty` leaves it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Throttling {
    #[serde(skip_serializing_if = "is_zero")]
    periods: u64,
    #[serde(skip_serializing_if = "is_zero")]
    throttled_periods: u64,
    #[serde(skip_serializing_if = "is_zero")]
    throttled_time: u64,
}

impl Throttling {
    fn is_unset(&self) -> bool {
        self.periods == 0
    }
}

// serde's `skip_serializing_if` takes a function of a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(count: &u64) -> bool {
    *count == 0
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

/// The interfaces of the places of a container's network space.
#[must_use]
pub fn interfaces(links: &[Link]) -> Vec<Interface> {
    links
        .iter()
        .map(|link| Interface { name: link.name.clone(), counters: link.counters })
        .collect()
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
                throttling: Throttling {
                    periods: figures.periods,
                    throttled_periods: figures.throttled_periods,
                    throttled_time: figures.throttled_ns,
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
            network_interfaces: &figures.interfaces,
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
            periods: 0,
            throttled_periods: 0,
            throttled_ns: 0,
            interfaces: Vec::new(),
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
    fn a_container_ran_out_of_memory_if_the_policy_stopped_it_or_the_limit_killed_it() {
        assert!(ran_out_of_memory(memory_end(1, 0, false).unwrap(), 137));
        assert!(ran_out_of_memory(memory_end(1, 0, true).unwrap(), 0));
        assert!(ran_out_of_memory(memory_end(0, 3, false).unwrap(), 137));
        // An allocation that failed and was handled ends nothing.
        assert!(!ran_out_of_memory(memory_end(0, 3, false).unwrap(), 1));
        assert_eq!(memory_end(0, 3, true), None);
        assert_eq!(memory_end(0, 0, false), None);
    }

    #[test]
    fn a_container_on_no_network_lists_no_interfaces() {
        let line: serde_json::Value =
            serde_json::from_str(&event("x", &Figures::default()).unwrap()).unwrap();
        assert!(line["data"].get("network_interfaces").is_none());
        assert_eq!(line["data"]["cpu"]["usage"]["total"], 0);
    }

    #[test]
    fn the_interfaces_are_the_places_in_their_order() {
        let counters = Counters { rx_bytes: 5, tx_packets: 2, ..Counters::default() };
        let links = [
            Link { name: "eth0".into(), counters, ..Link::default() },
            Link { name: "eth1".into(), ..Link::default() },
        ];
        assert_eq!(
            interfaces(&links),
            [
                Interface { name: "eth0".into(), counters },
                Interface { name: "eth1".into(), counters: Counters::default() },
            ]
        );
        assert_eq!(interfaces(&[]), []);
    }

    #[test]
    fn each_interface_has_runcs_counters() {
        let counters = Counters {
            rx_bytes: 1000,
            rx_packets: 10,
            rx_errors: 1,
            rx_dropped: 2,
            tx_bytes: 2000,
            tx_packets: 20,
            tx_errors: 3,
            tx_dropped: 4,
        };
        let two = Figures {
            interfaces: vec![
                Interface { name: "eth0".into(), counters },
                Interface { name: "eth1".into(), counters: Counters::default() },
            ],
            ..figures()
        };
        let line: serde_json::Value = serde_json::from_str(&event("web", &two).unwrap()).unwrap();
        assert_eq!(
            line["data"]["network_interfaces"],
            serde_json::json!([
                {"name": "eth0", "rx_bytes": 1000, "rx_packets": 10, "rx_errors": 1,
                 "rx_dropped": 2, "tx_bytes": 2000, "tx_packets": 20, "tx_errors": 3,
                 "tx_dropped": 4},
                {"name": "eth1", "rx_bytes": 0, "rx_packets": 0, "rx_errors": 0,
                 "rx_dropped": 0, "tx_bytes": 0, "tx_packets": 0, "tx_errors": 0,
                 "tx_dropped": 0}
            ])
        );
        // They cross from the keeper to `events` with the rest.
        let sent = serde_json::to_string(&two).unwrap();
        assert_eq!(serde_json::from_str::<Figures>(&sent).unwrap(), two);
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
    fn a_domain_with_a_quota_has_runcs_throttling_figures() {
        let capped = Figures {
            periods: 30,
            throttled_periods: 20,
            throttled_ns: 1_500_000_000,
            ..figures()
        };
        let line: serde_json::Value =
            serde_json::from_str(&event("web", &capped).unwrap()).unwrap();
        assert_eq!(
            line["data"]["cpu"]["throttling"],
            serde_json::json!({"periods": 30, "throttledPeriods": 20, "throttledTime": 1_500_000_000u64})
        );
        let unthrottled = Figures { periods: 30, ..figures() };
        let line: serde_json::Value =
            serde_json::from_str(&event("web", &unthrottled).unwrap()).unwrap();
        assert_eq!(line["data"]["cpu"]["throttling"], serde_json::json!({"periods": 30}));
    }
}
