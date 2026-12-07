// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Frames between interfaces: VLAN tags and a bridge's forwarding
//! database (ADR 0333).
//!
//! A VLAN interface sends and takes its frames through its parent's
//! link with an IEEE 802.1Q tag, which names its VLAN: [`tag`] adds it
//! to a frame on its way down, [`untag`] takes it from one on its way up,
//! and [`vlan_of`] says which VLAN a frame received is tagged for.
//!
//! A bridge joins the links of its ports into one network, as a switch
//! does: a frame one port received goes out of the port its destination
//! was last heard from, or of every other port when that is not known or
//! it goes to a group of machines (broadcast or multicast), and to the
//! bridge's own stack when it is for it. [`Fdb`] is where it keeps where
//! each machine was heard from, for [`AGEING_NS`] after it was last
//! heard, as Linux's bridges do; [`forward`] says where a frame goes.
//!
//! A LAN port (ADR 0944), a container's link on the machine's network
//! through one of its interfaces, is told apart from the others there by
//! its MAC address (macvlan) or by its IP addresses (ipvlan, whose ports
//! share their parent's MAC address): [`ipvlan_target`] says which address
//! a frame is for, and [`announce_v4`] and [`announce_v6`] make the
//! gratuitous ARP and the unsolicited neighbor advertisement a port sends
//! when it joins, so that the network's caches learn where its addresses
//! are now.
//!
//! These are the kernel's to call while it holds one stack's lock: none
//! takes a lock of its own.

use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{
    ArpOperation, ArpPacket, ArpRepr, EthernetAddress, EthernetFrame, EthernetProtocol,
    EthernetRepr, Icmpv6Packet, Icmpv6Repr, IpAddress, IpProtocol, Ipv4Address, Ipv6Address,
    Ipv6Packet, Ipv6Repr, NdiscNeighborFlags, NdiscRepr,
};

use crate::FRAME;

/// The bytes of an 802.1Q tag: its type and the VLAN's number, with the
/// frame's priority.
pub const VLAN_TAG: usize = 4;

/// The longest frame a link takes or sends: one of [`FRAME`] bytes with
/// a VLAN tag, which a VLAN on it sends and takes.
pub const TAGGED_FRAME: usize = FRAME + VLAN_TAG;

/// The type that says a frame is tagged, 802.1Q's Tag Protocol
/// Identifier.
const TPID: [u8; 2] = [0x81, 0x00];

/// The bytes of the two MAC addresses at the start of every frame.
const ADDRESSES: usize = 12;

/// The first VLAN number an interface may have: 0 is a frame with a
/// priority and no VLAN.
pub const VLAN_FIRST: u16 = 1;
/// The last: 4095 is reserved.
pub const VLAN_LAST: u16 = 4094;

/// The VLAN `frame` is tagged for, if it is tagged for one.
pub fn vlan_of(frame: &[u8]) -> Option<u16> {
    if frame.len() < ADDRESSES + VLAN_TAG + 2 || frame[ADDRESSES..ADDRESSES + 2] != TPID {
        return None;
    }
    let id = u16::from_be_bytes([frame[14], frame[15]]) & 0x0fff;
    (VLAN_FIRST..=VLAN_LAST).contains(&id).then_some(id)
}

/// Copies `frame`, tagged, without its tag into `out`: its length, or
/// `None` if it is not tagged or `out` is too short.
pub fn untag(frame: &[u8], out: &mut [u8]) -> Option<usize> {
    vlan_of(frame)?;
    let len = frame.len() - VLAN_TAG;
    let out = out.get_mut(..len)?;
    out[..ADDRESSES].copy_from_slice(&frame[..ADDRESSES]);
    out[ADDRESSES..].copy_from_slice(&frame[ADDRESSES + VLAN_TAG..]);
    Some(len)
}

