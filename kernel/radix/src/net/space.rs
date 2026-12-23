// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Network spaces (Phase 18, ADR 0638): the network a container's programs
//! have, as Linux's network namespaces give it.
//!
//! A space has a stack of its own for its `lo` (127.0.0.1/8 and ::1, polled
//! by whoever sends on it), tables of ports of its own, up to
//! [`PLACES_MAX`] places, each on a [`Segment`] of its own (ADR 0943), the
//! ports it published, and its settings. A segment is a
//! small network by name, a person's own: a stack on a loopback link that
//! holds the gateway's addresses and takes the packets of every address as
//! its own, so that its members, up to [`MEMBERS_MAX`] of them, reach one
//! another through it and never through the machine's cards or its
//! firewall, and the stack holds the address of none of them: a member's
//! sockets on it are bound to its own addresses and no other member's.
//! Which way a packet goes, which address a
//! member takes and where the gateway carries what is sent to it are
//! `radix_net::subnet`'s, which the host tests run.
//!
//! A socket of a space that sends to an address that is neither its own nor
//! a member's goes out through the machine's stacks, with a port of the
//! machine's tables taken through the authority the space was made with: the
//! space keeps the rights and ports of the capability it was made from.
//!
//! Each place is a link of the space's, as a container's `eth0`, `eth1`
//! and on are: a name, a number (`lo` is 1, and each place takes one more
//! than the highest the space has given, never one given before), the
//! metric of its default route, or none, and static routes through its
//! gateway. [`route`] picks the place a packet goes through as Linux picks
//! the interface (`radix_net::subnet::route`), and the packet goes from
//! that place's address. A segment made internal has no way out: no
//! default or static route goes through it, and its gateway answers port
//! 53 alone, for its name server.
//!
//! A segment has a name server at most (ADR 0643): a space that joined it
//! in that [`Role`], whose place has the gateway's two addresses, and whose
//! id the segment keeps with its members. What a member sends to the
//! gateway's port 53 goes on the segment to the name server's sockets then,
//! where it went to the machine's resolver before; `inet`'s way of a socket
//! asks whether the segment has one for that port alone.
//!
//! A LAN segment (ADR 0944) is on one of the machine's interfaces, its
//! parent: each member's place has a stack of its own, a LAN port
//! (`links::lan`), on the parent's network, past the machine's firewall,
//! as a Linux container's macvlan or ipvlan link is. Its prefixes and
//! routers are the network's: a member's addresses are checked against
//! the other members', the machine's own on the parent and the parent's
//! other ipvlan ports', and no further, as the network's other machines
//! are not known, and a member announces them as it joins. A macvlan
//! segment may leave its members' IPv4 addresses to the network's DHCP
//! server, which the container's keeper asks
//! ([`NetworkSpace::set_place_address`]): until a place has one it sends
//! and takes DHCP and ARP alone.
//!
//! Locking, outermost first: [`SEGMENTS`], which a segment's `members` may
//! be taken under; a socket's state, under which its way to an address
//! takes the space's `places`; a space's `places`, before its segments'
//! `members`, which holds a segment's `name_server` too, and before its
//! `lo`'s stack; and a space's `published`, which a socket's state lock is
//! never taken under and a machine's stack lock may be (a socket's pools
//! are made from a copy of the list, after it is let go). A join holds
//! `places` and then `members` to admit a member or to set the name
//! server's id, and a socket's way to the gateway's port 53 holds both to
//! read that id. A space's `hosted` is taken under none of these locks,
//! nor are they taken under it: [`publish`] and [`leave`] reach its sockets
//! with it let go. The lock of the machine's links is taken under
//! `members`, and none of these under it. No stack lock is taken under
//! `SEGMENTS` or `members`, and nothing is allocated under either or under
//! `places`: room is made first, with no lock held, and a place's static
//! routes are a list made before the lock is taken. A LAN port's stack is
//! made, and its port taken away, with none of these held, and its stack's
//! lock is taken after `places` and `members` are let go.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::iter;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File, Kernel};
use radix_cap::Rights;
use radix_klog::{TextBuf, info};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::ipv6;
use radix_net::ports::Tables;
use radix_net::smoltcp::config::IFACE_MAX_ADDR_COUNT;
use radix_net::subnet::{
    self, Choice, GatewayWay, MEMBERS_MAX, PlaceRoutes, Prefixes, Route, StaticRoute,
};
use radix_net::{IpAddress, IpCidr, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};
use radix_sync::Mutex;
use radix_vfs::next_id;

use super::links::{self, LanMode, LinkError, PortId};
use super::ports::{Protocol, TablesRef, Versions};
use super::{Interface, InterfaceRef, SEGMENT_MTU, SEGMENT_MTU_MAX, SEGMENT_MTU_MIN};
use crate::fs::inet::{Authority, InetSocket};

/// A network space, shared.
pub type SpaceRef = Arc<NetworkSpace, Kmalloc>;
/// A segment, shared.
pub type SegmentRef = Arc<Segment, Kmalloc>;

/// The most ports of a space one container port serves at once.
pub const PER_PORT: usize = 8;
/// The most ports a space publishes.
const PUBLISHED_MAX: usize = 64;
/// The most sockets of a space that are known to listen or to be bound to
/// a UDP port, which [`publish`] looks through.
const HOSTED_MAX: usize = 4096;

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

fn error(kind: Kernel) -> Status {
    kind.status(0)
}

/// Makes room for one more item in the list `held` holds, with no lock
/// held while it allocates, up to `limit` items: a list that holds that
/// many has none made. `Err` if there is no memory for it.
fn make_room<T, L: AsMut<Vec<T, Kmalloc>>>(held: &Mutex<L>, limit: usize) -> Result<(), ()> {
    loop {
        let wanted = {
            let mut guard = held.lock();
            let list = guard.as_mut();
            if list.capacity() > list.len() || list.len() >= limit {
                return Ok(());
            }
            (list.len() * 2 + 4).min(limit)
        };
        let mut bigger = Vec::new_in(kmalloc());
        bigger.try_reserve_exact(wanted).map_err(|_| ())?;
        let mut guard = held.lock();
        let list = guard.as_mut();
        if list.capacity() > list.len() {
            // Another thread made room.
            return Ok(());
        }
        if list.len() >= bigger.capacity() {
            // Another thread grew it, and filled it: its length is asked
            // again.
            continue;
        }
        core::mem::swap(list, &mut bigger);
        // What it held moves to the vector with room for it, in the order it
        // had, and the old one is freed once the lock is let go.
        let mut old = bigger.into_iter();
        for kept in old.by_ref() {
            // The new vector has room for every one: its capacity is more
            // than the length the old one had, which was checked above with
            // the lock held.
            let _ = list.push_within_capacity(kept);
        }
        drop(guard);
        drop(old);
        return Ok(());
    }
}

/// Adds `item` to `list`, making the room for it with no lock held:
/// `item` back if there is no memory for that.
fn push<T>(list: &Mutex<Vec<T, Kmalloc>>, mut item: T) -> Result<(), T> {
    loop {
        let mut guard = list.lock();
        match guard.push_within_capacity(item) {
            Ok(_) => return Ok(()),
            Err(back) => item = back,
        }
        drop(guard);
        if make_room(list, usize::MAX).is_err() {
            return Err(item);
        }
    }
}

/// The segments that live, found by owner and name. A segment goes when
/// its last space and capability do.
static SEGMENTS: Mutex<Vec<Weak<Segment, Kmalloc>, Kmalloc>> =
    Mutex::new(Vec::new_in(HEAP.with(Flags::MAY_SLEEP)));

/// A space's settings, as Linux's files under `/proc/sys/net` have them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `ip_forward`.
    pub forward: bool,
    /// `ping_group_range`, the first and the last group. It is kept and
    /// shown as a Linux program expects, and gates nothing: which programs
    /// may make ping sockets is the network capability's send right, as
    /// on the machine.
    pub ping_groups: (u32, u32),
    /// `ip_unprivileged_port_start`: 0 at first, so that every holder of
    /// the receive right may bind any port of the space.
    pub unprivileged_start: u32,
}

impl Settings {
    /// The machine has no `ping_group_range` of its own: a program makes a
    /// ping socket if its network capability has the send right, whatever
    /// its group is (`user::network`), so every group may. A space shows
    /// that as Linux writes it, 0 to 2147483647, which is also what
    /// Podman's default network has, so that a Linux program that reads
    /// the range finds its group allowed, as it is.
    const DEFAULT: Settings =
        Settings { forward: false, ping_groups: (0, i32::MAX as u32), unprivileged_start: 0 };
}

/// The most places a space has, `eth0` to `eth7` by default (ADR 0943).
pub const PLACES_MAX: usize = 8;
/// The most static routes through one place.
pub const ROUTES_MAX: usize = 16;
/// The longest name of a place's link, in bytes: Linux's IFNAMSIZ less
/// its NUL.
pub const LINK_NAME_MAX: usize = 15;
/// The number of a space's `lo`, as Linux numbers it: a place's link
/// takes one more than the highest the space has given, and no number is
/// given twice.
pub const LO_INDEX: u32 = 1;
/// The metric of the default route of a place `join_segment` gives, less
/// the number of its `eth` name, as netavark gives a container's networks
/// in turn.
pub const METRIC_BASE: u32 = 100;

/// What a place's link sent and received (ADR 0943), as Linux counts a
/// link's for `/proc/net/dev`. A place on a segment inside the machine has
/// no stack of its own (its segment's is every member's, and what goes
/// out goes through the machine's), so the space's sockets count what they
/// send and receive through it, each packet with its IP and transport
/// headers. A LAN port's stack counts its frames itself.
#[derive(Debug, Default)]
pub struct LinkCounters {
    rx_bytes: AtomicU64,
    rx_packets: AtomicU64,
    rx_errors: AtomicU64,
    rx_dropped: AtomicU64,
    tx_bytes: AtomicU64,
    tx_packets: AtomicU64,
    tx_errors: AtomicU64,
    tx_dropped: AtomicU64,
}

/// A place's counters, shared with the sockets that count through it.
pub type CountersRef = Arc<LinkCounters, Kmalloc>;

/// A copy of a link's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub rx_bytes: u64,
    pub rx_packets: u64,
    pub rx_errors: u64,
    pub rx_dropped: u64,
    pub tx_bytes: u64,
    pub tx_packets: u64,
    pub tx_errors: u64,
    pub tx_dropped: u64,
}

impl From<radix_net::Counters> for Counted {
    /// What a stack counts, and zero for what it does not.
    fn from(counters: radix_net::Counters) -> Counted {
        Counted {
            rx_bytes: counters.received_bytes,
            rx_packets: counters.received_packets,
            rx_errors: counters.received_damaged,
            tx_bytes: counters.sent_bytes,
            tx_packets: counters.sent_packets,
            tx_dropped: counters.send_dropped,
            ..Counted::default()
        }
    }
}

