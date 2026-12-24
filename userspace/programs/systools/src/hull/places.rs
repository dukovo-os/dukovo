// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The records a network space's places are made and read with
//! (radix-network(2)'s `make_segment` and radix-network-space(2)'s
//! `join_place`, `set_routes` and `places`, ADRs 0943 and 0944), as bytes
//! laid out by the ABI's own offsets, with no call of the kernel: the
//! unit tests read and write them, and [`super::assemble::kernel`] hands
//! them over.
//!
//! A space has at most [`PLACES_MAX`] places, each on one segment, named
//! `eth0` and on as the caller chooses. `places` writes a record for each
//! place and then the static routes of them all in one buffer, which
//! [`parse`] splits again. Where a record misreads, look at `places` in
//! `kdb` first: the kernel's records are fixed-size and the offsets here
//! are the ABI's constants.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use radix_abi::network::{IpvlanMode, MacvlanMode, SegmentFlags, SegmentKind, SegmentOptions};
use radix_abi::network_space::{PlaceFlags, PlaceRequest, SpacePlace, SpaceRoute};

/// The most places a space has, and so the most `ethN` names.
pub const PLACES_MAX: usize = radix_abi::network_space::PLACES_MAX as usize;
/// The most static routes a place has.
pub const ROUTES_MAX: usize = radix_abi::network_space::ROUTES_MAX as usize;
/// The bytes `places` is given room for: every place and every route.
pub const BUFFER_BYTES: usize =
    PLACES_MAX * SpacePlace::SIZE + PLACES_MAX * ROUTES_MAX * SpaceRoute::SIZE;

/// What a LAN segment is on the interface it is made on, with its mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lan {
    /// A MAC address for each member.
    Macvlan(MacvlanMode),
    /// The interface's MAC address for all of them.
    Ipvlan(IpvlanMode),
}

/// What `make_segment` is asked for: a segment of a network, or of the
/// machine's LAN.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentSpec {
    /// The segment's name.
    pub name: String,
    /// `None` for a segment inside the machine.
    pub lan: Option<Lan>,
    /// Whether it has no way out.
    pub internal: bool,
    /// Whether its members take their IPv4 addresses from the LAN's DHCP
    /// server.
    pub dhcp: bool,
    /// The MTU of its links, 0 for the kind's own.
    pub mtu: u32,
    /// The interface a LAN segment is on, empty for none.
    pub parent: String,
    /// The IPv4 prefix: an address of it and its length.
    pub v4: Option<(Ipv4Addr, u8)>,
    /// The IPv6 prefix.
    pub v6: Option<(Ipv6Addr, u8)>,
    /// The LAN's IPv4 router.
    pub v4_gateway: Option<Ipv4Addr>,
    /// The LAN's IPv6 router.
    pub v6_gateway: Option<Ipv6Addr>,
}

impl SegmentSpec {
    /// The `SegmentOptions` record.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; SegmentOptions::SIZE];
        let (kind, mode) = match self.lan {
            None => (SegmentKind::Loopback as u32, 0),
            Some(Lan::Macvlan(mode)) => (SegmentKind::Macvlan as u32, mode as u32),
            Some(Lan::Ipvlan(mode)) => (SegmentKind::Ipvlan as u32, mode as u32),
        };
        let mut flags = SegmentFlags::NONE.0;
        if self.internal {
            flags |= SegmentFlags::INTERNAL.0;
        }
        if self.dhcp {
            flags |= SegmentFlags::DHCP.0;
        }
        put(&mut bytes, SegmentOptions::OFFSET_KIND, &kind.to_ne_bytes());
        put(&mut bytes, SegmentOptions::OFFSET_MODE, &mode.to_ne_bytes());
        put(&mut bytes, SegmentOptions::OFFSET_FLAGS, &flags.to_ne_bytes());
        put(&mut bytes, SegmentOptions::OFFSET_MTU, &self.mtu.to_ne_bytes());
        put_name(&mut bytes, SegmentOptions::OFFSET_NAME, &self.name);
        put_name(&mut bytes, SegmentOptions::OFFSET_PARENT, &self.parent);
        if let Some((address, length)) = self.v4 {
            put(&mut bytes, SegmentOptions::OFFSET_V4, &address.octets());
            bytes[SegmentOptions::OFFSET_V4_PREFIX] = length;
        }
        if let Some((address, length)) = self.v6 {
            put(&mut bytes, SegmentOptions::OFFSET_V6, &address.octets());
            bytes[SegmentOptions::OFFSET_V6_PREFIX] = length;
        }
        if let Some(gateway) = self.v4_gateway {
            put(&mut bytes, SegmentOptions::OFFSET_V4_GATEWAY, &gateway.octets());
        }
        if let Some(gateway) = self.v6_gateway {
            put(&mut bytes, SegmentOptions::OFFSET_V6_GATEWAY, &gateway.octets());
        }
        // A name is at most 15 bytes (`check_segment`), a parent at most 15.
        bytes[SegmentOptions::OFFSET_NAME_LEN] = length_of(&self.name);
        bytes[SegmentOptions::OFFSET_PARENT_LEN] = length_of(&self.parent);
        bytes
    }
}

