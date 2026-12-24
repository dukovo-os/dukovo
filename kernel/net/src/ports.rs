// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which TCP and UDP ports sockets hold (ADR 0183): one socket a port, of
//! each protocol, whatever address it is bound to. A socket holds its
//! port from when it is bound until it is closed, and a connection made
//! from a port the kernel picked holds it until its last packets have
//! gone, so that a new connection does not take the place of one still
//! closing. The connections a listening socket takes hold none of their
//! own.
//!
//! The ports are the [`Tables`]' of one network: the machine's, or a
//! network space's own (ADR 0638), in which a port taken is free in every
//! other. A port taken is a [`Held`], which keeps the tables it was taken
//! from.
//!
//! Sockets bound to an interface (SO_BINDTODEVICE) before they take a
//! port may share it, one an interface, as on Linux: a DHCP client has a
//! socket on port 68 of each card (ADR 0191). A port shared so is held
//! while any of them holds it, and a socket bound to no interface cannot
//! take it meanwhile. In the same way ports published on one of the
//! machine's addresses each ([`Tables::take_at`]) may be one and the same
//! port, an address each.
//!
//! IPv4 and IPv6 have ports of their own (ADR 0332): a socket of
//! AF_INET holds IPv4's, one of AF_INET6 that is IPV6_V6ONLY IPv6's, and
//! one of AF_INET6 that takes both holds the port in both, as on Linux,
//! so that a server may listen on port 22 over both through one socket
//! or two.
//!
//! UDP sockets that set SO_REUSEADDR before they take a port share it
//! with the others that did, and those that set SO_REUSEPORT with the
//! others that set that, as on Linux (ADR 0336): two programs both hear
//! mDNS on port 5353. A ping socket's echo identifier
//! is held as a port is, of a protocol of its own.
//!
//! Who holds a port that others may hold too is kept in its tables' own
//! [`SharedPorts`], a list that grows as they come, so that what one
//! network's sockets share takes no room from another's.

use alloc::vec::Vec;
use core::ops::Deref;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_abi::network::EPHEMERAL_FIRST;
use radix_abi::startup::NETWORK_SLOTS;
use radix_random as random;
use radix_sync::Mutex;
use smoltcp::wire::IpAddress;

use crate::mem::{ALLOC, Alloc};

/// A transport protocol, which has ports of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// TCP's.
    Tcp,
    /// UDP's.
    Udp,
    /// Ping sockets' echo identifiers.
    Ping,
}

/// The versions of IP whose ports a socket holds: one, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Versions {
    /// IPv4's alone.
    Ipv4,
    /// IPv6's alone.
    Ipv6,
    /// Both: a socket of IPv6 that is not IPV6_V6ONLY.
    Both,
}

impl Versions {
    /// Whether they are `version`'s, IPv6's when `v6`.
    fn has(self, v6: bool) -> bool {
        match self {
            Versions::Ipv4 => !v6,
            Versions::Ipv6 => v6,
            Versions::Both => true,
        }
    }

    /// Those that both `self` and `other` have, if any: what a socket of
    /// `self` serves of what is published for `other`.
    pub fn common(self, other: Versions) -> Option<Versions> {
        match (self, other) {
            (Versions::Both, common) | (common, Versions::Both) => Some(common),
            (one, two) => (one == two).then_some(one),
        }
    }

    /// Each version, as whether it is IPv6.
    fn each(self) -> impl Iterator<Item = bool> {
        [false, true].into_iter().filter(move |&v6| self.has(v6))
    }
}

/// A bit for each port.
struct Table {
    words: [AtomicU64; 1024],
}

/// Where the next search for a port of the kernel's own starts.
struct Cursor(AtomicUsize);

/// The ports of one network: TCP's, UDP's and ping's tables, IPv4's then
/// IPv6's, 48 KiB in all, so that a network space's are made on the heap
/// (ADR 0058).
pub struct Tables {
    tables: [Table; 6],
    cursors: [Cursor; 3],
    /// The ports the kernel picks from, the first in the high half and the
    /// last in the low: EPHEMERAL_FIRST to 65,535 until
    /// [`Tables::set_range`] says another.
    range: AtomicU32,
    /// Who holds the ports that more than one may hold. Public for the
    /// kernel to give it its place in tables made of zeroed memory, where
    /// it is the one field for which zeros are no value.
    pub shared: SharedPorts,
}

/// [`Tables::range`] before anything sets it.
const DEFAULT_RANGE: u32 = ((EPHEMERAL_FIRST as u32) << 16) | 0xffff;