impl LinkCounters {
    /// Counts `packets` received, of `bytes` in all.
    pub fn received(&self, packets: u64, bytes: u64) {
        self.rx_packets.fetch_add(packets, Ordering::Relaxed);
        self.rx_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Counts `packets` sent, of `bytes` in all.
    pub fn sent(&self, packets: u64, bytes: u64) {
        self.tx_packets.fetch_add(packets, Ordering::Relaxed);
        self.tx_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Counts a packet that could not be sent: no way out, or a stack that
    /// refused it.
    pub fn send_failed(&self) {
        self.tx_errors.fetch_add(1, Ordering::Relaxed);
    }

    /// What they count now.
    pub fn get(&self) -> Counted {
        let load = |count: &AtomicU64| count.load(Ordering::Relaxed);
        Counted {
            rx_bytes: load(&self.rx_bytes),
            rx_packets: load(&self.rx_packets),
            rx_errors: load(&self.rx_errors),
            rx_dropped: load(&self.rx_dropped),
            tx_bytes: load(&self.tx_bytes),
            tx_packets: load(&self.tx_packets),
            tx_errors: load(&self.tx_errors),
            tx_dropped: load(&self.tx_dropped),
        }
    }
}

/// One of a space's places on a segment: its link.
pub struct Place {
    segment: SegmentRef,
    /// The stack its sockets are on: its segment's, or its LAN port's.
    interface: Arc<Interface, Kmalloc>,
    /// Its LAN port, on a LAN segment.
    lan: Option<PlaceLan>,
    /// Its link's number and name.
    index: u32,
    name: TextBuf<16>,
    /// Its addresses: unspecified for none, on a LAN segment.
    v4: Ipv4Address,
    v6: Ipv6Address,
    /// The metric of its default route.
    metric: u32,
    /// Whether it gives the space a default route.
    default: bool,
    /// Whether the space is the segment's name server, at the gateway's
    /// addresses, and not one of its members.
    serves_names: bool,
    /// Its static routes, at most [`ROUTES_MAX`]: replaced whole, never
    /// grown under the lock.
    routes: Vec<StaticRoute, Kmalloc>,
    counters: CountersRef,
}

/// A place's LAN port (ADR 0944).
#[derive(Clone, Copy)]
struct PlaceLan {
    port: PortId,
    mac: [u8; 6],
    /// Its prefixes: the segment's, with a DHCP lease's IPv4 one.
    prefixes: Prefixes,
    /// The routers its routes go through.
    gateway_v4: Option<Ipv4Address>,
    gateway_v6: Option<Ipv6Address>,
}

/// A space's places, in the order of their links' numbers.
struct Places {
    /// With room for [`PLACES_MAX`], made with the space.
    list: Vec<Place, Kmalloc>,
    /// The number the next place's link takes.
    next: u32,
}

/// What a space is on the segment it joins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// One of its members, at the addresses asked for, or for none the next
    /// free hosts of its prefixes.
    Member(Option<Ipv4Address>, Option<Ipv6Address>),
    /// Its name server (ADR 0643), at the gateway's addresses, which takes
    /// what the members send to the gateway's port 53 and nothing else of
    /// the gateway's. It is no member: it takes no member's host and is not
    /// counted among the [`MEMBERS_MAX`]. Its place gives no route.
    NameServer,
}

/// The place a space asks for on a segment.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// What the space is there.
    pub role: Role,
    /// Its link's name, or for none `eth` and the lowest number no link of
    /// the space has.
    pub name: Option<&'a [u8]>,
    /// The metric of its default route, or for none [`METRIC_BASE`] and
    /// the number of its `eth` name.
    pub metric: Option<u32>,
    /// Whether it gives the space a default route.
    pub default: bool,
    /// On a macvlan segment, its link's MAC address, or for none one made
    /// at random, locally administered, as Linux makes one.
    pub mac: Option<[u8; 6]>,
}

impl Request<'_> {
    /// What `join_segment` asks for: a member's place at `v4` and `v6`, as
    /// `eth` and the next number, with its default route.
    pub fn member(v4: Option<Ipv4Address>, v6: Option<Ipv6Address>) -> Request<'static> {
        Request { role: Role::Member(v4, v6), name: None, metric: None, default: true, mac: None }
    }

    /// What `serve_names` asks for.
    pub fn name_server() -> Request<'static> {
        Request { role: Role::NameServer, name: None, metric: None, default: false, mac: None }
    }
}

/// A copy of one of a space's places, taken out of its lock.
#[derive(Clone)]
pub struct Where {
    /// The stack of the segment, or of its LAN port.
    pub interface: Arc<Interface, Kmalloc>,
    /// Its link's number and name.
    pub index: u32,
    pub link: TextBuf<16>,
    /// The space's addresses there: unspecified for none, on a LAN
    /// segment.
    pub v4: Ipv4Address,
    pub v6: Ipv6Address,
    /// Its prefixes: the segment's, or a DHCP lease's.
    pub prefixes: Prefixes,
    /// The gateways its routes go through: a segment's inside the
    /// machine, or the network's routers on a LAN segment.
    pub gateway_v4: Option<Ipv4Address>,
    pub gateway_v6: Option<Ipv6Address>,
    /// On a LAN segment, its mode, its link's MAC address, and whether
    /// its IPv4 address comes from DHCP.
    pub lan: Option<(LanMode, [u8; 6], bool)>,
    /// The segment's name.
    pub segment: TextBuf<16>,
    /// Whether the segment is internal, with no way out.
    pub internal: bool,
    /// The metric of its default route.
    pub metric: u32,
    /// Whether it gives the space a default route.
    pub default: bool,
    /// Its link's MTU.
    pub mtu: u32,
    /// How many static routes it has.
    pub routes: usize,
    /// Whether the space is the segment's name server, at the gateway's
    /// addresses.
    pub serves_names: bool,
    /// What its link sent and received.
    pub counters: CountersRef,
}

impl Where {
    /// Whether it has an IPv4 address.
    pub fn has_v4(&self) -> bool {
        !self.v4.is_unspecified()
    }

    /// Whether it has an IPv6 address.
    pub fn has_v6(&self) -> bool {
        !self.v6.is_unspecified()
    }

    /// What its link sent and received: its LAN port's stack's count of
    /// frames, or what the space's sockets counted through it.
    pub fn counted(&self) -> Counted {
        if self.lan.is_none() {
            return self.counters.get();
        }
        self.interface.stack.lock().counters().into()
    }

    /// The space's address there of the version `to` is of.
    pub fn address_for(&self, to: IpAddress) -> IpAddress {
        match to {
            IpAddress::Ipv4(_) => IpAddress::Ipv4(self.v4),
            IpAddress::Ipv6(_) => IpAddress::Ipv6(self.v6),
        }
    }

    /// Whether `address` is the space's there.
    pub fn owns(&self, address: IpAddress) -> bool {
        subnet::own_on_segment(address, self.v4, self.v6)
    }
}

/// What a space published: its sockets that serve `container` take what
/// the machine's `host` port gets.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Which publication it is, for those that serve it to tell it by.
    pub id: u64,
    pub protocol: Protocol,
    pub host: u16,
    pub container: u16,
    /// The machine's address it is for; the unspecified one of a family
    /// for all of that family's, and none for all of them.
    pub address: Option<IpAddress>,
}

impl Entry {
    /// The one address it is for, if it is for one, and the versions of IP
    /// it is for.
    pub fn serves(&self) -> (Option<IpAddress>, Versions) {
        let versions = match self.address {
            None => Versions::Both,
            Some(IpAddress::Ipv4(_)) => Versions::Ipv4,
            Some(IpAddress::Ipv6(_)) => Versions::Ipv6,
        };
        (self.address.filter(|address| !address.is_unspecified()), versions)
    }
}

/// A publication and the machine's port it holds.
struct Published {
    entry: Entry,
    #[expect(dead_code, reason = "held to keep the machine's port taken")]
    held: Option<super::ports::Held>,
}

/// A network space.
pub struct NetworkSpace {
    /// Its id, which a Linux program's `/proc/self/ns/net` shows.
    id: u64,
    /// The real user of the capability it was made from.
    owner: u32,
    /// How many spaces it was made below, one inside the other: 0 for one
    /// made in the machine's. A number, not the space above: a space holds
    /// none, so that the end of the last process in one frees that one
    /// alone, however many were made on the way to it.
    level: u32,
    /// What its sockets may use of the machine: the rights and ports of
    /// the capability it was made from.
    authority: Authority,
    /// Its `lo`.
    loopback: Arc<Interface, Kmalloc>,
    /// Whether `lo` is up: one `make_space` made is, and one `unshare`
    /// made is not, as Linux's.
    up: AtomicBool,
    /// Its places, at most [`PLACES_MAX`].
    places: Mutex<Places>,
    ports: Arc<Tables, Kmalloc>,
    published: Mutex<Vec<Published, Kmalloc>>,
    /// Its sockets that listen or are bound to a UDP port, which
    /// [`publish`] gives its pools and parts to.
    hosted: Mutex<Vec<Weak<InetSocket, Kmalloc>, Kmalloc>>,
    settings: Mutex<Settings>,
    /// Whether it is quiet ([`NetworkSpace::set_quiet`], ADR 0958).
    quiet: AtomicBool,
    /// Held while it is quieted or let speak, and while a place it joined
    /// is quieted with it, so that every place is as the space is.
    quieting: Mutex<()>,
}

/// A segment of a person's: its prefixes, its stack, and its members.
pub struct Segment {
    owner: u32,
    name: TextBuf<16>,
    /// Its prefixes; on a LAN segment, the IPv4 one stands for none on a
    /// segment whose members take theirs from DHCP, and the IPv6 one on a
    /// segment with no IPv6 ([`LanMade`]).
    prefixes: Prefixes,
    made: Made,
    /// Its stack, inside the machine: none for a LAN segment, whose
    /// members' places each have their own.
    interface: Option<Arc<Interface, Kmalloc>>,
    members: Mutex<Members>,
}

/// The spaces on a segment.
struct Members {
    /// Its members, each at its own hosts of the prefixes.
    list: Vec<Member, Kmalloc>,
    /// The id of the space that is its name server, if one is.
    name_server: Option<u64>,
}

impl AsMut<Vec<Member, Kmalloc>> for Members {
    fn as_mut(&mut self) -> &mut Vec<Member, Kmalloc> {
        &mut self.list
    }
}

/// A space that is on a segment, and its addresses there: unspecified for
/// none, on a LAN segment.
struct Member {
    v4: Ipv4Address,
    v6: Ipv6Address,
    space: Weak<NetworkSpace, Kmalloc>,
}

impl Member {
    /// Whether it is `space`'s, which is on a segment once at most.
    fn is_of(&self, space: &NetworkSpace) -> bool {
        ptr::eq(self.space.as_ptr(), space)
    }
}

/// A name a segment may have: 1 to 15 bytes of letters, digits, `.`, `_`
/// and `-`.
fn name_ok(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name.iter().all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// How many spaces lie one below another at most, the machine's not
/// counted, as many as user maps do.
pub const LEVELS_MAX: u32 = 32;

/// Makes a space with `authority` for the user `owner`, `level` spaces
/// below the machine's ([`NetworkSpace::level`]), with its `lo` up or down.
///
/// # Errors
///
/// no_memory; no_room for a space [`LEVELS_MAX`] spaces deep already.
pub fn make(authority: Authority, owner: u32, level: u32, up: bool) -> Result<SpaceRef, Status> {
    if level >= LEVELS_MAX {
        return Err(error(Kernel::NoRoom));
    }
    let no_memory = error(Kernel::NoMemory);
    let loopback = super::space_loopback().ok_or(no_memory)?;
    let ports = super::ports::new_tables().ok_or(no_memory)?;
    let mut published = Vec::new_in(kmalloc());
    published.try_reserve_exact(PUBLISHED_MAX).map_err(|_| no_memory)?;
    let mut places = Vec::new_in(kmalloc());
    places.try_reserve_exact(PLACES_MAX).map_err(|_| no_memory)?;
    let space = NetworkSpace {
        id: crate::user::memberships::next_id(),
        owner,
        level,
        authority,
        loopback,
        up: AtomicBool::new(up),
        places: Mutex::new(Places { list: places, next: LO_INDEX + 1 }),
        ports,
        published: Mutex::new(published),
        hosted: Mutex::new(Vec::new_in(kmalloc())),
        settings: Mutex::new(Settings::DEFAULT),
        quiet: AtomicBool::new(false),
        quieting: Mutex::new(()),
    };
    let space = Arc::try_new_in(space, kmalloc()).map_err(|_| no_memory)?;
    info!(
        "Net: made network space {} for user {} at level {}, lo {}",
        space.id,
        space.owner,
        space.level,
        up_name(up)
    );
    Ok(space)
}

fn up_name(up: bool) -> &'static str {
    if up { "up" } else { "down" }
}

