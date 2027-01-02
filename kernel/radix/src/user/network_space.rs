// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods of a network space's capability (Phase 18,
//! radix-network-space(2), ADR 0638): making sockets in the space, joining
//! segments, as a member or as a name server (ADR 0643), each as a place
//! with its link, default route and static routes (ADR 0943), publishing
//! ports, and its links, addresses and settings.
//!
//! A segment's capability, from radix-network(2)'s `open_segment`, is of
//! the same kind: only `join_segment` and `serve_names` take it, and every
//! method here fails with wrong_kind on it.
//!
//! What the capability allows is checked again where it is used, as a
//! network capability's is: by the socket methods that take its slot
//! (`files`), which refuse one of another space than the socket's.

use alloc::vec::Vec;

use radix_abi::UserBuffer;
use radix_abi::errors::{File, Kernel};
use radix_abi::network::{self, AddressFamily, SegmentKind, SocketType};
use radix_abi::network_space::{
    self as abi, AddressArgs, InfoArgs, InfoResults, JoinPlaceArgs, JoinPlaceResults,
    JoinSegmentArgs, LeavePlaceArgs, LeaveSegmentArgs, LinksArgs, LinksResults, PlaceFlags,
    PlaceRequest, PlacesArgs, PlacesResults, PortsArgs, PortsResults, PublishArgs,
    RestoreSocketArgs, RestrictArgs, ServeNamesArgs, SetLinkArgs, SetPlaceAddressArgs,
    SetQuietArgs, SetRoutesArgs, SettingArgs, SettingResults, SocketArgs, SpaceInfo, SpaceLink,
    SpacePlace, SpaceProtocol, SpaceRoute, UnpublishArgs,
};
use radix_cap::{Capability, Derivation, ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_linux::credentials::CAP_NET_ADMIN;
use radix_net::subnet::StaticRoute;
use radix_net::{IpAddress, IpCidr, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};

use super::credentials::Credentials;
use super::memory::cap_rights;
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::users::{self, UserMapRef};
use super::{Result, UserRef, cap_error, error};
use crate::Arch;
use crate::caps;
use crate::fs::inet;
use crate::net::ports::Protocol;
use crate::net::space::{
    self, LO_INDEX, PLACES_MAX, ROUTES_MAX, Request, Role, SegmentRef, SettingError, SpaceRef,
    Where,
};

/// The number of the ports of a space, all of them.
const PORTS: u32 = 65_536;
/// The longest setting name and value, in bytes.
const SETTING_NAME_MAX: usize = 32;
const SETTING_VALUE_MAX: usize = 64;

/// The rights to a network space owned by the user map `guard` (the
/// machine's for `None`) that a process with `credentials` is given: those
/// with which it is used, and the control right, which changes its links,
/// addresses and settings and publishes the machine's ports for it, only
/// with CAP_NET_ADMIN over `guard`, as Linux asks for each such change.
pub fn rights_with(credentials: &Credentials, guard: Option<&UserMapRef>) -> Rights {
    let rights = ObjectKind::NetworkSpace.rights();
    if users::capable(credentials, guard, CAP_NET_ADMIN) {
        rights
    } else {
        rights.difference(Rights::CONTROL)
    }
}

/// The space in `user`'s slot `slot`, if its capability has the rights
/// `needs`: wrong_kind for a segment.
fn lookup(user: &UserRef, slot: u32, needs: Rights) -> Result<(Capability, SpaceRef)> {
    match objects::lookup(user.cspace, slot, ObjectKind::NetworkSpace, needs)? {
        (cap, Object::NetworkSpace(space)) => Ok((cap, space)),
        (_, Object::Segment(_)) => Err(error(Kernel::WrongKind)),
        _ => Err(error(Kernel::Gone)),
    }
}

/// The segment in `user`'s slot `slot`, if its capability has the control
/// right: wrong_kind for a space.
fn segment_in(user: &UserRef, slot: u32) -> Result<SegmentRef> {
    match objects::lookup(user.cspace, slot, ObjectKind::NetworkSpace, Rights::CONTROL)? {
        (_, Object::Segment(segment)) => Ok(segment),
        (_, Object::NetworkSpace(_)) => Err(error(Kernel::WrongKind)),
        _ => Err(error(Kernel::Gone)),
    }
}

/// Copies the caller's `buffer` into the start of `out`, as many bytes as
/// it holds, at most `out`'s length: how many.
fn read(buffer: UserBuffer, out: &mut [u8]) -> Result<usize> {
    let len = usize::try_from(buffer.len).map_err(|_| error(Kernel::InvalidArgument))?;
    if len > out.len() {
        return Err(error(Kernel::InvalidArgument));
    }
    if len > 0
        && (!radix_ipc::range::user_bytes(buffer.address, buffer.len)
            || !Arch::copy_from_user(&mut out[..len], buffer.address))
    {
        return Err(error(Kernel::BadAddress));
    }
    Ok(len)
}

/// Copies as much of `bytes` as the caller's `buffer` holds to it.
fn write(bytes: &[u8], buffer: UserBuffer) -> Result<()> {
    let fit = bytes.len().min(usize::try_from(buffer.len).unwrap_or(usize::MAX));
    if fit > 0
        && (!radix_ipc::range::user_bytes(buffer.address, fit as u64)
            || !Arch::copy_to_user(buffer.address, &bytes[..fit]))
    {
        return Err(error(Kernel::BadAddress));
    }
    Ok(())
}

/// The address `buffer` holds: 4 bytes for IPv4, 16 for IPv6.
fn address_in(buffer: UserBuffer) -> Result<IpAddress> {
    let mut bytes = [0u8; 16];
    match read(buffer, &mut bytes)? {
        4 => Ok(IpAddress::Ipv4(Ipv4Address::new(bytes[0], bytes[1], bytes[2], bytes[3]))),
        16 => Ok(IpAddress::Ipv6(Ipv6Address::from(bytes))),
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// The optional IPv4 address `buffer` holds: none if it is empty.
fn optional_v4(buffer: UserBuffer) -> Result<Option<Ipv4Address>> {
    let mut bytes = [0u8; 4];
    match read(buffer, &mut bytes)? {
        0 => Ok(None),
        4 => Ok(Some(Ipv4Address::from(bytes))),
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// The optional IPv6 address `buffer` holds: none if it is empty.
fn optional_v6(buffer: UserBuffer) -> Result<Option<Ipv6Address>> {
    let mut bytes = [0u8; 16];
    match read(buffer, &mut bytes)? {
        0 => Ok(None),
        16 => Ok(Some(Ipv6Address::from(bytes))),
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// The address a publication is for, `buffer` holding the family, 4 or 6,
/// and 16 bytes of the address, zeros for every address of the family;
/// none if it is empty.
fn publish_address(buffer: UserBuffer) -> Result<Option<IpAddress>> {
    let mut bytes = [0u8; 17];
    match read(buffer, &mut bytes)? {
        0 => Ok(None),
        17 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&bytes[1..]);
            match bytes[0] {
                4 if octets[4..].iter().all(|&byte| byte == 0) => Ok(Some(IpAddress::Ipv4(
                    Ipv4Address::new(octets[0], octets[1], octets[2], octets[3]),
                ))),
                6 => Ok(Some(IpAddress::Ipv6(Ipv6Address::from(octets)))),
                _ => Err(error(Kernel::InvalidArgument)),
            }
        }
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// A port a program gave: 1 to 65,535.
fn port_of(port: u32) -> Result<u16> {
    u16::try_from(port).ok().filter(|&port| port != 0).ok_or(error(Kernel::InvalidArgument))
}

/// What a published protocol is, in the ports' tables.
fn protocol_of(protocol: SpaceProtocol) -> Protocol {
    match protocol {
        SpaceProtocol::Tcp => Protocol::Tcp,
        SpaceProtocol::Udp => Protocol::Udp,
    }
}

/// A SpaceInfo of `space`'s first place, all zeros for none.
fn info_of(space: &space::NetworkSpace) -> [u8; SpaceInfo::SIZE] {
    let mut bytes = [0u8; SpaceInfo::SIZE];
    let Some(place) = space.first_place() else { return bytes };
    let prefixes = place.prefixes;
    let (gateway_v4, gateway_v6) = gateways(&place);
    bytes[0..4].copy_from_slice(&place.v4.octets());
    bytes[4..8].copy_from_slice(&gateway_v4.octets());
    bytes[8..24].copy_from_slice(&place.v6.octets());
    bytes[24..40].copy_from_slice(&gateway_v6.octets());
    let name = place.segment.as_str().as_bytes();
    bytes[40..40 + name.len()].copy_from_slice(name);
    bytes[56] = if place.has_v4() { prefixes.v4().prefix_len() } else { 0 };
    bytes[57] = if place.has_v6() { prefixes.v6().prefix_len() } else { 0 };
    // At most 15.
    bytes[58] = name.len() as u8;
    bytes
}

/// Where records go, one after another, in the caller's buffer: as many
/// as fit whole, and none after the first that does not, so that each is
/// where the reader counts it to be.
struct Records {
    buffer: UserBuffer,
    at: u64,
    full: bool,
}

impl Records {
    fn new(buffer: UserBuffer) -> Records {
        Records { buffer, at: 0, full: false }
    }

    /// Writes `record` after those before it, if it fits.
    fn put(&mut self, record: &[u8]) -> Result<()> {
        let len = record.len() as u64;
        self.full |= self.buffer.len.saturating_sub(self.at) < len;
        if self.full {
            return Ok(());
        }
        let buffer = UserBuffer { address: self.buffer.address.wrapping_add(self.at), len };
        write(record, buffer)?;
        self.at += len;
        Ok(())
    }
}

/// How many addresses a SpaceLink lists, and the bytes of one.
const LINK_ADDRESSES: usize = space::LO_GIVEN_MAX;
const ADDRESS_SIZE: usize = 24;

/// Writes `address`, a SpaceAddress, in `bytes`.
fn put_address(bytes: &mut [u8], address: IpAddress, prefix: u8) {
    match address {
        IpAddress::Ipv4(ip) => {
            bytes[..4].copy_from_slice(&ip.octets());
            bytes[17] = 4;
        }
        IpAddress::Ipv6(ip) => {
            bytes[..16].copy_from_slice(&ip.octets());
            bytes[17] = 6;
        }
    }
    bytes[16] = prefix;
}

/// A SpaceLink numbered `index`, called `name`, with `flags` and `mtu`, and
/// the first of the addresses `addresses` lists that fit.
fn link_bytes(
    index: u32,
    name: &str,
    flags: u32,
    mtu: u32,
    addresses: &[(IpAddress, u8)],
) -> [u8; SpaceLink::SIZE] {
    let mut bytes = [0u8; SpaceLink::SIZE];
    let listed = &addresses[..addresses.len().min(LINK_ADDRESSES)];
    bytes[0..4].copy_from_slice(&index.to_le_bytes());
    bytes[4..8].copy_from_slice(&flags.to_le_bytes());
    bytes[8..12].copy_from_slice(&mtu.to_le_bytes());
    bytes[12..16].copy_from_slice(&(listed.len() as u32).to_le_bytes());
    bytes[16..16 + name.len()].copy_from_slice(name.as_bytes());
    for (at, &(address, prefix)) in listed.iter().enumerate() {
        let start = 32 + at * ADDRESS_SIZE;
        put_address(&mut bytes[start..start + ADDRESS_SIZE], address, prefix);
    }
    bytes
}

/// The SpaceLink of `space`'s `lo`: 127.0.0.1/8, ::1/128 and those given
/// it, not the gateway's addresses a name server's place has there for
/// routing, IPv4's and IPv6's in turn.
fn lo_link(space: &space::NetworkSpace) -> [u8; SpaceLink::SIZE] {
    let mut own = [None; 2 * PLACES_MAX];
    for (pair, place) in own.as_chunks_mut::<2>().0.iter_mut().zip(space.places()) {
        pair[0] = Some(IpAddress::Ipv4(place.v4));
        pair[1] = Some(IpAddress::Ipv6(place.v6));
    }
    let skip = |address: &IpAddress| !own.contains(&Some(*address));
    let lo = space.lo();
    let mut v4 = [None; LINK_ADDRESSES];
    let mut v6 = [None; LINK_ADDRESSES];
    let mtu = {
        let stack = lo.stack.lock();
        let found =
            stack.ipv4_addresses().map(|cidr| (IpAddress::Ipv4(cidr.address()), cidr.prefix_len()));
        for (place, entry) in v4.iter_mut().zip(found.filter(|(address, _)| skip(address))) {
            *place = Some(entry);
        }
        let found =
            stack.ipv6_addresses().map(|cidr| (IpAddress::Ipv6(cidr.address()), cidr.prefix_len()));
        for (place, entry) in v6.iter_mut().zip(found.filter(|(address, _)| skip(address))) {
            *place = Some(entry);
        }
        stack.mtu() as u32
    };
    let mut listed = [(IpAddress::Ipv4(Ipv4Address::UNSPECIFIED), 0u8); LINK_ADDRESSES];
    let (mut count, mut first, mut second) =
        (0, v4.into_iter().flatten(), v6.into_iter().flatten());
    while count < LINK_ADDRESSES {
        let before = count;
        for next in [first.next(), second.next()].into_iter().flatten() {
            if count < LINK_ADDRESSES {
                listed[count] = next;
                count += 1;
            }
        }
        if count == before {
            break;
        }
    }
    // Up, and the loopback link.
    let flags = u32::from(space.is_up()) | 2;
    link_bytes(LO_INDEX, "lo", flags, mtu, &listed[..count])
}

/// A place's gateways, zeros for none: the network's routers on a LAN
/// segment, which may have none.
fn gateways(place: &Where) -> (Ipv4Address, Ipv6Address) {
    (
        place.gateway_v4.unwrap_or(Ipv4Address::UNSPECIFIED),
        place.gateway_v6.unwrap_or(Ipv6Address::UNSPECIFIED),
    )
}

/// The SpaceLink of one of a space's places: up, with its addresses, two
/// at most.
fn place_link(place: &Where) -> [u8; SpaceLink::SIZE] {
    let v4 = (IpAddress::Ipv4(place.v4), place.prefixes.v4().prefix_len());
    let v6 = (IpAddress::Ipv6(place.v6), place.prefixes.v6().prefix_len());
    let mut listed = [v4; 2];
    let mut count = 0;
    for (address, has) in [(v4, place.has_v4()), (v6, place.has_v6())] {
        if has {
            listed[count] = address;
            count += 1;
        }
    }
    link_bytes(place.index, place.link.as_str(), 1, place.mtu, &listed[..count])
}

/// The number of radix-network(2)'s SegmentKind of `place`'s segment.
fn kind_of(place: &Where) -> u32 {
    match place.lan {
        None => SegmentKind::Loopback.raw(),
        Some((mode, ..)) if mode.is_macvlan() => SegmentKind::Macvlan.raw(),
        Some(_) => SegmentKind::Ipvlan.raw(),
    }
}

/// The SpacePlace of `place`.
fn place_record(place: &Where) -> [u8; SpacePlace::SIZE] {
    let mut bytes = [0u8; SpacePlace::SIZE];
    let counted = place.counted();
    let counts = [
        counted.rx_bytes,
        counted.rx_packets,
        counted.rx_errors,
        counted.rx_dropped,
        counted.tx_bytes,
        counted.tx_packets,
        counted.tx_errors,
        counted.tx_dropped,
    ];
    for (at, count) in counts.into_iter().enumerate() {
        let start = SpacePlace::OFFSET_RX_BYTES + at * 8;
        bytes[start..start + 8].copy_from_slice(&count.to_le_bytes());
    }
    let mut flags = if place.default { PlaceFlags::NONE } else { PlaceFlags::NO_DEFAULT_ROUTE };
    if place.internal {
        flags = flags.union(PlaceFlags::INTERNAL);
    }
    // At most ROUTES_MAX.
    let routes = place.routes as u32;
    let words = [
        (SpacePlace::OFFSET_INDEX, place.index),
        (SpacePlace::OFFSET_KIND, kind_of(place)),
        (SpacePlace::OFFSET_FLAGS, flags.bits()),
        (SpacePlace::OFFSET_METRIC, place.metric),
        (SpacePlace::OFFSET_MTU, place.mtu),
        (SpacePlace::OFFSET_ROUTES, routes),
    ];
    for (start, word) in words {
        bytes[start..start + 4].copy_from_slice(&word.to_le_bytes());
    }
    let name = place.link.as_str().as_bytes();
    bytes[SpacePlace::OFFSET_NAME..SpacePlace::OFFSET_NAME + name.len()].copy_from_slice(name);
    let segment = place.segment.as_str().as_bytes();
    let at = SpacePlace::OFFSET_SEGMENT;
    bytes[at..at + segment.len()].copy_from_slice(segment);
    let prefixes = place.prefixes;
    let (gateway_v4, gateway_v6) = gateways(place);
    let addresses: [(usize, &[u8]); 4] = [
        (SpacePlace::OFFSET_V4, &place.v4.octets()),
        (SpacePlace::OFFSET_V4_GATEWAY, &gateway_v4.octets()),
        (SpacePlace::OFFSET_V6, &place.v6.octets()),
        (SpacePlace::OFFSET_V6_GATEWAY, &gateway_v6.octets()),
    ];
    for (start, octets) in addresses {
        bytes[start..start + octets.len()].copy_from_slice(octets);
    }
    // A loopback segment's links have no MAC address: zeros.
    if let Some((_, mac, _)) = place.lan {
        bytes[SpacePlace::OFFSET_MAC..SpacePlace::OFFSET_MAC + 6].copy_from_slice(&mac);
    }
    if place.has_v4() {
        bytes[SpacePlace::OFFSET_V4_PREFIX] = prefixes.v4().prefix_len();
    }
    if place.has_v6() {
        bytes[SpacePlace::OFFSET_V6_PREFIX] = prefixes.v6().prefix_len();
    }
    bytes
}

/// The SpaceRoute of `route`, through the place numbered `index`.
fn route_record(route: &StaticRoute, index: u32) -> [u8; SpaceRoute::SIZE] {
    let mut bytes = [0u8; SpaceRoute::SIZE];
    let (to, version): (&[u8], u8) = match route.to {
        IpCidr::Ipv4(cidr) => (&cidr.address().octets(), 4),
        IpCidr::Ipv6(cidr) => (&cidr.address().octets(), 6),
    };
    bytes[SpaceRoute::OFFSET_TO..SpaceRoute::OFFSET_TO + to.len()].copy_from_slice(to);
    let via: &[u8] = match route.via {
        IpAddress::Ipv4(ip) => &ip.octets(),
        IpAddress::Ipv6(ip) => &ip.octets(),
    };
    bytes[SpaceRoute::OFFSET_VIA..SpaceRoute::OFFSET_VIA + via.len()].copy_from_slice(via);
    let at = SpaceRoute::OFFSET_METRIC;
    bytes[at..at + 4].copy_from_slice(&route.metric.to_le_bytes());
    let at = SpaceRoute::OFFSET_INDEX;
    bytes[at..at + 4].copy_from_slice(&index.to_le_bytes());
    bytes[SpaceRoute::OFFSET_PREFIX] = route.to.prefix_len();
    bytes[SpaceRoute::OFFSET_VERSION] = version;
    bytes
}

/// The static route `bytes`, a SpaceRoute, gives: invalid_argument for a
/// version that is neither 4 nor 6, a prefix too long, an IPv4 address
/// with bytes set past its 4, a next hop of the other version, or reserved
/// bytes that are not zero. Whether its prefix has host bits and its next
/// hop is one the place may take is the space's to say.
fn route_in(bytes: &[u8]) -> Result<StaticRoute> {
    let invalid = error(Kernel::InvalidArgument);
    if bytes[SpaceRoute::OFFSET_RESERVED..SpaceRoute::SIZE].iter().any(|&byte| byte != 0) {
        return Err(invalid);
    }
    let mut to = [0u8; 16];
    to.copy_from_slice(&bytes[SpaceRoute::OFFSET_TO..SpaceRoute::OFFSET_VIA]);
    let mut via = [0u8; 16];
    via.copy_from_slice(&bytes[SpaceRoute::OFFSET_VIA..SpaceRoute::OFFSET_METRIC]);
    let at = SpaceRoute::OFFSET_METRIC;
    let metric = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let prefix = bytes[SpaceRoute::OFFSET_PREFIX];
    let (to, via) = match bytes[SpaceRoute::OFFSET_VERSION] {
        4 if prefix <= 32 && to[4..].iter().chain(&via[4..]).all(|&byte| byte == 0) => {
            let to = Ipv4Address::new(to[0], to[1], to[2], to[3]);
            let via = Ipv4Address::new(via[0], via[1], via[2], via[3]);
            (IpCidr::Ipv4(Ipv4Cidr::new(to, prefix)), IpAddress::Ipv4(via))
        }
        6 if prefix <= 128 => (
            IpCidr::Ipv6(Ipv6Cidr::new(Ipv6Address::from(to), prefix)),
            IpAddress::Ipv6(Ipv6Address::from(via)),
        ),
        _ => return Err(invalid),
    };
    Ok(StaticRoute { to, via, metric })
}

/// The place `bytes`, a PlaceRequest, asks for: invalid_argument for a
/// name longer than its field, a flag that no request takes, a `has_` byte
/// that is neither 0 nor 1, a MAC address that is not a unicast one, or
/// reserved bytes that are not zero. The name, and whether the segment's
/// links take a MAC address, are the space's to check.
fn place_request(bytes: &[u8; PlaceRequest::SIZE]) -> Result<(Request<'static>, [u8; 16], usize)> {
    let invalid = error(Kernel::InvalidArgument);
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let flag = |at: usize| match bytes[at] {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid),
    };
    let flags = PlaceFlags::from_bits(word(PlaceRequest::OFFSET_FLAGS)).ok_or(invalid)?;
    let name_len = usize::from(bytes[PlaceRequest::OFFSET_NAME_LEN]);
    let (has_v4, has_v6) = (flag(PlaceRequest::OFFSET_HAS_V4)?, flag(PlaceRequest::OFFSET_HAS_V6)?);
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&bytes[PlaceRequest::OFFSET_MAC..PlaceRequest::OFFSET_MAC + 6]);
    let mac = flag(PlaceRequest::OFFSET_HAS_MAC)?.then_some(mac);
    if name_len > space::LINK_NAME_MAX
        || flags.contains(PlaceFlags::INTERNAL)
        || mac.is_some_and(|mac| !radix_nic::usable_mac(mac))
        || bytes[PlaceRequest::OFFSET_RESERVED..PlaceRequest::SIZE].iter().any(|&byte| byte != 0)
    {
        return Err(invalid);
    }
    let at = PlaceRequest::OFFSET_V4;
    let v4 =
        has_v4.then(|| Ipv4Address::new(bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]));
    let mut octets = [0u8; 16];
    octets.copy_from_slice(&bytes[PlaceRequest::OFFSET_V6..PlaceRequest::OFFSET_MAC]);
    let v6 = has_v6.then(|| Ipv6Address::from(octets));
    let mut name = [0u8; 16];
    name[..name_len].copy_from_slice(&bytes[PlaceRequest::OFFSET_NAME..][..name_len]);
    let request = Request {
        role: Role::Member(v4, v6),
        name: None,
        metric: Some(word(PlaceRequest::OFFSET_METRIC)),
        default: !flags.contains(PlaceFlags::NO_DEFAULT_ROUTE),
        mac,
    };
    Ok((request, name, name_len))
}

/// The network_space interface, on the capability in `user`'s slot `slot`.
#[inline(never)]
pub fn method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    match label {
        // The C library asks its SLOT_NETWORK for a socket by a network
        // capability's label, whatever is in it. The two take the same words.
        abi::SOCKET | network::SOCKET => {
            let a = SocketArgs::decode(args)?;
            let (cap, space) = lookup(user, slot, Rights::NONE)?;
            let rights = cap.rights();
            if !rights.contains(Rights::SEND)
                && (a.kind == SocketType::Ping || !rights.contains(Rights::RECEIVE))
            {
                return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
            }
            let kind = match a.kind {
                SocketType::Stream => inet::Kind::Stream,
                SocketType::Datagram => inet::Kind::Datagram,
                SocketType::Ping => inet::Kind::Ping,
                SocketType::SequencedPacket => return Err(Kernel::NotSupported.status(0)),
            };
            let v6 = a.family == AddressFamily::Ipv6;
            inet::make(user, a.to, kind, v6, a.flags, Some(space))?;
            answer(label, 0, [0; 8])
        }
        abi::RESTRICT => {
            let a = RestrictArgs::decode(args)?;
            lookup(user, slot, Rights::COPY)?;
            let how = Derivation { rights: cap_rights(a.rights), badge: None, range: None };
            let (from, to) = (SlotRef::new(user.cspace, slot), SlotRef::new(user.cspace, a.to));
            caps::derive(from, to, how).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        abi::PORTS => {
            PortsArgs::decode(args)?;
            lookup(user, slot, Rights::NONE)?;
            let results = PortsResults { first: 0, count: PORTS };
            answer(label, PortsResults::WORDS, results.encode())
        }
        abi::INFO => {
            let a = InfoArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::READ)?;
            write(&info_of(&space), a.buffer)?;
            let results =
                InfoResults { id: space.id(), up: space.is_up(), has_place: space.has_place() };
            answer(label, InfoResults::WORDS, results.encode())
        }
        abi::JOIN_SEGMENT => {
            let a = JoinSegmentArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let segment = segment_in(user, a.segment)?;
            let asked = Request::member(optional_v4(a.v4)?, optional_v6(a.v6)?);
            space::join(&space, &segment, &asked).map_err(space::JoinError::status)?;
            answer(label, 0, [0; 8])
        }
        abi::LEAVE_SEGMENT => {
            LeaveSegmentArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            space::leave_all(&space);
            answer(label, 0, [0; 8])
        }
        abi::PUBLISH => {
            let a = PublishArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let (host, container) = (port_of(a.host_port)?, port_of(a.container_port)?);
            let address = publish_address(a.address)?;
            space::publish(&space, protocol_of(a.protocol), host, container, address)?;
            answer(label, 0, [0; 8])
        }
        abi::UNPUBLISH => {
            let a = UnpublishArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let host = port_of(a.host_port)?;
            let address = publish_address(a.address)?;
            space::unpublish(&space, protocol_of(a.protocol), host, address)?;
            answer(label, 0, [0; 8])
        }
        abi::LINKS => links(user, slot, label, args),
        abi::SET_LINK => {
            let a = SetLinkArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            match a.index {
                LO_INDEX => space.set_up(a.up),
                index if space.has_link(index) => return Err(error(Kernel::NotSupported)),
                _ => return Err(File::NoDevice.status(0)),
            }
            answer(label, 0, [0; 8])
        }
        abi::ADDRESS => {
            let a = AddressArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let address = address_in(a.address)?;
            let prefix = u8::try_from(a.prefix).map_err(|_| error(Kernel::InvalidArgument))?;
            match a.index {
                LO_INDEX => space.lo_address(a.add, address, prefix)?,
                index if space.has_link(index) => return Err(error(Kernel::NotSupported)),
                _ => return Err(File::NoDevice.status(0)),
            }
            answer(label, 0, [0; 8])
        }
        abi::SETTING => {
            let a = SettingArgs::decode(args)?;
            let needs = if a.set { Rights::CONTROL } else { Rights::READ };
            let (_, space) = lookup(user, slot, needs)?;
            let mut name = [0u8; SETTING_NAME_MAX];
            let name_len = read(a.name, &mut name)?;
            let mut value = [0u8; SETTING_VALUE_MAX];
            let value_len = read(a.value, &mut value)?;
            let name = core::str::from_utf8(&name[..name_len])
                .map_err(|_| error(Kernel::InvalidArgument))?;
            let set = if a.set {
                let text = core::str::from_utf8(&value[..value_len])
                    .map_err(|_| error(Kernel::InvalidArgument))?;
                Some(text)
            } else {
                None
            };
            let text = space.setting(name, set).map_err(|err| match err {
                SettingError::NotFound => File::NotFound.status(0),
                SettingError::Invalid => error(Kernel::InvalidArgument),
            })?;
            write(text.as_str().as_bytes(), a.text)?;
            let results = SettingResults { len: text.len() as u32 };
            answer(label, SettingResults::WORDS, results.encode())
        }
        abi::SERVE_NAMES => {
            let a = ServeNamesArgs::decode(args)?;
            // In join_segment's order: the space's rights, then the segment's.
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let segment = segment_in(user, a.segment)?;
            let asked = Request::name_server();
            space::join(&space, &segment, &asked).map_err(space::JoinError::status)?;
            answer(label, 0, [0; 8])
        }
        abi::JOIN_PLACE => join_place(user, slot, label, args),
        abi::LEAVE_PLACE => {
            let a = LeavePlaceArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            if !space::leave(&space, a.index) {
                return Err(File::NotFound.status(0));
            }
            answer(label, 0, [0; 8])
        }
        abi::SET_ROUTES => set_routes(user, slot, label, args),
        abi::PLACES => places(user, slot, label, args),
        abi::SET_PLACE_ADDRESS => {
            let a = SetPlaceAddressArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let invalid = error(Kernel::InvalidArgument);
            let lease = match optional_v4(a.address)? {
                Some(address) => {
                    let prefix = u8::try_from(a.prefix).map_err(|_| invalid)?;
                    Some((address, prefix, optional_v4(a.gateway)?))
                }
                None => None,
            };
            space.set_place_address(a.index, lease)?;
            answer(label, 0, [0; 8])
        }
        abi::SET_QUIET => {
            let a = SetQuietArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            space.set_quiet(a.quiet)?;
            answer(label, 0, [0; 8])
        }
        abi::RESTORE_SOCKET => restore_socket(user, slot, label, args),
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// Method `links`: the space's links, its `lo` and each place.
/// Never inlined into [`method`], so that its records and buffers are in
/// its own frame, not added to every method's (ADR 0058).
#[inline(never)]
fn links(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = LinksArgs::decode(args)?;
    let (_, space) = lookup(user, slot, Rights::READ)?;
    // Written one at a time, as the places are walked: a record
    // is large, and all of them would not fit the frame (ADR 0058).
    let mut out = Records::new(a.buffer);
    out.put(&lo_link(&space))?;
    let mut count = 1;
    for place in space.places() {
        out.put(&place_link(&place))?;
        count += 1;
    }
    let results = LinksResults { count };
    answer(label, LinksResults::WORDS, results.encode())
}

/// Method `join_place`: joins the space to a segment as one more place.
/// Never inlined into [`method`], so that its records and buffers are in
/// its own frame, not added to every method's (ADR 0058).
#[inline(never)]
fn join_place(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = JoinPlaceArgs::decode(args)?;
    // In join_segment's order: the space's rights, then the segment's.
    let (_, space) = lookup(user, slot, Rights::CONTROL)?;
    let segment = segment_in(user, a.segment)?;
    let mut bytes = [0u8; PlaceRequest::SIZE];
    if read(a.place, &mut bytes)? != PlaceRequest::SIZE {
        return Err(error(Kernel::InvalidArgument));
    }
    let (mut asked, name, name_len) = place_request(&bytes)?;
    asked.name = Some(&name[..name_len]);
    let index = space::join(&space, &segment, &asked).map_err(space::JoinError::status)?;
    let results = JoinPlaceResults { index };
    answer(label, JoinPlaceResults::WORDS, results.encode())
}

/// Method `set_routes`: sets a place's static routes.
/// Never inlined into [`method`], so that its records and buffers are in
/// its own frame, not added to every method's (ADR 0058).
#[inline(never)]
fn set_routes(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = SetRoutesArgs::decode(args)?;
    let (_, space) = lookup(user, slot, Rights::CONTROL)?;
    let len = usize::try_from(a.routes.len).map_err(|_| error(Kernel::InvalidArgument))?;
    if len % SpaceRoute::SIZE != 0 {
        return Err(error(Kernel::InvalidArgument));
    }
    if len / SpaceRoute::SIZE > ROUTES_MAX {
        return Err(error(Kernel::NoRoom));
    }
    let mut bytes = [0u8; SpaceRoute::SIZE * ROUTES_MAX];
    read(a.routes, &mut bytes[..len])?;
    let mut routes = Vec::new_in(radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP));
    routes.try_reserve_exact(len / SpaceRoute::SIZE).map_err(|_| error(Kernel::NoMemory))?;
    for record in bytes[..len].as_chunks::<{ SpaceRoute::SIZE }>().0 {
        // Room was made for each.
        let _ = routes.push_within_capacity(route_in(record)?);
    }
    space.set_routes(a.index, routes)?;
    answer(label, 0, [0; 8])
}

/// Method `restore_socket`: makes a socket of the space again from its
/// checkpoint record, reading the bytes its connections had to read and
/// to send from the data file (ADR 0958).
/// Never inlined into [`method`], so that its record and the sockets it
/// makes are in its own frame, not added to every method's (ADR 0058).
#[inline(never)]
fn restore_socket(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = RestoreSocketArgs::decode(args)?;
    let (cap, space) = lookup(user, slot, Rights::CONTROL)?;
    let (_, data) = objects::file(user.cspace, a.data, Rights::READ)?;
    let len = usize::try_from(a.record.len)
        .ok()
        .filter(|&len| len <= radix_checkpoint::MAX)
        .ok_or(error(Kernel::InvalidArgument))?;
    let mut record = Vec::new_in(radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP));
    record.try_reserve_exact(len).map_err(|_| error(Kernel::NoMemory))?;
    while record.len() < len {
        // Room was reserved above.
        let _ = record.push_within_capacity(0u8);
    }
    read(a.record, &mut record)?;
    inet::restore(user, &space, cap.rights(), &record, (&data.at.node, a.offset), a.to)?;
    answer(label, 0, [0; 8])
}

/// Method `places`: the space's places, then their routes.
/// Never inlined into [`method`], so that its records and buffers are in
/// its own frame, not added to every method's (ADR 0058).
#[inline(never)]
fn places(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = PlacesArgs::decode(args)?;
    let (_, space) = lookup(user, slot, Rights::READ)?;
    let mut out = Records::new(a.buffer);
    let mut count = 0;
    for place in space.places() {
        out.put(&place_record(&place))?;
        count += 1;
    }
    for place in space.places() {
        for route in space.routes_of(place.index).iter().flatten() {
            out.put(&route_record(route, place.index))?;
        }
    }
    let results = PlacesResults { count };
    answer(label, PlacesResults::WORDS, results.encode())
}