/// Copies `frame` into `out` tagged for VLAN `id`, with no priority:
/// its length, or `None` if it is shorter than its addresses and type or
/// `out` is too short.
pub fn tag(frame: &[u8], id: u16, out: &mut [u8]) -> Option<usize> {
    if frame.len() < ADDRESSES + 2 {
        return None;
    }
    let len = frame.len() + VLAN_TAG;
    let out = out.get_mut(..len)?;
    out[..ADDRESSES].copy_from_slice(&frame[..ADDRESSES]);
    out[ADDRESSES..ADDRESSES + 2].copy_from_slice(&TPID);
    out[ADDRESSES + 2..ADDRESSES + 4].copy_from_slice(&(id & 0x0fff).to_be_bytes());
    out[ADDRESSES + VLAN_TAG..].copy_from_slice(&frame[ADDRESSES..]);
    Some(len)
}

/// A frame's destination MAC address, and its source's.
pub fn addresses(frame: &[u8]) -> Option<([u8; 6], [u8; 6])> {
    let to = frame.get(..6)?.try_into().ok()?;
    let from = frame.get(6..12)?.try_into().ok()?;
    Some((to, from))
}

/// Whether `mac` names a group of machines, broadcast or multicast,
/// rather than one.
pub fn is_group(mac: [u8; 6]) -> bool {
    mac[0] & 1 != 0
}

/// The bytes of an Ethernet header: the two addresses and the type.
const HEADER: usize = ADDRESSES + 2;

/// Ethernet's types of IPv4, ARP and IPv6 packets.
const IPV4: [u8; 2] = [0x08, 0x00];
const ARP: [u8; 2] = [0x08, 0x06];
const IPV6: [u8; 2] = [0x86, 0xdd];

/// ICMPv6's neighbor solicitation and advertisement.
const NEIGHBOR_SOLICIT: u8 = 135;
const NEIGHBOR_ADVERT: u8 = 136;

/// The address an ipvlan frame is sorted by, and whether it is neighbor
/// resolution's, ARP or IPv6 neighbor discovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The address.
    pub address: IpAddress,
    /// Whether the frame asks or tells where the address is: ARP, or a
    /// neighbor solicitation or advertisement.
    pub neighbor: bool,
}

/// The address `frame`, untagged, is for, as Linux's ipvlan sorts frames
/// among its ports: an IPv4 or IPv6 packet's destination, the address an
/// ARP request or reply is about, or the target of a neighbor solicitation
/// or advertisement, whose destination is a multicast group. `None` for a
/// frame of another type, or one too short for it.
pub fn ipvlan_target(frame: &[u8]) -> Option<Target> {
    let kind = frame.get(ADDRESSES..HEADER)?;
    let body = &frame[HEADER..];
    let ipv4 = |at: usize| -> Option<IpAddress> {
        let octets: [u8; 4] = body.get(at..at + 4)?.try_into().ok()?;
        Some(IpAddress::Ipv4(Ipv4Address::from(octets)))
    };
    let ipv6 = |at: usize| -> Option<IpAddress> {
        let octets: [u8; 16] = body.get(at..at + 16)?.try_into().ok()?;
        Some(IpAddress::Ipv6(Ipv6Address::from(octets)))
    };
    if kind == IPV4 {
        return Some(Target { address: ipv4(16)?, neighbor: false });
    }
    if kind == ARP {
        // Ethernet's 6-byte addresses and IPv4's 4-byte ones: the target's
        // IPv4 address follows the sender's two and the target's MAC.
        if body.get(..6)? != [0, 1, 0x08, 0x00, 6, 4] {
            return None;
        }
        return Some(Target { address: ipv4(24)?, neighbor: true });
    }
    if kind == IPV6 {
        let next = *body.get(6)?;
        let icmp = body.get(40).copied();
        if next == 58 && matches!(icmp, Some(NEIGHBOR_SOLICIT | NEIGHBOR_ADVERT)) {
            return Some(Target { address: ipv6(48)?, neighbor: true });
        }
        return Some(Target { address: ipv6(24)?, neighbor: false });
    }
    None
}

