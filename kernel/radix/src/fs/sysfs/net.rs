// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/class/net` (ADR 0190): the network interfaces, as Linux's
//! `/sys/class/net` shows them, which ip(8) and the C library's
//! `if_nametoindex` and `getifaddrs` read.
//!
//! Each interface (`lo`, `net0`...) has Linux's files: `ifindex` and
//! `iflink`, its number (radix-network(2)); `address` and `broadcast`,
//! its MAC address and the one that reaches every card (all zeros for
//! `lo`), and `addr_len`; `mtu`, and Radix's `min_mtu` and `max_mtu`,
//! the range it can be told (ADR 0676); `type`, ARPHRD_ETHER (1),
//! ARPHRD_LOOPBACK (772) or for a tunnel ARPHRD_NONE (65534), as Linux's
//! WireGuard interfaces are; `flags`, IFF_UP with IFF_BROADCAST for a
//! card, IFF_LOOPBACK for `lo`, or IFF_POINTOPOINT and IFF_NOARP for a
//! tunnel, in hexadecimal; `operstate` (`up`, `down` for a card that
//! stopped with an error or a tunnel no program has open, `unknown` for
//! `lo` and for a tunnel a program has, as Linux says of WireGuard's) and
//! `carrier`; and in `statistics`, what it sent and received. A tunnel
//! has no MAC address: its `address` and `broadcast` are empty, and its
//! `addr_len` 0. And one of
//! Radix's own, `ipv4`, its IPv4 addresses with their prefixes, a line
//! each, the first the one it sends from, which Linux gives only through
//! netlink; and `ipv6`, what its IPv6 has (ADR 0331), a line each: its
//! addresses, tested or not, with what each is and how many seconds it
//! is preferred and valid for (`address 2001:db8::5/64 temporary
//! preferred 86000 valid 172000`, `tentative` at the end while it is
//! tested), the routers that advertised themselves (`router fe80::1
//! lifetime 1800`) and the one it was given (`router fe80::1 given`),
//! the DNS servers they advertised (`dns 2001:db8::53
//! lifetime 600`), the MTU (`mtu 1500`) and whether DHCPv6 is to give
//! addresses (`dhcp managed`) or other settings (`dhcp other`), which
//! netd(8) reads. And `link`, what the interface is (ADR 0333): `card`,
//! `loopback`, `bridge`, `tunnel` or `vlan 7 on net0` on its first line;
//! for a
//! bridge, a line for each port (`port net0`) and for each machine it
//! heard in the last five minutes, where and how many seconds ago
//! (`heard 52:54:00:12:34:56 on net0 12`); and for a bridge's port, the
//! bridge (`master br0`), which Linux shows as a `master` link; and how
//! many frames were lost to its full queues, if any (`lost 3`). A VLAN's
//! `iflink` is its parent's number, as on Linux.
//!
//! A bond (ADR 0677) says `bond` in `link`, with its ports as a bridge has,
//! and has Linux's `bonding`: `mode`, `xmit_hash_policy` and `lacp_rate` by
//! name and number (`802.3ad 4`), `slaves`, `primary` and `active_slave` by
//! name, `mii_status`, LACP's `ad_partner_mac` and `ad_partner_key`, and
//! Radix's `failovers`, how often another port became the active one. Each
//! of its ports has `bonding_slave`: `state`, `active` if the bond sends on
//! it and else `backup`, `mii_status`, `link_failure_count`, `perm_hwaddr`,
//! `ad_aggregator_id`, `ad_actor_oper_port_state` and
//! `ad_partner_oper_port_state`, with Radix's `ad_partner_system` and
//! `ad_partner_key`, which Linux says in `/proc/net/bonding` alone. The
//! `ad_` files say `N/A` in the other modes.
//!
//! And what its card says of its wire, which nic(8) shows (ADR 0341):
//! Linux's `speed`, in megabits a second, -1 while the link is down or
//! the card does not say, and `duplex`, `full`, `half` or `unknown`; and
//! Radix's `card`, for a card the kernel drives, a line for each of what
//! `ethtool -i` and `-g` show of Linux's: its driver (`driver
//! radix-intel-net`), its model (`model Intel 82574L`), its PCI address
//! (`bus 0000:00:03.0`), how many frames it holds each way
//! (`receive_slots 256`, `transmit_slots 256`), how it interrupts
//! (`interrupt MSI vector 0x31`) and how many received frames it dropped
//! (`dropped 0`) and its fastest link in megabits a second (`fastest
//! 10000`); for one a program or a USB controller's thread drives,
//! only `driver program` or `driver radix-usb`; for the others, nothing.
//! `features` says who makes the checksums of what it sends
//! (`checksum-send card`, or `kernel`) and cuts large packets into frames
//! (`cut card`; ADR 0674), and `blink card` if its lights can (ADR 0678); and `queues`, for a card with several receive
//! queues, how many frames each took and dropped (`rx0 frames 1200 dropped
//! 0`; ADR 0675).
//!
//! `lldp` is what a card heard of what it is plugged into (ADR 0678): a line
//! for each of up to four neighbors, how many seconds ago its newest frame
//! came and the frame, in hexadecimal, for a program to read. And `module`,
//! of a card with a cage for one, is the memory of the SFP+ or QSFP module
//! in it, root's alone, read as the file is opened: SFF-8079's 256 bytes and
//! the first 128 of SFF-8472's, or SFF-8636's 256 with page 0 and page 3;
//! empty while there is none.

