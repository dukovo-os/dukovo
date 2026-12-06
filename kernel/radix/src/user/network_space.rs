// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods of a network space's capability (Phase 18,
//! radix-network-space(2), ADR 0638): making sockets in the space, joining
//! a segment, as a member or as its name server (ADR 0643), publishing
//! ports, and its links, addresses and settings.
//!
//! A segment's capability, from radix-network(2)'s `open_segment`, is of
//! the same kind: only `join_segment` and `serve_names` take it, and every
//! method here fails with wrong_kind on it.
//!
//! What the capability allows is checked again where it is used, as a
//! network capability's is: by the socket methods that take its slot
//! (`files`), which refuse one of another space than the socket's.

use radix_abi::UserBuffer;
use radix_abi::errors::{File, Kernel};
use radix_abi::network::{AddressFamily, SocketType};
use radix_abi::network_space::{
    self as abi, AddressArgs, InfoArgs, InfoResults, JoinSegmentArgs, LeaveSegmentArgs, LinksArgs,
    LinksResults, PortsArgs, PortsResults, PublishArgs, RestrictArgs, ServeNamesArgs, SetLinkArgs,
    SettingArgs, SettingResults, SocketArgs, SpaceInfo, SpaceLink, SpaceProtocol, UnpublishArgs,
};
use radix_cap::{Capability, Derivation, ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_net::{IpAddress, Ipv4Address, Ipv6Address};

use super::memory::cap_rights;
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::{Result, UserRef, cap_error, error};
use crate::Arch;
use crate::caps;
use crate::fs::inet;
use crate::net::ports::Protocol;
use crate::net::space::{self, Role, SegmentRef, SettingError, SpaceRef};

/// The number of the ports of a space, all of them.
const PORTS: u32 = 65_536;
/// The longest setting name and value, in bytes.
const SETTING_NAME_MAX: usize = 32;
const SETTING_VALUE_MAX: usize = 64;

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
/// and 16 bytes of the address; none if it is empty.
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

/// A SpaceInfo of `space`'s place on its segment, all zeros for none.
fn info_of(space: &space::NetworkSpace) -> [u8; SpaceInfo::SIZE] {
    let mut bytes = [0u8; SpaceInfo::SIZE];
    let Some(place) = space.place() else { return bytes };
    let prefixes = place.prefixes;
    bytes[0..4].copy_from_slice(&place.v4.octets());
    bytes[4..8].copy_from_slice(&prefixes.gateway_v4().octets());
    bytes[8..24].copy_from_slice(&place.v6.octets());
    bytes[24..40].copy_from_slice(&prefixes.gateway_v6().octets());
    let name = place.name.as_str().as_bytes();
    bytes[40..40 + name.len()].copy_from_slice(name);
    bytes[56] = prefixes.v4().prefix_len();
    bytes[57] = prefixes.v6().prefix_len();
    // At most 15.
    bytes[58] = name.len() as u8;
    bytes
}

/// How many addresses a SpaceLink lists, and the bytes of one.
const LINK_ADDRESSES: usize = 4;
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
/// it, not the addresses its place on a segment has there for routing,
/// IPv4's and IPv6's in turn.
fn lo_link(space: &space::NetworkSpace) -> [u8; SpaceLink::SIZE] {
    let place = space.place();
    let own = place.as_ref().map(|place| [IpAddress::Ipv4(place.v4), IpAddress::Ipv6(place.v6)]);
    let skip = |address: &IpAddress| !own.is_some_and(|own| own.contains(address));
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
    link_bytes(1, "lo", flags, mtu, &listed[..count])
}

/// The SpaceLink of `space`'s place on its segment, `eth0`.
fn place_link(place: &space::Where) -> [u8; SpaceLink::SIZE] {
    let mtu = place.interface.stack.lock().mtu() as u32;
    let listed = [
        (IpAddress::Ipv4(place.v4), place.prefixes.v4().prefix_len()),
        (IpAddress::Ipv6(place.v6), place.prefixes.v6().prefix_len()),
    ];
    link_bytes(2, "eth0", 1, mtu, &listed)
}

/// The network_space interface, on the capability in `user`'s slot `slot`.
#[inline(never)]
pub fn method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    match label {
        abi::SOCKET => {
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
            let results = InfoResults {
                id: space.id(),
                up: space.is_up(),
                has_place: space.place().is_some(),
            };
            answer(label, InfoResults::WORDS, results.encode())
        }
        abi::JOIN_SEGMENT => {
            let a = JoinSegmentArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            let segment = segment_in(user, a.segment)?;
            let role = Role::Member(optional_v4(a.v4)?, optional_v6(a.v6)?);
            space::join(&space, &segment, role).map_err(space::JoinError::status)?;
            answer(label, 0, [0; 8])
        }
        abi::LEAVE_SEGMENT => {
            LeaveSegmentArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            space::leave(&space);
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
            space::unpublish(&space, protocol_of(a.protocol), port_of(a.host_port)?)?;
            answer(label, 0, [0; 8])
        }
        abi::LINKS => {
            let a = LinksArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::READ)?;
            let mut links = [[0u8; SpaceLink::SIZE]; 2];
            links[0] = lo_link(&space);
            let mut count = 1;
            if let Some(place) = space.place() {
                links[1] = place_link(&place);
                count = 2;
            }
            let room = usize::try_from(a.buffer.len).unwrap_or(usize::MAX) / SpaceLink::SIZE;
            for (at, link) in links.iter().take(count.min(room)).enumerate() {
                let buffer = UserBuffer {
                    address: a.buffer.address + (at * SpaceLink::SIZE) as u64,
                    len: SpaceLink::SIZE as u64,
                };
                write(link, buffer)?;
            }
            let results = LinksResults { count: count as u32 };
            answer(label, LinksResults::WORDS, results.encode())
        }
        abi::SET_LINK => {
            let a = SetLinkArgs::decode(args)?;
            let (_, space) = lookup(user, slot, Rights::CONTROL)?;
            match a.index {
                1 => space.set_up(a.up),
                2 if space.place().is_some() => return Err(error(Kernel::NotSupported)),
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
                1 => space.lo_address(a.add, address, prefix)?,
                2 if space.place().is_some() => return Err(error(Kernel::NotSupported)),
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
            space::join(&space, &segment, Role::NameServer).map_err(space::JoinError::status)?;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}
