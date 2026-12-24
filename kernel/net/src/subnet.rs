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
//!
//! A space has up to eight places, each on its own segment (ADR 0943), and
//! [`route`] picks among them as Linux picks among a container's
//! interfaces: the segment whose prefix holds the address, then a static
//! route or a default one, by the longest prefix and then the lowest
//! metric. An internal segment has no way out: its gateway takes port 53
//! for the segment's name server and nothing else ([`gateway_way`]), and
//! no default or static route goes through it.

use crate::{IpAddress, IpCidr, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};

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

/// Which way a packet from a network space goes. A number is the place's,
/// its position in the list [`route`] is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// To the space's own stack: 127.0.0.0/8, ::1, and the space's own
    /// addresses.
    Loopback,
    /// To another member of the place's segment, through its stack.
    Segment(u8),
    /// To the place's gateway, which carries it to the machine itself, or
    /// keeps it on the segment for its name server ([`gateway_way`]).
    Gateway(u8),
    /// By a static route of the place's, to the next hop given, which on a
    /// segment inside the machine is its gateway: out through the machine's
    /// own stacks, as [`Route::Outside`] goes.
    Via(u8, IpAddress),
    /// By the place's default route: out through the machine's own stacks,
    /// as a program's of the person goes.
    Outside(u8),
    /// Nowhere: no place's prefix holds the address and no route leads to
    /// it, which a program sees as ENETUNREACH.
    Unreachable,
}

/// A static route through a place, as `ip route add TO via VIA metric M`
/// gives one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaticRoute {
    /// The prefix it reaches, with no host bits set.
    pub to: IpCidr,
    /// The next hop, on the place's segment.
    pub via: IpAddress,
    /// Its metric: the lower wins among routes of one prefix length.
    pub metric: u32,
}

/// What [`route`] knows of one of a space's places.
#[derive(Clone, Copy, Debug)]
pub struct PlaceRoutes<'a> {
    /// The prefixes of its segment.
    pub prefixes: &'a Prefixes,
    /// The metric of its default route, and of its prefixes' routes.
    pub metric: u32,
    /// Whether it gives the space a default route.
    pub default: bool,
    /// Whether its segment has a way out of it: not an internal one.
    pub way_out: bool,
    /// Its static routes.
    pub routes: &'a [StaticRoute],
    /// Whether it has an IPv4 address: a place on a LAN segment (ADR 0944)
    /// may have none, and carries no IPv4 then.
    pub has_v4: bool,
    /// Whether it has an IPv6 address, likewise.
    pub has_v6: bool,
}

impl PlaceRoutes<'_> {
    /// Whether it carries packets to `to`: it has an address of its version.
    fn carries(&self, to: IpAddress) -> bool {
        match to {
            IpAddress::Ipv4(_) => self.has_v4,
            IpAddress::Ipv6(_) => self.has_v6,
        }
    }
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
pub fn is_loopback(to: IpAddress) -> bool {
    match to {
        IpAddress::Ipv4(address) => address.is_loopback(),
        IpAddress::Ipv6(address) => address.is_loopback(),
    }
}

/// Whether `prefixes` holds `to`, and whether `to` is their gateway's.
fn holds(prefixes: &Prefixes, to: IpAddress) -> (bool, bool) {
    match to {
        IpAddress::Ipv4(address) => {
            (prefixes.v4.contains_addr(&address), address == prefixes.gateway_v4())
        }
        IpAddress::Ipv6(address) => {
            (prefixes.v6.contains_addr(&address), address == prefixes.gateway_v6())
        }
    }
}