/// What a segment is made with besides its prefixes (radix-network(2)'s
/// `make_segment`, ADR 0943).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// No way out: its members reach one another and port 53 of the
    /// gateway, its name server's, and nothing of the machine or beyond.
    pub internal: bool,
    /// Its links' MTU, [`SEGMENT_MTU_MIN`] to [`SEGMENT_MTU_MAX`].
    pub mtu: u32,
    /// On a LAN segment (ADR 0944), how it is on the machine's network.
    pub lan: Option<LanMade>,
}

impl Made {
    /// What `open_segment` makes a segment with.
    pub const DEFAULT: Made = Made { internal: false, mtu: SEGMENT_MTU as u32, lan: None };
}

/// How a LAN segment is on the machine's network (ADR 0944).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanMade {
    /// The machine's interface it is on, by its number: a card, a VLAN
    /// or a bridge.
    pub parent: usize,
    pub mode: LanMode,
    /// Whether its members take their IPv4 addresses from the network's
    /// DHCP server, on macvlan alone.
    pub dhcp: bool,
    /// Whether it has an IPv6 prefix.
    pub v6: bool,
    /// The network's routers, which its members' default routes go
    /// through.
    pub gateway_v4: Option<Ipv4Address>,
    pub gateway_v6: Option<Ipv6Address>,
}

/// The segment of `owner`'s called `name`, which it makes if there is none:
/// of the prefixes given, or for none the live segment's, or the default
/// ones for a new one; and with `made`, which a live one must have, or for
/// none as `open_segment` makes one, or as the live one is.
///
/// # Errors
///
/// invalid_argument for a name that is not one, prefixes that a segment
/// may not have, or ones or options that differ from a live segment's;
/// no_memory.
pub fn open_segment(
    owner: u32,
    name: &[u8],
    v4: Option<Ipv4Cidr>,
    v6: Option<Ipv6Cidr>,
    made: Option<Made>,
) -> Result<SegmentRef, Status> {
    let invalid = error(Kernel::InvalidArgument);
    if !name_ok(name) {
        return Err(invalid);
    }
    let name = core::str::from_utf8(name).map_err(|_| invalid)?;
    let mut text = TextBuf::<16>::new();
    text.push_str(name);
    let wanted = match (v4, v6) {
        (None, None) => None,
        (v4, v6) => Some(
            Prefixes::new(v4.unwrap_or(subnet::DEFAULT_V4), v6.unwrap_or(subnet::DEFAULT_V6))
                .ok_or(invalid)?,
        ),
    };
    let found = |list: &mut Vec<Weak<Segment, Kmalloc>, Kmalloc>| {
        list.retain(|segment| segment.strong_count() > 0);
        for segment in list.iter().filter_map(Weak::upgrade) {
            if segment.owner != owner || segment.name.as_str() != name {
                continue;
            }
            // A prefix given must be the live one's, and so must options.
            let differs = wanted.is_some_and(|wanted| {
                (v4.is_some() && wanted.v4() != segment.prefixes.v4())
                    || (v6.is_some() && wanted.v6() != segment.prefixes.v6())
            });
            let other = made.is_some_and(|made| made != segment.made);
            return if differs || other { Err(invalid) } else { Ok(Some(segment)) };
        }
        Ok(None)
    };
    if let Some(segment) = found(&mut SEGMENTS.lock())? {
        return Ok(segment);
    }
    // No segment of that name: made with no lock held, and added if no one
    // else added one meanwhile, which the hold that adds it looks for.
    let prefixes = wanted.unwrap_or(Prefixes::DEFAULT);
    let made = made.unwrap_or(Made::DEFAULT);
    let mtu = usize::try_from(made.mtu).map_err(|_| invalid)?;
    if !(SEGMENT_MTU_MIN..=SEGMENT_MTU_MAX).contains(&mtu) {
        return Err(invalid);
    }
    let interface = match made.lan {
        None => Some(super::segment_stack(name, prefixes, mtu).ok_or(error(Kernel::NoMemory))?),
        Some(_) => None,
    };
    // Its list of members has room made as they come.
    let members = Mutex::new(Members { list: Vec::new_in(kmalloc()), name_server: None });
    let segment = Segment { owner, name: text, prefixes, made, interface, members };
    let segment = Arc::try_new_in(segment, kmalloc()).map_err(|_| error(Kernel::NoMemory))?;
    loop {
        let mut list = SEGMENTS.lock();
        if let Some(other) = found(&mut list)? {
            return Ok(other);
        }
        if list.push_within_capacity(Arc::downgrade(&segment)).is_ok() {
            break;
        }
        drop(list);
        make_room(&SEGMENTS, usize::MAX).map_err(|()| error(Kernel::NoMemory))?;
    }
    match made.lan {
        Some(lan) => {
            let parent = super::numbered(lan.parent).map_or("?", |parent| parent.name.as_str());
            let dhcp = if lan.dhcp { ", addresses by DHCP" } else { "" };
            info!(
                "Net: made {} segment {name} on {parent} for user {owner}, MTU {}{dhcp}",
                mode_name(lan.mode),
                made.mtu
            );
        }
        None => {
            let kind = if made.internal { "internal " } else { "" };
            info!("Net: made {kind}segment {name} for user {owner}, MTU {}", made.mtu);
        }
    }
    Ok(segment)
}

impl Segment {
    /// Its name.
    pub fn name(&self) -> &str {
        self.name.as_str()
    }
}

/// What a LAN segment's mode is called, as `ip link` names Linux's.
fn mode_name(mode: LanMode) -> &'static str {
    match mode {
        LanMode::Bridge => "macvlan bridge",
        LanMode::Private => "macvlan private",
        LanMode::Vepa => "macvlan vepa",
        LanMode::L2 => "ipvlan l2",
        LanMode::L3 => "ipvlan l3",
    }
}

/// Why [`join`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinError {
    /// The space would be the name server of a segment of another user's.
    NotOwner,
    /// The space is on the segment already, or has a link of the name.
    Exists,
    /// An address asked for is taken, or is the gateway's, or the space's
    /// own on another place; or the segment has a name server already.
    Occupied,
    /// An address asked for is not a host of the prefix, or the link's
    /// name is not one.
    Invalid,
    /// The segment has no free host, or [`MEMBERS_MAX`] members, or the
    /// space has [`PLACES_MAX`] places.
    NoRoom,
    /// No memory.
    NoMemory,
    /// A name server on a LAN segment, whose network has its own.
    WrongKind,
}

impl JoinError {
    /// The status it is.
    pub fn status(self) -> Status {
        match self {
            JoinError::NotOwner => error(Kernel::MissingRights),
            JoinError::Exists => File::Exists.status(0),
            JoinError::Occupied => error(Kernel::Occupied),
            JoinError::Invalid => error(Kernel::InvalidArgument),
            JoinError::NoRoom => error(Kernel::NoRoom),
            JoinError::NoMemory => error(Kernel::NoMemory),
            JoinError::WrongKind => error(Kernel::WrongKind),
        }
    }
}

/// Why a setting was not read or changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingError {
    /// It is not one.
    NotFound,
    /// The value is not one it takes.
    Invalid,
}

/// The most addresses of `lo` in all, its own two and those given it: as
/// many as radix-network-space(2)'s `links` lists.
pub const LO_GIVEN_MAX: usize = 4;
/// How many addresses `lo` has of each version of IP at most: its own and
/// those given it, and the gateway's of each segment the space is the name
/// server of. Its stack holds as many of both.
const LO_ADDRESSES: usize = LO_GIVEN_MAX + NAME_SERVER_PLACES_MAX;

/// The most segments a space is the name server of: each puts the
/// gateway's two addresses on its `lo`, whose stack holds 16 with its own
/// and those given it.
const NAME_SERVER_PLACES_MAX: usize = 4;

/// The name of a place's link, if `name` is one: 1 to [`LINK_NAME_MAX`]
/// bytes of text with no `/`, white space or NUL, and not `lo`, as Linux's
/// `dev_valid_name` takes one.
fn link_name(name: &[u8]) -> Option<TextBuf<16>> {
    let bad = |b: &u8| *b == b'/' || *b == 0 || b.is_ascii_whitespace();
    if name.is_empty() || name.len() > LINK_NAME_MAX || name.iter().any(bad) || name == b"lo" {
        return None;
    }
    let mut text = TextBuf::<16>::new();
    text.push_str(core::str::from_utf8(name).ok()?);
    Some(text)
}

/// `eth` and the lowest number no link of `places` has, and the number.
fn next_eth(places: &[Place]) -> (TextBuf<16>, u32) {
    // At most PLACES_MAX names are taken, so one of the first PLACES_MAX
    // + 1 numbers is free.
    let mut number = 0;
    loop {
        let mut text = TextBuf::<16>::new();
        let _ = core::fmt::write(&mut text, format_args!("eth{number}"));
        if !places.iter().any(|place| place.name.as_str() == text.as_str())
            || number > PLACES_MAX as u32
        {
            return (text, number);
        }
        number += 1;
    }
}

/// Gives `space` a place on `segment` as `asked` says, and returns its
/// link's number.
///
/// # Errors
///
/// See [`JoinError`].
pub fn join(space: &SpaceRef, segment: &SegmentRef, asked: &Request) -> Result<u32, JoinError> {
    let index = join_place(space, segment, asked)?;
    // A place a quiet space joins is quiet from the start (ADR 0958).
    let quieting = space.quieting.lock();
    if space.is_quiet()
        && let Some(place) = space.places().find(|place| place.index == index)
        && !hush(
            &place.interface,
            place.lan.is_some(),
            place.serves_names,
            place.v4,
            place.v6,
            true,
        )
    {
        drop(quieting);
        leave(space, index);
        return Err(JoinError::NoRoom);
    }
    Ok(index)
}

/// Joins `space` to `segment` as `asked`, as [`join`] does, but for the
/// quiet.
fn join_place(space: &SpaceRef, segment: &SegmentRef, asked: &Request) -> Result<u32, JoinError> {
    // A name server answers every member's questions about names: only its
    // owner's space may, not one of another person's who was given the
    // segment's capability.
    if asked.role == Role::NameServer && space.owner != segment.owner {
        return Err(JoinError::NotOwner);
    }
    let name = match asked.name {
        Some(name) => Some(link_name(name).ok_or(JoinError::Invalid)?),
        None => None,
    };
    if let Some(lan) = segment.made.lan {
        return join_lan(space, segment, asked, lan, name.as_ref());
    }
    // A link inside the machine has no MAC address.
    if asked.mac.is_some() {
        return Err(JoinError::Invalid);
    }
    let Some(interface) = segment.interface.clone() else { return Err(JoinError::Invalid) };
    // What the place counts is made first, with no lock held.
    let counters =
        Arc::try_new_in(LinkCounters::default(), kmalloc()).map_err(|_| JoinError::NoMemory)?;
    loop {
        // Room for a member is made first, with no lock held: nothing
        // allocates under `places`. A name server is no member and needs
        // none.
        if matches!(asked.role, Role::Member(..)) {
            make_room(&segment.members, MEMBERS_MAX).map_err(|()| JoinError::NoMemory)?;
        }
        let named = Named { name: name.clone(), metric: asked.metric, default: asked.default };
        match join_once(space, segment, &interface, asked.role, &named, &counters) {
            Ok(index) => return Ok(index),
            Err(Some(err)) => return Err(err),
            // Another space took the room that was made: made again.
            Err(None) => {}
        }
    }
}

/// What a place is called and routes, as [`join`] asks.
struct Named {
    name: Option<TextBuf<16>>,
    metric: Option<u32>,
    default: bool,
}

