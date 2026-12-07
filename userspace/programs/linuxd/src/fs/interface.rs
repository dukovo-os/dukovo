// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of one network interface of a network space under
//! `/sys/class/net/<name>`, in the text of the kernel's own
//! `/kernel/class/net/<name>` (radix-sysfs(5)).
//!
//! A program outside any space reads the kernel's files as they are. A
//! program in a network space reads its space's links, which the kernel
//! keeps no folder for: [`text`] makes each file from the [`Link`] that
//! netlink lists for it, so that `/sys/class/net` and `ip link` agree on
//! the numbers, the MTU, the state, the MAC address and the counters.
//!
//! When a file shows a value `ip -s link` does not, compare the two in
//! `netlink::machine::link_of_space`, which both read.

use super::node::InterfaceEntry;
use crate::netlink::machine::Link;

/// IFF_RUNNING and IFF_LOWER_UP, which Linux's `flags` file leaves out:
/// they are the state `operstate` and `carrier` give.
const STATE_FLAGS: u32 = 0x40 | 0x1_0000;

/// IF_OPER_DOWN and IF_OPER_UP, an interface's `operstate`.
const IF_OPER_DOWN: u8 = 2;
const IF_OPER_UP: u8 = 6;

/// The text of file `entry` of the interface `link`; none for the
/// directories.
pub fn text(entry: InterfaceEntry, link: &Link) -> Option<String> {
    let stats = &link.stats;
    let count = match entry {
        InterfaceEntry::Address => return Some(mac(&link.address)),
        InterfaceEntry::Mtu => u64::from(link.mtu),
        InterfaceEntry::Ifindex => u64::from(link.index),
        InterfaceEntry::Flags => return Some(format!("{:#x}\n", link.flags & !STATE_FLAGS)),
        InterfaceEntry::Type => u64::from(link.kind),
        InterfaceEntry::Operstate => {
            let state = match link.operstate {
                IF_OPER_UP => "up",
                IF_OPER_DOWN => "down",
                _ => "unknown",
            };
            return Some(format!("{state}\n"));
        }
        InterfaceEntry::Carrier => u64::from(link.operstate != IF_OPER_DOWN),
        InterfaceEntry::RxBytes => stats.rx_bytes,
        InterfaceEntry::RxPackets => stats.rx_packets,
        InterfaceEntry::RxErrors => stats.rx_errors,
        InterfaceEntry::RxDropped => stats.rx_dropped,
        InterfaceEntry::TxBytes => stats.tx_bytes,
        InterfaceEntry::TxPackets => stats.tx_packets,
        InterfaceEntry::TxErrors => stats.tx_errors,
        InterfaceEntry::TxDropped => stats.tx_dropped,
        InterfaceEntry::Dir | InterfaceEntry::Statistics => return None,
    };
    Some(format!("{count}\n"))
}

/// A MAC address as the kernel's `address` file writes it,
/// `52:54:00:12:34:56`; an empty line for an interface that has none.
fn mac(address: &[u8]) -> String {
    let parts: Vec<String> = address.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}\n", parts.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netlink::machine::Stats;

    fn card() -> Link {
        Link {
            index: 5,
            name: "eth2".into(),
            kind: 1,
            flags: 0x1003 | STATE_FLAGS,
            mtu: 1400,
            address: vec![0x02, 0x42, 0xc0, 0xa8, 0x01, 0x32],
            broadcast: vec![0xff; 6],
            operstate: IF_OPER_UP,
            stats: Stats {
                rx_bytes: 1_048_576,
                rx_packets: 800,
                rx_errors: 1,
                rx_dropped: 2,
                tx_bytes: 4096,
                tx_packets: 40,
                tx_errors: 3,
                tx_dropped: 4,
                ..Stats::default()
            },
        }
    }

    #[test]
    fn a_card_has_the_files_the_kernels_interfaces_have() {
        let link = card();
        let shown = |entry| text(entry, &link).unwrap();
        assert_eq!(shown(InterfaceEntry::Address), "02:42:c0:a8:01:32\n");
        assert_eq!(shown(InterfaceEntry::Mtu), "1400\n");
        assert_eq!(shown(InterfaceEntry::Ifindex), "5\n");
        assert_eq!(shown(InterfaceEntry::Flags), "0x1003\n");
        assert_eq!(shown(InterfaceEntry::Type), "1\n");
        assert_eq!(shown(InterfaceEntry::Operstate), "up\n");
        assert_eq!(shown(InterfaceEntry::Carrier), "1\n");
    }

    #[test]
    fn the_statistics_are_the_links_counters() {
        let link = card();
        let counts: Vec<String> = InterfaceEntry::statistics_files()
            .iter()
            .map(|&entry| text(entry, &link).unwrap())
            .collect();
        assert_eq!(counts, ["1048576\n", "800\n", "1\n", "2\n", "4096\n", "40\n", "3\n", "4\n"]);
    }

    #[test]
    fn a_link_that_is_down_has_no_carrier_and_one_without_a_mac_address_an_empty_line() {
        let link = Link { operstate: IF_OPER_DOWN, address: Vec::new(), ..card() };
        assert_eq!(text(InterfaceEntry::Operstate, &link).unwrap(), "down\n");
        assert_eq!(text(InterfaceEntry::Carrier, &link).unwrap(), "0\n");
        assert_eq!(text(InterfaceEntry::Address, &link).unwrap(), "\n");
    }

    #[test]
    fn a_directory_has_no_text_and_a_loopback_state_is_unknown() {
        let link = Link { operstate: 0, ..card() };
        assert_eq!(text(InterfaceEntry::Dir, &link), None);
        assert_eq!(text(InterfaceEntry::Statistics, &link), None);
        assert_eq!(text(InterfaceEntry::Operstate, &link).unwrap(), "unknown\n");
        assert_eq!(text(InterfaceEntry::Carrier, &link).unwrap(), "1\n");
    }
}