use core::fmt::{self, Write};
use core::sync::atomic::Ordering;

use radix_net::Counters;
use radix_net::bond::lacp::Side;
use radix_net::bond::{Hash, Shown as BondPort};
use radix_net::ipv6::Kind as Ipv6Kind;
use radix_net::{Link as _, mtu};
use radix_nic::MODULE;
use radix_vfs::synthetic::{FixedDir, ListedDir, Listing};
use radix_vfs::{Error, Kind, NodeRef, Result, Text, mem, next_id};

use super::asked::asked;
use super::value;
use crate::net::links::{self, BondStanding, Role};
use crate::net::{self, Interface, lldp};

/// Adds `net` to `class`.
pub(super) fn add(class: &FixedDir) -> Result<()> {
    let interfaces: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Interfaces)?;
    class.add("net", ListedDir::make(next_id(), interfaces)?)
}

/// `net`: a directory for each interface.
struct Interfaces;

impl Listing for Interfaces {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for interface in net::interfaces() {
            if !f(interface.name.as_str(), Kind::Directory) {
                return;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let interface = net::interfaces()
            .find(|interface| interface.name.as_str() == name)
            .ok_or(Error::NotFound)?;
        interface_dir(interface)
    }
}

/// What one of an interface's files says.
type Field = fn(&'static Interface, &mut Text) -> fmt::Result;

/// Linux's ARPHRD_ETHER, ARPHRD_LOOPBACK and ARPHRD_NONE, an interface's
/// `type`.
const ETHER: u16 = 1;
const LOOPBACK: u16 = 772;
const NONE: u16 = 65534;

/// Linux's IFF_UP, IFF_BROADCAST, IFF_LOOPBACK, IFF_POINTOPOINT,
/// IFF_NOARP and IFF_MULTICAST.
const UP: u32 = 0x1;
const BROADCAST: u32 = 0x2;
const IS_LOOPBACK: u32 = 0x8;
const POINTOPOINT: u32 = 0x10;
const NOARP: u32 = 0x80;
const MULTICAST: u32 = 0x1000;
/// And IFF_MASTER and IFF_SLAVE, a bond's and its ports'.
const MASTER: u32 = 0x400;
const SLAVE: u32 = 0x800;

/// Whether `interface` is a tunnel, which has no MAC address.
fn is_tunnel(interface: &Interface) -> bool {
    links::role(interface.number) == Some(Role::Tunnel)
}

/// Writes `interface`'s MAC address, or `mac` for `lo`, or nothing for a
/// tunnel, which has none.
fn write_address(interface: &Interface, text: &mut Text, mac: [u8; 6]) -> fmt::Result {
    if is_tunnel(interface) { writeln!(text) } else { write_mac(text, mac) }
}

/// An interface's files, as Linux's.
const FILES: [(&str, Field); 22] = [
    ("ifindex", |i, t| writeln!(t, "{}", i.index())),
    ("iflink", |i, t| match links::role(i.number) {
        Some(Role::Vlan { parent, .. }) => writeln!(t, "{}", parent + 1),
        _ => writeln!(t, "{}", i.index()),
    }),
    // Linux gives a link that is made again another number.
    ("made", |i, t| writeln!(t, "{}", i.made.load(Ordering::Relaxed))),
    ("address", |i, t| write_address(i, t, i.stack.lock().mac().map_or([0; 6], |mac| mac.0))),
    ("broadcast", |i, t| write_address(i, t, if i.is_loopback() { [0; 6] } else { [0xff; 6] })),
    ("addr_len", |i, t| writeln!(t, "{}", if is_tunnel(i) { 0 } else { 6 })),
    ("mtu", |i, t| writeln!(t, "{}", i.stack.lock().mtu())),
    // The range it can be told (ADR 0676): Linux says it over netlink
    // alone, and has no files of it.
    ("min_mtu", |i, t| match links::mtu_most(i.number) {
        Some(_) => writeln!(t, "{}", mtu::LEAST),
        None => writeln!(t, "{}", i.stack.lock().mtu()),
    }),
    ("max_mtu", |i, t| match links::mtu_most(i.number) {
        Some(most) => writeln!(t, "{most}"),
        None => writeln!(t, "{}", i.stack.lock().mtu()),
    }),
    ("type", |i, t| {
        let kind = if i.is_loopback() {
            LOOPBACK
        } else if is_tunnel(i) {
            NONE
        } else {
            ETHER
        };
        writeln!(t, "{kind}")
    }),
    ("flags", |i, t| {
        // A card joins multicast groups (ADR 0336); `lo` and a tunnel do
        // not, as on Linux.
        let kind = if i.is_loopback() {
            IS_LOOPBACK
        } else if is_tunnel(i) {
            POINTOPOINT | NOARP
        } else {
            BROADCAST | MULTICAST
        };
        let bond = if links::role(i.number) == Some(Role::Bond) {
            MASTER
        } else if links::bond_port(i.number).is_some() {
            SLAVE
        } else {
            0
        };
        writeln!(t, "{:#x}", UP | kind | bond)
    }),
    ("operstate", |i, t| writeln!(t, "{}", operstate(i))),
    ("carrier", |i, t| writeln!(t, "{}", u8::from(operstate(i) != "down"))),
    ("ipv4", |i, t| {
        // `lo` has the cards' addresses after its own, to reach them,
        // which Linux keeps in its local table: they are the cards'.
        let own = if i.is_loopback() { 1 } else { usize::MAX };
        for cidr in i.stack.lock().ipv4_addresses().take(own) {
            writeln!(t, "{cidr}")?;
        }
        Ok(())
    }),
    ("ipv6", write_ipv6),
    ("link", write_link),
    ("speed", |i, t| {
        let wire = i.stack.lock().link().wire().unwrap_or_default();
        if wire.up && wire.mbps != 0 { writeln!(t, "{}", wire.mbps) } else { writeln!(t, "-1") }
    }),
    ("duplex", |i, t| {
        let wire = i.stack.lock().link().wire().unwrap_or_default();
        let duplex = match wire {
            _ if !wire.up || wire.mbps == 0 => "unknown",
            radix_nic::Link { full_duplex: true, .. } => "full",
            _ => "half",
        };
        writeln!(t, "{duplex}")
    }),
    ("card", write_card),
    ("features", write_features),
    ("queues", write_queues),
    ("lldp", write_lldp),
];

/// `card`: what the kernel knows of the interface's card.
fn write_card(interface: &'static Interface, text: &mut Text) -> fmt::Result {
    if let Some(card) = interface.hardware.get() {
        writeln!(text, "driver {}", card.driver)?;
        writeln!(text, "model {}", card.model)?;
        writeln!(text, "bus {}", card.bus)?;
        writeln!(text, "receive_slots {}", card.receive_slots)?;
        writeln!(text, "transmit_slots {}", card.transmit_slots)?;
        writeln!(text, "interrupt {}", card.interrupt)?;
    }
    let mut stack = interface.stack.lock();
    if let Some(mbps) = stack.link().fastest() {
        writeln!(text, "fastest {mbps}")?;
    }
    if let Some(version) = stack.link().firmware() {
        writeln!(text, "firmware {version}")?;
    }
    match stack.link() {
        net::Card::Program(card) => writeln!(text, "driver {}", card.driver()),
        card => match card.dropped() {
            Some(dropped) if interface.hardware.get().is_some() => {
                writeln!(text, "dropped {dropped}")
            }
            _ => Ok(()),
        },
    }
}

/// The name of the interface numbered `number`, or `?` if it is gone.
fn name_of(number: usize) -> &'static str {
    net::interfaces()
        .find(|interface| interface.number == number)
        .map_or("?", |interface| interface.name.as_str())
}

/// The ports of the bridge or bond numbered `number`.
fn ports_of(number: usize) -> impl Iterator<Item = &'static Interface> {
    let ports = links::ports(number);
    net::interfaces().filter(move |port| ports & (1 << port.number) != 0)
}

