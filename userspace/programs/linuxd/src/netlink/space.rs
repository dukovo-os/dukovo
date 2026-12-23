// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The network space a program's netlink sockets are in (ADR 0638), and
//! the network it shows.
//!
//! A program in a container with a network space of its own has that
//! space's `lo` and `eth0`, addresses and settings, not the machine's.
//! The kernel puts a capability to the space in linuxd's slot when a
//! socket is made (radix-linux-call(2)'s `network_space`), and the socket
//! keeps it, as a Linux socket keeps its network namespace, with the
//! control right only if the program had CAP_NET_ADMIN then, as netlink
//! asks of the process that opened the socket. Sockets of one space made
//! with the same right share one capability and so one descriptor of
//! linuxd's ([`Spaces`]), as a program that opens many has the one.
//!
//! [`Space`] is what linuxd asks of the capability (radix-network-space(2)):
//! [`KernelSpace`] calls the kernel, and the host's tests give one that
//! keeps its links in memory. [`SpaceMachine`] is the [`Machine`] of a
//! space: its interfaces and addresses from `links`, each place's MAC
//! address and counters from `places`, `lo`'s counters and its routes from
//! the `net/dev`, `net/route` and `net/ipv6_route` files of a process in
//! it (radix-proc(5)'s `/processes/<n>/net`), which the kernel keeps for
//! the space the process is in. A space has up to eight places, `eth0` to
//! `eth7` by default, and every one is a link with its own number, MTU,
//! addresses and routes.
//!
//! When a program sees an interface, an address or a counter it should
//! not, read the space's `links` and `places` with
//! `radix-network-space(2)` from a program that holds it, and compare them
//! with the records [`parse_links`] and [`parse_places`] read.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::sync::{Arc, Weak};

use radix_abi::capability::{self, Rights};
use radix_abi::errors::{File, Kernel};
use radix_abi::network_space::{
    self, SpaceAddress, SpaceLink as Record, SpaceLinkFlags, SpacePlace as PlaceRecord,
};
use radix_abi::process::{self, NamespaceKind};
use radix_abi::startup;

use super::machine::{self, Address, Link, Machine, Route, Stats};
use crate::sys::{SYS, errno_of, slot_of};

/// One link of a space, as `links` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceLink {
    /// Its number: 1 for `lo`, 2 for `eth0`.
    pub index: u32,
    /// Whether it is up.
    pub up: bool,
    /// Whether it is the space's loopback.
    pub loopback: bool,
    /// The longest packet it takes.
    pub mtu: u32,
    /// Its name.
    pub name: String,
    /// Its addresses and their prefix lengths, in order.
    pub addresses: Vec<(IpAddr, u8)>,
}

/// What `places` says of a place that `links` does not: its link's MAC
/// address and what the link has counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpacePlace {
    /// The number of its link.
    pub index: u32,
    /// Its link's MAC address; all zeros on a loopback segment, which has
    /// no link layer.
    pub mac: [u8; 6],
    /// What its sockets have sent and received.
    pub stats: Stats,
}

/// What linuxd asks of a network space; every error is the errno a
/// netlink request or a file fails with.
pub trait Space: Send + Sync {
    /// The space's links: `lo` and one for each place.
    fn links(&self) -> Result<Vec<SpaceLink>, i32>;

    /// The space's places, by the number of their links.
    fn places(&self) -> Result<Vec<SpacePlace>, i32>;

    /// Brings link `index` up or down: `lo` only.
    fn set_link(&self, index: u32, up: bool) -> Result<(), i32>;

    /// Adds or takes away the address `address`/`prefix` of link
    /// `index`: `lo` only.
    fn address(&self, index: u32, add: bool, address: IpAddr, prefix: u8) -> Result<(), i32>;

    /// The text of the setting `name` (`ip_forward` and the like), or
    /// with `value` the text it has once it is set to it.
    fn setting(&self, name: &str, value: Option<&str>) -> Result<String, i32>;

    /// Whether the space may be changed through this capability.
    fn control(&self) -> bool;

    /// The space's id, which its capabilities in every descriptor share.
    fn id(&self) -> u64;
}

/// How many links a space lists: `lo` and a link for each of the most
/// places it has.
const LINKS_MAX: usize = 1 + network_space::PLACES_MAX as usize;

/// How many places a space lists.
const PLACES_MAX: usize = network_space::PLACES_MAX as usize;

/// The longest text a setting has: the kernel's buffer for it is 48
/// bytes.
const SETTING_MAX: usize = 64;

/// A network space of the kernel, through the capability in a descriptor
/// of linuxd's, which it closes when it ends.
pub struct KernelSpace {
    fd: OwnedFd,
    control: bool,
    id: u64,
}

