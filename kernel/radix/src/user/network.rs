// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods of the network capability (Phase 12, radix-network(2),
//! ADR 0183): making network sockets, deriving a capability for fewer
//! ports or rights, as Spark does for each service, and with the control
//! right setting the interfaces up (ADR 0190), opening tunnels for the
//! programs that carry their packets (ADR 0339), opening packet captures
//! (ADR 0346), and making network spaces and the segments they join, an
//! internal one or one of another MTU among them (ADRs 0638, 0943).
//!
//! What a network capability allows is checked again where it is used:
//! by the socket methods that take its slot (`files`), not by the socket
//! it made, which is a file like any other.

use radix_abi::errors::{File, Kernel};
use radix_abi::network::{
    self as abi, ANNOUNCE_MOST, AddLinkArgs, AddLinkResults, AddressFamily, AnnounceArgs,
    BLINK_MOST, BlinkArgs, BondSettings, ConfigureArgs, ConfigureIpv6Args, InterfaceAddress,
    InterfaceAddressIpv6, Ipv6Flags, Ipv6Settings, LinkKind, MakeSegmentArgs, MakeSpaceArgs,
    OpenCaptureArgs, OpenSegmentArgs, OpenTunnelArgs, PortsArgs, PortsResults, RemoveLinkArgs,
    RestrictArgs, SegmentFlags, SegmentKind, SegmentOptions, SetBondArgs, SetMasterArgs,
    SetMtuArgs, SocketArgs, SocketType,
};
use radix_abi::startup;
use radix_cap::{Capability, Derivation, ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_klog::warn;
use radix_mm::{Flags, HEAP};
use radix_net::bond::{Hash, Mode, Settings};
use radix_net::ports::Ranges;
use radix_net::{Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr, ipv6};

use super::memory::cap_rights;
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::{Result, UserRef, cap_error, error};
use crate::Arch;
use crate::caps;
use crate::fs::{capture, inet, tunnel};
use crate::net::links::{self, LinkError, Role};
use crate::net::{self, ConfigureError, lldp, space};

/// What a network space `user` makes may use of the machine: the rights
/// of `first`, the network capability it is made through, and of every
/// other network capability in the caller's network slots, and the ports
/// of each of them with the receive right, which publishing checks (ADR
/// 0638). A person's session holds the send right and the receive right in
/// two capabilities, the second from port 1024 (signin(8)'s
/// `give_network`), and a space of theirs both connects out and publishes;
/// a service is given a capability for each port it listens on, and a
/// space it makes publishes each of them. It may do no more than the
/// caller's own capabilities let the caller do.
pub fn held_authority(user: &UserRef, first: Option<&Capability>) -> inet::Authority {
    let mut rights = Rights::NONE;
    let mut ports = Ranges::NONE;
    let slots = startup::SLOT_NETWORK..startup::SLOT_NETWORK + startup::NETWORK_SLOTS;
    let held = slots.filter_map(|slot| objects::capability(user.cspace, slot).ok());
    for cap in first.cloned().into_iter().chain(held) {
        let Some((start, count)) = cap.range().filter(|_| cap.kind() == ObjectKind::Network) else {
            continue;
        };
        rights = rights.union(cap.rights());
        if cap.rights().contains(Rights::RECEIVE) {
            ports.add(start, count);
        }
    }
    inet::Authority { rights, ports }
}

/// Calls the method `label` on `cap`, a network capability in `user`'s
/// slot `slot`, kept out of line, as [`super::methods::call`] says.
#[inline(never)]
pub fn method(
    user: &UserRef,
    slot: u32,
    cap: &Capability,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let (base, len) = cap.range().ok_or(error(Kernel::WrongKind))?;
    match label {
        abi::SOCKET => {
            let a = SocketArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::NONE).map_err(cap_error)?;
            let rights = cap.rights();
            let sends = rights.contains(Rights::SEND) || rights.contains(Rights::LOCAL);
            // A ping socket only sends, and takes the replies to what it sent.
            if !sends && (a.kind == SocketType::Ping || !rights.contains(Rights::RECEIVE)) {
                return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
            }
            let kind = match a.kind {
                SocketType::Stream => inet::Kind::Stream,
                SocketType::Datagram => inet::Kind::Datagram,
                SocketType::Ping => inet::Kind::Ping,
                // A Unix socket's type alone, as Linux has no network
                // sockets of it (ADR 0633).
                SocketType::SequencedPacket => return Err(Kernel::NotSupported.status(0)),
            };
            let v6 = a.family == AddressFamily::Ipv6;
            inet::make(user, a.to, kind, v6, a.flags, None)?;
            answer(label, 0, [0; 8])
        }
        abi::RESTRICT => {
            let a = RestrictArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::COPY).map_err(cap_error)?;
            let offset = u64::from(a.first).checked_sub(base).ok_or(error(Kernel::OutOfRange))?;
            let how = Derivation {
                rights: cap_rights(a.rights),
                badge: None,
                range: Some((offset, u64::from(a.count))),
            };
            let (from, to) = (SlotRef::new(user.cspace, slot), SlotRef::new(user.cspace, a.to));
            caps::derive(from, to, how).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        abi::PORTS => {
            PortsArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::NONE).map_err(cap_error)?;
            // A range of ports is at most the 65,536 of the network.
            let results = PortsResults { first: base as u32, count: len as u32 };
            answer(label, PortsResults::WORDS, results.encode())
        }
        abi::CONFIGURE => {
            let a = ConfigureArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let (addresses, count) = addresses_in(a.addresses.address, a.addresses.len)?;
            let router = router_in(a.router.address, a.router.len)?;
            net::configure(a.interface, &addresses[..count], router).map_err(configure_error)?;
            answer(label, 0, [0; 8])
        }
        abi::CONFIGURE_IPV6 => {
            let a = ConfigureIpv6Args::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let change = settings_in(a.settings.address, a.settings.len)?;
            let (addresses, count) = addresses_ipv6_in(a.addresses.address, a.addresses.len)?;
            let router = router_ipv6_in(a.router.address, a.router.len)?;
            net::configure_ipv6(a.interface, change, &addresses[..count], router)
                .map_err(configure_error)?;
            answer(label, 0, [0; 8])
        }
        abi::ADD_LINK => {
            let a = AddLinkArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let mut name = [0u8; 16];
            let len = usize::try_from(a.name.len).ok().filter(|&len| len < name.len());
            let len = len.ok_or(error(Kernel::InvalidArgument))?;
            copy_in(&mut name[..len], a.name.address, a.name.len)?;
            let role = match a.kind {
                LinkKind::Bridge => Role::Bridge,
                LinkKind::Tunnel => Role::Tunnel,
                LinkKind::Bond => Role::Bond,
                LinkKind::Vlan => {
                    let parent = number_of(a.parent)?;
                    let id = u16::try_from(a.vlan).map_err(|_| error(Kernel::InvalidArgument))?;
                    Role::Vlan { parent, id }
                }
            };
            let number = links::add(role, &name[..len]).map_err(link_error)?;
            // At most MAX_INTERFACES.
            let results = AddLinkResults { interface: number as u32 + 1 };
            answer(label, AddLinkResults::WORDS, results.encode())
        }
        abi::SET_MASTER => {
            let a = SetMasterArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let port = number_of(a.interface)?;
            let bridge = match a.bridge {
                0 => None,
                bridge => Some(number_of(bridge)?),
            };
            links::set_master(port, bridge).map_err(link_error)?;
            answer(label, 0, [0; 8])
        }
        abi::SET_MTU => {
            let a = SetMtuArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let mtu = (a.mtu != 0).then_some(a.mtu);
            links::set_mtu(number_of(a.interface)?, mtu).map_err(link_error)?;
            answer(label, 0, [0; 8])
        }
        abi::SET_BOND => {
            let a = SetBondArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let settings = bond_settings(a.settings.address, a.settings.len)?;
            links::set_bond(number_of(a.interface)?, settings).map_err(link_error)?;
            answer(label, 0, [0; 8])
        }
        abi::ANNOUNCE => {
            let a = AnnounceArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            announce(number_of(a.interface)?, a.data.address, a.data.len)?;
            answer(label, 0, [0; 8])
        }
        abi::BLINK => {
            let a = BlinkArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let interface = net::by_index(a.interface).ok_or(File::NoDevice.status(0))?;
            if a.seconds > BLINK_MOST {
                return Err(error(Kernel::OutOfRange));
            }
            interface.blink(a.seconds).map_err(|_| error(Kernel::NotSupported))?;
            answer(label, 0, [0; 8])
        }
        abi::REMOVE_LINK => {
            let a = RemoveLinkArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            links::remove(number_of(a.interface)?).map_err(link_error)?;
            answer(label, 0, [0; 8])
        }
        abi::OPEN_TUNNEL => {
            let a = OpenTunnelArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            tunnel::open(user, number_of(a.interface)?, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        abi::MAKE_SPACE => {
            let a = MakeSpaceArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::NONE).map_err(cap_error)?;
            // Its sockets send and receive through what this one allows.
            let rights = cap.rights();
            if !rights.contains(Rights::SEND) && !rights.contains(Rights::RECEIVE) {
                return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
            }
            let authority = held_authority(user, Some(cap));
            let space = space::make(authority, user.process.user(), None, true)?;
            let kind = ObjectKind::NetworkSpace;
            let mut object = Some(Object::NetworkSpace(space));
            objects::create(
                SlotRef::new(user.cspace, a.to),
                kind,
                kind.rights(),
                &mut object,
                None,
            )?;
            answer(label, 0, [0; 8])
        }
        abi::OPEN_SEGMENT => {
            let a = OpenSegmentArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::NONE).map_err(cap_error)?;
            let rights = cap.rights();
            if !rights.contains(Rights::SEND) && !rights.contains(Rights::RECEIVE) {
                return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
            }
            let mut name = [0u8; 16];
            let len = usize::try_from(a.name.len).ok().filter(|&len| len < name.len());
            let len = len.ok_or(error(Kernel::InvalidArgument))?;
            copy_in(&mut name[..len], a.name.address, a.name.len)?;
            let v4 = prefix_v4_in(a.v4)?;
            let v6 = prefix_v6_in(a.v6)?;
            let segment = space::open_segment(user.process.user(), &name[..len], v4, v6, None)?;
            put_segment(user, segment, a.to)?;
            answer(label, 0, [0; 8])
        }
        abi::MAKE_SEGMENT => {
            let a = MakeSegmentArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::NONE).map_err(cap_error)?;
            let mut bytes = [0u8; SegmentOptions::SIZE];
            copy_in(&mut bytes, a.options.address, a.options.len)?;
            let asked = segment_options(&bytes)?;
            let (lan, mtu) = if asked.kind == SegmentKind::Loopback {
                // A segment of the person's own: anyone who uses the
                // network, to send or to listen.
                let rights = cap.rights();
                if !rights.contains(Rights::SEND) && !rights.contains(Rights::RECEIVE) {
                    return Err(Kernel::MissingRights.status(u32::from(Rights::SEND.bits())));
                }
                let mtu = if asked.mtu == 0 { net::SEGMENT_MTU as u32 } else { asked.mtu };
                (None, mtu)
            } else {
                // A segment on the machine's network passes its firewall:
                // the control right, as for the machine's links, which a
                // capability of its own carries (Spark's `admin.network`,
                // with neither the send right nor the receive one).
                cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
                let (lan, mtu) = lan_made(&asked)?;
                (Some(lan), mtu)
            };
            let name = &asked.name[..asked.name_len];
            let made = space::Made { internal: asked.internal, mtu, lan };
            let owner = user.process.user();
            let segment = space::open_segment(owner, name, asked.v4, asked.v6, Some(made))?;
            put_segment(user, segment, a.to)?;
            answer(label, 0, [0; 8])
        }
        abi::OPEN_CAPTURE => {
            let a = OpenCaptureArgs::decode(args)?;
            cap.check(ObjectKind::Network, Rights::CONTROL).map_err(cap_error)?;
            let interface = match a.interface {
                0 => None,
                index => Some(number_of(index)?),
            };
            capture::open(user, interface, a.snap, a.buffer, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// Puts a capability with every right to `segment` in `user`'s slot `to`.
fn put_segment(user: &UserRef, segment: space::SegmentRef, to: u32) -> Result<()> {
    let kind = ObjectKind::NetworkSpace;
    let mut object = Some(Object::Segment(segment));
    objects::create(SlotRef::new(user.cspace, to), kind, kind.rights(), &mut object, None)?;
    Ok(())
}

/// What the BondSettings of `len` bytes at the caller's `address` say:
/// invalid_argument for a mode or hash there is not, no_device for a primary
/// port that is no interface.
fn bond_settings(address: u64, len: u64) -> Result<Settings> {
    let invalid = error(Kernel::InvalidArgument);
    let mut bytes = [0; BondSettings::SIZE];
    if len != bytes.len() as u64 {
        return Err(invalid);
    }
    copy_in(&mut bytes, address, len)?;
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let named = |at: usize| usize::try_from(word(at)).ok();
    let mode = named(BondSettings::OFFSET_MODE).and_then(|mode| Mode::ALL.get(mode));
    let hash = named(BondSettings::OFFSET_HASH).and_then(|hash| Hash::ALL.get(hash));
    let fast = match word(BondSettings::OFFSET_FAST) {
        0 => false,
        1 => true,
        _ => return Err(invalid),
    };
    let primary = match word(BondSettings::OFFSET_PRIMARY) {
        0 => None,
        index => Some(number_of(index)?),
    };
    Ok(Settings { mode: *mode.ok_or(invalid)?, hash: *hash.ok_or(invalid)?, fast, primary })
}

/// What a SegmentOptions asks for.
struct SegmentAsk {
    kind: SegmentKind,
    mode: u32,
    internal: bool,
    dhcp: bool,
    /// The MTU, the kind's own for 0.
    mtu: u32,
    name: [u8; 16],
    name_len: usize,
    parent: [u8; 16],
    parent_len: usize,
    v4: Option<Ipv4Cidr>,
    v6: Option<Ipv6Cidr>,
    /// A LAN segment's routers.
    gateway_v4: Option<Ipv4Address>,
    gateway_v6: Option<Ipv6Address>,
}

/// What a LAN segment `asked` for is made with (ADR 0944), and the MTU of
/// its members' links: the parent's, which is at most 1,500, for 0.
/// no_device for a parent the machine has not, not_supported for `lo`, a
/// tunnel or a bridge's port as a parent and for a macvlan segment on a
/// card whose driver takes one MAC address alone, invalid_argument for an
/// MTU above the parent's.
fn lan_made(asked: &SegmentAsk) -> Result<(space::LanMade, u32)> {
    let name = core::str::from_utf8(&asked.parent[..asked.parent_len])
        .map_err(|_| File::NoDevice.status(0))?;
    let parent = net::by_name(name).ok_or(File::NoDevice.status(0))?;
    let number = parent.number;
    let card = match links::role(number) {
        Some(Role::Tunnel) => return Err(error(Kernel::NotSupported)),
        // A bond's ports are cards that take several.
        Some(Role::Vlan { parent, .. }) if links::role(parent).is_some() => None,
        Some(Role::Vlan { parent, .. }) => Some(parent),
        Some(Role::Bridge | Role::Bond) => None,
        None => Some(number),
    };
    if parent.is_loopback() || links::master(number).is_some() {
        return Err(error(Kernel::NotSupported));
    }
    let mode = match (asked.kind, asked.mode) {
        (SegmentKind::Macvlan, 0) => links::LanMode::Bridge,
        (SegmentKind::Macvlan, 1) => links::LanMode::Private,
        (SegmentKind::Macvlan, 2) => links::LanMode::Vepa,
        (SegmentKind::Ipvlan, 0) => links::LanMode::L2,
        (SegmentKind::Ipvlan, 1) => links::LanMode::L3,
        _ => return Err(error(Kernel::InvalidArgument)),
    };
    // A bridge takes every frame its ports' cards do; a card, or the one
    // beneath a VLAN, takes its macvlan ports' as its driver can.
    let card = card.and_then(net::by_number);
    if mode.is_macvlan() && card.is_some_and(|card| !card.takes_addresses()) {
        warn!(
            "Net: a macvlan segment on {name}: this card's driver cannot take more than one \
             address; use ipvlan"
        );
        return Err(error(Kernel::NotSupported));
    }
    // A port's frames are queued in buffers of an Ethernet's size.
    let largest = parent.stack.lock().mtu().min(net::SEGMENT_MTU) as u32;
    let mtu = match asked.mtu {
        0 => largest,
        mtu if (net::SEGMENT_MTU_MIN as u32..=largest).contains(&mtu) => mtu,
        _ => return Err(error(Kernel::InvalidArgument)),
    };
    let lan = space::LanMade {
        parent: number,
        mode,
        dhcp: asked.dhcp,
        v6: asked.v6.is_some(),
        gateway_v4: asked.gateway_v4,
        gateway_v6: asked.gateway_v6,
    };
    Ok((lan, mtu))
}

/// What `bytes`, a SegmentOptions, asks for: invalid_argument for a kind,
/// mode or flag it does not know, the dhcp flag on a segment that is not
/// macvlan, a mode, parent or gateway on a loopback segment, a name
/// longer than its field, or reserved bytes that are not zero; and on a
/// macvlan or ipvlan segment for the internal flag, no parent, an IPv4
/// prefix with the dhcp flag or none without it, or a router that is not
/// a host of its prefix.
fn segment_options(bytes: &[u8; SegmentOptions::SIZE]) -> Result<SegmentAsk> {
    let invalid = error(Kernel::InvalidArgument);
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let zeros = |from: usize, to: usize| bytes[from..to].iter().all(|&b| b == 0);
    let kind = SegmentKind::from_raw(word(SegmentOptions::OFFSET_KIND)).ok_or(invalid)?;
    let mode = word(SegmentOptions::OFFSET_MODE);
    let flags = SegmentFlags::from_bits(word(SegmentOptions::OFFSET_FLAGS)).ok_or(invalid)?;
    let modes = match kind {
        SegmentKind::Loopback => 1,
        SegmentKind::Macvlan => 3,
        SegmentKind::Ipvlan => 2,
    };
    if mode >= modes
        || (flags.contains(SegmentFlags::DHCP) && kind != SegmentKind::Macvlan)
        || !zeros(SegmentOptions::OFFSET_RESERVED, SegmentOptions::SIZE)
    {
        return Err(invalid);
    }
    let name_len = usize::from(bytes[SegmentOptions::OFFSET_NAME_LEN]);
    let parent_len = usize::from(bytes[SegmentOptions::OFFSET_PARENT_LEN]);
    if name_len > 15 || parent_len > 15 {
        return Err(invalid);
    }
    // A loopback segment is the machine's own: no parent, and its gateway
    // is the first host of its prefix.
    if kind == SegmentKind::Loopback
        && (parent_len != 0
            || !zeros(SegmentOptions::OFFSET_PARENT, SegmentOptions::OFFSET_V4)
            || !zeros(SegmentOptions::OFFSET_V4_GATEWAY, SegmentOptions::OFFSET_NAME_LEN))
    {
        return Err(invalid);
    }
    let mut name = [0u8; 16];
    name.copy_from_slice(&bytes[SegmentOptions::OFFSET_NAME..SegmentOptions::OFFSET_PARENT]);
    let at4 = SegmentOptions::OFFSET_V4;
    let v4 = match bytes[SegmentOptions::OFFSET_V4_PREFIX] {
        0 => None,
        len => {
            let ip = Ipv4Address::new(bytes[at4], bytes[at4 + 1], bytes[at4 + 2], bytes[at4 + 3]);
            Some(Ipv4Cidr::new(ip, len.min(32)))
        }
    };
    let v6 = match bytes[SegmentOptions::OFFSET_V6_PREFIX] {
        0 => None,
        len => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(
                &bytes[SegmentOptions::OFFSET_V6..SegmentOptions::OFFSET_V4_GATEWAY],
            );
            Some(Ipv6Cidr::new(Ipv6Address::from(octets), len.min(128)))
        }
    };
    // A prefix longer than its address has is no prefix: one a segment may
    // not have, which `open_segment` refuses.
    if v4.is_some_and(|cidr| bytes[SegmentOptions::OFFSET_V4_PREFIX] != cidr.prefix_len())
        || v6.is_some_and(|cidr| bytes[SegmentOptions::OFFSET_V6_PREFIX] != cidr.prefix_len())
    {
        return Err(invalid);
    }
    let mtu = word(SegmentOptions::OFFSET_MTU);
    let internal = flags.contains(SegmentFlags::INTERNAL);
    let dhcp = flags.contains(SegmentFlags::DHCP);
    let mut parent = [0u8; 16];
    parent.copy_from_slice(&bytes[SegmentOptions::OFFSET_PARENT..SegmentOptions::OFFSET_V4]);
    let at = SegmentOptions::OFFSET_V4_GATEWAY;
    let gateway_v4 = Ipv4Address::new(bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]);
    let gateway_v4 = Some(gateway_v4).filter(|gateway| !gateway.is_unspecified());
    let mut octets = [0u8; 16];
    octets.copy_from_slice(
        &bytes[SegmentOptions::OFFSET_V6_GATEWAY..SegmentOptions::OFFSET_NAME_LEN],
    );
    let gateway_v6 = Some(Ipv6Address::from(octets)).filter(|gateway| !gateway.is_unspecified());
    if kind != SegmentKind::Loopback {
        // A LAN segment is on a network that has its own way out; its IPv4
        // prefix is the network's, or a DHCP lease's, and its routers are
        // hosts of its prefixes.
        let host4 =
            |gateway: Ipv4Address| v4.is_some_and(|cidr| radix_net::subnet::host_v4(cidr, gateway));
        let host6 =
            |gateway: Ipv6Address| v6.is_some_and(|cidr| radix_net::subnet::host_v6(cidr, gateway));
        if internal
            || parent_len == 0
            || dhcp == v4.is_some()
            || gateway_v4.is_some_and(|gateway| !host4(gateway))
            || gateway_v6.is_some_and(|gateway| !host6(gateway))
        {
            return Err(invalid);
        }
    }
    Ok(SegmentAsk {
        kind,
        mode,
        internal,
        dhcp,
        mtu,
        name,
        name_len,
        parent,
        parent_len,
        v4,
        v6,
        gateway_v4,
        gateway_v6,
    })
}