/// `link`: what the interface is, its ports if a bridge or bond and what a
/// bridge heard, and its bridge or bond if a port.
fn write_link(interface: &'static Interface, text: &mut Text) -> fmt::Result {
    let number = interface.number;
    match links::role(number) {
        _ if interface.is_loopback() => writeln!(text, "loopback")?,
        Some(Role::Bond) => {
            writeln!(text, "bond")?;
            for port in ports_of(number) {
                writeln!(text, "port {}", port.name)?;
            }
        }
        Some(Role::Bridge) => {
            writeln!(text, "bridge")?;
            for port in ports_of(number) {
                writeln!(text, "port {}", port.name)?;
            }
            links::heard(number, |heard, now| {
                write!(text, "heard ")?;
                let [a, b, c, d, e, f] = heard.mac;
                write!(text, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")?;
                let ago = now.saturating_sub(heard.at_ns) / 1_000_000_000;
                writeln!(text, " on {} {ago}", name_of(heard.port))
            })?;
        }
        Some(Role::Vlan { parent, id }) => writeln!(text, "vlan {id} on {}", name_of(parent))?,
        Some(Role::Tunnel) => writeln!(text, "tunnel")?,
        None => writeln!(text, "card")?,
    }
    if let Some(master) = links::master(number) {
        writeln!(text, "master {}", name_of(master))?;
    }
    match links::lost(number) + crate::net::tunnel::lost(number) {
        0 => Ok(()),
        lost => writeln!(text, "lost {lost}"),
    }
}

/// Seconds from `now` to `until`, rounded down, or `forever`.
struct Left(Option<u64>, u64);

impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(until) if until != u64::MAX => {
                write!(f, "{}", until.saturating_sub(self.1) / 1_000_000_000)
            }
            _ => f.write_str("forever"),
        }
    }
}