impl KernelSpace {
    /// The space the capability in `fd` stands for, whose rights say
    /// whether it may be changed.
    ///
    /// # Errors
    ///
    /// The errno of the kernel's answer when it cannot say what the
    /// capability holds, or the space's id.
    pub fn new(fd: OwnedFd) -> Result<KernelSpace, i32> {
        let slot = slot_of(fd.as_raw_fd());
        let held = capability::info(&SYS, slot).map_err(errno_of)?;
        let mut place = [0u8; network_space::SpaceInfo::SIZE];
        let info = network_space::info(&SYS, slot, &mut place).map_err(errno_of_space)?;
        Ok(KernelSpace { fd, control: held.rights.contains(Rights::CONTROL), id: info.id })
    }

    /// The network space of process `pid`, by its machine number, with the
    /// right to change it; none for a process in the machine's network,
    /// which has no space.
    ///
    /// # Errors
    ///
    /// ESRCH when there is no such process, and EMFILE when no descriptor
    /// of linuxd's is free to hold the space in.
    pub fn of_process(pid: u64) -> Result<Option<KernelSpace>, i32> {
        let opened = sysapi::kernel::new_descriptor(|to| {
            process::namespace_of(&SYS, startup::SLOT_PROCESS, pid, NamespaceKind::Network, to)
        });
        match opened {
            Ok(fd) => KernelSpace::new(fd).map(Some),
            Err(status) => match Kernel::from_status(status) {
                Some(Kernel::InvalidArgument) => Ok(None),
                Some(Kernel::NoRoom) => Err(libc::EMFILE),
                _ => Err(errno_of(status)),
            },
        }
    }

    fn slot(&self) -> u32 {
        slot_of(self.fd.as_raw_fd())
    }
}

/// The errno for a failed call on a space: Linux's for the interface and
/// the address that are not there, else the C library's.
fn errno_of_space(status: radix_abi::Status) -> i32 {
    match (File::from_status(status), Kernel::from_status(status)) {
        (Some(File::NoDevice), _) => libc::ENODEV,
        (Some(File::NotFound), _) => libc::EADDRNOTAVAIL,
        (_, Some(Kernel::MissingRights)) => libc::EPERM,
        _ => errno_of(status),
    }
}

impl Space for KernelSpace {
    fn links(&self) -> Result<Vec<SpaceLink>, i32> {
        let mut bytes = [0u8; Record::SIZE * LINKS_MAX];
        let listed = network_space::links(&SYS, self.slot(), &mut bytes).map_err(errno_of_space)?;
        let count = usize::try_from(listed.count).unwrap_or(LINKS_MAX).min(LINKS_MAX);
        Ok(parse_links(&bytes[..count * Record::SIZE]))
    }

    fn places(&self) -> Result<Vec<SpacePlace>, i32> {
        // The static routes that follow the places in the kernel's answer
        // are left out by a buffer of the places' size.
        let mut bytes = [0u8; PlaceRecord::SIZE * PLACES_MAX];
        let listed =
            network_space::places(&SYS, self.slot(), &mut bytes).map_err(errno_of_space)?;
        let count = usize::try_from(listed.count).unwrap_or(PLACES_MAX).min(PLACES_MAX);
        Ok(parse_places(&bytes[..count * PlaceRecord::SIZE]))
    }

    fn set_link(&self, index: u32, up: bool) -> Result<(), i32> {
        network_space::set_link(&SYS, self.slot(), index, up).map_err(errno_of_space)
    }

    fn address(&self, index: u32, add: bool, address: IpAddr, prefix: u8) -> Result<(), i32> {
        let bytes: Vec<u8> = match address {
            IpAddr::V4(address) => address.octets().to_vec(),
            IpAddr::V6(address) => address.octets().to_vec(),
        };
        network_space::address(&SYS, self.slot(), index, add, &bytes, u32::from(prefix))
            .map_err(errno_of_space)
    }

    fn setting(&self, name: &str, value: Option<&str>) -> Result<String, i32> {
        let mut text = [0u8; SETTING_MAX];
        let shown = network_space::setting(
            &SYS,
            self.slot(),
            name.as_bytes(),
            value.unwrap_or_default().as_bytes(),
            value.is_some(),
            &mut text,
        )
        .map_err(errno_of_space)?;
        let length = usize::try_from(shown.len).unwrap_or(SETTING_MAX).min(SETTING_MAX);
        String::from_utf8(text[..length].to_vec()).map_err(|_| libc::EIO)
    }

    fn control(&self) -> bool {
        self.control
    }

    fn id(&self) -> u64 {
        self.id
    }
}

/// The spaces linuxd holds a capability to, which the sockets share: a
/// socket takes the space of its caller into a descriptor and asks its id,
/// and one held already with the same id and right is used instead, and
/// the new descriptor closes. So the many sockets of a program in one space
/// hold one or two of linuxd's descriptors, with and without the control
/// right, and not one each, of the few linuxd has.
#[derive(Default)]
pub struct Spaces {
    held: Vec<Held>,
}