/// The name and metric of a new place among `list`, `space`'s places on
/// segments other than `segment`, as `named` asks: Exists if the space is
/// on the segment or has a link of the name, NoRoom if it has
/// [`PLACES_MAX`] places.
fn name_place(
    list: &[Place],
    segment: &SegmentRef,
    named: &Named,
) -> Result<(TextBuf<16>, u32), JoinError> {
    if list.iter().any(|place| Arc::ptr_eq(&place.segment, segment))
        || named
            .name
            .as_ref()
            .is_some_and(|name| list.iter().any(|place| place.name.as_str() == name.as_str()))
    {
        return Err(JoinError::Exists);
    }
    if list.len() >= PLACES_MAX {
        return Err(JoinError::NoRoom);
    }
    Ok(match named.name.clone() {
        Some(name) => (name, named.metric.unwrap_or(METRIC_BASE)),
        None => {
            let (name, number) = next_eth(list);
            (name, named.metric.unwrap_or(METRIC_BASE.saturating_add(number)))
        }
    })
}

/// The space's addresses on its places in `list`: each address leads to
/// one place, and is not taken again on another.
fn own_addresses(
    list: &[Place],
) -> ([Option<Ipv4Address>; PLACES_MAX], [Option<Ipv6Address>; PLACES_MAX]) {
    let mut own4 = [None; PLACES_MAX];
    let mut own6 = [None; PLACES_MAX];
    for ((v4, v6), place) in own4.iter_mut().zip(own6.iter_mut()).zip(list) {
        *v4 = Some(place.v4).filter(|v4| !v4.is_unspecified());
        *v6 = Some(place.v6).filter(|v6| !v6.is_unspecified());
    }
    (own4, own6)
}

/// [`join`], once: `Err(None)` if the list of members had no room left for
/// one more. Never inlined, as [`join_lan`] is not.
#[inline(never)]
fn join_once(
    space: &SpaceRef,
    segment: &SegmentRef,
    interface: &Arc<Interface, Kmalloc>,
    role: Role,
    named: &Named,
    counters: &CountersRef,
) -> Result<u32, Option<JoinError>> {
    let mut places = space.places.lock();
    let list = &places.list;
    let (name, metric) = name_place(list, segment, named)?;
    let (own4, own6) = own_addresses(list);
    let (v4, v6) = {
        let mut members = segment.members.lock();
        match role {
            Role::Member(v4, v6) => {
                members.admit(space, segment.prefixes, (v4, v6), (&own4, &own6))?
            }
            Role::NameServer => {
                let (v4, v6) = (segment.prefixes.gateway_v4(), segment.prefixes.gateway_v6());
                if list.iter().filter(|place| place.serves_names).count() >= NAME_SERVER_PLACES_MAX
                {
                    return Err(Some(JoinError::NoRoom));
                }
                if members.name_server.is_some()
                    || own4.contains(&Some(v4))
                    || own6.contains(&Some(v6))
                {
                    return Err(Some(JoinError::Occupied));
                }
                members.name_server = Some(space.id);
                (v4, v6)
            }
        }
    };
    // The segment's stack holds the gateway's addresses alone and takes
    // every packet: a member's addresses are on its sockets there, which
    // are bound to them, and what the space sends to them goes through the
    // segment's stack back to it, as to another member. A name server's
    // are the gateway's, which are on its own `lo` too, so that what it
    // sends to the gateway stays there and is not carried to the machine.
    let serves_names = role == Role::NameServer;
    if serves_names {
        space.lo_add(Some(Ipv4Cidr::new(v4, 32)), Some(Ipv6Cidr::new(v6, 128)));
    }
    let index = places.next;
    places.next = index.saturating_add(1);
    let place = Place {
        segment: segment.clone(),
        interface: interface.clone(),
        lan: None,
        index,
        name,
        v4,
        v6,
        metric,
        default: named.default && !serves_names,
        serves_names,
        routes: Vec::new_in(kmalloc()),
        counters: counters.clone(),
    };
    let link = place.name.clone();
    // Room for PLACES_MAX was made with the space, and fewer are there.
    let _ = places.list.push_within_capacity(place);
    drop(places);
    let segment = segment.name();
    if serves_names {
        info!(
            "Net: network space {} serves the names of segment {segment} at {v4}, {v6}, as \
             {link} ({index})",
            space.id
        );
    } else {
        info!(
            "Net: network space {} joined segment {segment} as {link} ({index}) at {v4}, {v6}, \
             metric {metric}",
            space.id
        );
    }
    Ok(index)
}

/// The DHCP client's port, which a place on a LAN segment waiting for its
/// lease takes datagrams on (ADR 0944).
pub const DHCP_CLIENT_PORT: u16 = 68;
/// The DHCP server's port, the one such a place sends to.
pub const DHCP_SERVER_PORT: u16 = 67;

/// The machine's own addresses on `parent`, as many as a stack has.
fn parent_addresses(parent: &Interface) -> [Option<IpAddress>; IFACE_MAX_ADDR_COUNT] {
    let mut own = [None; IFACE_MAX_ADDR_COUNT];
    let stack = parent.stack.lock();
    let v4 = stack.ipv4_addresses().map(|cidr| IpAddress::Ipv4(cidr.address()));
    let v6 = stack.ipv6_addresses().map(|cidr| IpAddress::Ipv6(cidr.address()));
    for (slot, address) in own.iter_mut().zip(v4.chain(v6)) {
        *slot = Some(address);
    }
    own
}

/// [`join`] on a LAN segment (ADR 0944): the place's port and its stack,
/// on a thread of its own, are made first, with no lock held, and taken
/// away again if the space cannot join. Never inlined, or [`join`]'s frame
/// would hold the values of both ways, beneath the stack this one builds
/// (ADR 0058).
#[inline(never)]
fn join_lan(
    space: &SpaceRef,
    segment: &SegmentRef,
    asked: &Request,
    lan: LanMade,
    name: Option<&TextBuf<16>>,
) -> Result<u32, JoinError> {
    let Role::Member(v4, v6) = asked.role else { return Err(JoinError::WrongKind) };
    if !lan.mode.is_macvlan() && asked.mac.is_some() {
        return Err(JoinError::Invalid);
    }
    // The prefix of a segment whose members take their IPv4 addresses from
    // DHCP is the lease's; one of IPv6 the segment has none of is none.
    if (lan.dhcp && v4.is_some()) || (!lan.v6 && v6.is_some()) {
        return Err(JoinError::Invalid);
    }
    let parent =
        super::numbered(lan.parent).filter(|parent| !parent.gone()).ok_or(JoinError::Invalid)?;
    let own = parent_addresses(parent);
    let parent_mac = parent.stack.lock().mac().ok_or(JoinError::Invalid)?.0;
    let mac = match (lan.mode.is_macvlan(), asked.mac) {
        (false, _) => parent_mac,
        (true, Some(mac)) => mac,
        (true, None) => {
            let mut random = [0u8; 6];
            radix_random::fill(&mut random);
            radix_nic::local_mac(random)
        }
    };
    let counters =
        Arc::try_new_in(LinkCounters::default(), kmalloc()).map_err(|_| JoinError::NoMemory)?;
    let mtu = usize::try_from(segment.made.mtu).unwrap_or(SEGMENT_MTU).min(SEGMENT_MTU);
    let port = links::add_port(lan.parent, parent_mac, lan.mode, mac, mtu);
    let port = port.map_err(|err| match err {
        LinkError::Taken => JoinError::Occupied,
        LinkError::NoRoom => JoinError::NoRoom,
        LinkError::NoMemory => JoinError::NoMemory,
        _ => JoinError::Invalid,
    })?;
    let link = links::Lan { id: port, mac };
    let interface = super::lan_stack(segment.name(), link, mtu);
    let Some(interface) = interface.filter(|interface| super::start_port(port, interface)) else {
        links::remove_port(port);
        return Err(JoinError::NoMemory);
    };
    let place_lan = PlaceLan {
        port,
        mac,
        prefixes: segment.prefixes,
        gateway_v4: lan.gateway_v4,
        gateway_v6: lan.gateway_v6,
    };
    let joined = loop {
        if let Err(()) = make_room(&segment.members, MEMBERS_MAX) {
            break Err(JoinError::NoMemory);
        }
        let named = Named { name: name.cloned(), metric: asked.metric, default: asked.default };
        // The machine's own on the parent, and those of the ipvlan ports
        // there, of other segments too, which the frames for them go to
        // alone.
        let taken =
            |address| own.contains(&Some(address)) || links::is_port_address(lan.parent, address);
        let ask = Wanted { v4, v6, taken: &taken };
        match join_lan_once(space, segment, &interface, place_lan, &ask, &named, &counters) {
            Ok(joined) => break Ok(joined),
            Err(Some(err)) => break Err(err),
            // Another space took the room that was made: made again.
            Err(None) => {}
        }
    };
    let (index, v4, v6) = match joined {
        Ok(joined) => joined,
        Err(err) => {
            links::remove_port(port);
            interface.go();
            return Err(err);
        }
    };
    let routes = [None; ROUTES_MAX];
    if !set_up_port(&interface, &place_lan, (v4, v6), asked.default, &routes) {
        // Another space's port took one of them meanwhile.
        leave(space, index);
        return Err(JoinError::Occupied);
    }
    announce(lan.parent, port);
    info!(
        "Net: network space {} joined segment {} ({}) as its link {index} at {}, {}, MAC \
         {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        space.id,
        segment.name(),
        mode_name(lan.mode),
        Shown(v4.map(IpAddress::Ipv4)),
        Shown(v6.map(IpAddress::Ipv6)),
        mac[0],
        mac[1],
        mac[2],
        mac[3],
        mac[4],
        mac[5],
    );
    Ok(index)
}

/// An address in the log, or that there is none.
struct Shown(Option<IpAddress>);

impl core::fmt::Display for Shown {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(address) => write!(f, "{address}"),
            None => f.write_str("no address"),
        }
    }
}

/// The addresses a space asks for on a LAN segment, and which there are
/// taken by what is no member of it.
struct Wanted<'a> {
    v4: Option<Ipv4Address>,
    v6: Option<Ipv6Address>,
    taken: &'a dyn Fn(IpAddress) -> bool,
}

/// [`join_lan`], once: the place's link's number and its addresses, or
/// `Err(None)` if the list of members had no room left for one more.
fn join_lan_once(
    space: &SpaceRef,
    segment: &SegmentRef,
    interface: &Arc<Interface, Kmalloc>,
    lan: PlaceLan,
    wanted: &Wanted<'_>,
    named: &Named,
    counters: &CountersRef,
) -> Result<(u32, Option<Ipv4Address>, Option<Ipv6Address>), Option<JoinError>> {
    let Some(made) = segment.made.lan else { return Err(Some(JoinError::Invalid)) };
    let mut places = space.places.lock();
    let list = &places.list;
    let (name, metric) = name_place(list, segment, named)?;
    let (own4, own6) = own_addresses(list);
    let (v4, v6) = {
        let mut members = segment.members.lock();
        members.admit_lan(space, segment.prefixes, made, wanted, (&own4, &own6))?
    };
    let index = places.next;
    places.next = index.saturating_add(1);
    let place = Place {
        segment: segment.clone(),
        interface: interface.clone(),
        lan: Some(lan),
        index,
        name,
        v4: v4.unwrap_or(Ipv4Address::UNSPECIFIED),
        v6: v6.unwrap_or(Ipv6Address::UNSPECIFIED),
        metric,
        default: named.default,
        serves_names: false,
        routes: Vec::new_in(kmalloc()),
        counters: counters.clone(),
    };
    // Room for PLACES_MAX was made with the space, and fewer are there.
    let _ = places.list.push_within_capacity(place);
    Ok((index, v4, v6))
}

