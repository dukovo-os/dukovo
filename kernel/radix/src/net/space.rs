// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Network spaces (Phase 18, ADR 0638): the network a container's programs
//! have, as Linux's network namespaces give it.
//!
//! A space has a stack of its own for its `lo` (127.0.0.1/8 and ::1, polled
//! by whoever sends on it), tables of ports of its own, at most one place on
//! a [`Segment`], the ports it published, and its settings. A segment is a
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
//! A segment has a name server at most (ADR 0643): a space that joined it
//! in that [`Role`], whose place has the gateway's two addresses, and whose
//! id the segment keeps with its members. What a member sends to the
//! gateway's port 53 goes on the segment to the name server's sockets then,
//! where it went to the machine's resolver before; `inet`'s way of a socket
//! asks whether the segment has one for that port alone.
//!
//! Locking, outermost first: [`SEGMENTS`], which a segment's `members` may
//! be taken under; a socket's state, under which its way to an address
//! takes the space's `place`; a space's `place`, before its segment's
//! `members`, which holds the segment's `name_server` too, and before its
//! `lo`'s stack; and a space's `published`, which a socket's state lock is
//! never taken under and a machine's stack lock may be (a socket's pools
//! are made from a copy of the list, after it is let go). A join holds
//! `place` and then `members` to admit a member or to set the name
//! server's id, and a socket's way to the gateway's port 53 holds both to
//! read that id. A space's `hosted` is taken under none of these locks,
//! nor are they taken under it: [`publish`] and [`leave`] reach its sockets
//! with it let go. No stack lock is taken under `SEGMENTS` or `members`,
//! and nothing is allocated under either or under `place`: room is made
//! first, with no lock held.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::array;
use core::iter::{self, Flatten};
use core::sync::atomic::{AtomicBool, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File, Kernel};
use radix_cap::Rights;
use radix_klog::{TextBuf, info};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::ports::Tables;
use radix_net::subnet::{self, Choice, GatewayWay, MEMBERS_MAX, Prefixes, Route};
use radix_net::{IpAddress, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};
use radix_sync::Mutex;
use radix_vfs::next_id;

use super::ports::{Protocol, Reuse, TablesRef, Versions};
use super::{Interface, InterfaceRef};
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

/// What a space's place on a segment is.
pub struct Place {
    segment: SegmentRef,
    v4: Ipv4Address,
    v6: Ipv6Address,
    /// Whether the space is the segment's name server, at the gateway's
    /// addresses, and not one of its members.
    serves_names: bool,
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
    /// counted among the [`MEMBERS_MAX`].
    NameServer,
}

/// A copy of a space's place, taken out of its lock.
#[derive(Clone)]
pub struct Where {
    /// The stack of the segment.
    pub interface: Arc<Interface, Kmalloc>,
    /// The space's addresses there.
    pub v4: Ipv4Address,
    pub v6: Ipv6Address,
    /// The segment's prefixes, and with them its gateway's addresses.
    pub prefixes: Prefixes,
    /// The segment's name.
    pub name: TextBuf<16>,
    /// Whether the space is the segment's name server, at the gateway's
    /// addresses.
    pub serves_names: bool,
}