/// Which way a packet to `to` goes from a space whose own addresses are
/// those `own` says, and which has `places`, as Linux routes a container's
/// packets among its interfaces:
///
/// 1. A loopback address or one of the space's own: [`Route::Loopback`].
/// 2. An address of a place's prefix: [`Route::Gateway`] for its gateway's,
///    else [`Route::Segment`]. If two places' prefixes hold it, the longer
///    prefix wins, then the lower metric, then the place first in the list.
/// 3. A static route or a default route of a place whose segment has a way
///    out: the longest prefix that holds `to` wins, a default route's being
///    0 bits long, then the lowest metric, then a default route before a
///    static one, then the place first in the list: [`Route::Via`] or
///    [`Route::Outside`].
/// 4. Else [`Route::Unreachable`].
///
/// A place with no address of `to`'s version is passed over. A space on
/// no segment has its loopback alone.
pub fn route(to: IpAddress, own: impl Fn(IpAddress) -> bool, places: &[PlaceRoutes]) -> Route {
    if is_loopback(to) || own(to) {
        return Route::Loopback;
    }
    let numbered = places.iter().take(usize::from(u8::MAX)).enumerate();
    let numbered = numbered.filter(|(_, place)| place.carries(to));
    // The place whose prefix holds it: (prefix length, metric) least by
    // the longest prefix, then the lowest metric.
    let mut on: Option<((u8, u32), u8, bool)> = None;
    for (at, place) in numbered.clone() {
        let (inside, gateway) = holds(place.prefixes, to);
        if !inside {
            continue;
        }
        let len = match to {
            IpAddress::Ipv4(_) => place.prefixes.v4.prefix_len(),
            IpAddress::Ipv6(_) => place.prefixes.v6.prefix_len(),
        };
        let rank = (u8::MAX - len, place.metric);
        // Within the bound of `take`.
        let at = at as u8;
        if on.is_none_or(|(best, _, _)| rank < best) {
            on = Some((rank, at, gateway));
        }
    }
    if let Some((_, at, gateway)) = on {
        return if gateway { Route::Gateway(at) } else { Route::Segment(at) };
    }
    // The routes out: (prefix length, metric, static) least by the longest
    // prefix, then the lowest metric, then a default route first.
    let mut out: Option<((u8, u32, bool), Route)> = None;
    let mut consider = |rank: (u8, u32, bool), way: Route| {
        if out.is_none_or(|(best, _)| rank < best) {
            out = Some((rank, way));
        }
    };
    for (at, place) in numbered.filter(|(_, place)| place.way_out) {
        // Within the bound of `take`.
        let at = at as u8;
        if place.default {
            consider((u8::MAX, place.metric, false), Route::Outside(at));
        }
        for route in place.routes.iter().filter(|route| route.to.contains_addr(&to)) {
            consider(
                (u8::MAX - route.to.prefix_len(), route.metric, true),
                Route::Via(at, route.via),
            );
        }
    }
    out.map_or(Route::Unreachable, |(_, way)| way)
}

/// Whether `route` may go through a place on a segment inside the machine
/// of `prefixes`: its prefix has no host bits set, and its next hop is the
/// segment's gateway of its version of IP, the only host such a segment
/// sends through (ADR 0943).
pub fn through_gateway(route: &StaticRoute, prefixes: &Prefixes) -> bool {
    let network = match route.to {
        IpCidr::Ipv4(cidr) => network_bits_v4(cidr),
        IpCidr::Ipv6(cidr) => network_bits_v6(cidr),
    };
    network && route.via == prefixes.gateway_for(route.to.address())
}

/// Whether `route` may go through a place on a LAN segment (ADR 0944)
/// whose prefixes are `v4` and `v6`: its prefix has no host bits set, and
/// its next hop is a host of the place's prefix of its version, any of the
/// network's routers.
pub fn via_host(route: &StaticRoute, v4: Ipv4Cidr, v6: Ipv6Cidr) -> bool {
    match (route.to, route.via) {
        (IpCidr::Ipv4(cidr), IpAddress::Ipv4(via)) => network_bits_v4(cidr) && host_v4(v4, via),
        (IpCidr::Ipv6(cidr), IpAddress::Ipv6(via)) => network_bits_v6(cidr) && host_v6(v6, via),
        _ => false,
    }
}

/// Whether `address` is a host of `prefix`: inside it, and neither its
/// network's address nor its broadcast address.
pub fn host_v4(prefix: Ipv4Cidr, address: Ipv4Address) -> bool {
    let network = u32::from(prefix.address());
    let host_bits = 32 - u32::from(prefix.prefix_len());
    let broadcast = network | u32::MAX.checked_shr(32 - host_bits).unwrap_or(0);
    let at = u32::from(address);
    prefix.contains_addr(&address) && at != network && at != broadcast
}

/// Whether `address` is a host of `prefix`: inside it, and not its
/// subnet-router anycast address, the network's own.
pub fn host_v6(prefix: Ipv6Cidr, address: Ipv6Address) -> bool {
    prefix.contains_addr(&address) && u128::from(address) != u128::from(prefix.address())
}