/// A space held, for as long as a socket keeps it.
struct Held {
    id: u64,
    control: bool,
    space: Weak<dyn Space>,
}

impl Spaces {
    /// The space held already that is `space`'s, with the same right, if
    /// a socket still keeps it; otherwise none, and `space` is the one held
    /// from now on. Spaces no socket keeps any more are forgotten.
    pub fn find(&mut self, space: &Arc<dyn Space>) -> Option<Arc<dyn Space>> {
        self.held.retain(|held| held.space.strong_count() > 0);
        let (id, control) = (space.id(), space.control());
        let found = self
            .held
            .iter()
            .find(|held| held.id == id && held.control == control)
            .and_then(|held| held.space.upgrade());
        if found.is_none() {
            self.held.push(Held { id, control, space: Arc::downgrade(space) });
        }
        found
    }

    /// How many spaces are held.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.held.len()
    }
}

/// The links of the records `links` wrote, each of `SpaceLink::SIZE`
/// bytes: those that are whole, with the addresses of a version of IP
/// the record names rightly.
pub fn parse_links(bytes: &[u8]) -> Vec<SpaceLink> {
    bytes
        .as_chunks::<{ Record::SIZE }>()
        .0
        .iter()
        .map(|record| {
            let word =
                |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default());
            let name = &record[Record::OFFSET_NAME..Record::OFFSET_NAME + 16];
            let length = name.iter().position(|&byte| byte == 0).unwrap_or(name.len());
            let count = usize::try_from(word(Record::OFFSET_ADDRESS_COUNT)).unwrap_or(usize::MAX);
            let addresses = (0..count.min(network_space::LINK_ADDRESSES as usize))
                .filter_map(|each| {
                    let at = Record::OFFSET_FIRST + each * SpaceAddress::SIZE;
                    parse_address(&record[at..at + SpaceAddress::SIZE])
                })
                .collect();
            SpaceLink {
                index: word(Record::OFFSET_INDEX),
                up: word(Record::OFFSET_FLAGS) & SpaceLinkFlags::UP.bits() != 0,
                loopback: word(Record::OFFSET_FLAGS) & SpaceLinkFlags::LOOPBACK.bits() != 0,
                mtu: word(Record::OFFSET_MTU),
                name: String::from_utf8_lossy(&name[..length]).into_owned(),
                addresses,
            }
        })
        .collect()
}

/// The places of the records `places` wrote, each of `SpacePlace::SIZE`
/// bytes: those that are whole.
pub fn parse_places(bytes: &[u8]) -> Vec<SpacePlace> {
    bytes
        .as_chunks::<{ PlaceRecord::SIZE }>()
        .0
        .iter()
        .map(|record| {
            let word =
                |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default());
            let counter =
                |at: usize| u64::from_le_bytes(record[at..at + 8].try_into().unwrap_or_default());
            let mac = &record[PlaceRecord::OFFSET_MAC..PlaceRecord::OFFSET_MAC + 6];
            SpacePlace {
                index: word(PlaceRecord::OFFSET_INDEX),
                mac: mac.try_into().unwrap_or_default(),
                stats: Stats {
                    rx_bytes: counter(PlaceRecord::OFFSET_RX_BYTES),
                    rx_packets: counter(PlaceRecord::OFFSET_RX_PACKETS),
                    rx_errors: counter(PlaceRecord::OFFSET_RX_ERRORS),
                    rx_dropped: counter(PlaceRecord::OFFSET_RX_DROPPED),
                    tx_bytes: counter(PlaceRecord::OFFSET_TX_BYTES),
                    tx_packets: counter(PlaceRecord::OFFSET_TX_PACKETS),
                    tx_errors: counter(PlaceRecord::OFFSET_TX_ERRORS),
                    tx_dropped: counter(PlaceRecord::OFFSET_TX_DROPPED),
                    ..Stats::default()
                },
            }
        })
        .collect()
}

/// The address and prefix length of a `SpaceAddress` record; none for a
/// version that is neither 4 nor 6, or a prefix longer than the address.
fn parse_address(record: &[u8]) -> Option<(IpAddr, u8)> {
    let ip = &record[SpaceAddress::OFFSET_IP..SpaceAddress::OFFSET_IP + 16];
    let prefix = record[SpaceAddress::OFFSET_PREFIX];
    match record[SpaceAddress::OFFSET_VERSION] {
        4 if prefix <= 32 => Some((IpAddr::V4(Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3])), prefix)),
        6 if prefix <= 128 => {
            let octets: [u8; 16] = ip.try_into().ok()?;
            Some((IpAddr::V6(Ipv6Addr::from(octets)), prefix))
        }
        _ => None,
    }
}