impl Where {
    /// The space's address there of the version `to` is of.
    pub fn address_for(&self, to: IpAddress) -> IpAddress {
        match to {
            IpAddress::Ipv4(_) => IpAddress::Ipv4(self.v4),
            IpAddress::Ipv6(_) => IpAddress::Ipv6(self.v6),
        }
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
    /// The machine's address it is for, or all of them.
    pub address: Option<IpAddress>,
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
    /// The space `unshare` made it below, if any: how deep it is.
    parent: Option<SpaceRef>,
    /// What its sockets may use of the machine: the rights and ports of
    /// the capability it was made from.
    authority: Authority,
    /// Its `lo`.
    loopback: Arc<Interface, Kmalloc>,
    /// Whether `lo` is up: one `make_space` made is, and one `unshare`
    /// made is not, as Linux's.
    up: AtomicBool,
    place: Mutex<Option<Place>>,
    ports: Arc<Tables, Kmalloc>,
    published: Mutex<Vec<Published, Kmalloc>>,
    /// Its sockets that listen or are bound to a UDP port, which
    /// [`publish`] gives its pools and parts to.
    hosted: Mutex<Vec<Weak<InetSocket, Kmalloc>, Kmalloc>>,
    settings: Mutex<Settings>,
}

/// A segment of a person's: its prefixes, its stack, and its members.
pub struct Segment {
    owner: u32,
    name: TextBuf<16>,
    prefixes: Prefixes,
    interface: Arc<Interface, Kmalloc>,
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

/// A space that is on a segment, and its addresses there.
struct Member {
    v4: Ipv4Address,
    v6: Ipv6Address,
    space: Weak<NetworkSpace, Kmalloc>,
}

/// A name a segment may have: 1 to 15 bytes of letters, digits, `.`, `_`
/// and `-`.
fn name_ok(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name.iter().all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Makes a space with `authority` for the user `owner`, below `parent`, with
/// its `lo` up or down.
///
/// # Errors
///
/// no_memory.
pub fn make(
    authority: Authority,
    owner: u32,
    parent: Option<SpaceRef>,
    up: bool,
) -> Result<SpaceRef, Status> {
    let no_memory = error(Kernel::NoMemory);
    let loopback = super::space_loopback().ok_or(no_memory)?;
    let ports = super::ports::new_tables().ok_or(no_memory)?;
    let mut published = Vec::new_in(kmalloc());
    published.try_reserve_exact(PUBLISHED_MAX).map_err(|_| no_memory)?;
    let space = NetworkSpace {
        id: crate::user::memberships::next_id(),
        owner,
        parent,
        authority,
        loopback,
        up: AtomicBool::new(up),
        place: Mutex::new(None),
        ports,
        published: Mutex::new(published),
        hosted: Mutex::new(Vec::new_in(kmalloc())),
        settings: Mutex::new(Settings::DEFAULT),
    };
    let space = Arc::try_new_in(space, kmalloc()).map_err(|_| no_memory)?;
    info!(
        "Net: made network space {} for user {} at level {}, lo {}",
        space.id,
        space.owner,
        space.level(),
        up_name(up)
    );
    Ok(space)
}

fn up_name(up: bool) -> &'static str {
    if up { "up" } else { "down" }
}

/// The segment of `owner`'s called `name`, which it makes if there is none:
/// of the prefixes given, or for none the live segment's, or the default
/// ones for a new one.
///
/// # Errors
///
/// invalid_argument for a name that is not one, prefixes that a segment
/// may not have, or ones that differ from a live segment's; no_memory.
pub fn open_segment(
    owner: u32,
    name: &[u8],
    v4: Option<Ipv4Cidr>,
    v6: Option<Ipv6Cidr>,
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
    let found = |wanted: &Option<Prefixes>| -> Result<Option<SegmentRef>, Status> {
        let mut list = SEGMENTS.lock();
        list.retain(|segment| segment.strong_count() > 0);
        for segment in list.iter().filter_map(Weak::upgrade) {
            if segment.owner != owner || segment.name.as_str() != name {
                continue;
            }
            // A prefix given must be the live one's.
            let differs = wanted.is_some_and(|wanted| {
                (v4.is_some() && wanted.v4() != segment.prefixes.v4())
                    || (v6.is_some() && wanted.v6() != segment.prefixes.v6())
            });
            return if differs { Err(invalid) } else { Ok(Some(segment)) };
        }
        Ok(None)
    };
    if let Some(segment) = found(&wanted)? {
        return Ok(segment);
    }
    // No segment of that name: made with no lock held, and added if no one
    // else added one meanwhile.
    let prefixes = wanted.unwrap_or(Prefixes::DEFAULT);
    let interface = super::segment_stack(prefixes).ok_or(error(Kernel::NoMemory))?;
    // Its list of members has room made as they come.
    let members = Mutex::new(Members { list: Vec::new_in(kmalloc()), name_server: None });
    let segment = Segment { owner, name: text, prefixes, interface, members };
    let segment = Arc::try_new_in(segment, kmalloc()).map_err(|_| error(Kernel::NoMemory))?;
    if let Some(other) = found(&wanted)? {
        return Ok(other);
    }
    push(&SEGMENTS, Arc::downgrade(&segment)).map_err(|_| error(Kernel::NoMemory))?;
    info!("Net: made segment {name} for user {owner}");
    Ok(segment)
}

impl Segment {
    /// Its name.
    pub fn name(&self) -> &str {
        self.name.as_str()
    }
}

/// Why [`join`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinError {
    /// The space would be the name server of a segment of another user's.
    NotOwner,
    /// The space has a place already.
    Exists,
    /// An address asked for is taken, or is the gateway's; or the segment
    /// has a name server already.
    Occupied,
    /// An address asked for is not a host of the prefix.
    Invalid,
    /// The segment has no free host, or [`MEMBERS_MAX`] members.
    NoRoom,
    /// No memory.
    NoMemory,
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

/// How many addresses `lo` has of each version of IP at most.
const LO_ADDRESSES: usize = 8;

/// Gives `space` a place on `segment` in `role`.
///
/// # Errors
///
/// See [`JoinError`].
pub fn join(space: &SpaceRef, segment: &SegmentRef, role: Role) -> Result<(), JoinError> {
    // A name server answers every member's questions about names: only its
    // owner's space may, not one of another person's who was given the
    // segment's capability.
    if role == Role::NameServer && space.owner != segment.owner {
        return Err(JoinError::NotOwner);
    }
    loop {
        // Room for a member is made first, with no lock held: nothing
        // allocates under `place`. A name server is no member and needs none.
        if matches!(role, Role::Member(..)) {
            make_room(&segment.members, MEMBERS_MAX).map_err(|()| JoinError::NoMemory)?;
        }
        match join_once(space, segment, role) {
            Ok(()) => return Ok(()),
            Err(Some(err)) => return Err(err),
            // Another space took the room that was made: made again.
            Err(None) => {}
        }
    }
}

/// [`join`], once: `Err(None)` if the list of members had no room left for
/// one more.
fn join_once(space: &SpaceRef, segment: &SegmentRef, role: Role) -> Result<(), Option<JoinError>> {
    let mut place = space.place.lock();
    if place.is_some() {
        return Err(Some(JoinError::Exists));
    }
    let (v4, v6) = {
        let mut members = segment.members.lock();
        match role {
            Role::Member(v4, v6) => members.admit(space, segment.prefixes, v4, v6)?,
            Role::NameServer => {
                if members.name_server.is_some() {
                    return Err(Some(JoinError::Occupied));
                }
                members.name_server = Some(space.id);
                (segment.prefixes.gateway_v4(), segment.prefixes.gateway_v6())
            }
        }
    };
    // The segment's stack holds the gateway's addresses alone and takes
    // every packet: the space's addresses are on its `lo` and on its
    // sockets, which are bound to them. A name server's are the gateway's,
    // so that what it sends to the gateway stays on its own `lo`.
    space.lo_add(Some(Ipv4Cidr::new(v4, 32)), Some(Ipv6Cidr::new(v6, 128)));
    let serves_names = role == Role::NameServer;
    *place = Some(Place { segment: segment.clone(), v4, v6, serves_names });
    drop(place);
    let name = segment.name();
    if serves_names {
        info!("Net: network space {} serves the names of segment {name} at {v4}, {v6}", space.id);
    } else {
        info!("Net: network space {} joined segment {name} as {v4}, {v6}", space.id);
    }
    Ok(())
}

impl Members {
    /// Adds `space` as a member at `v4` and `v6`, or for none the next free
    /// hosts of `prefixes`, and gives the addresses it took: `Err(None)` if
    /// the list has no room for it.
    fn admit(
        &mut self,
        space: &SpaceRef,
        prefixes: Prefixes,
        v4: Option<Ipv4Address>,
        v6: Option<Ipv6Address>,
    ) -> Result<(Ipv4Address, Ipv6Address), Option<JoinError>> {
        let list = &mut self.list;
        list.retain(|member| member.space.strong_count() > 0);
        if list.len() >= MEMBERS_MAX {
            return Err(Some(JoinError::NoRoom));
        }
        let chosen = |choice: Choice| match choice {
            Choice::Outside => Some(JoinError::Invalid),
            Choice::Occupied => Some(JoinError::Occupied),
            Choice::NoRoom => Some(JoinError::NoRoom),
        };
        let v4 = subnet::choose_v4(prefixes.v4(), v4, |at| list.iter().any(|m| m.v4 == at))
            .map_err(chosen)?;
        let v6 = subnet::choose_v6(prefixes.v6(), v6, |at| list.iter().any(|m| m.v6 == at))
            .map_err(chosen)?;
        let member = Member { v4, v6, space: Arc::downgrade(space) };
        list.push_within_capacity(member).map_err(|_| None)?;
        Ok((v4, v6))
    }
}

/// Takes `space` off its segment, if it is on one, and has its sockets that
/// listen or are bound to a port let go of the segment's stack, so that
/// what is sent there to the addresses it had reaches whatever space takes
/// them next, and a name server that comes after it gets port 53.
pub fn leave(space: &NetworkSpace) {
    let taken = space.place.lock().take();
    if let Some(place) = taken {
        let segment = place.depart(space);
        space.leave_hosts(&segment.interface);
    }
}

impl Place {
    /// A copy of it, as [`NetworkSpace::place`] gives it.
    fn copy(&self) -> Where {
        Where {
            interface: self.segment.interface.clone(),
            v4: self.v4,
            v6: self.v6,
            prefixes: self.segment.prefixes,
            name: self.segment.name.clone(),
            serves_names: self.serves_names,
        }
    }