/// `ipv6`: what the interface's IPv6 has.
fn write_ipv6(interface: &'static Interface, text: &mut Text) -> fmt::Result {
    let now = crate::sched::now_ns();
    let stack = interface.stack.lock();
    let ipv6 = stack.ipv6();
    // `lo` has the cards' addresses after its own, as for IPv4.
    let own = if interface.is_loopback() { 1 } else { usize::MAX };
    for address in ipv6.addresses().take(own) {
        let kind = match address.kind {
            Ipv6Kind::LinkLocal => "link-local",
            Ipv6Kind::Stable => "stable",
            Ipv6Kind::Temporary => "temporary",
            Ipv6Kind::Static => "given",
        };
        write!(
            text,
            "address {} {kind} preferred {} valid {}",
            address.cidr,
            Left(address.preferred_until, now),
            Left(address.valid_until, now)
        )?;
        writeln!(text, "{}", if address.tentative() { " tentative" } else { "" })?;
    }
    for router in ipv6.routers() {
        writeln!(text, "router {} lifetime {}", router.address, Left(Some(router.until), now))?;
    }
    if let Some(router) = ipv6.given_router() {
        writeln!(text, "router {router} given")?;
    }
    for server in ipv6.dns() {
        writeln!(text, "dns {} lifetime {}", server.address, Left(Some(server.until), now))?;
    }
    if let Some(mtu) = ipv6.mtu() {
        writeln!(text, "mtu {mtu}")?;
    }
    match ipv6.dhcp() {
        (true, _) => writeln!(text, "dhcp managed"),
        (false, true) => writeln!(text, "dhcp other"),
        (false, false) => Ok(()),
    }
}

/// What one of the files in a bond's `bonding` says.
type BondField = fn(usize, &BondStanding, &mut Text) -> fmt::Result;