/// Writes into `out` the gratuitous ARP request of the machine at `mac`
/// that has `ip`, to every machine of the network, as `arping -U` sends
/// it: its length, or `None` if `out` is too short.
pub fn announce_v4(mac: [u8; 6], ip: Ipv4Address, out: &mut [u8]) -> Option<usize> {
    let arp = ArpRepr::EthernetIpv4 {
        operation: ArpOperation::Request,
        source_hardware_addr: EthernetAddress(mac),
        source_protocol_addr: ip,
        target_hardware_addr: EthernetAddress([0; 6]),
        target_protocol_addr: ip,
    };
    let len = HEADER + arp.buffer_len();
    let out = out.get_mut(..len)?;
    let mut frame = EthernetFrame::new_unchecked(&mut *out);
    let ethernet = EthernetRepr {
        src_addr: EthernetAddress(mac),
        dst_addr: EthernetAddress::BROADCAST,
        ethertype: EthernetProtocol::Arp,
    };
    ethernet.emit(&mut frame);
    arp.emit(&mut ArpPacket::new_unchecked(frame.payload_mut()));
    Some(len)
}

/// Writes into `out` the unsolicited neighbor advertisement of the machine
/// at `mac` that has `ip`, to every node of the link, with the override
/// flag, as RFC 4861 7.2.6 has a node send one when its link-layer address
/// changes: its length, or `None` if `out` is too short.
pub fn announce_v6(mac: [u8; 6], ip: Ipv6Address, out: &mut [u8]) -> Option<usize> {
    let all_nodes = Ipv6Address::new(0xff02, 0, 0, 0, 0, 0, 0, 1);
    let advert = Icmpv6Repr::Ndisc(NdiscRepr::NeighborAdvert {
        flags: NdiscNeighborFlags::OVERRIDE,
        target_addr: ip,
        lladdr: Some(EthernetAddress(mac).into()),
    });
    let header = Ipv6Repr {
        src_addr: ip,
        dst_addr: all_nodes,
        next_header: IpProtocol::Icmpv6,
        payload_len: advert.buffer_len(),
        // Neighbor discovery's messages are refused with any other.
        hop_limit: 255,
    };
    let len = HEADER + header.buffer_len() + advert.buffer_len();
    let out = out.get_mut(..len)?;
    let mut frame = EthernetFrame::new_unchecked(&mut *out);
    let ethernet = EthernetRepr {
        src_addr: EthernetAddress(mac),
        // 33:33 and the group's last four bytes, as RFC 2464 maps it.
        dst_addr: EthernetAddress([0x33, 0x33, 0, 0, 0, 1]),
        ethertype: EthernetProtocol::Ipv6,
    };
    ethernet.emit(&mut frame);
    let mut packet = Ipv6Packet::new_unchecked(frame.payload_mut());
    header.emit(&mut packet);
    let mut icmp = Icmpv6Packet::new_unchecked(packet.payload_mut());
    advert.emit(&ip, &all_nodes, &mut icmp, &ChecksumCapabilities::default());
    Some(len)
}

/// How long a bridge remembers where it heard a machine, as Linux's
/// `ageing_time`: five minutes.
pub const AGEING_NS: u64 = 300_000_000_000;

/// The most machines a bridge remembers; the one heard longest ago makes
/// room for another.
pub const FDB_ENTRIES: usize = 256;

/// Where a bridge heard a machine, and when last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    /// The machine's MAC address.
    pub mac: [u8; 6],
    /// The port, by its interface's number.
    pub port: usize,
    /// When, by the kernel's clock.
    pub at_ns: u64,
}

/// A bridge's forwarding database: where it heard each machine, in
/// `entries`, as many as they hold ([`FDB_ENTRIES`] in the kernel's).
pub struct Fdb<E> {
    entries: E,
}

impl<E: AsRef<[Option<Heard>]> + AsMut<[Option<Heard>]>> Fdb<E> {
    /// One that keeps what it hears in `entries`, all empty.
    pub const fn new(entries: E) -> Fdb<E> {
        Fdb { entries }
    }