/// What `join_place` is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceSpec {
    /// The link's name.
    pub name: String,
    /// The metric of its default route.
    pub metric: u32,
    /// Whether it has no default route.
    pub no_default_route: bool,
    /// The IPv4 address, or the next free host (none until a lease on a
    /// DHCP segment).
    pub v4: Option<Ipv4Addr>,
    /// The IPv6 address, or the next free host.
    pub v6: Option<Ipv6Addr>,
    /// The MAC address of a macvlan link, or one the kernel makes.
    pub mac: Option<[u8; 6]>,
}

impl PlaceSpec {
    /// The `PlaceRequest` record.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; PlaceRequest::SIZE];
        let flags = if self.no_default_route { PlaceFlags::NO_DEFAULT_ROUTE.0 } else { 0 };
        put(&mut bytes, PlaceRequest::OFFSET_METRIC, &self.metric.to_ne_bytes());
        put(&mut bytes, PlaceRequest::OFFSET_FLAGS, &flags.to_ne_bytes());
        put_name(&mut bytes, PlaceRequest::OFFSET_NAME, &self.name);
        bytes[PlaceRequest::OFFSET_NAME_LEN] = length_of(&self.name);
        if let Some(address) = self.v4 {
            put(&mut bytes, PlaceRequest::OFFSET_V4, &address.octets());
            bytes[PlaceRequest::OFFSET_HAS_V4] = 1;
        }
        if let Some(address) = self.v6 {
            put(&mut bytes, PlaceRequest::OFFSET_V6, &address.octets());
            bytes[PlaceRequest::OFFSET_HAS_V6] = 1;
        }
        if let Some(mac) = self.mac {
            put(&mut bytes, PlaceRequest::OFFSET_MAC, &mac);
            bytes[PlaceRequest::OFFSET_HAS_MAC] = 1;
        }
        bytes
    }
}

/// A static route through a place: the prefix it reaches, its next hop
/// and its metric.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    /// An address of the prefix it reaches.
    pub to: IpAddr,
    /// The length of that prefix.
    pub prefix: u8,
    /// The next hop.
    pub via: IpAddr,
    /// Its metric.
    pub metric: u32,
}

/// The `SpaceRoute` records of `routes`, for `set_routes`.
#[must_use]
pub fn encode_routes(routes: &[Route]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(routes.len() * SpaceRoute::SIZE);
    for route in routes {
        let mut record = [0u8; SpaceRoute::SIZE];
        let version = if route.to.is_ipv4() { 4 } else { 6 };
        put(&mut record, SpaceRoute::OFFSET_TO, &widened(route.to));
        put(&mut record, SpaceRoute::OFFSET_VIA, &widened(route.via));
        put(&mut record, SpaceRoute::OFFSET_METRIC, &route.metric.to_ne_bytes());
        record[SpaceRoute::OFFSET_PREFIX] = route.prefix;
        record[SpaceRoute::OFFSET_VERSION] = version;
        bytes.extend_from_slice(&record);
    }
    bytes
}