/// Gives the stack of a LAN port, `lan`'s, its addresses `v4` and `v6`,
/// with their prefixes, a default route through the network's routers if
/// it gives the space one, and `routes`, its static routes; and tells
/// `links` which addresses its frames are for. Called with no lock of the
/// space's held. False if they are another ipvlan port's.
fn set_up_port(
    interface: &Interface,
    lan: &PlaceLan,
    (v4, v6): (Option<Ipv4Address>, Option<Ipv6Address>),
    default: bool,
    routes: &[Option<(IpCidr, IpAddress)>; ROUTES_MAX],
) -> bool {
    let (table, count) = route_table(routes);
    {
        let mut stack = interface.stack.lock();
        let v4_cidr = v4.map(|v4| Ipv4Cidr::new(v4, lan.prefixes.v4().prefix_len()));
        let gateway_v4 = lan.gateway_v4.filter(|_| default && v4.is_some());
        stack.configure(v4_cidr.as_slice(), gateway_v4);
        match v6 {
            Some(v6) => {
                let mut secret = [0u8; 16];
                radix_random::fill(&mut secret);
                // Its address is given; router advertisements on the
                // network give it neither addresses nor routes.
                let settings = ipv6::Settings { secret, autoconf: false, temporary: false };
                let cidr = Ipv6Cidr::new(v6, lan.prefixes.v6().prefix_len());
                let gateway_v6 = lan.gateway_v6.filter(|_| default);
                stack.configure_ipv6(Some(settings), &[cidr], gateway_v6);
            }
            None => stack.configure_ipv6(None, &[], None),
        }
        stack.set_static_routes(&table[..count]);
    }
    links::set_port_addresses(lan.port, v4, v6)
}

/// The routes of `routes`, packed at the front of the table, and how many
/// there are.
fn route_table(
    routes: &[Option<(IpCidr, IpAddress)>; ROUTES_MAX],
) -> ([(IpCidr, IpAddress); ROUTES_MAX], usize) {
    let none = Ipv4Address::UNSPECIFIED;
    let mut table = [(IpCidr::Ipv4(Ipv4Cidr::new(none, 0)), IpAddress::Ipv4(none)); ROUTES_MAX];
    let mut count = 0;
    for (slot, route) in table.iter_mut().zip(routes.iter().flatten()) {
        *slot = *route;
        count += 1;
    }
    (table, count)
}

/// Has the LAN port `port`, on the interface numbered `parent`, announce
/// its addresses (ADR 0944), and the machine's stack there forget the MAC
/// addresses it knew of its neighbors: an address the port took may have
/// been another MAC address's, which a gratuitous ARP does not move in the
/// machine's own cache.
fn announce(parent: usize, port: PortId) {
    links::announce(port);
    if let Some(parent) = super::numbered(parent) {
        parent.stack.lock().forget_neighbors();
    }
}

impl Members {
    /// Adds `space` as a member at the addresses `wanted`, or for none the
    /// next free hosts of `prefixes` that are not among the space's `own`,
    /// and gives the addresses it took: `Err(None)` if the list has no
    /// room for it.
    fn admit(
        &mut self,
        space: &SpaceRef,
        prefixes: Prefixes,
        wanted: (Option<Ipv4Address>, Option<Ipv6Address>),
        own: (&[Option<Ipv4Address>], &[Option<Ipv6Address>]),
    ) -> Result<(Ipv4Address, Ipv6Address), Option<JoinError>> {
        let list = &mut self.list;
        list.retain(|member| member.space.strong_count() > 0);
        if list.len() >= MEMBERS_MAX {
            return Err(Some(JoinError::NoRoom));
        }
        let taken4 = |at| own.0.contains(&Some(at)) || list.iter().any(|m| m.v4 == at);
        let v4 = subnet::choose_v4(prefixes.v4(), wanted.0, taken4).map_err(chosen)?;
        let taken6 = |at| own.1.contains(&Some(at)) || list.iter().any(|m| m.v6 == at);
        let v6 = subnet::choose_v6(prefixes.v6(), wanted.1, taken6).map_err(chosen)?;
        let member = Member { v4, v6, space: Arc::downgrade(space) };
        list.push_within_capacity(member).map_err(|_| None)?;
        Ok((v4, v6))
    }

    /// Adds `space` as a member of a LAN segment of `prefixes`, made as
    /// `made` says, at the addresses `wanted`, or for none the first free
    /// hosts beside the network's routers and what is taken: none of IPv4
    /// on a segment whose members take theirs from DHCP, and none of IPv6
    /// on one with no IPv6.
    fn admit_lan(
        &mut self,
        space: &SpaceRef,
        prefixes: Prefixes,
        made: LanMade,
        wanted: &Wanted<'_>,
        own: (&[Option<Ipv4Address>], &[Option<Ipv6Address>]),
    ) -> Result<(Option<Ipv4Address>, Option<Ipv6Address>), Option<JoinError>> {
        let list = &mut self.list;
        list.retain(|member| member.space.strong_count() > 0);
        if list.len() >= MEMBERS_MAX {
            return Err(Some(JoinError::NoRoom));
        }
        let taken4 = |at| {
            own.0.contains(&Some(at))
                || list.iter().any(|m| m.v4 == at)
                || (wanted.taken)(IpAddress::Ipv4(at))
        };
        let v4 = if made.dhcp {
            None
        } else {
            let gateway = made.gateway_v4;
            Some(
                subnet::choose_v4_beside(prefixes.v4(), gateway, wanted.v4, taken4)
                    .map_err(chosen)?,
            )
        };
        let taken6 = |at| {
            own.1.contains(&Some(at))
                || list.iter().any(|m| m.v6 == at)
                || (wanted.taken)(IpAddress::Ipv6(at))
        };
        let v6 = if made.v6 {
            let gateway = made.gateway_v6;
            Some(
                subnet::choose_v6_beside(prefixes.v6(), gateway, wanted.v6, taken6)
                    .map_err(chosen)?,
            )
        } else {
            None
        };
        let member = Member {
            v4: v4.unwrap_or(Ipv4Address::UNSPECIFIED),
            v6: v6.unwrap_or(Ipv6Address::UNSPECIFIED),
            space: Arc::downgrade(space),
        };
        list.push_within_capacity(member).map_err(|_| None)?;
        Ok((v4, v6))
    }
}

/// Why an address was not taken, as [`join`] says it.
fn chosen(choice: Choice) -> Option<JoinError> {
    match choice {
        Choice::Outside => Some(JoinError::Invalid),
        Choice::Occupied => Some(JoinError::Occupied),
        Choice::NoRoom => Some(JoinError::NoRoom),
    }
}

/// Takes away `space`'s place whose link is numbered `index`, and has its
/// sockets that listen or are bound to a port let go of the segment's
/// stack, so that what is sent there to the addresses it had reaches
/// whatever space takes them next, and a name server that comes after it
/// gets port 53. False if it has no such place.
pub fn leave(space: &NetworkSpace, index: u32) -> bool {
    let taken = {
        let mut places = space.places.lock();
        let Some(at) = places.list.iter().position(|place| place.index == index) else {
            return false;
        };
        // In order: the list stays by number.
        places.list.remove(at)
    };
    let interface = taken.interface.clone();
    taken.depart(space);
    space.each_host(|socket| socket.leave_segment(&interface));
    true
}

/// Takes away every place of `space`'s, as [`leave`] takes each.
pub fn leave_all(space: &NetworkSpace) {
    loop {
        let first = space.places.lock().list.first().map(|place| place.index);
        match first {
            Some(index) => {
                leave(space, index);
            }
            None => return,
        }
    }
}

impl Place {
    /// A copy of it, as [`NetworkSpace::places`] gives it.
    fn copy(&self) -> Where {
        let segment = &self.segment;
        let (gateway_v4, gateway_v6) = match &self.lan {
            Some(lan) => (lan.gateway_v4, lan.gateway_v6),
            None => (Some(segment.prefixes.gateway_v4()), Some(segment.prefixes.gateway_v6())),
        };
        let lan = self.lan.as_ref().zip(segment.made.lan);
        Where {
            interface: self.interface.clone(),
            index: self.index,
            link: self.name.clone(),
            v4: self.v4,
            v6: self.v6,
            prefixes: self.prefixes(),
            gateway_v4,
            gateway_v6,
            lan: lan.map(|(lan, made)| (made.mode, lan.mac, made.dhcp)),
            segment: segment.name.clone(),
            internal: segment.made.internal,
            metric: self.metric,
            default: self.default,
            mtu: segment.made.mtu,
            routes: self.routes.len(),
            serves_names: self.serves_names,
            counters: self.counters.clone(),
        }
    }

    /// Its prefixes: its segment's, or with its DHCP lease's.
    fn prefixes(&self) -> Prefixes {
        self.lan.as_ref().map_or(self.segment.prefixes, |lan| lan.prefixes)
    }

    /// What routing knows of it, for a packet to `to`: a name server's
    /// place is on its segment at port 53 alone, and gives no route beyond
    /// it; a LAN place's default route needs a router of `to`'s version.
    fn routes<'a>(&'a self, prefixes: &'a Prefixes, to: IpAddress) -> PlaceRoutes<'a> {
        let routing = !self.serves_names;
        let router = self.lan.as_ref().is_none_or(|lan| match to {
            IpAddress::Ipv4(_) => lan.gateway_v4.is_some(),
            IpAddress::Ipv6(_) => lan.gateway_v6.is_some(),
        });
        PlaceRoutes {
            prefixes,
            metric: self.metric,
            default: self.default && routing && router,
            way_out: !self.segment.made.internal && routing,
            routes: if routing { &self.routes } else { &[] },
            has_v4: !self.v4.is_unspecified(),
            has_v6: !self.v6.is_unspecified(),
        }
    }

    /// Takes `space`'s addresses off its segment, and a name server's off
    /// its own `lo`, and a LAN place's port away: a name server's going
    /// gives the gateway's port 53 back to the machine's resolver.
    fn depart(self, space: &NetworkSpace) {
        let Place { segment, interface, lan, index, name, v4, v6, serves_names, .. } = self;
        // A segment's stack lets its addresses speak again.
        if space.is_quiet() {
            hush(&interface, lan.is_some(), serves_names, v4, v6, false);
        }
        {
            let mut members = segment.members.lock();
            if serves_names {
                members.name_server = None;
            } else {
                members.list.retain(|member| !member.is_of(space));
            }
        }
        if let Some(lan) = lan {
            links::remove_port(lan.port);
            interface.go();
        }
        if serves_names {
            space.lo_remove(v4, v6);
            info!(
                "Net: network space {} no longer serves the names of segment {}: its gateway \
                 carries port 53 to the machine's resolver again",
                space.id,
                segment.name()
            );
        } else {
            info!(
                "Net: network space {} left segment {}, {name} ({index})",
                space.id,
                segment.name()
            );
        }
    }
}

/// Quiets the stack of one of a space's places, with `on`, or lets it
/// speak (ADR 0958): a LAN port's (`own`), which is the space's alone,
/// whole; a segment's, which others share, from and to the space's
/// addresses there, `v4` and `v6`. A name server's place, at the gateway's
/// addresses, which every member asks, stays as it is. False, with
/// nothing changed, if the segment's stack keeps as many addresses quiet
/// as it can ([`radix_net::hush::HUSHED_MAX`]).
fn hush(
    interface: &Interface,
    own: bool,
    serves_names: bool,
    v4: Ipv4Address,
    v6: Ipv6Address,
    on: bool,
) -> bool {
    if serves_names {
        return true;
    }
    let mut stack = interface.stack.lock();
    let hush = stack.hush_mut();
    if own {
        hush.set_all(on);
        return true;
    }
    let addresses = [IpAddress::Ipv4(v4), IpAddress::Ipv6(v6)];
    let mut held = addresses.into_iter().filter(|address| !address.is_unspecified());
    if !on {
        held.for_each(|address| hush.remove(address));
        return true;
    }
    let before = *hush;
    if held.all(|address| hush.add(address)) {
        return true;
    }
    *hush = before;
    false
}