    /// Notes that `mac`, one machine's, was heard on `port` at `now_ns`.
    pub fn learn(&mut self, mac: [u8; 6], port: usize, now_ns: u64) {
        if is_group(mac) || mac == [0; 6] {
            return;
        }
        let heard = Heard { mac, port, at_ns: now_ns };
        let entries = self.entries.as_mut();
        if let Some(entry) = entries.iter_mut().flatten().find(|entry| entry.mac == mac) {
            *entry = heard;
            return;
        }
        let slot = match entries.iter().position(Option::is_none) {
            Some(free) => free,
            None => {
                let oldest = entries
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, entry)| entry.map_or(0, |entry| entry.at_ns));
                oldest.map_or(0, |(at, _)| at)
            }
        };
        if let Some(entry) = entries.get_mut(slot) {
            *entry = Some(heard);
        }
    }

    /// The port `mac` was last heard on, if within [`AGEING_NS`] of
    /// `now_ns`.
    pub fn find(&self, mac: [u8; 6], now_ns: u64) -> Option<usize> {
        self.entries
            .as_ref()
            .iter()
            .flatten()
            .find(|entry| entry.mac == mac && now_ns.saturating_sub(entry.at_ns) < AGEING_NS)
            .map(|entry| entry.port)
    }

    /// Forgets the machines heard on `port`, which left the bridge.
    pub fn forget(&mut self, port: usize) {
        for entry in self.entries.as_mut() {
            if entry.is_some_and(|entry| entry.port == port) {
                *entry = None;
            }
        }
    }

    /// The machines heard within [`AGEING_NS`] of `now_ns`.
    pub fn heard(&self, now_ns: u64) -> impl Iterator<Item = Heard> + '_ {
        self.entries
            .as_ref()
            .iter()
            .flatten()
            .copied()
            .filter(move |entry| now_ns.saturating_sub(entry.at_ns) < AGEING_NS)
    }
}

/// Where a frame goes on a bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forward {
    /// To the bridge's own stack.
    pub up: bool,
    /// Out of one port, by its interface's number.
    pub port: Option<usize>,
    /// Out of every port but the one it came in on, if any.
    pub flood: bool,
}