    /// Takes `space`'s addresses off its segment and its own `lo`, and gives
    /// back the segment: a name server's going gives the gateway's port 53
    /// back to the machine's resolver.
    fn depart(self, space: &NetworkSpace) -> SegmentRef {
        let Place { segment, v4, v6, serves_names } = self;
        {
            let mut members = segment.members.lock();
            if serves_names {
                members.name_server = None;
            } else {
                members.list.retain(|member| member.v4 != v4);
            }
        }
        space.lo_remove(v4, v6);
        if serves_names {
            info!(
                "Net: network space {} no longer serves the names of segment {}: its gateway \
                 carries port 53 to the machine's resolver again",
                space.id,
                segment.name()
            );
        }
        segment
    }
}

/// Where a packet to `to` from `space` goes (ADR 0638).
pub fn route(space: &NetworkSpace, to: IpAddress) -> Route {
    let prefixes = space.place.lock().as_ref().map(|place| place.segment.prefixes);
    subnet::route(to, |own| space.loopback.stack.lock().has_address(own), prefixes.as_ref())
}

/// The stacks and the addresses on them where a socket of a space bound to
/// `address` (any if none) and to the interface numbered `device` (0 for
/// none), of `versions` of IP, with its port, is: its `lo`, up or down, as a
/// Linux socket binds and listens on a `lo` that is down (nothing is sent
/// through it until it is up), and its place on a segment, for any address
/// at its own addresses there and for one of its own at that one, on any
/// port, or on port 53 alone for a name server's (ADR 0643).
pub type Stacks = Flatten<array::IntoIter<Option<(InterfaceRef, Option<IpAddress>)>, 3>>;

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

