// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The addresses and routes of network spaces (ADR 0638): the prefixes of
//! a segment, which way a packet from a space goes, which address a space
//! takes on a segment, and where the gateway carries what is sent to it.
//!
//! A segment has an IPv4 and an IPv6 prefix. Its gateway is the first
//! host of each, 10.88.0.1 and fd00:88::1 in the default segment, and a
//! member takes the next free host of each, or the one it asks for. The
//! kernel's code that holds the spaces and their stacks decides nothing
//! here, so that the host tests run these rules as they are.
//!
//! A segment's stack holds only the gateway's two addresses and takes the
//! packets of every address as its own (`Stack::set_any_ip`), so that
//! however many members it has, it holds the addresses of none. A member's
//! sockets on it are bound to the member's own two addresses
//! ([`own_on_segment`]), so that what is sent to an address reaches the
//! sockets of that member and no other's.
//!
//! A segment may have a name server (ADR 0643): a space whose place there
//! has the gateway's two addresses. What a member sends to the gateway's
//! port 53 then stays on the segment and reaches the name server's
//! sockets, and every other port of the gateway is still carried to the
//! machine ([`gateway_way`]); the name server's sockets are on the segment
//! at that port alone ([`on_segment`]).

use crate::{IpAddress, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};

/// The most members a segment has at once: as many as the ports of a
/// Linux bridge, which `BR_MAX_PORTS` in its source limits to 1024. Rootless
/// Podman's default network holds as many containers as the host has
/// memory for.
pub const MEMBERS_MAX: usize = 1024;

/// The port the gateway carries to the machine's resolver, whatever the
/// protocol: DNS's, unless the segment has a name server, which takes it.
/// See [`carried`] and [`gateway_way`].
pub const RESOLVER_PORT: u16 = 53;

/// The address the machine's resolver answers at (resolved(8), ADR 0193).
pub const RESOLVER: Ipv4Address = Ipv4Address::new(127, 0, 0, 53);

/// Which way a packet from a network space goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// To the space's own stack: 127.0.0.0/8, ::1, and the space's own
    /// addresses.
    Loopback,
    /// To another member of the segment, through its stack.
    Segment,
    /// To the segment's gateway, which carries it to the machine itself,
    /// or keeps it on the segment for its name server ([`gateway_way`]).
    Gateway,
    /// Out through the machine's own stacks, as a program's of the person
    /// does.
    Outside,
}

/// The prefixes of a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefixes {
    v4: Ipv4Cidr,
    v6: Ipv6Cidr,
}

/// The default segment's IPv4 prefix, as Podman's default network has.
pub const DEFAULT_V4: Ipv4Cidr = Ipv4Cidr::new(Ipv4Address::new(10, 88, 0, 0), 16);
/// The default segment's IPv6 prefix.
pub const DEFAULT_V6: Ipv6Cidr =
    Ipv6Cidr::new(Ipv6Address::new(0xfd00, 0x88, 0, 0, 0, 0, 0, 0), 64);

impl Prefixes {
    /// The default segment's.
    pub const DEFAULT: Prefixes = Prefixes { v4: DEFAULT_V4, v6: DEFAULT_V6 };

    /// The prefixes of `v4` and `v6`, each with the host bits of its
    /// address cleared; `None` if either is not one a segment may have:
    /// IPv4's of 1 to 30 bits and IPv6's of 1 to 126, each of an address
    /// that is not loopback, multicast or unspecified, so that the gateway
    /// and a member fit.
    pub fn new(v4: Ipv4Cidr, v6: Ipv6Cidr) -> Option<Prefixes> {
        let v4 = network_v4(v4)?;
        let v6 = network_v6(v6)?;
        Some(Prefixes { v4, v6 })
    }

    /// The IPv4 prefix.
    pub fn v4(&self) -> Ipv4Cidr {
        self.v4
    }

    /// The IPv6 prefix.
    pub fn v6(&self) -> Ipv6Cidr {
        self.v6
    }

    /// The gateway's IPv4 address: the first host.
    pub fn gateway_v4(&self) -> Ipv4Address {
        Ipv4Address::from(u32::from(self.v4.address()).wrapping_add(1))
    }