/// Where a frame to `to` goes on a bridge whose own address is `own`,
/// which heard what `fdb` says: from port `from`, or from the bridge's
/// own stack for `None`. A frame to a group goes up and to every other
/// port; one to the bridge, up; one to a machine heard on a port, out of
/// that port, unless it came in on it; one to a machine not heard,
/// everywhere but up.
pub fn forward<E: AsRef<[Option<Heard>]> + AsMut<[Option<Heard>]>>(
    fdb: &Fdb<E>,
    own: [u8; 6],
    to: [u8; 6],
    from: Option<usize>,
    now_ns: u64,
) -> Forward {
    let came_in = from.is_some();
    if is_group(to) {
        return Forward { up: came_in, port: None, flood: true };
    }
    if to == own {
        return Forward { up: came_in, port: None, flood: false };
    }
    match fdb.find(to, now_ns) {
        Some(port) if Some(port) == from => Forward { up: false, port: None, flood: false },
        Some(port) => Forward { up: false, port: Some(port), flood: false },
        None => Forward { up: false, port: None, flood: true },
    }
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use super::*;

    const A: [u8; 6] = [2, 0, 0, 0, 0, 0xa];
    const B: [u8; 6] = [2, 0, 0, 0, 0, 0xb];
    const OWN: [u8; 6] = [2, 0, 0, 0, 0, 0xf];
    const ALL: [u8; 6] = [0xff; 6];

    /// A frame from `from` to `to` of IPv4, with `body`.
    fn frame(to: [u8; 6], from: [u8; 6], body: &[u8]) -> Vec<u8> {
        let mut out = to.to_vec();
        out.extend_from_slice(&from);
        out.extend_from_slice(&[0x08, 0x00]);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn tags_go_on_and_come_off() {
        let plain = frame(B, A, b"payload");
        let mut tagged = [0u8; 64];
        let len = tag(&plain, 7, &mut tagged).unwrap();
        assert_eq!(len, plain.len() + VLAN_TAG);
        assert_eq!(&tagged[12..18], [0x81, 0x00, 0x00, 0x07, 0x08, 0x00]);
        assert_eq!(vlan_of(&tagged[..len]), Some(7));
        assert_eq!(vlan_of(&plain), None);
        let mut back = [0u8; 64];
        let back_len = untag(&tagged[..len], &mut back).unwrap();
        assert_eq!(&back[..back_len], plain.as_slice());
        // The priority bits are not the VLAN; VLAN 0 and 4095 are none.
        tagged[14] = 0xe0;
        assert_eq!(vlan_of(&tagged[..len]), Some(7));
        tagged[14..16].copy_from_slice(&[0xe0, 0]);
        assert_eq!(vlan_of(&tagged[..len]), None);
        tagged[14..16].copy_from_slice(&[0x0f, 0xff]);
        assert_eq!(vlan_of(&tagged[..len]), None);
        // Too short to tag, or to tag into.
        assert_eq!(tag(&plain[..13], 7, &mut [0; 64]), None);
        assert_eq!(tag(&plain, 7, &mut [0; 8]), None);
        assert_eq!(untag(&plain, &mut back), None);
    }

    #[test]
    fn a_bridge_learns_where_machines_are_and_forgets_them() {
        let mut fdb = Fdb::new([None; FDB_ENTRIES]);
        // A group's frame goes up and everywhere; an unknown machine's
        // everywhere but up.
        assert_eq!(
            forward(&fdb, OWN, ALL, Some(1), 0),
            Forward { up: true, port: None, flood: true }
        );
        assert_eq!(
            forward(&fdb, OWN, B, Some(1), 0),
            Forward { up: false, port: None, flood: true }
        );
        fdb.learn(A, 1, 0);
        fdb.learn(B, 2, 0);
        fdb.learn(ALL, 3, 0);
        assert_eq!(fdb.heard(0).count(), 2);
        // To the bridge, up; to a known machine, out of its port, unless
        // it came in there.
        assert_eq!(
            forward(&fdb, OWN, OWN, Some(1), 0),
            Forward { up: true, port: None, flood: false }
        );
        assert_eq!(
            forward(&fdb, OWN, B, Some(1), 0),
            Forward { up: false, port: Some(2), flood: false }
        );
        assert_eq!(
            forward(&fdb, OWN, B, Some(2), 0),
            Forward { up: false, port: None, flood: false }
        );
        // What the bridge sends goes out, never up.
        assert_eq!(
            forward(&fdb, OWN, B, None, 0),
            Forward { up: false, port: Some(2), flood: false }
        );
        assert_eq!(
            forward(&fdb, OWN, ALL, None, 0),
            Forward { up: false, port: None, flood: true }
        );
        // A machine moves; one not heard for five minutes is forgotten.
        fdb.learn(B, 1, 10);
        assert_eq!(fdb.find(B, 10), Some(1));
        assert_eq!(fdb.find(A, AGEING_NS), None);
        assert_eq!(fdb.find(B, AGEING_NS), Some(1));
        fdb.forget(1);
        assert_eq!(fdb.find(B, 10), None);
    }

    /// A frame of `kind` from A to B with `body`.
    fn typed(kind: [u8; 2], body: &[u8]) -> Vec<u8> {
        let mut out = B.to_vec();
        out.extend_from_slice(&A);
        out.extend_from_slice(&kind);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn ipvlan_sorts_by_the_address_a_frame_is_for() {
        let v4 = Ipv4Address::new(192, 168, 77, 50);
        let v6 = Ipv6Address::new(0xfd77, 0, 0, 0, 0, 0, 0, 0x50);
        let packet = IpAddress::Ipv4(v4);
        // An IPv4 packet: its destination, the last 4 of its 20 bytes.
        let mut header = [0u8; 20];
        header[0] = 0x45;
        header[16..20].copy_from_slice(&v4.octets());
        let target = ipvlan_target(&typed(IPV4, &header)).unwrap();
        assert_eq!(target, Target { address: packet, neighbor: false });
        // An ARP request for it: the address asked about.
        let mut arp = [0u8; 64];
        let arp_len = announce_v4(A, v4, &mut arp).unwrap();
        let target = ipvlan_target(&arp[..arp_len]).unwrap();
        assert_eq!(target, Target { address: packet, neighbor: true });
        // An IPv6 packet: its destination; a neighbor advertisement, its
        // target, though it goes to every node.
        let mut header = [0u8; 48];
        header[0] = 0x60;
        header[6] = 17;
        header[24..40].copy_from_slice(&v6.octets());
        let target = ipvlan_target(&typed(IPV6, &header)).unwrap();
        assert_eq!(target, Target { address: IpAddress::Ipv6(v6), neighbor: false });
        let mut advert = [0u8; 128];
        let len = announce_v6(A, v6, &mut advert).unwrap();
        let target = ipvlan_target(&advert[..len]).unwrap();
        assert_eq!(target, Target { address: IpAddress::Ipv6(v6), neighbor: true });
        // A neighbor solicitation names its target likewise.
        advert[HEADER + 40] = NEIGHBOR_SOLICIT;
        assert_eq!(ipvlan_target(&advert[..len]).unwrap().address, IpAddress::Ipv6(v6));
        // Another type, an ARP of other addresses, or too short: none.
        assert_eq!(ipvlan_target(&typed([0x88, 0xcc], &header)), None);
        arp[HEADER + 4] = 8;
        assert_eq!(ipvlan_target(&arp[..arp_len]), None);
        assert_eq!(ipvlan_target(&typed(IPV4, &[0x45; 19])), None);
        assert_eq!(ipvlan_target(&A), None);
    }

    #[test]
    fn a_port_announces_its_addresses_as_linux_does() {
        let v4 = Ipv4Address::new(192, 168, 77, 50);
        let mut out = [0u8; 128];
        let len = announce_v4(A, v4, &mut out).unwrap();
        let frame = EthernetFrame::new_checked(&out[..len]).unwrap();
        assert_eq!(frame.dst_addr(), EthernetAddress::BROADCAST);
        let arp = ArpRepr::parse(&ArpPacket::new_checked(frame.payload()).unwrap()).unwrap();
        let ArpRepr::EthernetIpv4 { operation, source_protocol_addr, target_protocol_addr, .. } =
            arp
        else {
            panic!("not an Ethernet and IPv4 ARP: {arp:?}")
        };
        assert_eq!(operation, ArpOperation::Request);
        assert_eq!((source_protocol_addr, target_protocol_addr), (v4, v4));
        let v6 = Ipv6Address::new(0xfd77, 0, 0, 0, 0, 0, 0, 0x50);
        let len = announce_v6(A, v6, &mut out).unwrap();
        let frame = EthernetFrame::new_checked(&out[..len]).unwrap();
        assert_eq!(frame.dst_addr(), EthernetAddress([0x33, 0x33, 0, 0, 0, 1]));
        let packet = Ipv6Packet::new_checked(frame.payload()).unwrap();
        let header = Ipv6Repr::parse(&packet).unwrap();
        assert_eq!((header.src_addr, header.hop_limit), (v6, 255));
        let icmp = Icmpv6Packet::new_checked(packet.payload()).unwrap();
        let checks = ChecksumCapabilities::default();
        let advert = Icmpv6Repr::parse(&header.src_addr, &header.dst_addr, &icmp, &checks);
        let Ok(Icmpv6Repr::Ndisc(NdiscRepr::NeighborAdvert { flags, target_addr, lladdr })) =
            advert
        else {
            panic!("not a neighbor advertisement: {advert:?}")
        };
        assert_eq!((flags, target_addr), (NdiscNeighborFlags::OVERRIDE, v6));
        assert_eq!(lladdr, Some(EthernetAddress(A).into()));
        // Too short to write.
        assert_eq!(announce_v4(A, v4, &mut out[..41]), None);
        assert_eq!(announce_v6(A, v6, &mut out[..85]), None);
    }

    #[test]
    fn the_machine_heard_longest_ago_makes_room() {
        let mut fdb = Fdb::new([None; FDB_ENTRIES]);
        for n in 0..FDB_ENTRIES {
            fdb.learn([6, 0, 0, 0, (n >> 8) as u8, n as u8], 1, n as u64 + 1);
        }
        fdb.learn(A, 2, 1_000);
        assert_eq!(fdb.find([6, 0, 0, 0, 0, 0], 1_000), None);
        assert_eq!(fdb.find([6, 0, 0, 0, 0, 1], 1_000), Some(1));
        assert_eq!(fdb.find(A, 1_000), Some(2));
    }
}