/// A bond's files, as Linux's.
const BONDING: [(&str, BondField); 10] = [
    ("mode", |_, bond, t| {
        writeln!(t, "{} {}", bond.settings.mode.name(), bond.settings.mode as u8)
    }),
    ("xmit_hash_policy", |_, bond, t| {
        let hash = bond.settings.hash;
        let number = Hash::ALL.iter().position(|other| *other == hash).unwrap_or(0);
        writeln!(t, "{} {number}", hash.name())
    }),
    ("lacp_rate", |_, bond, t| {
        writeln!(t, "{}", if bond.settings.fast { "fast 1" } else { "slow 0" })
    }),
    ("slaves", |number, _, t| {
        for (at, port) in ports_of(number).enumerate() {
            write!(t, "{}{}", if at == 0 { "" } else { " " }, port.name)?;
        }
        writeln!(t)
    }),
    ("primary", |_, bond, t| writeln!(t, "{}", bond.settings.primary.map_or("", name_of))),
    ("active_slave", |_, bond, t| writeln!(t, "{}", bond.active.map_or("", name_of))),
    ("mii_status", |number, _, t| {
        writeln!(t, "{}", up_or_down(links::bond_wire(number).is_some_and(|wire| wire.up)))
    }),
    ("ad_partner_mac", |_, bond, t| match bond.partner {
        Some(partner) => write_mac(t, partner.system),
        None => writeln!(t, "N/A"),
    }),
    ("ad_partner_key", |_, bond, t| match bond.partner {
        Some(partner) => writeln!(t, "{}", partner.key),
        None => writeln!(t, "N/A"),
    }),
    ("failovers", |_, bond, t| writeln!(t, "{}", bond.failovers)),
];

/// What one of the files in `bonding_slave`, a bond's port's, says.
type PortField = fn(&BondPort, &mut Text) -> fmt::Result;

/// A bond's port's files, as Linux's.
const BONDING_SLAVE: [(&str, PortField); 9] = [
    ("state", |port, t| writeln!(t, "{}", if port.sends { "active" } else { "backup" })),
    ("mii_status", |port, t| writeln!(t, "{}", up_or_down(port.link.up))),
    ("link_failure_count", |port, t| writeln!(t, "{}", port.failures)),
    ("perm_hwaddr", |port, t| write_mac(t, port.mac)),
    ("ad_aggregator_id", |port, t| match port.lacp.and_then(|lacp| lacp.group) {
        Some(group) => writeln!(t, "{group}"),
        None => writeln!(t, "N/A"),
    }),
    ("ad_actor_oper_port_state", |port, t| write_state(t, port.lacp.map(|lacp| lacp.actor))),
    ("ad_partner_oper_port_state", |port, t| write_state(t, port.lacp.map(|lacp| lacp.partner))),
    ("ad_partner_system", |port, t| match port.lacp {
        Some(lacp) => write_mac(t, lacp.partner.system),
        None => writeln!(t, "N/A"),
    }),
    ("ad_partner_key", |port, t| match port.lacp {
        Some(lacp) => writeln!(t, "{}", lacp.partner.key),
        None => writeln!(t, "N/A"),
    }),
];

/// `up` or `down`, as Linux's `mii_status`.
fn up_or_down(up: bool) -> &'static str {
    if up { "up" } else { "down" }
}

/// Writes the state of an end of LACP's, a number of its bits.
fn write_state(text: &mut Text, side: Option<Side>) -> fmt::Result {
    match side {
        Some(side) => writeln!(text, "{}", side.state),
        None => writeln!(text, "N/A"),
    }
}

/// `features`: who makes checksums and cuts large packets into frames.
fn write_features(interface: &'static Interface, text: &mut Text) -> fmt::Result {
    let does = interface.stack.lock().link().offloads();
    let who = |is_card| if is_card { "card" } else { "kernel" };
    writeln!(text, "checksum-send {}", who(does.checksums))?;
    writeln!(text, "cut {}", who(does.cut > 0))?;
    let blinks = interface.jack.get().is_some_and(net::jack::Jack::has_lights);
    if blinks { writeln!(text, "blink card") } else { Ok(()) }
}