/// The network of a space, as netlink lists it.
pub struct SpaceMachine<'a> {
    space: &'a dyn Space,
    /// `/processes/<n>/net` of a process in the space.
    routes: &'a Path,
}

impl<'a> SpaceMachine<'a> {
    /// The network of `space`, whose routes are in the files of `net`.
    pub fn new(space: &'a dyn Space, net: &'a (impl AsRef<Path> + ?Sized)) -> SpaceMachine<'a> {
        SpaceMachine { space, routes: net.as_ref() }
    }

    /// The space's links as the kernel lists them now, each with the
    /// interface netlink shows for it.
    fn listed(&self) -> Vec<(SpaceLink, Link)> {
        space_links(self.space, self.loopback_stats())
    }

    /// What `lo` has counted, from the `net/dev` of a process in the
    /// space.
    fn loopback_stats(&self) -> Stats {
        let text = std::fs::read_to_string(self.routes.join("dev")).unwrap_or_default();
        loopback_stats(&text)
    }
}

/// What `lo` has counted, from the text of a `net/dev` of a process in
/// the space: `links` does not carry it.
pub fn loopback_stats(dev: &str) -> Stats {
    machine::parse_stats(dev).get("lo").copied().unwrap_or_default()
}

impl Machine for SpaceMachine<'_> {
    fn links(&self) -> Vec<Link> {
        self.listed().into_iter().map(|(_, link)| link).collect()
    }

    fn addresses(&self) -> Vec<Address> {
        addresses_of(&self.listed())
    }

    fn routes(&self) -> Vec<Route> {
        let listed = self.listed();
        let addresses = addresses_of(&listed);
        let links: Vec<Link> = listed.into_iter().map(|(_, link)| link).collect();
        let ipv4 = std::fs::read_to_string(self.routes.join("route")).unwrap_or_default();
        let ipv6 = std::fs::read_to_string(self.routes.join("ipv6_route")).unwrap_or_default();
        let mut routes = machine::parse_routes(&ipv4, &links, &addresses);
        routes.extend(machine::parse_ipv6_routes(&ipv6, &links));
        routes
    }
}

/// The links of `space` as the kernel lists them now, each with the
/// interface netlink shows for it; `loopback` is what `lo` has counted,
/// which `links` does not say. A space that cannot be asked has none to
/// list, as a machine with no files has none; one whose places cannot be
/// asked shows its cards without their MAC addresses and counters.
pub fn space_links(space: &dyn Space, loopback: Stats) -> Vec<(SpaceLink, Link)> {
    let places = space.places().unwrap_or_default();
    space
        .links()
        .unwrap_or_default()
        .into_iter()
        .map(|listed| {
            let place = places.iter().find(|place| place.index == listed.index);
            let mut link = machine::link_of_space(&listed, place);
            if listed.loopback {
                link.stats = loopback;
            }
            (listed, link)
        })
        .collect()
}

/// The addresses of every link in `listed`, in the order of the links.
fn addresses_of(listed: &[(SpaceLink, Link)]) -> Vec<Address> {
    listed.iter().flat_map(|(listed, link)| machine::addresses_of_space(link, listed)).collect()
}

/// A space in memory, for the host's tests: its links, what it was
/// asked, and the settings it keeps.
#[cfg(test)]
pub struct FakeSpace {
    /// Whether it may be changed.
    pub control: bool,
    /// Its id: one of its own for each, unless a test gives it one.
    pub id: u64,
    /// What it keeps, which its calls change.
    pub state: std::sync::Mutex<FakeState>,
}

/// What a [`FakeSpace`] keeps.
#[cfg(test)]
pub struct FakeState {
    /// Its links.
    pub links: Vec<SpaceLink>,
    /// What `places` says of its cards.
    pub places: Vec<SpacePlace>,
    /// How many times `places` was asked.
    pub places_asked: usize,
    /// The calls that changed it, as text.
    pub calls: Vec<String>,
    /// The settings and their text.
    pub settings: std::collections::BTreeMap<String, String>,
}