/// Where a packet from a space goes, and through which of its places.
#[derive(Clone)]
pub enum Routed {
    /// To its own `lo`.
    Loopback,
    /// To another member of the place's segment.
    Segment(Where),
    /// To the place's gateway, which takes it the way given, or for none,
    /// on an internal segment, refuses it.
    Gateway(Where, Option<GatewayWay>),
    /// Out through the machine's stacks, from the place's addresses: by its
    /// default route, or by a static route through its gateway.
    Outside(Where),
    /// Through a place on a LAN segment, on the network it is on (ADR
    /// 0944): its port's stack sends it to its neighbor, or through the
    /// router its routes give.
    Lan(Where),
    /// Nowhere: ENETUNREACH.
    Unreachable,
}

/// What a place that is not there routes: nothing.
const NO_PLACE: PlaceRoutes<'static> = PlaceRoutes {
    prefixes: &Prefixes::DEFAULT,
    metric: u32::MAX,
    default: false,
    way_out: false,
    routes: &[],
    has_v4: false,
    has_v6: false,
};

/// Where a packet to `to`, at its `port`, from `space` goes (ADRs 0638,
/// 0943): the place is chosen by `subnet::route` and copied in one hold of
/// the space's `places`, under which the segment's `members` is taken to
/// ask whether the segment has a name server, for port 53 alone, and its
/// `lo`'s stack to ask whether `to` is its own.
pub fn route(space: &NetworkSpace, to: IpAddress, port: u16) -> Routed {
    let places = space.places.lock();
    let mut prefixes = [Prefixes::DEFAULT; PLACES_MAX];
    for (entry, place) in prefixes.iter_mut().zip(&places.list) {
        *entry = place.prefixes();
    }
    let mut table = [NO_PLACE; PLACES_MAX];
    for ((entry, place), prefixes) in table.iter_mut().zip(&places.list).zip(&prefixes) {
        *entry = place.routes(prefixes, to);
    }
    let count = places.list.len().min(PLACES_MAX);
    let own = |own| space.loopback.stack.lock().has_address(own);
    let place = |at: u8| places.list.get(usize::from(at));
    let routed = subnet::route(to, own, &table[..count]);
    // A LAN place's stack is on the network itself, with its routes.
    if let Route::Segment(at) | Route::Gateway(at) | Route::Via(at, _) | Route::Outside(at) = routed
        && let Some(place) = place(at).filter(|place| place.lan.is_some())
    {
        return Routed::Lan(place.copy());
    }
    match routed {
        Route::Loopback => Routed::Loopback,
        Route::Segment(at) => place(at).map_or(Routed::Unreachable, |p| Routed::Segment(p.copy())),
        Route::Gateway(at) => place(at).map_or(Routed::Unreachable, |place| {
            let segment = &place.segment;
            let has_name_server = || segment.members.lock().name_server.is_some();
            let way = subnet::gateway_way(port, segment.made.internal, has_name_server);
            Routed::Gateway(place.copy(), way)
        }),
        // A segment inside the machine has one next hop, its gateway, which
        // carries what it is given out through the machine.
        Route::Via(at, _) | Route::Outside(at) => {
            place(at).map_or(Routed::Unreachable, |p| Routed::Outside(p.copy()))
        }
        Route::Unreachable => Routed::Unreachable,
    }
}

/// Whether a socket bound to the link numbered `device`, at `port`, is a
/// DHCP client's on `place`, a LAN place with no IPv4 address yet (ADR
/// 0944): what it takes and sends is DHCP's alone until it has a lease.
fn waits_for_lease(place: &Where, device: u32, port: u16) -> bool {
    place.lan.is_some() && !place.has_v4() && device == place.index && port == DHCP_CLIENT_PORT
}

/// A stack a socket is on, and the address its part there is bound to
/// (any if none).
pub type OnStack = (InterfaceRef, Option<IpAddress>);

/// The stacks and the addresses on them where a socket of a space bound to
/// `address` (any if none) and to the link numbered `device` (0 for none),
/// of `versions` of IP, with its port, is: its `lo`, up or down, as a Linux
/// socket binds and listens on a `lo` that is down (nothing is sent through
/// it until it is up), and each of its places, for any address at its own
/// addresses there and for one of its own at that one, on any port, or on
/// port 53 alone for a name server's (ADR 0643). Walked a place at a time,
/// as [`PlacesList`] is, so that no caller holds every place's stacks in
/// its frame (ADR 0058).
pub struct Stacks<'a> {
    space: &'a NetworkSpace,
    address: Option<IpAddress>,
    device: u32,
    versions: Versions,
    port: u16,
    /// Whether `lo` was looked at.
    lo_seen: bool,
    /// The places not looked at yet.
    places: PlacesList<'a>,
    /// The last place's second stack, given next.
    held: Option<OnStack>,
}

impl Stacks<'_> {
    /// Where on `place` the socket is: none, one or both of its addresses.
    fn on_place(&self, place: &Where) -> [Option<OnStack>; 2] {
        if (self.device != 0 && self.device != place.index)
            || !subnet::on_segment(self.port, place.serves_names)
        {
            return [None, None];
        }
        let segment = InterfaceRef::Space(place.interface.clone());
        match self.address {
            None => {
                let v4 = matches!(self.versions, Versions::Ipv4 | Versions::Both);
                let v6 = matches!(self.versions, Versions::Ipv6 | Versions::Both) && place.has_v6();
                let first = if v4 && place.has_v4() {
                    Some((segment.clone(), Some(IpAddress::Ipv4(place.v4))))
                } else if v4 && waits_for_lease(place, self.device, self.port) {
                    // Its DHCP client's, on the place it is bound to: at
                    // any address, to take the server's broadcast.
                    Some((segment.clone(), None))
                } else {
                    None
                };
                [first, v6.then_some((segment, Some(IpAddress::Ipv6(place.v6))))]
            }
            Some(own) if place.owns(own) => [Some((segment, Some(own))), None],
            Some(_) => [None, None],
        }
    }
}

impl Iterator for Stacks<'_> {
    type Item = OnStack;

    fn next(&mut self) -> Option<OnStack> {
        if !self.lo_seen {
            self.lo_seen = true;
            let lo_has = |address| self.space.loopback.stack.lock().has_address(address);
            if (self.device == 0 || self.device == LO_INDEX) && self.address.is_none_or(lo_has) {
                return Some((self.space.lo(), self.address));
            }
        }
        if let Some(held) = self.held.take() {
            return Some(held);
        }
        while let Some(place) = self.places.next() {
            let [first, second] = self.on_place(&place);
            if let Some(first) = first {
                self.held = second;
                return Some(first);
            }
            if second.is_some() {
                return second;
            }
        }
        None
    }
}

/// A space's places, each copied as the walk comes to it, in the order of
/// their links' numbers. No walk holds more than one: a [`Where`] is
/// large, and the listings that walk them (`/processes/net/*`, the
/// space's `links` and `places`) would otherwise hold all of them at once
/// in their frames (ADR 0058). A place that joins or leaves during a walk
/// is listed or not, as in a Linux netlink dump.
pub struct PlacesList<'a> {
    space: &'a NetworkSpace,
    /// The number of the last place's link given: 0 before the first.
    after: u32,
}

impl Iterator for PlacesList<'_> {
    type Item = Where;

    fn next(&mut self) -> Option<Where> {
        let places = self.space.places.lock();
        let next = places.list.iter().filter(|place| place.index > self.after);
        let place = next.min_by_key(|place| place.index)?;
        self.after = place.index;
        Some(place.copy())
    }
}

impl NetworkSpace {
    /// Its id.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// What its sockets may use of the machine.
    pub fn authority(&self) -> &Authority {
        &self.authority
    }

    /// Its tables of ports, which a port taken in them keeps.
    pub fn ports(&self) -> &Arc<Tables, Kmalloc> {
        &self.ports
    }