/// `queues`: a line for each of the card's receive queues.
fn write_queues(interface: &'static Interface, text: &mut Text) -> fmt::Result {
    let mut stack = interface.stack.lock();
    let Some(lanes) = stack.link().lanes() else { return Ok(()) };
    for (number, (frames, dropped)) in lanes.counts().enumerate() {
        writeln!(text, "rx{number} frames {frames} dropped {dropped}")?;
    }
    Ok(())
}

/// `lldp`: a line for each neighbor's newest frame.
fn write_lldp(interface: &'static Interface, text: &mut Text) -> fmt::Result {
    lldp::heard(interface.number, |seconds, frame| {
        write!(text, "{seconds} ")?;
        frame.iter().try_for_each(|byte| write!(text, "{byte:02x}"))?;
        writeln!(text)
    })
}

/// What one of the counts in `statistics` says, by what the stack counts and
/// what the card does.
type Statistic = fn(&Counters, &Lost) -> u64;

/// The received frames that a card's driver dropped, and those that the card
/// itself lost.
struct Lost {
    dropped: u64,
    errors: radix_nic::Errors,
}

/// The files of `statistics`, as Linux's: zero for what nothing counts.
const STATISTICS: [(&str, Statistic); 9] = [
    ("rx_bytes", |c, _| c.received_bytes),
    ("rx_packets", |c, _| c.received_packets),
    ("rx_errors", |c, lost| c.received_damaged + lost.errors.damaged),
    ("rx_crc_errors", |_, lost| lost.errors.damaged),
    ("rx_dropped", |_, lost| lost.dropped + lost.errors.missed),
    ("tx_bytes", |c, _| c.sent_bytes),
    ("tx_packets", |c, _| c.sent_packets),
    ("tx_errors", |_, _| 0),
    ("tx_dropped", |c, _| c.send_dropped),
];

/// What `count` says of `interface` now.
fn count_of(interface: &Interface, count: Statistic) -> u64 {
    let mut stack = interface.stack.lock();
    let card = stack.link();
    let lost = Lost { dropped: card.dropped().unwrap_or(0), errors: card.errors() };
    count(&stack.counters(), &lost)
}

/// `operstate`: `lo` has no link to be up or down, as on Linux; a card's
/// is down once it stopped with an error, and one a program drives while
/// no driver has attached it or its driver says so (ADR 0198); a tunnel's
/// while no program has it open, and unknown while one has, as Linux says
/// of a WireGuard interface's (ADR 0339).
fn operstate(interface: &Interface) -> &'static str {
    if interface.is_loopback() {
        "unknown"
    } else if interface.stack.lock().link().down() {
        "down"
    } else if is_tunnel(interface) {
        "unknown"
    } else {
        "up"
    }
}

/// Writes `mac` as Linux does, `52:54:00:12:34:56`, and a newline.
fn write_mac(text: &mut Text, mac: [u8; 6]) -> fmt::Result {
    let [a, b, c, d, e, f] = mac;
    writeln!(text, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
}

/// An interface's directory.
fn interface_dir(interface: &'static Interface) -> Result<NodeRef> {
    let dir = FixedDir::new(next_id())?;
    for (name, field) in FILES {
        dir.add(name, value(move |text| field(interface, text))?)?;
    }
    let statistics = dir.add_dir("statistics", next_id())?;
    for (name, count) in STATISTICS {
        let say = move |text: &mut Text| writeln!(text, "{}", count_of(interface, count));
        statistics.add(name, value(say)?)?;
    }
    if let Some(jack) = interface.jack.get().filter(|jack| jack.is_cage()) {
        dir.add("module", asked(MODULE, || jack.module().map_err(|_| Error::Io))?)?;
    }
    // What the interface is now: the directory is made anew at each look.
    let number = interface.number;
    if links::role(number) == Some(Role::Bond) {
        let bonding = dir.add_dir("bonding", next_id())?;
        for (name, field) in BONDING {
            let say = move |text: &mut Text| match links::bond_standing(number) {
                Some(bond) => field(number, &bond, text),
                None => Ok(()),
            };
            bonding.add(name, value(say)?)?;
        }
    }
    if links::bond_port(number).is_some() {
        let port = dir.add_dir("bonding_slave", next_id())?;
        for (name, field) in BONDING_SLAVE {
            let say = move |text: &mut Text| match links::bond_port(number) {
                Some(port) => field(&port, text),
                None => Ok(()),
            };
            port.add(name, value(say)?)?;
        }
    }
    Ok(dir)
}