#[cfg(test)]
impl FakeSpace {
    /// A space with `lo` up and a card of the default segment, as a
    /// container that was just made has them, which `control` says may be
    /// changed.
    pub fn new(control: bool) -> FakeSpace {
        let lo = SpaceLink {
            index: 1,
            up: true,
            loopback: true,
            mtu: 65536,
            name: "lo".into(),
            addresses: vec![
                (IpAddr::V4(Ipv4Addr::LOCALHOST), 8),
                (IpAddr::V6(Ipv6Addr::LOCALHOST), 128),
            ],
        };
        let eth0 = SpaceLink {
            index: 2,
            up: true,
            loopback: false,
            mtu: 1500,
            name: "eth0".into(),
            addresses: vec![
                (IpAddr::V4(Ipv4Addr::new(10, 88, 0, 2)), 16),
                (IpAddr::V6(Ipv6Addr::new(0xfd00, 0x88, 0, 0, 0, 0, 0, 2)), 64),
            ],
        };
        let settings = [
            ("ip_forward", "0\n"),
            ("ping_group_range", "0\t2147483647\n"),
            ("ip_unprivileged_port_start", "0\n"),
            ("ip_local_port_range", "49152\t65535\n"),
        ];
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        FakeSpace {
            control,
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            state: std::sync::Mutex::new(FakeState {
                links: vec![lo, eth0],
                places: vec![SpacePlace { index: 2, ..SpacePlace::default() }],
                places_asked: 0,
                calls: Vec::new(),
                settings: settings
                    .iter()
                    .map(|(name, text)| ((*name).to_string(), (*text).to_string()))
                    .collect(),
            }),
        }
    }

    /// The same space with the id `id`, as another capability to it has.
    #[must_use]
    pub fn with_id(mut self, id: u64) -> FakeSpace {
        self.id = id;
        self
    }

    /// The same space with a card more: link number `index`, called
    /// `name`, with the addresses `addresses`, MTU 1500, the MAC address
    /// `mac` (zeros for a loopback segment's) and the counters `stats`.
    #[must_use]
    pub fn with_card(
        self,
        index: u32,
        name: &str,
        addresses: &[(IpAddr, u8)],
        mac: [u8; 6],
        stats: Stats,
    ) -> FakeSpace {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.links.push(SpaceLink {
                index,
                up: true,
                loopback: false,
                mtu: 1500,
                name: name.into(),
                addresses: addresses.to_vec(),
            });
            state.places.push(SpacePlace { index, mac, stats });
        }
        self
    }

    /// The calls that changed it so far.
    pub fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).calls.clone()
    }
}

#[cfg(test)]
impl Space for FakeSpace {
    fn links(&self) -> Result<Vec<SpaceLink>, i32> {
        Ok(self.state.lock().unwrap().links.clone())
    }

    fn places(&self) -> Result<Vec<SpacePlace>, i32> {
        let mut state = self.state.lock().unwrap();
        state.places_asked += 1;
        Ok(state.places.clone())
    }

    fn set_link(&self, index: u32, up: bool) -> Result<(), i32> {
        let mut state = self.state.lock().unwrap();
        let link = state.links.iter_mut().find(|link| link.index == index);
        match link {
            None => Err(libc::ENODEV),
            Some(link) if !link.loopback => Err(libc::EOPNOTSUPP),
            Some(link) => {
                link.up = up;
                state.calls.push(format!("set_link {index} {up}"));
                Ok(())
            }
        }
    }

    fn address(&self, index: u32, add: bool, address: IpAddr, prefix: u8) -> Result<(), i32> {
        let mut state = self.state.lock().unwrap();
        let link = state.links.iter_mut().find(|link| link.index == index);
        let link = match link {
            None => return Err(libc::ENODEV),
            Some(link) if !link.loopback => return Err(libc::EOPNOTSUPP),
            Some(link) => link,
        };
        let present = link.addresses.iter().position(|&(held, _)| held == address);
        match (add, present) {
            (true, Some(_)) => return Err(libc::EEXIST),
            (true, None) if link.addresses.len() == network_space::LINK_ADDRESSES as usize => {
                return Err(libc::ENOSPC);
            }
            (true, None) => link.addresses.push((address, prefix)),
            (false, Some(at)) => {
                link.addresses.remove(at);
            }
            (false, None) => return Err(libc::EADDRNOTAVAIL),
        }
        state.calls.push(format!("address {index} {add} {address}/{prefix}"));
        Ok(())
    }

    fn setting(&self, name: &str, value: Option<&str>) -> Result<String, i32> {
        let mut state = self.state.lock().unwrap();
        if !state.settings.contains_key(name) {
            return Err(libc::ENOENT);
        }
        if let Some(value) = value {
            let words: Vec<&str> = value.split_whitespace().collect();
            let numbers: Vec<Option<u32>> = words.iter().map(|word| word.parse().ok()).collect();
            // What the kernel takes: 0 or 1, a port, or two numbers.
            let valid = matches!(
                (name, numbers.as_slice()),
                ("ip_forward", [Some(0 | 1)])
                    | ("ip_unprivileged_port_start", [Some(0..=65535)])
                    | ("ping_group_range" | "ip_local_port_range", [Some(_), Some(_)])
            );
            if !valid {
                return Err(libc::EINVAL);
            }
            let text = format!("{}\n", words.join("\t"));
            state.settings.insert(name.to_string(), text);
            state.calls.push(format!("setting {name} {value}"));
        }
        Ok(state.settings[name].clone())
    }