    /// The gateway's IPv6 address: the first host.
    pub fn gateway_v6(&self) -> Ipv6Address {
        Ipv6Address::from(u128::from(self.v6.address()).wrapping_add(1))
    }

    /// The gateway's address of `to`'s version of IP.
    pub fn gateway_for(&self, to: IpAddress) -> IpAddress {
        match to {
            IpAddress::Ipv4(_) => IpAddress::Ipv4(self.gateway_v4()),
            IpAddress::Ipv6(_) => IpAddress::Ipv6(self.gateway_v6()),
        }
    }
}

/// `cidr` with its host bits cleared, if a segment may have it.
fn network_v4(cidr: Ipv4Cidr) -> Option<Ipv4Cidr> {
    let len = cidr.prefix_len();
    if !(1..=30).contains(&len) {
        return None;
    }
    let address = cidr.address();
    if address.is_loopback() || address.is_multicast() || address.is_unspecified() {
        return None;
    }
    let mask = u32::MAX << (32 - u32::from(len));
    Some(Ipv4Cidr::new(Ipv4Address::from(u32::from(address) & mask), len))
}

/// `cidr` with its host bits cleared, if a segment may have it.
fn network_v6(cidr: Ipv6Cidr) -> Option<Ipv6Cidr> {
    let len = cidr.prefix_len();
    if !(1..=126).contains(&len) {
        return None;
    }
    let address = cidr.address();
    if address.is_loopback() || address.is_multicast() || address.is_unspecified() {
        return None;
    }
    let mask = u128::MAX << (128 - u32::from(len));
    Some(Ipv6Cidr::new(Ipv6Address::from(u128::from(address) & mask), len))
}

/// Whether `to` is a loopback address: 127.0.0.0/8 or ::1.
fn loopback(to: IpAddress) -> bool {
    match to {
        IpAddress::Ipv4(address) => address.is_loopback(),
        IpAddress::Ipv6(address) => address.is_loopback(),
    }
}

/// Which way a packet to `to` goes from a space whose own addresses are
/// those `own` says, and which is on a segment of `segment`'s prefixes, if
/// it is on one: its own loopback, another member of the segment, the
/// gateway, or out through the machine's stacks. A space on no segment has
/// only its loopback, and the rest is `Outside`, which it has no way to.
pub fn route(to: IpAddress, own: impl Fn(IpAddress) -> bool, segment: Option<&Prefixes>) -> Route {
    if loopback(to) || own(to) {
        return Route::Loopback;
    }
    let Some(prefixes) = segment else { return Route::Outside };
    let (inside, gateway) = match to {
        IpAddress::Ipv4(address) => {
            (prefixes.v4.contains_addr(&address), address == prefixes.gateway_v4())
        }
        IpAddress::Ipv6(address) => {
            (prefixes.v6.contains_addr(&address), address == prefixes.gateway_v6())
        }
    };
    match (inside, gateway) {
        (false, _) => Route::Outside,
        (true, true) => Route::Gateway,
        (true, false) => Route::Segment,
    }
}

/// Whether a socket of a space whose own addresses on a segment are `v4`
/// and `v6` may be bound to `address` there, or send from it: its own and
/// no other, so that it never takes another member's packets nor sends
/// as another member. A member's own are hosts of the prefix, and the
/// gateway's address, a loopback address and the other hosts are not; a
/// name server's own are the gateway's (ADR 0643), on the port
/// [`on_segment`] allows it.
pub fn own_on_segment(address: IpAddress, v4: Ipv4Address, v6: Ipv6Address) -> bool {
    address == IpAddress::Ipv4(v4) || address == IpAddress::Ipv6(v6)
}

/// Whether a socket of a space on a segment, with its port `port`, is on
/// the segment (ADR 0643): a member's on any port; the name server's, whose
/// addresses there are the gateway's, on port 53 alone, so that it answers
/// as the gateway's name server and is nothing else of the gateway's: it
/// sends from no other port of the gateway's to a member, and takes nothing
/// a member sends to another port there, which the gateway carries to the
/// machine.
pub fn on_segment(port: u16, serves_names: bool) -> bool {
    !serves_names || port == RESOLVER_PORT
}

/// Why no address was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The address asked for is not a host of the prefix.
    Outside,
    /// The address asked for is taken, or is the gateway's.
    Occupied,
    /// No host of the prefix is free.
    NoRoom,
}