    /// How many spaces it was made below, one inside the other.
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Whether its `lo` is up.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Acquire)
    }

    /// Brings its `lo` up or down.
    pub fn set_up(&self, up: bool) {
        self.up.store(up, Ordering::Release);
    }

    /// Whether it is quiet ([`NetworkSpace::set_quiet`]).
    pub fn is_quiet(&self) -> bool {
        self.quiet.load(Ordering::Acquire)
    }

    /// Quiets it, with `quiet`, or lets it speak again (radix-network-
    /// space(2)'s `set_quiet`, ADR 0958): the stacks of its `lo` and of its
    /// LAN ports, its own, drop every packet as it comes and as it goes,
    /// and a segment's stack those from and to its addresses there, so
    /// that neither end of a connection hears anything from the other, not
    /// even the reset of a socket that is gone. A place it joins while it
    /// is quiet is quiet from the start, and one it leaves speaks again.
    /// Its sockets on the machine's stacks, for what goes out through the
    /// machine, are not quieted.
    ///
    /// # Errors
    ///
    /// busy if a segment it is on keeps as many addresses quiet as it can:
    /// it stays as it was.
    pub fn set_quiet(&self, quiet: bool) -> Result<(), Status> {
        let _quieting = self.quieting.lock();
        if self.is_quiet() == quiet {
            return Ok(());
        }
        let place_hush = |place: &Where, on: bool| {
            hush(&place.interface, place.lan.is_some(), place.serves_names, place.v4, place.v6, on)
        };
        // Quiet while its places are quieted or let speak, so that a place
        // it leaves meanwhile speaks again as it goes.
        self.quiet.store(true, Ordering::Release);
        for (done, place) in self.places().enumerate() {
            if !place_hush(&place, quiet) {
                for earlier in self.places().take(done) {
                    place_hush(&earlier, false);
                }
                self.quiet.store(false, Ordering::Release);
                return Err(error(Kernel::Busy));
            }
        }
        self.loopback.stack.lock().hush_mut().set_all(quiet);
        self.quiet.store(quiet, Ordering::Release);
        if quiet {
            info!("Net: network space {} is quiet", self.id);
        } else {
            // What waited to be sent goes now.
            self.loopback.kick();
            for place in self.places() {
                place.interface.kick();
            }
            info!("Net: network space {} speaks again", self.id);
        }
        Ok(())
    }

    /// Its `lo`.
    pub fn lo(&self) -> InterfaceRef {
        InterfaceRef::Space(self.loopback.clone())
    }

    /// A copy of each of its places, by the number of its link.
    pub fn places(&self) -> PlacesList<'_> {
        PlacesList { space: self, after: 0 }
    }

    /// A copy of its first place, the one with the lowest number, if it
    /// has one: what `info` shows.
    pub fn first_place(&self) -> Option<Where> {
        self.places.lock().list.first().map(Place::copy)
    }

    /// Whether it has a place.
    pub fn has_place(&self) -> bool {
        !self.places.lock().list.is_empty()
    }

    /// Whether it has a link numbered `index`: `lo` or a place's.
    pub fn has_link(&self, index: u32) -> bool {
        index == LO_INDEX || self.places.lock().list.iter().any(|place| place.index == index)
    }

    /// The static routes of its place numbered `index`, in order.
    pub fn routes_of(&self, index: u32) -> [Option<StaticRoute>; ROUTES_MAX] {
        let mut found = [None; ROUTES_MAX];
        let places = self.places.lock();
        if let Some(place) = places.list.iter().find(|place| place.index == index) {
            for (slot, route) in found.iter_mut().zip(&place.routes) {
                *slot = Some(*route);
            }
        }
        found
    }

    /// Sets the static routes of its place numbered `index` to `routes`, in
    /// place of those it had. The list is made by the caller, so that
    /// nothing is allocated under `places`, and the old one is freed after.
    ///
    /// # Errors
    ///
    /// not_found if it has no such place; invalid_argument for more than
    /// [`ROUTES_MAX`] (the caller refuses those with no_room), a route
    /// through a place that serves names or is on an internal segment, or
    /// one whose next hop is not the segment's gateway, or on a LAN
    /// segment (ADR 0944) a host of the place's prefix of an address it
    /// has.
    pub fn set_routes(&self, index: u32, routes: Vec<StaticRoute, Kmalloc>) -> Result<(), Status> {
        let invalid = error(Kernel::InvalidArgument);
        let mut table = [None; ROUTES_MAX];
        let (old, port) = {
            let mut places = self.places.lock();
            let place = places
                .list
                .iter_mut()
                .find(|place| place.index == index)
                .ok_or(File::NotFound.status(0))?;
            let segment = &place.segment;
            let routing = !place.serves_names && !segment.made.internal;
            if !routes.is_empty() && !routing {
                return Err(invalid);
            }
            let prefixes = place.prefixes();
            let (has_v4, has_v6) = (!place.v4.is_unspecified(), !place.v6.is_unspecified());
            let next_hop = |route: &StaticRoute| match &place.lan {
                None => subnet::through_gateway(route, &prefixes),
                Some(_) => {
                    let version = match route.via {
                        IpAddress::Ipv4(_) => has_v4,
                        IpAddress::Ipv6(_) => has_v6,
                    };
                    version && subnet::via_host(route, prefixes.v4(), prefixes.v6())
                }
            };
            if routes.len() > ROUTES_MAX || !routes.iter().all(next_hop) {
                return Err(invalid);
            }
            for (slot, route) in table.iter_mut().zip(&routes) {
                *slot = Some((route.to, route.via));
            }
            let port = place.lan.map(|_| place.interface.clone());
            (core::mem::replace(&mut place.routes, routes), port)
        };
        // A LAN place's stack sends by them itself.
        if let Some(interface) = port {
            let (kept, count) = route_table(&table);
            interface.stack.lock().set_static_routes(&kept[..count]);
        }
        info!("Net: network space {} set the routes of its link {index}", self.id);
        drop(old);
        Ok(())
    }

    /// Sets the IPv4 address of its place numbered `index`, on a macvlan
    /// segment whose members take theirs from DHCP (ADR 0944), to `lease`:
    /// an address, the length of its prefix and the network's router, if
    /// it has one; or with none takes the address away. The place's port
    /// announces it, and its stack has it at once.
    ///
    /// # Errors
    ///
    /// not_found if it has no such place; not_supported for a place on
    /// another kind of segment; invalid_argument for an address that is
    /// not a host of its prefix, a prefix of 0 or more than 30 bits, or a
    /// router outside it or at the address itself; occupied for an address
    /// the machine has on the segment's parent, or an ipvlan port there,
    /// another member or another place of the space's.
    pub fn set_place_address(
        &self,
        index: u32,
        lease: Option<(Ipv4Address, u8, Option<Ipv4Address>)>,
    ) -> Result<(), Status> {
        let invalid = error(Kernel::InvalidArgument);
        // What is taken on the parent, whose stack and ports have locks of
        // their own, is looked at before the places are held.
        let on_parent = {
            let places = self.places.lock();
            let place = places.list.iter().find(|place| place.index == index);
            place.and_then(|place| place.segment.made.lan).map(|made| made.parent)
        };
        if let (Some(parent), Some((v4, ..))) = (on_parent, lease) {
            let v4 = IpAddress::Ipv4(v4);
            let own =
                super::numbered(parent).is_some_and(|at| parent_addresses(at).contains(&Some(v4)));
            if own || links::is_port_address(parent, v4) {
                return Err(error(Kernel::Occupied));
            }
        }
        let (interface, lan, v6, default, parent, table) = {
            let mut places = self.places.lock();
            let at = places
                .list
                .iter()
                .position(|place| place.index == index)
                .ok_or(File::NotFound.status(0))?;
            let place = &places.list[at];
            let made = place.segment.made.lan.filter(|made| made.dhcp);
            let (Some(made), Some(lan)) = (made, place.lan) else {
                return Err(error(Kernel::NotSupported));
            };
            let (v4, prefixes, gateway) = match lease {
                Some((v4, len, gateway)) => {
                    let cidr = Ipv4Cidr::new(v4, len);
                    let prefixes = Prefixes::new(cidr, lan.prefixes.v6())
                        .filter(|_| (1..=30).contains(&len))
                        .ok_or(invalid)?;
                    let inside = |at| subnet::host_v4(prefixes.v4(), at);
                    if !inside(v4) || gateway.is_some_and(|g| !inside(g) || g == v4) {
                        return Err(invalid);
                    }
                    if places.list.iter().any(|other| other.index != index && other.v4 == v4) {
                        return Err(error(Kernel::Occupied));
                    }
                    (v4, prefixes, gateway)
                }
                None => (Ipv4Address::UNSPECIFIED, place.segment.prefixes, None),
            };
            {
                let mut members = place.segment.members.lock();
                let taken = members.list.iter().any(|m| !m.is_of(self) && m.v4 == v4);
                if !v4.is_unspecified() && taken {
                    return Err(error(Kernel::Occupied));
                }
                if let Some(member) = members.list.iter_mut().find(|m| m.is_of(self)) {
                    member.v4 = v4;
                }
            }
            let place = &mut places.list[at];
            place.v4 = v4;
            let lan = place.lan.as_mut().ok_or(invalid)?;
            lan.prefixes = prefixes;
            lan.gateway_v4 = gateway;
            let lan = *lan;
            let mut table = [None; ROUTES_MAX];
            for (slot, route) in table.iter_mut().zip(&place.routes) {
                *slot = Some((route.to, route.via));
            }
            let v6 = Some(place.v6).filter(|v6| !v6.is_unspecified());
            (place.interface.clone(), lan, v6, place.default, made.parent, table)
        };
        let v4 = lease.map(|(v4, ..)| v4);
        // A macvlan port's addresses are not what its frames are sorted by,
        // so that none refuses them.
        let _ = set_up_port(&interface, &lan, (v4, v6), default, &table);
        if v4.is_some() {
            announce(parent, lan.port);
        }
        match lease {
            Some((v4, len, gateway)) => info!(
                "Net: network space {} has the address {v4}/{len} on its link {index}, through \
                 the router {}",
                self.id,
                Shown(gateway.map(IpAddress::Ipv4))
            ),
            None => info!("Net: network space {} gave up the address of its link {index}", self.id),
        }
        Ok(())
    }

    /// The counters of its place whose address `address` is, if one's is
    /// and its sockets count what goes through it: not a LAN place's, whose
    /// port's stack counts its frames.
    pub fn counters_at(&self, address: IpAddress) -> Option<CountersRef> {
        let places = self.places.lock();
        let owner =
            places.list.iter().find(|place| subnet::own_on_segment(address, place.v4, place.v6))?;
        owner.lan.is_none().then(|| owner.counters.clone())
    }

    /// A copy of its place on a LAN segment whose link is numbered
    /// `index`, if it is one.
    pub fn lan_place(&self, index: u32) -> Option<Where> {
        let places = self.places.lock();
        let place = places.list.iter().find(|place| place.index == index)?;
        place.lan.is_some().then(|| place.copy())
    }

    /// The counters of its first place, which counts what comes through
    /// its publications.
    pub fn first_counters(&self) -> Option<CountersRef> {
        self.places.lock().list.first().map(|place| place.counters.clone())
    }

    /// Whether one of its places is on `interface`, a segment's stack, at
    /// `address`; with none, whether `interface` is a LAN place's own stack,
    /// where a socket at any address is the place's DHCP client's
    /// (`waits_for_lease`), which keeps it once the lease has come.
    pub fn holds(&self, interface: &InterfaceRef, address: Option<IpAddress>) -> bool {
        let places = self.places.lock();
        places.list.iter().any(|place| {
            interface.is(&place.interface)
                && match address {
                    Some(address) => subnet::own_on_segment(address, place.v4, place.v6),
                    None => place.lan.is_some(),
                }
        })
    }

    /// Whether `address` is the space's on one of its places.
    pub fn is_place_address(&self, address: IpAddress) -> bool {
        let places = self.places.lock();
        places.list.iter().any(|place| subnet::own_on_segment(address, place.v4, place.v6))
    }

    /// The address of `like`'s version a connection made through a
    /// publication shows as its own: the space's on its first place, or
    /// else its loopback address.
    pub fn shown_for(&self, like: IpAddress) -> IpAddress {
        match self.first_place() {
            Some(place) => place.address_for(like),
            None => match like {
                IpAddress::Ipv4(_) => IpAddress::Ipv4(super::LOOPBACK),
                IpAddress::Ipv6(_) => IpAddress::Ipv6(super::LOOPBACK_IPV6),
            },
        }
    }

    /// Its settings.
    pub fn settings(&self) -> Settings {
        *self.settings.lock()
    }

    /// The stacks a socket bound to `address`, `device` and `port` is on, as
    /// [`Stacks`] says, with the address its part there is bound to.
    pub fn stacks(
        &self,
        address: Option<IpAddress>,
        device: u32,
        versions: Versions,
        port: u16,
    ) -> Stacks<'_> {
        let places = self.places();
        Stacks { space: self, address, device, versions, port, lo_seen: false, places, held: None }
    }

    /// Adds addresses to its `lo`, as many as fit.
    fn lo_add(&self, v4: Option<Ipv4Cidr>, v6: Option<Ipv6Cidr>) {
        let mut stack = self.loopback.stack.lock();
        let mut list4 = [Ipv4Cidr::new(Ipv4Address::UNSPECIFIED, 32); LO_ADDRESSES];
        let mut count = 0;
        for cidr in stack.ipv4_addresses().take(LO_ADDRESSES).chain(v4) {
            if count < LO_ADDRESSES {
                list4[count] = cidr;
                count += 1;
            }
        }
        stack.set_ipv4_addresses(&list4[..count]);
        let mut list6 = [Ipv6Cidr::new(Ipv6Address::UNSPECIFIED, 128); LO_ADDRESSES];
        count = 0;
        for cidr in stack.ipv6_addresses().take(LO_ADDRESSES).chain(v6) {
            if count < LO_ADDRESSES {
                list6[count] = cidr;
                count += 1;
            }
        }
        stack.set_ipv6_addresses(&list6[..count]);
    }

    /// Takes the addresses `v4` and `v6` off its `lo`.
    fn lo_remove(&self, v4: Ipv4Address, v6: Ipv6Address) {
        let mut stack = self.loopback.stack.lock();
        let mut list4 = [Ipv4Cidr::new(Ipv4Address::UNSPECIFIED, 32); LO_ADDRESSES];
        let mut count = 0;
        for cidr in stack.ipv4_addresses().filter(|cidr| cidr.address() != v4).take(LO_ADDRESSES) {
            list4[count] = cidr;
            count += 1;
        }
        stack.set_ipv4_addresses(&list4[..count]);
        let mut list6 = [Ipv6Cidr::new(Ipv6Address::UNSPECIFIED, 128); LO_ADDRESSES];
        count = 0;
        for cidr in stack.ipv6_addresses().filter(|cidr| cidr.address() != v6).take(LO_ADDRESSES) {
            list6[count] = cidr;
            count += 1;
        }
        stack.set_ipv6_addresses(&list6[..count]);
    }

    /// Adds (`add`) or takes away the address `address`, with a prefix of
    /// `prefix` bits, of its `lo`.
    ///
    /// # Errors
    ///
    /// invalid_argument for a prefix that is too long or an address that is
    /// not a unicast one; occupied for one it has; not_found for one it has
    /// not, or that is its own or one of its places'; no_room for one more
    /// than [`LO_GIVEN_MAX`], beside which each gateway's it serves the
    /// names at has room.
    pub fn lo_address(&self, add: bool, address: IpAddress, prefix: u8) -> Result<(), Status> {
        let invalid = error(Kernel::InvalidArgument);
        let longest = if matches!(address, IpAddress::Ipv4(_)) { 32 } else { 128 };
        let loopback = match address {
            IpAddress::Ipv4(ip) => ip.is_loopback(),
            IpAddress::Ipv6(ip) => ip.is_loopback(),
        };
        if prefix > longest || address.is_unspecified() || address.is_multicast() || loopback {
            return Err(invalid);
        }
        let place_address = self.is_place_address(address);
        let places = self.places.lock();
        let mut stack = self.loopback.stack.lock();
        let has = stack.has_address(address);
        if add && has {
            return Err(error(Kernel::Occupied));
        }
        // The gateways' are not among those given it.
        let given = {
            let served = |at: &IpAddress| {
                let mut serving = places.list.iter().filter(|place| place.serves_names);
                serving.any(|place| subnet::own_on_segment(*at, place.v4, place.v6))
            };
            let v4 = stack.ipv4_addresses().map(|cidr| IpAddress::Ipv4(cidr.address()));
            let v6 = stack.ipv6_addresses().map(|cidr| IpAddress::Ipv6(cidr.address()));
            v4.chain(v6).filter(|at| !served(at)).count()
        };
        if add && given >= LO_GIVEN_MAX {
            return Err(error(Kernel::NoRoom));
        }
        if !add && (!has || place_address) {
            return Err(File::NotFound.status(0));
        }
        match address {
            IpAddress::Ipv4(ip) => {
                let mut list = [Ipv4Cidr::new(Ipv4Address::UNSPECIFIED, 32); LO_ADDRESSES];
                let mut count = 0;
                for cidr in stack.ipv4_addresses().filter(|cidr| add || cidr.address() != ip) {
                    if count == LO_ADDRESSES {
                        return Err(error(Kernel::NoRoom));
                    }
                    list[count] = cidr;
                    count += 1;
                }
                if add {
                    if count == LO_ADDRESSES {
                        return Err(error(Kernel::NoRoom));
                    }
                    list[count] = Ipv4Cidr::new(ip, prefix);
                    count += 1;
                }
                stack.set_ipv4_addresses(&list[..count]);
            }
            IpAddress::Ipv6(ip) => {
                let mut list = [Ipv6Cidr::new(Ipv6Address::UNSPECIFIED, 128); LO_ADDRESSES];
                let mut count = 0;
                for cidr in stack.ipv6_addresses().filter(|cidr| add || cidr.address() != ip) {
                    if count == LO_ADDRESSES {
                        return Err(error(Kernel::NoRoom));
                    }
                    list[count] = cidr;
                    count += 1;
                }
                if add {
                    if count == LO_ADDRESSES {
                        return Err(error(Kernel::NoRoom));
                    }
                    list[count] = Ipv6Cidr::new(ip, prefix);
                    count += 1;
                }
                stack.set_ipv6_addresses(&list[..count]);
            }
        }
        Ok(())
    }

    /// The text of the setting `name`, or with `set` changed to it first.
    ///
    /// # Errors
    ///
    /// See [`SettingError`].
    pub fn setting(&self, name: &str, set: Option<&str>) -> Result<TextBuf<48>, SettingError> {
        let mut settings = self.settings.lock();
        let number = |text: &str| text.trim().parse::<u32>().map_err(|_| SettingError::Invalid);
        let mut out = TextBuf::<48>::new();
        match name {
            "ip_forward" => {
                if let Some(value) = set {
                    settings.forward = match number(value)? {
                        0 => false,
                        1 => true,
                        _ => return Err(SettingError::Invalid),
                    };
                }
                let _ =
                    core::fmt::write(&mut out, format_args!("{}\n", u8::from(settings.forward)));
            }
            "ping_group_range" => {
                if let Some(value) = set {
                    let mut words = value.split_whitespace();
                    let (Some(first), Some(last), None) =
                        (words.next(), words.next(), words.next())
                    else {
                        return Err(SettingError::Invalid);
                    };
                    settings.ping_groups = (number(first)?, number(last)?);
                }
                let (first, last) = settings.ping_groups;
                let _ = core::fmt::write(&mut out, format_args!("{first}\t{last}\n"));
            }
            "ip_unprivileged_port_start" => {
                if let Some(value) = set {
                    let start = number(value)?;
                    if start > 65_535 {
                        return Err(SettingError::Invalid);
                    }
                    settings.unprivileged_start = start;
                }
                let _ =
                    core::fmt::write(&mut out, format_args!("{}\n", settings.unprivileged_start));
            }
            "ip_local_port_range" => {
                if let Some(value) = set {
                    let mut words = value.split_whitespace();
                    let (Some(first), Some(last), None) =
                        (words.next(), words.next(), words.next())
                    else {
                        return Err(SettingError::Invalid);
                    };
                    let (first, last) = (number(first)?, number(last)?);
                    let (Ok(first), Ok(last)) = (u16::try_from(first), u16::try_from(last)) else {
                        return Err(SettingError::Invalid);
                    };
                    if !self.ports.set_range(first, last) {
                        return Err(SettingError::Invalid);
                    }
                }
                let (first, last) = self.ports.range();
                let _ = core::fmt::write(&mut out, format_args!("{first}\t{last}\n"));
            }
            _ => return Err(SettingError::NotFound),
        }
        Ok(out)
    }

    /// Notes `socket`, which listens or is bound to a UDP port, so that
    /// [`publish`] can give it what it published.
    pub fn host(&self, socket: Weak<InetSocket, Kmalloc>) {
        {
            let mut hosted = self.hosted.lock();
            hosted.retain(|other| other.strong_count() > 0);
            if hosted.len() >= HOSTED_MAX {
                return;
            }
        }
        let _ = push(&self.hosted, socket);
    }

    /// Tells `each` of the sockets noted by [`NetworkSpace::host`] that
    /// still live: one at a time, with `hosted` let go while the socket's
    /// own lock is taken, and with nothing to allocate, as neither leaving
    /// nor unpublishing may fail. The list is walked from its end, so that
    /// the sockets that are gone, which [`NetworkSpace::host`] takes out of
    /// it meanwhile, move none of those still to be reached past the walk,
    /// though one may be told twice; and one noted after the walk began was
    /// noted after what it is told of, and finds that itself
    /// (`InetSocket`'s `hosted`).
    fn each_host(&self, each: impl Fn(&InetSocket)) {
        let mut at = self.hosted.lock().len();
        while at > 0 {
            at -= 1;
            let socket = self.hosted.lock().get(at).and_then(Weak::upgrade);
            if let Some(socket) = socket {
                each(&socket);
            }
        }
    }

    /// What it published that serves `container` of `protocol`, at most
    /// [`PER_PORT`] of them.
    pub fn entries_for(&self, protocol: Protocol, container: u16) -> [Option<Entry>; PER_PORT] {
        let mut found = [None; PER_PORT];
        let published = self.published.lock();
        let serving = published
            .iter()
            .map(|published| published.entry)
            .filter(|entry| entry.protocol == protocol && entry.container == container);
        for (place, entry) in found.iter_mut().zip(serving) {
            *place = Some(entry);
        }
        found
    }
}