/// What a link has counted, as Linux's `/proc/net/dev` does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Counters {
    pub rx_bytes: u64,
    pub rx_packets: u64,
    pub rx_errors: u64,
    pub rx_dropped: u64,
    pub tx_bytes: u64,
    pub tx_packets: u64,
    pub tx_errors: u64,
    pub tx_dropped: u64,
}

/// A place of a space, as `places` writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// The link's number, which `leave_place` and `set_routes` name it by.
    pub index: u32,
    /// Its name: `eth0`.
    pub name: String,
    /// The segment's name.
    pub segment: String,
    /// Whether the segment is a macvlan one, on which each place has a MAC
    /// address of its own.
    pub macvlan: bool,
    /// Whether the segment is on the LAN, macvlan or ipvlan, where the
    /// place is reached at its own address; else it is inside the machine.
    pub lan: bool,
    /// Whether the segment is internal: a published port has no way in
    /// through it.
    pub internal: bool,
    /// The metric of its default route.
    pub metric: u32,
    /// Whether it has no default route.
    pub no_default_route: bool,
    /// Its MTU.
    pub mtu: u32,
    /// Its IPv4 address, none until a lease on a DHCP segment.
    pub v4: Option<Ipv4Addr>,
    /// The length of the IPv4 prefix.
    pub v4_prefix: u8,
    /// The IPv4 gateway.
    pub v4_gateway: Option<Ipv4Addr>,
    /// Its IPv6 address.
    pub v6: Option<Ipv6Addr>,
    /// The length of the IPv6 prefix.
    pub v6_prefix: u8,
    /// The IPv6 gateway.
    pub v6_gateway: Option<Ipv6Addr>,
    /// Its MAC address, zeros on a segment inside the machine.
    pub mac: [u8; 6],
    /// Its static routes.
    pub routes: Vec<Route>,
    /// What it has counted.
    pub counters: Counters,
}

impl Link {
    /// Whether the space's published ports come in through the place: it is
    /// on a network inside the machine that is not internal.
    #[must_use]
    pub fn takes_ports(&self) -> bool {
        !self.lan && !self.internal
    }
}

/// The places and routes of a `places` buffer holding `count` places.
///
/// # Errors
///
/// A buffer too short for what `count` and the places' route counts say.
pub fn parse(bytes: &[u8], count: usize) -> Result<Vec<Link>, String> {
    let short = || "the kernel's list of places is shorter than it says".to_string();
    let mut links = Vec::new();
    let mut next_route = count * SpacePlace::SIZE;
    for number in 0..count {
        let start = number * SpacePlace::SIZE;
        let record = bytes.get(start..start + SpacePlace::SIZE).ok_or_else(short)?;
        let mut link = link_of(record);
        let wanted = u32_at(record, SpacePlace::OFFSET_ROUTES);
        for _ in 0..wanted {
            let route = bytes.get(next_route..next_route + SpaceRoute::SIZE).ok_or_else(short)?;
            link.routes.push(route_of(route));
            next_route += SpaceRoute::SIZE;
        }
        links.push(link);
    }
    if links.len() == count { Ok(links) } else { Err(short()) }
}