/// Whether `cidr`'s address has no bit set past its prefix.
fn network_bits_v4(cidr: Ipv4Cidr) -> bool {
    // Shifting a 32-bit number by 32 is none: a /32 has no host bits.
    let len = u32::from(cidr.prefix_len());
    u32::from(cidr.address()).checked_shl(len).unwrap_or(0) == 0
}

/// Whether `cidr`'s address has no bit set past its prefix.
fn network_bits_v6(cidr: Ipv6Cidr) -> bool {
    let len = u32::from(cidr.prefix_len());
    u128::from(cidr.address()).checked_shl(len).unwrap_or(0) == 0
}

/// Whether a socket of a space whose own addresses on a segment are `v4`
/// and `v6` may be bound to `address` there, or send from it: its own and
/// no other, so that it never takes another member's packets nor sends
/// as another member. A member's own are hosts of the prefix, and the
/// gateway's address, a loopback address and the other hosts are not; a
/// name server's own are the gateway's (ADR 0643), on the port
/// [`on_segment`] allows it.
///
/// The unspecified address is no one's: a place on a LAN segment that has
/// no address of a version (ADR 0944) holds it in that one's stead.
pub fn own_on_segment(address: IpAddress, v4: Ipv4Address, v6: Ipv6Address) -> bool {
    !address.is_unspecified() && (address == IpAddress::Ipv4(v4) || address == IpAddress::Ipv6(v6))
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
    let gateway = Ipv4Address::from(u32::from(prefix.address()).wrapping_add(1));
    choose_v4_beside(prefix, Some(gateway), wanted, taken)
}

/// The IPv4 address a member takes in `prefix` on a network whose router
/// is `gateway`, if it has one, which no member takes: `wanted` if it is a
/// free host, else the first free host. A LAN segment's router (ADR 0944)
/// is wherever the network has it.
pub fn choose_v4_beside(
    prefix: Ipv4Cidr,
    gateway: Option<Ipv4Address>,
    wanted: Option<Ipv4Address>,
    taken: impl Fn(Ipv4Address) -> bool,
) -> Result<Ipv4Address, Choice> {
    let network = u32::from(prefix.address());
    let host_bits = 32 - u32::from(prefix.prefix_len());
    // The network's address and the broadcast address are no hosts.
    let broadcast = network | (u32::MAX >> (32 - host_bits));
    let last = broadcast.wrapping_sub(1);
    let gateway = gateway.map(u32::from);
    let free = |at: u32| Some(at) != gateway && !taken(Ipv4Address::from(at));
    match wanted {
        Some(wanted) => {
            let at = u32::from(wanted);
            if at <= network || at > last {
                return Err(Choice::Outside);
            }
            if free(at) { Ok(wanted) } else { Err(Choice::Occupied) }
        }
        None => (network.wrapping_add(1)..=last)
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
    let gateway = Ipv6Address::from(u128::from(prefix.address()).wrapping_add(1));
    choose_v6_beside(prefix, Some(gateway), wanted, taken)
}

/// The IPv6 address a member takes in `prefix` beside `gateway`, as
/// [`choose_v4_beside`] chooses.
pub fn choose_v6_beside(
    prefix: Ipv6Cidr,
    gateway: Option<Ipv6Address>,
    wanted: Option<Ipv6Address>,
    taken: impl Fn(Ipv6Address) -> bool,
) -> Result<Ipv6Address, Choice> {
    let network = u128::from(prefix.address());
    let host_bits = 128 - u32::from(prefix.prefix_len());
    // The subnet-router anycast address, the network's own, is no host.
    let last = network | (u128::MAX >> (128 - host_bits));
    let gateway = gateway.map(u128::from);
    let free = |at: u128| Some(at) != gateway && !taken(Ipv6Address::from(at));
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
            // them, or the gateway's: the search ends within that many
            // steps of the network's address.
            let mut at = network.wrapping_add(1);
            for _ in 0..=MEMBERS_MAX + 1 {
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
/// carried to the machine, unless the segment is `internal` (ADR 0943),
/// whose gateway is its name server's port 53 alone: `None` for the rest.
/// `has_name_server` says whether the segment has one, and is asked only
/// for port 53, so that the way of every other port takes no lock of the
/// segment's.
pub fn gateway_way(
    port: u16,
    internal: bool,
    has_name_server: impl FnOnce() -> bool,
) -> Option<GatewayWay> {
    if port == RESOLVER_PORT && has_name_server() {
        Some(GatewayWay::Segment)
    } else if internal {
        None
    } else {
        Some(GatewayWay::Carried)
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