/// The IPv4 prefix `buffer` holds, an address and the length of its prefix:
/// none for an empty one, invalid_argument for any other length than 5.
fn prefix_v4_in(buffer: radix_abi::UserBuffer) -> Result<Option<Ipv4Cidr>> {
    match buffer.len {
        0 => Ok(None),
        5 => {
            let mut bytes = [0u8; 5];
            copy_in(&mut bytes, buffer.address, buffer.len)?;
            let ip = Ipv4Address::new(bytes[0], bytes[1], bytes[2], bytes[3]);
            Ok(Some(Ipv4Cidr::new(ip, bytes[4])))
        }
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// The IPv6 prefix `buffer` holds, an address and the length of its prefix:
/// none for an empty one, invalid_argument for any other length than 17.
fn prefix_v6_in(buffer: radix_abi::UserBuffer) -> Result<Option<Ipv6Cidr>> {
    match buffer.len {
        0 => Ok(None),
        17 => {
            let mut bytes = [0u8; 17];
            copy_in(&mut bytes, buffer.address, buffer.len)?;
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&bytes[..16]);
            Ok(Some(Ipv6Cidr::new(Ipv6Address::from(octets), bytes[16])))
        }
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// The kernel's number for the interface Linux numbers `index`
/// (`ifindex`), if there is one.
fn number_of(index: u32) -> Result<usize> {
    net::by_index(index).map(|interface| interface.number).ok_or(File::NoDevice.status(0))
}

/// Has card `number` say the caller's `len` bytes at `address`.
fn announce(number: usize, address: u64, len: u64) -> Result<()> {
    if len > ANNOUNCE_MOST {
        return Err(error(Kernel::InvalidArgument));
    }
    let mut data = radix_mm::bytes::zeroed(len as usize, HEAP.with(Flags::MAY_SLEEP))
        .map_err(|_| error(Kernel::NoMemory))?;
    if len > 0 {
        copy_in(&mut data, address, len)?;
    }
    lldp::announce(number, &data).map_err(link_error)
}

/// What `add_link`, `set_master` and `remove_link` fail with.
fn link_error(err: LinkError) -> radix_abi::Status {
    match err {
        LinkError::Name | LinkError::Vlan => error(Kernel::InvalidArgument),
        LinkError::Mtu => error(Kernel::OutOfRange),
        LinkError::Taken => error(Kernel::Occupied),
        LinkError::NoDevice => File::NoDevice.status(0),
        LinkError::NotSupported => error(Kernel::NotSupported),
        LinkError::NoRoom => error(Kernel::NoRoom),
        LinkError::NoMemory => error(Kernel::NoMemory),
    }
}

/// What `configure` and `configure_ipv6` fail with when `net` would not.
fn configure_error(err: ConfigureError) -> radix_abi::Status {
    match err {
        ConfigureError::NoInterface => File::NoDevice.status(0),
        ConfigureError::Loopback => error(Kernel::NotSupported),
        ConfigureError::Off => Kernel::NotSupported.status(1),
    }
}

/// Copies the caller's `len` bytes at `address` into `bytes`, which must
/// be as long.
fn copy_in(bytes: &mut [u8], address: u64, len: u64) -> Result<()> {
    if len != bytes.len() as u64 {
        return Err(error(Kernel::InvalidArgument));
    }
    if !radix_ipc::range::user_bytes(address, len) || !Arch::copy_from_user(bytes, address) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(())
}

/// What `configure_ipv6` changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ipv6Change {
    /// How the interface makes its addresses: `None` for IPv6 off.
    Settings(Option<ipv6::Settings>),
    /// Only the addresses it was given and its router.
    GivenOnly,
}

/// `configure_ipv6`'s settings, an Ipv6Settings structure.
fn settings_in(address: u64, len: u64) -> Result<Ipv6Change> {
    let mut bytes = [0u8; Ipv6Settings::SIZE];
    copy_in(&mut bytes, address, len)?;
    let flags = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let flags = Ipv6Flags::from_bits(flags).ok_or(error(Kernel::InvalidArgument))?;
    if bytes[4..8] != [0; 4] {
        return Err(error(Kernel::InvalidArgument));
    }
    if flags.contains(Ipv6Flags::GIVEN_ONLY) {
        return Ok(Ipv6Change::GivenOnly);
    }
    if !flags.contains(Ipv6Flags::ENABLED) {
        return Ok(Ipv6Change::Settings(None));
    }
    let mut secret = [0u8; 16];
    secret.copy_from_slice(&bytes[8..24]);
    Ok(Ipv6Change::Settings(Some(ipv6::Settings {
        secret,
        autoconf: flags.contains(Ipv6Flags::AUTOCONF),
        temporary: flags.contains(Ipv6Flags::TEMPORARY),
    })))
}

/// The most IPv6 addresses `configure_ipv6` takes.
const ADDRESSES_IPV6_MAX: usize = abi::ADDRESSES_IPV6_MAX as usize;

/// `configure_ipv6`'s addresses: InterfaceAddressIpv6 structures, each a
/// unicast address that is not link-local and a prefix of 1 to 128, with
/// its reserved bytes zero.
fn addresses_ipv6_in(address: u64, len: u64) -> Result<([Ipv6Cidr; ADDRESSES_IPV6_MAX], usize)> {
    let size = InterfaceAddressIpv6::SIZE as u64;
    if !len.is_multiple_of(size) || len / size > abi::ADDRESSES_IPV6_MAX {
        return Err(error(Kernel::InvalidArgument));
    }
    let count = (len / size) as usize;
    let mut bytes = [0u8; InterfaceAddressIpv6::SIZE * ADDRESSES_IPV6_MAX];
    let bytes = &mut bytes[..InterfaceAddressIpv6::SIZE * count];
    copy_in(bytes, address, len)?;
    let mut addresses = [Ipv6Cidr::new(Ipv6Address::UNSPECIFIED, 0); ADDRESSES_IPV6_MAX];
    for (at, entry) in bytes.as_chunks::<{ InterfaceAddressIpv6::SIZE }>().0.iter().enumerate() {
        let ip = unicast_ipv6(&entry[..16])?;
        let prefix = entry[16];
        if !(1..=128).contains(&prefix)
            || ipv6::link_local(&ip)
            || entry[17..].iter().any(|&byte| byte != 0)
        {
            return Err(error(Kernel::InvalidArgument));
        }
        addresses[at] = Ipv6Cidr::new(ip, prefix);
    }
    Ok((addresses, count))
}

/// `configure_ipv6`'s router: none for 0 bytes, else a unicast address's
/// 16, link-local as routers' are or not.
fn router_ipv6_in(address: u64, len: u64) -> Result<Option<Ipv6Address>> {
    if len == 0 {
        return Ok(None);
    }
    let mut bytes = [0u8; 16];
    copy_in(&mut bytes, address, len)?;
    unicast_ipv6(&bytes).map(Some)
}

/// `bytes`, an IPv6 address in network byte order, if it is one a host
/// may have: not ::, a multicast or the loopback address, or an
/// IPv4-mapped one.
fn unicast_ipv6(bytes: &[u8]) -> Result<Ipv6Address> {
    let mut octets = [0u8; 16];
    octets.copy_from_slice(bytes);
    let ip = Ipv6Address::from(octets);
    if ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() || ip.to_ipv4_mapped().is_some()
    {
        return Err(error(Kernel::InvalidArgument));
    }
    Ok(ip)
}

/// The most addresses `configure` takes.
const ADDRESSES_MAX: usize = abi::ADDRESSES_MAX as usize;

/// The `len` bytes at the caller's `address`, read as `configure`'s
/// addresses: InterfaceAddress structures, each a unicast address and a
/// prefix of at most 32, with its reserved bytes zero.
fn addresses_in(address: u64, len: u64) -> Result<([Ipv4Cidr; ADDRESSES_MAX], usize)> {
    let size = InterfaceAddress::SIZE as u64;
    if !len.is_multiple_of(size) || len / size > abi::ADDRESSES_MAX {
        return Err(error(Kernel::InvalidArgument));
    }
    let count = (len / size) as usize;
    let mut bytes = [0u8; InterfaceAddress::SIZE * ADDRESSES_MAX];
    let bytes = &mut bytes[..InterfaceAddress::SIZE * count];
    if !radix_ipc::range::user_bytes(address, len) || !Arch::copy_from_user(bytes, address) {
        return Err(error(Kernel::BadAddress));
    }
    let mut addresses = [Ipv4Cidr::new(Ipv4Address::UNSPECIFIED, 0); ADDRESSES_MAX];
    for (at, entry) in bytes.as_chunks::<{ InterfaceAddress::SIZE }>().0.iter().enumerate() {
        let ip = unicast(&entry[..4])?;
        let prefix = entry[4];
        if prefix > 32 || entry[5..].iter().any(|&byte| byte != 0) {
            return Err(error(Kernel::InvalidArgument));
        }
        addresses[at] = Ipv4Cidr::new(ip, prefix);
    }
    Ok((addresses, count))
}

/// The `len` bytes at the caller's `address`, read as `configure`'s
/// router: none for 0 bytes, else a unicast address's 4.
fn router_in(address: u64, len: u64) -> Result<Option<Ipv4Address>> {
    match len {
        0 => Ok(None),
        4 => {
            let mut bytes = [0u8; 4];
            if !radix_ipc::range::user_bytes(address, len)
                || !Arch::copy_from_user(&mut bytes, address)
            {
                return Err(error(Kernel::BadAddress));
            }
            unicast(&bytes).map(Some)
        }
        _ => Err(error(Kernel::InvalidArgument)),
    }
}

/// `bytes`, an IPv4 address in network byte order, if it is one a host
/// may have: not 0.0.0.0, a broadcast, multicast or loopback address.
fn unicast(bytes: &[u8]) -> Result<Ipv4Address> {
    let ip = Ipv4Address::new(bytes[0], bytes[1], bytes[2], bytes[3]);
    if ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() || ip.is_loopback() {
        return Err(error(Kernel::InvalidArgument));
    }
    Ok(ip)
}