impl Tables {
    /// Tables in which no port is held, for a static's initializer: made
    /// anywhere else, they are 48 KiB on a frame.
    #[expect(clippy::large_stack_arrays, reason = "a static's initializer holds them")]
    pub const fn empty() -> Tables {
        Tables {
            tables: [const { Table { words: [const { AtomicU64::new(0) }; 1024] } }; 6],
            cursors: [const { Cursor(AtomicUsize::new(0)) }; 3],
            range: AtomicU32::new(DEFAULT_RANGE),
            shared: SharedPorts::new(),
        }
    }

    /// The ports the kernel picks from, the first and the last: Linux's
    /// `ip_local_port_range`.
    pub fn range(&self) -> (u16, u16) {
        let range = self.range.load(Ordering::Relaxed);
        ((range >> 16) as u16, range as u16)
    }

    /// Has the kernel pick from `first` to `last` from now on, which must
    /// be ports, `first` not above `last`: false, and nothing changed, if
    /// they are not.
    pub fn set_range(&self, first: u16, last: u16) -> bool {
        if first == 0 || first > last {
            return false;
        }
        self.range.store((u32::from(first) << 16) | u32::from(last), Ordering::Relaxed);
        true
    }

    fn table(&self, protocol: Protocol, v6: bool) -> &Table {
        &self.tables[protocol as usize * 2 + usize::from(v6)]
    }

    /// Whether a socket holds `port` of `protocol` and IPv6 if `v6`, else
    /// IPv4, in these tables, alone or with others.
    pub fn held(&self, protocol: Protocol, v6: bool, port: u16) -> bool {
        let (word, bit) = place(port);
        self.table(protocol, v6).words[word].load(Ordering::Acquire) & bit != 0
    }

    /// Takes `port` (1 to 65,535) of `protocol` and `versions` in the
    /// tables `owner` is, unless a socket holds it in any of them.
    pub fn take<O: Deref<Target = Tables>>(
        owner: O,
        protocol: Protocol,
        versions: Versions,
        port: u16,
    ) -> Option<Held<O>> {
        Tables::take_on(owner, protocol, versions, port, 0, Reuse::NONE)
    }

    /// Takes `port` (1 to 65,535) of `protocol` and `versions` in the
    /// tables `owner` is, on the interface numbered `device`, for a socket
    /// bound to it, unless a socket bound to no interface or to that one
    /// holds it; on 0, alone. With `reuse`, others that reuse it alike may
    /// hold it too, whatever their interfaces, and it is taken beside
    /// them. `None` too when there is no memory to note one that shares.
    pub fn take_on<O: Deref<Target = Tables>>(
        owner: O,
        protocol: Protocol,
        versions: Versions,
        port: u16,
        device: u32,
        reuse: Reuse,
    ) -> Option<Held<O>> {
        Tables::take_as(owner, protocol, versions, port, Holder { device, address: None, reuse })
    }

    /// Takes `port` (1 to 65,535) of `protocol` in the tables `owner` is,
    /// on `address` alone, for what is published there: another may take it
    /// on another address, and no socket may that is not bound so.
    pub fn take_at<O: Deref<Target = Tables>>(
        owner: O,
        protocol: Protocol,
        port: u16,
        address: IpAddress,
    ) -> Option<Held<O>> {
        let versions = match address {
            IpAddress::Ipv4(_) => Versions::Ipv4,
            IpAddress::Ipv6(_) => Versions::Ipv6,
        };
        let holder = Holder { address: Some(address), ..Holder::default() };
        Tables::take_as(owner, protocol, versions, port, holder)
    }

    fn take_as<O: Deref<Target = Tables>>(
        owner: O,
        protocol: Protocol,
        versions: Versions,
        port: u16,
        holder: Holder,
    ) -> Option<Held<O>> {
        if port == 0 {
            return None;
        }
        let tables = &*owner;
        let mut taken = [false; 2];
        for v6 in versions.each() {
            if !tables.take_one(protocol, v6, port, holder) {
                // Those taken go back.
                for (v6, _) in [false, true].into_iter().zip(taken).filter(|(_, t)| *t) {
                    tables.release(protocol, v6, port, holder);
                }
                return None;
            }
            taken[usize::from(v6)] = true;
        }
        Some(Held { owner, protocol, versions, port, holder })
    }