/// The IPv4 address a member takes in `prefix`: `wanted` if it is a free
/// host, else the next free host after the gateway's. `taken` says
/// whether a member has an address.
pub fn choose_v4(
    prefix: Ipv4Cidr,
    wanted: Option<Ipv4Address>,
    taken: impl Fn(Ipv4Address) -> bool,
) -> Result<Ipv4Address, Choice> {
    let network = u32::from(prefix.address());
    let host_bits = 32 - u32::from(prefix.prefix_len());
    // The network's address and the broadcast address are no hosts.
    let broadcast = network | (u32::MAX >> (32 - host_bits));
    let (gateway, last) = (network.wrapping_add(1), broadcast.wrapping_sub(1));
    let free = |at: u32| at != gateway && !taken(Ipv4Address::from(at));
    match wanted {
        Some(wanted) => {
            let at = u32::from(wanted);
            if at <= network || at > last {
                return Err(Choice::Outside);
            }
            if free(at) { Ok(wanted) } else { Err(Choice::Occupied) }
        }
        None => (gateway.wrapping_add(1)..=last)
            .find(|&at| free(at))
            .map(Ipv4Address::from)
            .ok_or(Choice::NoRoom),
    }
}

/// The IPv6 address a member takes in `prefix`, as [`choose_v4`] chooses.
pub fn choose_v6(
    prefix: Ipv6Cidr,
    wanted: Option<Ipv6Address>,
    taken: impl Fn(Ipv6Address) -> bool,
) -> Result<Ipv6Address, Choice> {
    let network = u128::from(prefix.address());
    let host_bits = 128 - u32::from(prefix.prefix_len());
    // The subnet-router anycast address, the network's own, is no host.
    let last = network | (u128::MAX >> (128 - host_bits));
    let gateway = network.wrapping_add(1);
    let free = |at: u128| at != gateway && !taken(Ipv6Address::from(at));
    match wanted {
        Some(wanted) => {
            let at = u128::from(wanted);
            if at <= network || at > last {
                return Err(Choice::Outside);
            }
            if free(at) { Ok(wanted) } else { Err(Choice::Occupied) }
        }
        None => {
            // Every host taken so far is a member's, at most MEMBERS_MAX of
            // them: the search ends within that many steps of the gateway.
            let mut at = gateway.wrapping_add(1);
            for _ in 0..=MEMBERS_MAX {
                if at > last {
                    break;
                }
                if free(at) {
                    return Ok(Ipv6Address::from(at));
                }
                at = at.wrapping_add(1);
            }
            Err(Choice::NoRoom)
        }
    }
}

/// Which way what a member sends to its segment's gateway goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatewayWay {
    /// On the segment, to its name server, which holds the gateway's
    /// addresses there.
    Segment,
    /// To the machine, where [`carried`] says.
    Carried,
}

/// Which way a TCP connection or a UDP datagram to the gateway's `port`,
/// or a ping with port 0, goes (ADR 0643): what goes to port 53 of a
/// segment with a name server stays on the segment, and everything else is
/// carried to the machine. `has_name_server` says whether the segment has
/// one, and is asked only for port 53, so that the way of every other port
/// takes no lock of the segment's.
pub fn gateway_way(port: u16, has_name_server: impl FnOnce() -> bool) -> GatewayWay {
    if port == RESOLVER_PORT && has_name_server() {
        GatewayWay::Segment
    } else {
        GatewayWay::Carried
    }
}

/// Where the gateway carries what a space sends it, in a TCP connection
/// or a UDP datagram to `port`, or a ping with port 0: port 53 to the
/// machine's resolver, at [`RESOLVER`], and any other to the machine's own
/// address of the version `v6` says, `card_v4` or `card_v6` (the first
/// card's address, or the first global IPv6 one). `None` if the machine
/// has none to carry it to.
pub fn carried(
    port: u16,
    v6: bool,
    card_v4: Option<Ipv4Address>,
    card_v6: Option<Ipv6Address>,
) -> Option<IpAddress> {
    if port == RESOLVER_PORT {
        return Some(IpAddress::Ipv4(RESOLVER));
    }
    if v6 { card_v6.map(IpAddress::Ipv6) } else { card_v4.map(IpAddress::Ipv4) }
}