    /// How many spaces it is below.
    pub fn level(&self) -> u32 {
        self.parent.as_ref().map_or(0, |parent| parent.level() + 1)
    }

    /// Whether its `lo` is up.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Acquire)
    }

    /// Brings its `lo` up or down.
    pub fn set_up(&self, up: bool) {
        self.up.store(up, Ordering::Release);
    }

    /// Its `lo`.
    pub fn lo(&self) -> InterfaceRef {
        InterfaceRef::Space(self.loopback.clone())
    }

    /// A copy of its place on a segment, if it has one, and which way what
    /// it sends to the gateway's `port` goes (ADR 0643), in one hold of its
    /// place's lock: the segment's members' lock is taken under it, to ask
    /// whether the segment has a name server, for port 53 alone.
    pub fn gateway(&self, port: u16) -> Option<(Where, GatewayWay)> {
        let place = self.place.lock();
        let place = place.as_ref()?;
        let way = subnet::gateway_way(port, || place.segment.members.lock().name_server.is_some());
        Some((place.copy(), way))
    }

    /// A copy of its place on a segment, if it has one.
    pub fn place(&self) -> Option<Where> {
        self.place.lock().as_ref().map(Place::copy)
    }

    /// The address of `like`'s version a connection made through a
    /// publication shows as its own: the space's place on its segment, or
    /// else its loopback address.
    pub fn shown_for(&self, like: IpAddress) -> IpAddress {
        match self.place() {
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

    /// Its interfaces, as `lo` and `eth0` are listed.
    pub fn interfaces(&self) -> Flatten<array::IntoIter<Option<InterfaceRef>, 2>> {
        let place = self.place().map(|place| InterfaceRef::Space(place.interface));
        [Some(self.lo()), place].into_iter().flatten()
    }

    /// The stacks a socket bound to `address`, `device` and `port` is on, as
    /// [`Stacks`] says, with the address its part there is bound to.
    pub fn stacks(
        &self,
        address: Option<IpAddress>,
        device: u32,
        versions: Versions,
        port: u16,
    ) -> Stacks {
        let mut found: [Option<(InterfaceRef, Option<IpAddress>)>; 3] = [None, None, None];
        let mut at = 0;
        let lo_has = |address: IpAddress| self.loopback.stack.lock().has_address(address);
        if (device == 0 || device == 1) && address.is_none_or(lo_has) {
            found[at] = Some((self.lo(), address));
            at += 1;
        }
        let on_segment = |place: &Where| {
            (device == 0 || device == 2) && subnet::on_segment(port, place.serves_names)
        };
        if let Some(place) = self.place().filter(on_segment) {
            let segment = InterfaceRef::Space(place.interface.clone());
            match address {
                None => {
                    if matches!(versions, Versions::Ipv4 | Versions::Both) {
                        found[at] = Some((segment.clone(), Some(IpAddress::Ipv4(place.v4))));
                        at += 1;
                    }
                    if matches!(versions, Versions::Ipv6 | Versions::Both) {
                        found[at] = Some((segment, Some(IpAddress::Ipv6(place.v6))));
                    }
                }
                Some(own) if subnet::own_on_segment(own, place.v4, place.v6) => {
                    found[at] = Some((segment, Some(own)));
                }
                Some(_) => {}
            }
        }
        found.into_iter().flatten()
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
    /// not, or that is its own or its place's; no_room.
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
        let place = self.place();
        let places =
            place.as_ref().map(|place| [IpAddress::Ipv4(place.v4), IpAddress::Ipv6(place.v6)]);
        let mut stack = self.loopback.stack.lock();
        let has = stack.has_address(address);
        if add && has {
            return Err(error(Kernel::Occupied));
        }
        if !add && (!has || places.is_some_and(|places| places.contains(&address))) {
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

    /// Has each socket noted by [`NetworkSpace::host`] let go of `segment`'s
    /// stack, which the space has left: one at a time, with `hosted` let go
    /// while the socket's own lock is taken, and with nothing to allocate,
    /// as leaving cannot fail. The list is walked from its end, so that the
    /// sockets that are gone, which [`NetworkSpace::host`] takes out of it
    /// meanwhile, move none of those still to be reached past the walk; and
    /// one noted after the walk began was noted after the place went, and
    /// lets go of the segment itself (`InetSocket`'s `hosted`).
    fn leave_hosts(&self, segment: &Interface) {
        let mut at = self.hosted.lock().len();
        while at > 0 {
            at -= 1;
            let socket = self.hosted.lock().get(at).and_then(Weak::upgrade);
            if let Some(socket) = socket {
                socket.leave_segment(segment);
            }
        }
    }

    /// The sockets noted by [`NetworkSpace::host`] that still live.
    fn hosts(&self) -> Result<Vec<Arc<InetSocket, Kmalloc>, Kmalloc>, Status> {
        let hosted = self.hosted.lock();
        let mut found = Vec::new_in(kmalloc());
        found.try_reserve_exact(hosted.len()).map_err(|_| error(Kernel::NoMemory))?;
        for socket in hosted.iter().filter_map(Weak::upgrade) {
            let _ = found.push_within_capacity(socket);
        }
        Ok(found)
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
        if let Some(place) = self.place.get_mut().take() {
            place.depart(self);
        }
        info!("Net: network space {} is gone", self.id);
    }
}

/// Publishes the machine's port `host` of `protocol`, on `address` or all
/// of the machine's, to the sockets of `space` that serve `container`:
/// the pools and parts are made for those that do now, and for those that
/// come to later ([`NetworkSpace::entries_for`]).
///
/// # Errors
///
/// missing_rights unless the space's authority receives on `host`;
/// occupied if the machine's port is taken or published already; no_room
/// for too many; no_memory.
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
    let versions = match address {
        None => Versions::Both,
        Some(IpAddress::Ipv4(_)) => Versions::Ipv4,
        Some(IpAddress::Ipv6(_)) => Versions::Ipv6,
    };
    let held = Tables::take_on(TablesRef::machine(), protocol, versions, host, 0, Reuse::NONE)
        .ok_or(error(Kernel::Occupied))?;
    let entry = Entry { id: next_id(), protocol, host, container, address };
    // Room for it was made with the space; the port goes back if it fails.
    {
        let mut published = space.published.lock();
        if published.len() >= PUBLISHED_MAX
            || published.iter().filter(|p| p.entry.container == container).count() >= PER_PORT
        {
            return Err(error(Kernel::NoRoom));
        }
        if published.iter().any(|p| p.entry.protocol == protocol && p.entry.host == host) {
            return Err(error(Kernel::Occupied));
        }
        published
            .push_within_capacity(Published { entry, held: Some(held) })
            .map_err(|_| error(Kernel::NoRoom))?;
    }
    // Its pools and parts are made after `published` is let go.
    for socket in space.hosts()? {
        socket.publish(&entry);
    }
    Ok(())
}

/// Takes the publication of the machine's `host` port of `protocol` away.
///
/// # Errors
///
/// not_found if the space published none; no_memory.
pub fn unpublish(space: &SpaceRef, protocol: Protocol, host: u16) -> Result<(), Status> {
    let removed = {
        let mut published = space.published.lock();
        let at = published
            .iter()
            .position(|p| p.entry.protocol == protocol && p.entry.host == host)
            .ok_or(File::NotFound.status(0))?;
        published.swap_remove(at)
    };
    for socket in space.hosts()? {
        socket.unpublish(removed.entry.id);
    }
    // The machine's port is free once its pools are gone.
    drop(removed);
    Ok(())
}

/// The interfaces a listing for `space` shows: the machine's if it is none,
/// else the space's own.
pub fn listed(space: Option<&NetworkSpace>) -> impl Iterator<Item = InterfaceRef> {
    let machine = iter::once(space.is_none()).filter(|&machine| machine);
    let machine = machine.flat_map(|_| super::interfaces().map(InterfaceRef::Machine));
    let own = space.into_iter().flat_map(NetworkSpace::interfaces);
    machine.chain(own)
}