    /// Takes a port of `protocol` and `versions` that no socket holds, from
    /// those the kernel picks from ([`Tables::range`]), in the tables `owner`
    /// is. For TCP, the
    /// next free one after a place chosen at random the first time, so that
    /// the ports a machine uses are not guessed from its boot, and one just
    /// closed is not soon used again for a connection still closing at the
    /// other end. For UDP, the first free one from a place chosen at random
    /// each time (RFC 6056's first algorithm), as Linux picks them: a DNS
    /// answer is taken for a query's by its port and a 16-bit number, which
    /// together an attacker off the path must guess (ADR 0193). A port is
    /// picked that none holds, and held as `reuse` says, so that others that
    /// reuse ports alike may take it beside it, as on Linux.
    pub fn take_any<O: Deref<Target = Tables> + Clone>(
        owner: O,
        protocol: Protocol,
        versions: Versions,
        reuse: Reuse,
    ) -> Option<Held<O>> {
        let cursor = &owner.cursors[protocol as usize].0;
        let (first, last) = owner.range();
        let count = usize::from(last) - usize::from(first) + 1;
        if protocol != Protocol::Tcp {
            cursor.store(random::u64() as usize % count, Ordering::Relaxed);
        } else if cursor.load(Ordering::Relaxed) == 0 {
            let start = (random::u64() % count as u64) as usize + 1;
            let _ = cursor.compare_exchange(0, start, Ordering::Relaxed, Ordering::Relaxed);
        }
        for _ in 0..count {
            let next = cursor.fetch_add(1, Ordering::Relaxed);
            let port = usize::from(first) + next % count;
            let Some(held) = Tables::take(owner.clone(), protocol, versions, port as u16) else {
                continue;
            };
            if !reuse.any() {
                return Some(held);
            }
            // Free: held anew to be shared. Another may take it between, and
            // if it shares too, the two do.
            drop(held);
            if let Some(held) =
                Tables::take_on(owner.clone(), protocol, versions, port as u16, 0, reuse)
            {
                return Some(held);
            }
        }
        None
    }

    /// Takes `port` of `protocol` and one version of IP for `holder`, as
    /// [`Tables::take_on`] and [`Tables::take_at`] say.
    fn take_one(&self, protocol: Protocol, v6: bool, port: u16, holder: Holder) -> bool {
        let (word, bit) = place(port);
        let words = &self.table(protocol, v6).words;
        if holder.alone() {
            // Another socket's, if set: no hold is made, as dropping one
            // frees the port.
            return words[word].fetch_or(bit, Ordering::AcqRel) & bit == 0;
        }
        let Some(mut shared) = self.shared.lock_with_room() else { return false };
        let before = words[word].fetch_or(bit, Ordering::AcqRel);
        if before & bit != 0 {
            // Held by one socket alone, or by some this one may not be beside.
            let mut holders = shared.iter().filter(|s| s.holds(protocol, v6, port)).peekable();
            if holders.peek().is_none() || !holders.all(|s| s.holder.beside(&holder)) {
                return false;
            }
        }
        // There is room for it.
        let _ = shared.push_within_capacity(Shared { protocol, v6, port, holder });
        true
    }

    /// Lets go of `port` of `protocol` and one version of IP, which
    /// `holder` holds, alone or with others.
    fn release(&self, protocol: Protocol, v6: bool, port: u16, holder: Holder) {
        let (word, bit) = place(port);
        let words = &self.table(protocol, v6).words;
        if holder.alone() {
            words[word].fetch_and(!bit, Ordering::Release);
            return;
        }
        let mut shared = self.shared.0.lock();
        let ours = Shared { protocol, v6, port, holder };
        if let Some(at) = shared.iter().position(|s| *s == ours) {
            shared.swap_remove(at);
        }
        if !shared.iter().any(|s| s.holds(protocol, v6, port)) {
            words[word].fetch_and(!bit, Ordering::Release);
        }
    }
}

/// Who holds the ports of one network that more than one may hold: those
/// of sockets bound to an interface, of sockets that reuse ports, and of
/// what is published on an address. It grows as they come. Nothing is
/// locked under its lock, and nothing allocated: a socket's port is let go
/// on its interface's thread, which must not wait for memory.
pub struct SharedPorts(Mutex<Vec<Shared, Alloc>>);

impl SharedPorts {
    /// Those of tables in which no port is held.
    #[expect(clippy::new_without_default, reason = "made in a const, where no Default is")]
    pub const fn new() -> SharedPorts {
        SharedPorts(Mutex::new(Vec::new_in(ALLOC)))
    }

    /// The list, locked, with room for one more: `None` if there is no
    /// memory for it, which is asked for with the lock let go.
    fn lock_with_room(&self) -> Option<radix_sync::MutexGuard<'_, Vec<Shared, Alloc>>> {
        loop {
            let mut held = self.0.lock();
            if held.len() < held.capacity() {
                return Some(held);
            }
            let wanted = held.len() * 2 + 4;
            drop(held);
            let mut longer = Vec::new_in(ALLOC);
            longer.try_reserve_exact(wanted).ok()?;
            held = self.0.lock();
            if held.len() == held.capacity() && held.len() < longer.capacity() {
                for shared in held.iter() {
                    // There is room for each.
                    let _ = longer.push_within_capacity(*shared);
                }
                core::mem::swap(&mut *held, &mut longer);
            }
            // The list not kept is freed with the lock let go, and the room
            // looked at again, which another may have taken.
            drop(held);
        }
    }
}