fn link_of(record: &[u8]) -> Link {
    let flags = u32_at(record, SpacePlace::OFFSET_FLAGS);
    let kind = u32_at(record, SpacePlace::OFFSET_KIND);
    let counter = |at| u64::from_ne_bytes(array_at(record, at));
    let v4 = Ipv4Addr::from(array_at::<4>(record, SpacePlace::OFFSET_V4));
    let v6 = Ipv6Addr::from(array_at::<16>(record, SpacePlace::OFFSET_V6));
    let v4_gateway = Ipv4Addr::from(array_at::<4>(record, SpacePlace::OFFSET_V4_GATEWAY));
    let v6_gateway = Ipv6Addr::from(array_at::<16>(record, SpacePlace::OFFSET_V6_GATEWAY));
    Link {
        index: u32_at(record, SpacePlace::OFFSET_INDEX),
        name: text_at(record, SpacePlace::OFFSET_NAME),
        segment: text_at(record, SpacePlace::OFFSET_SEGMENT),
        macvlan: kind == SegmentKind::Macvlan as u32,
        lan: kind != SegmentKind::Loopback as u32,
        internal: flags & PlaceFlags::INTERNAL.0 != 0,
        metric: u32_at(record, SpacePlace::OFFSET_METRIC),
        no_default_route: flags & PlaceFlags::NO_DEFAULT_ROUTE.0 != 0,
        mtu: u32_at(record, SpacePlace::OFFSET_MTU),
        v4: Some(v4).filter(|address| !address.is_unspecified()),
        v4_prefix: record[SpacePlace::OFFSET_V4_PREFIX],
        v4_gateway: Some(v4_gateway).filter(|address| !address.is_unspecified()),
        v6: Some(v6).filter(|address| !address.is_unspecified()),
        v6_prefix: record[SpacePlace::OFFSET_V6_PREFIX],
        v6_gateway: Some(v6_gateway).filter(|address| !address.is_unspecified()),
        mac: array_at(record, SpacePlace::OFFSET_MAC),
        routes: Vec::new(),
        counters: Counters {
            rx_bytes: counter(SpacePlace::OFFSET_RX_BYTES),
            rx_packets: counter(SpacePlace::OFFSET_RX_PACKETS),
            rx_errors: counter(SpacePlace::OFFSET_RX_ERRORS),
            rx_dropped: counter(SpacePlace::OFFSET_RX_DROPPED),
            tx_bytes: counter(SpacePlace::OFFSET_TX_BYTES),
            tx_packets: counter(SpacePlace::OFFSET_TX_PACKETS),
            tx_errors: counter(SpacePlace::OFFSET_TX_ERRORS),
            tx_dropped: counter(SpacePlace::OFFSET_TX_DROPPED),
        },
    }
}

fn route_of(record: &[u8]) -> Route {
    let version = record[SpaceRoute::OFFSET_VERSION];
    let address = |at| {
        let bytes: [u8; 16] = array_at(record, at);
        if version == 4 {
            IpAddr::V4(Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]))
        } else {
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
    };
    Route {
        to: address(SpaceRoute::OFFSET_TO),
        prefix: record[SpaceRoute::OFFSET_PREFIX],
        via: address(SpaceRoute::OFFSET_VIA),
        metric: u32_at(record, SpaceRoute::OFFSET_METRIC),
    }
}

/// The lowest number N for which no link of `links` is called `ethN`, for
/// a container that joins one more network without naming its interface,
/// as Podman names them; none once the space has all its places.
#[must_use]
pub fn free_number(links: &[Link]) -> Option<u32> {
    if links.len() >= PLACES_MAX {
        return None;
    }
    (0..).find(|number| !links.iter().any(|link| link.name == format!("eth{number}")))
}

/// The address as the 16 bytes a record keeps: an IPv4 one in the first
/// four.
fn widened(address: IpAddr) -> [u8; 16] {
    match address {
        IpAddr::V4(address) => {
            let mut bytes = [0u8; 16];
            bytes[..4].copy_from_slice(&address.octets());
            bytes
        }
        IpAddr::V6(address) => address.octets(),
    }
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

/// `name` at `at`, zero-padded to the 16 bytes a record's names have.
fn put_name(bytes: &mut [u8], at: usize, name: &str) {
    let name = name.as_bytes();
    let shown = &name[..name.len().min(16)];
    put(bytes, at, shown);
}

fn length_of(name: &str) -> u8 {
    u8::try_from(name.len().min(16)).unwrap_or(16)
}

fn array_at<const N: usize>(record: &[u8], at: usize) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&record[at..at + N]);
    out
}

fn u32_at(record: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(array_at(record, at))
}