    fn control(&self) -> bool {
        self.control
    }

    fn id(&self) -> u64 {
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `SpaceLink` record as the kernel writes it.
    fn record(
        index: u32,
        flags: u32,
        mtu: u32,
        name: &str,
        addresses: &[(u8, [u8; 16], u8)],
    ) -> Vec<u8> {
        let mut bytes = vec![0u8; Record::SIZE];
        bytes[Record::OFFSET_INDEX..][..4].copy_from_slice(&index.to_le_bytes());
        bytes[Record::OFFSET_FLAGS..][..4].copy_from_slice(&flags.to_le_bytes());
        bytes[Record::OFFSET_MTU..][..4].copy_from_slice(&mtu.to_le_bytes());
        bytes[Record::OFFSET_ADDRESS_COUNT..][..4]
            .copy_from_slice(&(addresses.len() as u32).to_le_bytes());
        bytes[Record::OFFSET_NAME..][..name.len()].copy_from_slice(name.as_bytes());
        for (each, (version, ip, prefix)) in addresses.iter().enumerate() {
            let at = Record::OFFSET_FIRST + each * SpaceAddress::SIZE;
            bytes[at..at + 16].copy_from_slice(ip);
            bytes[at + SpaceAddress::OFFSET_PREFIX] = *prefix;
            bytes[at + SpaceAddress::OFFSET_VERSION] = *version;
        }
        bytes
    }

    fn v4(a: u8, b: u8, c: u8, d: u8) -> [u8; 16] {
        let mut ip = [0u8; 16];
        ip[..4].copy_from_slice(&[a, b, c, d]);
        ip
    }

    #[test]
    fn the_records_of_links_are_read_with_their_addresses() {
        let mut bytes = record(
            1,
            3,
            65536,
            "lo",
            &[(4, v4(127, 0, 0, 1), 8), (6, Ipv6Addr::LOCALHOST.octets(), 128)],
        );
        bytes.extend_from_slice(&record(2, 1, 1500, "eth0", &[(4, v4(10, 88, 0, 2), 16)]));
        let links = parse_links(&bytes);
        assert_eq!(links.len(), 2);
        assert_eq!(
            links[0],
            SpaceLink {
                index: 1,
                up: true,
                loopback: true,
                mtu: 65536,
                name: "lo".into(),
                addresses: vec![
                    (IpAddr::V4(Ipv4Addr::LOCALHOST), 8),
                    (IpAddr::V6(Ipv6Addr::LOCALHOST), 128),
                ],
            }
        );
        assert_eq!((links[1].name.as_str(), links[1].up, links[1].loopback), ("eth0", true, false));
        assert_eq!(links[1].addresses, [(IpAddr::V4(Ipv4Addr::new(10, 88, 0, 2)), 16)]);
    }

    #[test]
    fn a_link_that_is_down_and_a_partial_record_are_read_as_they_are() {
        let mut bytes = record(1, 2, 65536, "lo", &[]);
        assert!(!parse_links(&bytes)[0].up);
        // Bytes that do not make a whole record are no link.
        bytes.extend_from_slice(&[1, 2, 3]);
        assert_eq!(parse_links(&bytes).len(), 1);
        assert!(parse_links(&[]).is_empty());
    }

    #[test]
    fn an_address_of_no_version_or_a_prefix_too_long_is_left_out() {
        let bytes = record(
            2,
            1,
            1500,
            "eth0",
            &[
                (5, v4(1, 2, 3, 4), 8),
                (4, v4(1, 2, 3, 4), 33),
                (6, [1; 16], 129),
                (4, v4(1, 2, 3, 4), 32),
            ],
        );
        assert_eq!(parse_links(&bytes)[0].addresses, [(IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 32)]);
    }

    #[test]
    fn a_count_past_the_four_addresses_a_record_has_reads_no_more() {
        let mut bytes = record(1, 1, 1500, "lo", &[(4, v4(1, 1, 1, 1), 8); 4]);
        bytes[Record::OFFSET_ADDRESS_COUNT..][..4].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(parse_links(&bytes)[0].addresses.len(), 4);
    }

    #[test]
    fn a_name_of_fifteen_letters_and_a_name_with_no_end_are_read_whole() {
        let bytes = record(3, 1, 1500, "fifteen-letters", &[]);
        assert_eq!(parse_links(&bytes)[0].name, "fifteen-letters");
        let mut bytes = record(3, 1, 1500, "", &[]);
        bytes[Record::OFFSET_NAME..][..16].copy_from_slice(&[b'x'; 16]);
        assert_eq!(parse_links(&bytes)[0].name, "x".repeat(16));
    }

    /// A `SpacePlace` record as the kernel writes it.
    fn place_record(index: u32, mac: [u8; 6], counters: [u64; 8]) -> Vec<u8> {
        let mut bytes = vec![0u8; PlaceRecord::SIZE];
        let offsets = [
            PlaceRecord::OFFSET_RX_BYTES,
            PlaceRecord::OFFSET_RX_PACKETS,
            PlaceRecord::OFFSET_RX_ERRORS,
            PlaceRecord::OFFSET_RX_DROPPED,
            PlaceRecord::OFFSET_TX_BYTES,
            PlaceRecord::OFFSET_TX_PACKETS,
            PlaceRecord::OFFSET_TX_ERRORS,
            PlaceRecord::OFFSET_TX_DROPPED,
        ];
        for (at, count) in offsets.into_iter().zip(counters) {
            bytes[at..at + 8].copy_from_slice(&count.to_le_bytes());
        }
        bytes[PlaceRecord::OFFSET_INDEX..][..4].copy_from_slice(&index.to_le_bytes());
        bytes[PlaceRecord::OFFSET_MAC..][..6].copy_from_slice(&mac);
        bytes
    }

    #[test]
    fn the_records_of_places_are_read_with_their_mac_addresses_and_counters() {
        let mut bytes = place_record(2, [0; 6], [0; 8]);
        bytes.extend_from_slice(&place_record(5, [2, 0, 0, 0, 0, 9], [1, 2, 3, 4, 5, 6, 7, 8]));
        // Bytes that do not make a whole record are no place.
        bytes.extend_from_slice(&[1, 2, 3]);
        let places = parse_places(&bytes);
        assert_eq!(places.len(), 2);
        assert_eq!(
            (places[0].index, places[0].mac, places[0].stats),
            (2, [0; 6], Stats::default())
        );
        assert_eq!((places[1].index, places[1].mac), (5, [2, 0, 0, 0, 0, 9]));
        let stats = places[1].stats;
        assert_eq!(
            (stats.rx_bytes, stats.rx_packets, stats.rx_errors, stats.rx_dropped),
            (1, 2, 3, 4)
        );
        assert_eq!(
            (stats.tx_bytes, stats.tx_packets, stats.tx_errors, stats.tx_dropped),
            (5, 6, 7, 8)
        );
        assert!(parse_places(&[]).is_empty());
    }

    #[test]
    fn a_space_of_eight_places_lists_nine_links() {
        let mut space = FakeSpace::new(true);
        for number in 1..8u32 {
            space =
                space.with_card(2 + number, &format!("eth{number}"), &[], [0; 6], Stats::default());
        }
        let machine = SpaceMachine::new(&space, "/nowhere");
        let names: Vec<String> = machine.links().into_iter().map(|link| link.name).collect();
        assert_eq!(names, ["lo", "eth0", "eth1", "eth2", "eth3", "eth4", "eth5", "eth6", "eth7"]);
    }

    #[test]
    fn a_place_has_the_mac_address_and_counters_its_link_has_and_lo_those_of_the_dev_file() {
        let folder = std::env::temp_dir().join(format!("linuxd-space-dev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("dev"),
            "Inter-|   Receive\n face |bytes\n\
             \x20   lo:      90       9    0    0    0     0          0         0       90       9    0    0    0     0       0          0\n",
        )
        .unwrap();
        let space = FakeSpace::new(true).with_card(
            5,
            "eth1",
            &[],
            [2, 0, 0, 0, 0, 9],
            Stats { rx_bytes: 100, tx_packets: 7, ..Stats::default() },
        );
        let links = SpaceMachine::new(&space, &folder).links();
        assert_eq!((links[0].stats.rx_bytes, links[0].stats.tx_packets), (90, 9));
        // eth0 is on a loopback segment: no address, no counts.
        assert_eq!((links[1].address.is_empty(), links[1].stats), (true, Stats::default()));
        assert_eq!(links[2].address, [2, 0, 0, 0, 0, 9]);
        assert_eq!(links[2].broadcast, [0xff; 6]);
        assert_eq!((links[2].stats.rx_bytes, links[2].stats.tx_packets), (100, 7));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_space_whose_places_cannot_be_asked_still_lists_its_links() {
        struct NoPlaces(FakeSpace);
        impl Space for NoPlaces {
            fn links(&self) -> Result<Vec<SpaceLink>, i32> {
                self.0.links()
            }
            fn places(&self) -> Result<Vec<SpacePlace>, i32> {
                Err(libc::EIO)
            }
            fn set_link(&self, index: u32, up: bool) -> Result<(), i32> {
                self.0.set_link(index, up)
            }
            fn address(
                &self,
                index: u32,
                add: bool,
                address: IpAddr,
                prefix: u8,
            ) -> Result<(), i32> {
                self.0.address(index, add, address, prefix)
            }
            fn setting(&self, name: &str, value: Option<&str>) -> Result<String, i32> {
                self.0.setting(name, value)
            }
            fn control(&self) -> bool {
                self.0.control()
            }
            fn id(&self) -> u64 {
                self.0.id()
            }
        }
        let space = NoPlaces(FakeSpace::new(true).with_card(
            3,
            "eth1",
            &[],
            [2, 0, 0, 0, 0, 9],
            Stats::default(),
        ));
        let links = SpaceMachine::new(&space, "/nowhere").links();
        assert_eq!(links.len(), 3);
        assert!(links[2].address.is_empty());
    }

    #[test]
    fn a_spaces_interfaces_have_the_flags_linux_shows_them_with() {
        let space = FakeSpace::new(true);
        let machine = SpaceMachine::new(&space, "/nowhere");
        let links = machine.links();
        assert_eq!(links.len(), 2);
        // lo: UP, LOOPBACK, RUNNING and LOWER_UP, whose state is unknown.
        assert_eq!((links[0].name.as_str(), links[0].kind, links[0].flags), ("lo", 772, 0x1_0049));
        assert_eq!((links[0].operstate, links[0].mtu, links[0].index), (0, 65536, 1));
        assert_eq!(links[0].address, [0; 6]);
        // eth0: UP, BROADCAST, MULTICAST, RUNNING and LOWER_UP, and up.
        assert_eq!((links[1].name.as_str(), links[1].kind, links[1].flags), ("eth0", 1, 0x1_1043));
        assert_eq!((links[1].operstate, links[1].mtu, links[1].index), (6, 1500, 2));
        assert!(links[1].address.is_empty());
    }

    #[test]
    fn a_loopback_that_is_down_does_not_run() {
        let space = FakeSpace::new(true);
        space.set_link(1, false).unwrap();
        let machine = SpaceMachine::new(&space, "/nowhere");
        let lo = machine.links().remove(0);
        assert_eq!((lo.flags, lo.operstate), (0x8, 2));
    }

    #[test]
    fn a_spaces_addresses_belong_to_their_links() {
        let space = FakeSpace::new(true);
        let machine = SpaceMachine::new(&space, "/nowhere");
        let addresses = machine.addresses();
        let shown: Vec<(u32, String, u8)> = addresses
            .iter()
            .map(|address| (address.index, address.address.to_string(), address.prefix_len))
            .collect();
        assert_eq!(
            shown,
            [
                (1, "127.0.0.1".to_string(), 8),
                (1, "::1".to_string(), 128),
                (2, "10.88.0.2".to_string(), 16),
                (2, "fd00:88::2".to_string(), 64),
            ]
        );
        // lo has no broadcast address and a host scope; eth0 has both of
        // a card's.
        assert_eq!((addresses[0].broadcast, addresses[0].scope), (None, 254));
        assert_eq!(addresses[0].label.as_deref(), Some("lo"));
        assert_eq!(addresses[2].broadcast, Some(Ipv4Addr::new(10, 88, 255, 255)));
        assert_eq!((addresses[2].scope, addresses[2].label.as_deref()), (0, Some("eth0")));
        assert_eq!(addresses[3].label, None);
    }

    #[test]
    fn routes_are_read_from_the_files_of_a_process_in_the_space() {
        let folder = std::env::temp_dir().join(format!("linuxd-space-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("route"),
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
             eth0\t0000580A\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n",
        )
        .unwrap();
        let space = FakeSpace::new(true);
        let routes = SpaceMachine::new(&space, &folder).routes();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].destination.to_string(), "10.88.0.0");
        assert_eq!((routes[0].prefix_len, routes[0].index), (16, 2));
        assert_eq!(routes[0].source, Some("10.88.0.2".parse().unwrap()));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_space_with_no_route_files_has_no_routes_and_one_that_cannot_be_asked_no_links() {
        let space = FakeSpace::new(true);
        assert!(SpaceMachine::new(&space, "/nowhere").routes().is_empty());

        struct Gone;
        impl Space for Gone {
            fn links(&self) -> Result<Vec<SpaceLink>, i32> {
                Err(libc::EIO)
            }
            fn places(&self) -> Result<Vec<SpacePlace>, i32> {
                Err(libc::EIO)
            }
            fn set_link(&self, _: u32, _: bool) -> Result<(), i32> {
                Err(libc::EIO)
            }
            fn address(&self, _: u32, _: bool, _: IpAddr, _: u8) -> Result<(), i32> {
                Err(libc::EIO)
            }
            fn setting(&self, _: &str, _: Option<&str>) -> Result<String, i32> {
                Err(libc::EIO)
            }
            fn control(&self) -> bool {
                false
            }
            fn id(&self) -> u64 {
                0
            }
        }
        let machine = SpaceMachine::new(&Gone, "/nowhere");
        assert!(machine.links().is_empty() && machine.addresses().is_empty());
    }
}