/// How a datagram socket shares its port, as on Linux (ADR 0336): with
/// SO_REUSEADDR, with the others that set it; with SO_REUSEPORT, with
/// the others that set that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reuse {
    /// SO_REUSEADDR.
    pub address: bool,
    /// SO_REUSEPORT.
    pub port: bool,
}

impl Reuse {
    /// Shared with none.
    pub const NONE: Reuse = Reuse { address: false, port: false };

    /// Whether it shares with any.
    fn any(self) -> bool {
        self.address || self.port
    }

    /// Whether a socket that reuses as this does may share a port with
    /// one that reuses as `other` does: both set SO_REUSEADDR, or both
    /// SO_REUSEPORT.
    fn with(self, other: Reuse) -> bool {
        (self.address && other.address) || (self.port && other.port)
    }
}

/// What a holder of a port lets others hold beside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Holder {
    /// The interface it holds the port on, 0 for every one.
    device: u32,
    /// The address it holds the port on, or every one.
    address: Option<IpAddress>,
    /// How it reuses the port.
    reuse: Reuse,
}

impl Holder {
    /// Whether it holds its ports alone: the bit of each says all there is
    /// to know.
    fn alone(&self) -> bool {
        self.device == 0 && self.address.is_none() && !self.reuse.any()
    }

    /// Whether `other` may hold a port beside this one: both reuse it
    /// alike, or they are bound to two interfaces or two addresses.
    fn beside(&self, other: &Holder) -> bool {
        self.reuse.with(other.reuse)
            || (self.device != 0 && other.device != 0 && self.device != other.device)
            || matches!((self.address, other.address), (Some(one), Some(two)) if one != two)
    }
}

/// A port of one version of IP that `holder` holds and others may hold
/// too: its bit is set while any is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shared {
    protocol: Protocol,
    v6: bool,
    port: u16,
    holder: Holder,
}

impl Shared {
    /// Whether it holds `port` of `protocol` and one version of IP.
    fn holds(&self, protocol: Protocol, v6: bool, port: u16) -> bool {
        self.protocol == protocol && self.v6 == v6 && self.port == port
    }
}

/// How many ranges of ports [`Ranges`] holds: one for each of a program's
/// network capabilities (radix-startup(2)'s NETWORK_SLOTS).
pub const RANGES_MAX: usize = NETWORK_SLOTS as usize;

/// The ranges of ports a holder of network capabilities receives on, one
/// for each capability with the receive right, up to [`RANGES_MAX`]: a
/// service that listens on ports 80 and 443 is given a capability for
/// each, and a network space it makes publishes both (ADR 0638). Each is
/// kept as its first and its last port, so that all of them take 32 bytes,
/// which each call that binds, connects or sends through a capability
/// copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranges {
    /// The first `count` of them, each its first and last port.
    ranges: [(u16, u16); RANGES_MAX],
    count: u8,
}

impl Ranges {
    /// No port.
    pub const NONE: Ranges = Ranges { ranges: [(0, 0); RANGES_MAX], count: 0 };

    /// The `count` ports from `first`: a network capability's range.
    pub fn of(first: u64, count: u64) -> Ranges {
        let mut ranges = Ranges::NONE;
        ranges.add(first, count);
        ranges
    }

    /// Adds the `count` ports from `first`, unless it has that range
    /// already or has [`RANGES_MAX`]. Ports past 65,535 are none.
    pub fn add(&mut self, first: u64, count: u64) {
        let Ok(start) = u16::try_from(first) else { return };
        if count == 0 {
            return;
        }
        let last = u16::try_from(first.saturating_add(count - 1)).unwrap_or(u16::MAX);
        let held = usize::from(self.count);
        if held == RANGES_MAX || self.ranges[..held].contains(&(start, last)) {
            return;
        }
        self.ranges[held] = (start, last);
        self.count += 1;
    }

    /// Whether `port` is in one of them.
    pub fn has(&self, port: u16) -> bool {
        let held = &self.ranges[..usize::from(self.count)];
        held.iter().any(|&(first, last)| (first..=last).contains(&port))
    }
}

/// A port a socket holds, until it is dropped. `owner` is the [`Tables`] it
/// was taken in, which it keeps.
pub struct Held<O: Deref<Target = Tables>> {
    owner: O,
    protocol: Protocol,
    versions: Versions,
    port: u16,
    holder: Holder,
}

impl<O: Deref<Target = Tables>> Held<O> {
    /// The port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether others may hold it too, on other interfaces.
    pub fn shared(&self) -> bool {
        self.holder.device != 0
    }
}

impl<O: Deref<Target = Tables>> Drop for Held<O> {
    fn drop(&mut self) {
        for v6 in self.versions.each() {
            self.owner.release(self.protocol, v6, self.port, self.holder);
        }
    }
}

fn place(port: u16) -> (usize, u64) {
    (usize::from(port) / 64, 1 << (port % 64))
}