/// The text of the 16 bytes at `at`, up to the first zero.
fn text_at(record: &[u8], at: usize) -> String {
    let bytes = &record[at..at + 16];
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(16);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(index: u32, name: &str, segment: &str, v4: [u8; 4], routes: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; SpacePlace::SIZE];
        put(&mut bytes, SpacePlace::OFFSET_RX_BYTES, &1_000_000u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_RX_PACKETS, &700u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_RX_ERRORS, &1u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_RX_DROPPED, &2u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_TX_BYTES, &2_000_000u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_TX_PACKETS, &900u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_TX_ERRORS, &3u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_TX_DROPPED, &4u64.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_INDEX, &index.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_KIND, &(SegmentKind::Macvlan as u32).to_ne_bytes());
        let internal = if index == 2 { PlaceFlags::INTERNAL.0 } else { 0 };
        let flags = PlaceFlags::NO_DEFAULT_ROUTE.0 | internal;
        put(&mut bytes, SpacePlace::OFFSET_FLAGS, &flags.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_METRIC, &101u32.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_MTU, &1400u32.to_ne_bytes());
        put(&mut bytes, SpacePlace::OFFSET_ROUTES, &routes.to_ne_bytes());
        put_name(&mut bytes, SpacePlace::OFFSET_NAME, name);
        put_name(&mut bytes, SpacePlace::OFFSET_SEGMENT, segment);
        put(&mut bytes, SpacePlace::OFFSET_V4, &v4);
        put(&mut bytes, SpacePlace::OFFSET_V4_GATEWAY, &[192, 168, 77, 1]);
        put(&mut bytes, SpacePlace::OFFSET_MAC, &[2, 0x42, 0xc0, 0xa8, 0x4d, 0x34]);
        bytes[SpacePlace::OFFSET_V4_PREFIX] = 24;
        bytes
    }

    #[test]
    fn a_places_buffer_gives_each_place_with_its_routes_and_counters() {
        let mut buffer = record(2, "eth0", "podman1", [192, 168, 77, 50], 2);
        buffer.extend(record(3, "eth1", "lan", [0, 0, 0, 0], 0));
        let routes = [
            Route {
                to: "10.5.0.0".parse().unwrap(),
                prefix: 16,
                via: "192.168.77.9".parse().unwrap(),
                metric: 7,
            },
            Route {
                to: "fd00:5::".parse().unwrap(),
                prefix: 64,
                via: "fd00:77::9".parse().unwrap(),
                metric: 0,
            },
        ];
        buffer.extend(encode_routes(&routes));
        let links = parse(&buffer, 2).unwrap();
        assert_eq!(links.len(), 2);
        let first = &links[0];
        assert_eq!(
            (first.index, first.name.as_str(), first.segment.as_str()),
            (2, "eth0", "podman1")
        );
        assert_eq!(first.v4, Some(Ipv4Addr::new(192, 168, 77, 50)));
        assert_eq!(first.v4_gateway, Some(Ipv4Addr::new(192, 168, 77, 1)));
        assert_eq!((first.v4_prefix, first.metric, first.mtu), (24, 101, 1400));
        assert!(first.no_default_route && first.macvlan);
        assert!(first.internal && !links[1].internal);
        assert_eq!(first.mac, [2, 0x42, 0xc0, 0xa8, 0x4d, 0x34]);
        assert_eq!(first.routes, routes);
        assert_eq!(first.counters.rx_bytes, 1_000_000);
        assert_eq!(first.counters.tx_dropped, 4);
        assert_eq!(links[1].v4, None);
        assert!(links[1].routes.is_empty());
    }

    #[test]
    fn a_buffer_that_is_shorter_than_its_count_says_is_refused() {
        let buffer = record(2, "eth0", "lan", [10, 0, 0, 2], 1);
        assert!(parse(&buffer, 1).is_err());
        assert!(parse(&buffer, 2).is_err());
        assert_eq!(parse(&[], 0).unwrap(), Vec::new());
    }

    #[test]
    fn a_segment_is_asked_for_in_the_abis_layout() {
        let spec = SegmentSpec {
            name: "podman1".into(),
            lan: Some(Lan::Macvlan(MacvlanMode::Vepa)),
            internal: false,
            dhcp: true,
            mtu: 1400,
            parent: "net0".into(),
            v4: Some((Ipv4Addr::new(192, 168, 77, 0), 24)),
            v6: None,
            v4_gateway: Some(Ipv4Addr::new(192, 168, 77, 1)),
            v6_gateway: None,
        };
        let bytes = spec.encode();
        assert_eq!(bytes.len(), 96);
        assert_eq!(u32_at(&bytes, SegmentOptions::OFFSET_KIND), 1);
        assert_eq!(u32_at(&bytes, SegmentOptions::OFFSET_MODE), 2);
        assert_eq!(u32_at(&bytes, SegmentOptions::OFFSET_FLAGS), 2);
        assert_eq!(u32_at(&bytes, SegmentOptions::OFFSET_MTU), 1400);
        assert_eq!(&bytes[SegmentOptions::OFFSET_NAME..][..7], b"podman1");
        assert_eq!(bytes[SegmentOptions::OFFSET_NAME_LEN], 7);
        assert_eq!(&bytes[SegmentOptions::OFFSET_PARENT..][..4], b"net0");
        assert_eq!(bytes[SegmentOptions::OFFSET_PARENT_LEN], 4);
        assert_eq!(bytes[SegmentOptions::OFFSET_V4_PREFIX], 24);
        assert_eq!(bytes[SegmentOptions::OFFSET_V6_PREFIX], 0);
        assert_eq!(&bytes[SegmentOptions::OFFSET_V4_GATEWAY..][..4], [192, 168, 77, 1]);
        assert_eq!(&bytes[SegmentOptions::OFFSET_RESERVED..], [0; 4]);
    }

    #[test]
    fn a_place_asks_for_an_address_and_a_mac_only_when_it_names_one() {
        let mut spec = PlaceSpec { name: "eth1".into(), metric: 101, ..PlaceSpec::default() };
        let bytes = spec.encode();
        assert_eq!(bytes.len(), 56);
        assert_eq!(&bytes[PlaceRequest::OFFSET_HAS_V4..][..3], [0, 0, 0]);
        spec.v4 = Some(Ipv4Addr::new(10, 89, 0, 5));
        spec.mac = Some([2, 0x42, 0, 0, 0, 9]);
        spec.no_default_route = true;
        let bytes = spec.encode();
        assert_eq!(&bytes[PlaceRequest::OFFSET_V4..][..4], [10, 89, 0, 5]);
        assert_eq!(bytes[PlaceRequest::OFFSET_HAS_V4], 1);
        assert_eq!(bytes[PlaceRequest::OFFSET_HAS_V6], 0);
        assert_eq!(bytes[PlaceRequest::OFFSET_HAS_MAC], 1);
        assert_eq!(&bytes[PlaceRequest::OFFSET_MAC..][..6], [2, 0x42, 0, 0, 0, 9]);
        assert_eq!(bytes[PlaceRequest::OFFSET_NAME_LEN], 4);
        assert_eq!(u32_at(&bytes, PlaceRequest::OFFSET_METRIC), 101);
        assert_eq!(u32_at(&bytes, PlaceRequest::OFFSET_FLAGS), 1);
        assert_eq!(&bytes[PlaceRequest::OFFSET_RESERVED..], [0, 0]);
    }

    #[test]
    fn a_route_is_a_record_of_48_bytes_with_the_version_and_prefix() {
        let route = Route {
            to: "10.5.0.0".parse().unwrap(),
            prefix: 16,
            via: "192.168.77.9".parse().unwrap(),
            metric: 7,
        };
        let bytes = encode_routes(&[route, route]);
        assert_eq!(bytes.len(), 96);
        assert_eq!(&bytes[..4], [10, 5, 0, 0]);
        assert_eq!(&bytes[SpaceRoute::OFFSET_VIA..][..4], [192, 168, 77, 9]);
        assert_eq!(bytes[SpaceRoute::OFFSET_PREFIX], 16);
        assert_eq!(bytes[SpaceRoute::OFFSET_VERSION], 4);
        assert_eq!(u32_at(&bytes, SpaceRoute::OFFSET_METRIC), 7);
        assert!(encode_routes(&[]).is_empty());
    }

    #[test]
    fn the_next_free_interface_number_is_the_lowest_not_taken() {
        let mut links = parse(&record(2, "eth0", "a", [10, 0, 0, 2], 0), 1).unwrap();
        links.extend(parse(&record(5, "eth2", "b", [10, 1, 0, 2], 0), 1).unwrap());
        assert_eq!(free_number(&links), Some(1));
        assert_eq!(free_number(&[]), Some(0));
        // A space with every place has none, whatever the names are.
        let full: Vec<Link> =
            (0..8).map(|n| Link { name: format!("lan{n}"), ..Link::default() }).collect();
        assert_eq!(free_number(&full), None);
    }
}