impl Drop for NetworkSpace {
    fn drop(&mut self) {
        // No socket of the space lives to let go of the segment's stack:
        // each keeps the space.
        let places = core::mem::replace(&mut self.places.get_mut().list, Vec::new_in(kmalloc()));
        for place in places {
            place.depart(self);
        }
        info!("Net: network space {} is gone", self.id);
    }
}

/// Publishes the machine's port `host` of `protocol`, on `address` (as
/// [`Entry::address`] says it), to the sockets of `space` that serve
/// `container`: the pools and parts are made for those that do now, and
/// for those that come to later ([`NetworkSpace::entries_for`]).
///
/// # Errors
///
/// missing_rights unless the space's authority receives on `host`;
/// occupied if the machine's port is taken or published already on an
/// address of these; no_room for too many.
///
/// The inbound right is not needed: the machine reaches a published port
/// at once, and other machines as the firewall's rules allow, as for any
/// socket a person's session binds. Only a space whose authority has the
/// inbound right gets the firewall's inbound rule for it
/// ([`InetSocket::publish`]).
pub fn publish(
    space: &SpaceRef,
    protocol: Protocol,
    host: u16,
    container: u16,
    address: Option<IpAddress>,
) -> Result<(), Status> {
    let authority = space.authority;
    if !authority.rights.contains(Rights::RECEIVE) || !authority.receives_on(host) {
        return Err(Kernel::MissingRights.status(u32::from(Rights::RECEIVE.bits())));
    }
    let entry = Entry { id: next_id(), protocol, host, container, address };
    // The hold tells the publications of one port on two addresses, this
    // space's or another's, from two on the same.
    let held = match entry.serves() {
        (Some(address), _) => Tables::take_at(TablesRef::machine(), protocol, host, address),
        (None, versions) => Tables::take(TablesRef::machine(), protocol, versions, host),
    }
    .ok_or(error(Kernel::Occupied))?;
    // Room for it was made with the space; the port goes back if it fails.
    {
        let mut published = space.published.lock();
        if published.len() >= PUBLISHED_MAX
            || published.iter().filter(|p| p.entry.container == container).count() >= PER_PORT
        {
            return Err(error(Kernel::NoRoom));
        }
        published
            .push_within_capacity(Published { entry, held: Some(held) })
            .map_err(|_| error(Kernel::NoRoom))?;
    }
    // Its pools and parts are made after `published` is let go.
    space.each_host(|socket| socket.publish(&entry));
    Ok(())
}

/// Takes the publications of the machine's `host` port of `protocol` away:
/// each of them, or the one on `address`, as it was given to [`publish`].
///
/// # Errors
///
/// not_found if the space published none.
pub fn unpublish(
    space: &SpaceRef,
    protocol: Protocol,
    host: u16,
    address: Option<IpAddress>,
) -> Result<(), Status> {
    let next = || {
        let mut published = space.published.lock();
        let at = published.iter().position(|Published { entry, .. }| {
            entry.protocol == protocol
                && entry.host == host
                && (address.is_none() || entry.address == address)
        })?;
        Some(published.swap_remove(at))
    };
    let mut found = false;
    while let Some(removed) = next() {
        space.each_host(|socket| socket.unpublish(removed.entry.id));
        // The machine's port is free once its pools are gone.
        drop(removed);
        found = true;
    }
    if found { Ok(()) } else { Err(File::NotFound.status(0)) }
}

/// A link a listing shows, as `/proc/net` and `ip link` show them.
pub enum Link {
    /// An interface with a stack of its own: one of the machine's, or a
    /// space's `lo`.
    Stack(InterfaceRef),
    /// A space's place, on its segment's stack, which every member of the
    /// segment shares.
    Place(Where),
}

impl Link {
    /// Its stack.
    pub fn interface(&self) -> &Interface {
        match self {
            Link::Stack(interface) => interface,
            Link::Place(place) => &place.interface,
        }
    }

    /// Its name.
    pub fn name(&self) -> &str {
        match self {
            Link::Stack(interface) => interface.name.as_str(),
            Link::Place(place) => place.link.as_str(),
        }
    }

    /// The place it is, if it is one.
    pub fn place(&self) -> Option<&Where> {
        match self {
            Link::Stack(_) => None,
            Link::Place(place) => Some(place),
        }
    }
}

/// The links a listing for `space` shows: the machine's interfaces if it
/// is none, else the space's `lo` and its places.
pub fn listed(space: Option<&NetworkSpace>) -> impl Iterator<Item = Link> {
    let machine = iter::once(space.is_none()).filter(|&machine| machine);
    let machine = machine.flat_map(|_| super::interfaces().map(InterfaceRef::Machine));
    let lo = space.map(NetworkSpace::lo);
    let places = space.into_iter().flat_map(NetworkSpace::places).map(Link::Place);
    machine.chain(lo).map(Link::Stack).chain(places)
}
