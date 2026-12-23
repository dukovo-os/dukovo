// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bridges, VLANs (ADR 0333) and bonds (ADR 0677): interfaces whose frames
//! go through other interfaces' links, as Linux's `bridge`, `vlan` and
//! `bond` links do.
//!
//! A VLAN interface, `net0.7`, is on a parent's link: what it sends goes
//! out of its parent tagged for its VLAN, and the frames its parent
//! receives tagged for it come to it untagged. It has its parent's MAC
//! address. A bridge, `br0`, joins its ports into one network: a frame a
//! port receives goes on to the port its destination was last heard on,
//! or to every other port, and to the bridge's own stack when it is for
//! the bridge or for every machine; what the bridge's stack sends goes out
//! of the port its destination was heard on, or of every port. A port
//! has no addresses of its own while it is one, as on Linux; the bridge
//! takes the first port's MAC address, as Linux's takes its lowest. A bond
//! uses several cards as one, its ports ([`mod@bond`]).
//!
//! Each interface's frames pass through [`hooks`] (radix-net's
//! [`Hooks`]): its link's frames for the interfaces above it are taken
//! out of what it receives into those interfaces' queues, and theirs to
//! send come from its queue. The queues are taken under one lock, which
//! a stack's lock may be held under but which never holds one: the
//! interfaces never wait for one another's stacks. An interface given a
//! frame is woken once the poll that gave it has let go of its stack
//! ([`wake_given`]).
//!
//! A bridge, bond or VLAN is made from a program, through the network
//! capability's control right ([`add`], radix-network(2)'s `add_link`),
//! and its stack on a thread of its own with a stack large enough to make
//! one on. One taken away (`remove_link`) is gone from every listing and
//! takes no more frames; its place among the interfaces is kept for a link
//! of its name, which has it again with nothing of the one before, and is
//! no other's until the machine restarts: sockets have places on its stack.
//!
//! A tunnel (ADR 0339) is made and taken away the same way, its stack on
//! a thread of its own; its packets go through its program
//! ([`super::tunnel`]), not through other interfaces.
//!
//! The LAN ports of network spaces (ADR 0944) are on interfaces' links by
//! the same hooks, in a table of their own ([`lan`]). How long a packet
//! each interface takes, no longer than those beneath it, is [`mod@mtu`]
//! (ADR 0676).

mod bond;
mod lan;
mod mtu;

pub(super) use bond::readdress;
pub use bond::{
    Standing as BondStanding, bond_port, set_bond, standing as bond_standing, tend,
    wire as bond_wire,
};
pub use lan::{
    Lan, LanMode, PortId, Wanted, add_port, announce, attach_port, filters_due, is_port_address,
    log_filter, port_stack, remove_port, set_port_addresses,
};
pub use mtu::{add_card as add_card_mtu, mtu_most, set_mtu, settle as settle_mtus};

use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use radix_klog::{TextBuf, info};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::layer2::{self, FDB_ENTRIES, Fdb, Heard};
use radix_net::mtu::{Beneath, Mtus};
use radix_net::queue::{Packet, Place};
use radix_net::{Hooks, Note, Taken};
use radix_sync::Mutex;

use super::{MAX_INTERFACES, kmalloc, numbered};
use crate::sched::{self, Options, Policy, wait};

/// The packets each queue holds at most.
const QUEUE_PACKETS: usize = 256;
/// The bytes a queue of one of the machine's interfaces holds: the windows
/// of a few TCP connections (ADR 0674).
const QUEUE_BYTES: usize = 512 * 1024;

/// What a bridge, VLAN or tunnel interface is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A bridge, which its ports join.
    Bridge,
    /// A VLAN on the interface numbered `parent`, with the VLAN number
    /// `id`.
    Vlan { parent: usize, id: u16 },
    /// A tunnel, whose packets a program carries (ADR 0339).
    Tunnel,
    /// A bond, which cards join (ADR 0677).
    Bond,
}

/// The link of a bridge or VLAN interface: frames from its queue, and to
/// those of the interfaces beneath it.
pub struct Virtual {
    /// Its interface's number.
    pub number: usize,
    /// Its MAC address.
    pub mac: [u8; 6],
}

impl Virtual {
    /// The next packet for its stack, copied into `frame`.
    pub fn receive(&self, frame: &mut [u8]) -> Option<Taken> {
        let mut state = STATE.lock();
        state.up.get_mut(self.number)?.as_mut()?.pop(frame)
    }

    /// Sends `frame`, its stack's, with what `note` says it needs, through
    /// the interfaces beneath it, whose links do it: false if none took it.
    pub fn send(&self, frame: &[u8], note: Note) -> bool {
        let now = sched::now_ns();
        let mut state = STATE.lock();
        match state.roles.get(self.number).copied().flatten() {
            Some(Role::Vlan { parent, id }) => {
                let tag = layer2::tag(id);
                Packet::tagged(frame, note, &tag)
                    .is_some_and(|packet| state.give_out(parent, &packet))
            }
            Some(Role::Bridge) => state.bridge_out(self.number, frame, note, None, now),
            Some(Role::Bond) => state.bond_out(self.number, frame, note, now),
            Some(Role::Tunnel) | None => false,
        }
    }
}

/// A queue of packets, on the heap.
pub(super) type Queue = radix_net::queue::Queue<Vec<u8, Kmalloc>, Vec<Place, Kmalloc>>;

/// An empty queue of `bytes` bytes: `None` without the memory.
pub(super) fn queue(bytes: usize) -> Option<Queue> {
    let places = super::values(Place::default, QUEUE_PACKETS)?;
    Some(Queue::new(radix_mm::bytes::zeroed(bytes, kmalloc()).ok()?, places))
}

/// A bridge's table of where it heard each machine.
type Table = Fdb<Vec<Option<Heard>, Kmalloc>>;

/// The bridges and VLANs, their queues and what the bridges heard.
struct State {
    roles: [Option<Role>; MAX_INTERFACES],
    /// The bridge or bond each interface is a port of.
    master: [Option<usize>; MAX_INTERFACES],
    /// Each bridge's and VLAN's own address.
    macs: [[u8; 6]; MAX_INTERFACES],
    /// The frames for each bridge's and VLAN's stack.
    up: [Option<Queue>; MAX_INTERFACES],
    /// The frames for each interface's link to send, of the interfaces
    /// above it.
    out: [Option<Queue>; MAX_INTERFACES],
    fdb: [Option<Table>; MAX_INTERFACES],
    bonds: [Option<bond::Kept>; MAX_INTERFACES],
    /// Frames lost because the interface's queue was full.
    lost: [u64; MAX_INTERFACES],
    /// The LAN ports of every interface, by slot, grown with no lock held.
    ports: Vec<Option<lan::Port>, Kmalloc>,
    /// How each interface's frames are sorted among its ports.
    demux: [Option<lan::Demux>; MAX_INTERFACES],
    /// The frames each interface's ports send its own stack.
    inward: [Option<Queue>; MAX_INTERFACES],
    /// Each interface's MTU, and what a card or tunnel says of its own.
    mtus: Mtus<MAX_INTERFACES>,
    own_mtu: [Option<Beneath>; MAX_INTERFACES],
    /// The serial of the last port made.
    serial: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    roles: [None; MAX_INTERFACES],
    master: [None; MAX_INTERFACES],
    macs: [[0; 6]; MAX_INTERFACES],
    up: [const { None }; MAX_INTERFACES],
    out: [const { None }; MAX_INTERFACES],
    fdb: [const { None }; MAX_INTERFACES],
    bonds: [const { None }; MAX_INTERFACES],
    lost: [0; MAX_INTERFACES],
    ports: Vec::new_in(HEAP.with(Flags::MAY_SLEEP)),
    demux: [const { None }; MAX_INTERFACES],
    inward: [const { None }; MAX_INTERFACES],
    mtus: Mtus::new(),
    own_mtu: [None; MAX_INTERFACES],
    serial: 0,
});

/// The interfaces given frames since they were last woken, a bit each.
static GIVEN: AtomicU32 = AtomicU32::new(0);

/// Whether any bridge, VLAN or LAN port was made: until one is, no frame
/// is looked at on its way.
static ANY: AtomicBool = AtomicBool::new(false);

impl State {
    /// Puts `packet` in interface `number`'s queue of packets to send, and
    /// marks it to be woken: false if it has none or it is full.
    fn give_out(&mut self, number: usize, packet: &Packet<'_>) -> bool {
        let Some(queue) = self.out.get_mut(number).and_then(Option::as_mut) else { return false };
        let given = queue.push(packet);
        if given {
            GIVEN.fetch_or(1 << number, Ordering::Relaxed);
        } else {
            self.lost[number] += 1;
        }
        given
    }

    /// Puts `packet` in the queue of interface `number`'s stack, likewise.
    fn give_up(&mut self, number: usize, packet: &Packet<'_>) -> bool {
        let Some(queue) = self.up.get_mut(number).and_then(Option::as_mut) else { return false };
        let given = queue.push(packet);
        if given {
            GIVEN.fetch_or(1 << number, Ordering::Relaxed);
        } else {
            self.lost[number] += 1;
        }
        given
    }

    /// Sends `frame` on through bridge `bridge`, which came in on port
    /// `from` or from the bridge's own stack: up, out of one port, or of
    /// every other. False if it went nowhere.
    fn bridge_out(
        &mut self,
        bridge: usize,
        frame: &[u8],
        note: Note,
        from: Option<usize>,
        now: u64,
    ) -> bool {
        let Some((to, source)) = layer2::addresses(frame) else { return false };
        let own = self.macs[bridge];
        // A frame for a macvlan port on the bridge goes up, for the bridge's
        // stack to hand it on.
        let to_port = from.is_some() && self.is_port_mac(bridge, to);
        let Some(fdb) = self.fdb[bridge].as_mut() else { return false };
        if let Some(port) = from {
            fdb.learn(source, port, now);
        }
        let packet = Packet::new(frame, note);
        if to_port {
            return self.give_up(bridge, &packet);
        }
        let forward = layer2::forward(fdb, own, to, from, now);
        let mut went = false;
        if forward.up {
            went |= self.give_up(bridge, &packet);
        }
        if let Some(port) = forward.port {
            went |= self.give_out(port, &packet);
        }
        if forward.flood {
            for port in 0..MAX_INTERFACES {
                if self.master[port] == Some(bridge) && Some(port) != from {
                    went |= self.give_out(port, &packet);
                }
            }
        }
        went
    }

    /// The interfaces of `from`, a bit each, and those above them whose
    /// frames go through them and for which `f` holds.
    fn above(&self, from: u32, f: impl Fn(usize) -> bool) -> u32 {
        let mut all = from;
        loop {
            let on = |number: Option<usize>| number.is_some_and(|number| all & (1 << number) != 0);
            let is_next = |at: &usize| {
                let parent = match self.roles[*at] {
                    Some(Role::Vlan { parent, .. }) => Some(parent),
                    _ => None,
                };
                let is_masters = (0..MAX_INTERFACES)
                    .any(|port| self.master[port] == Some(*at) && on(Some(port)));
                !on(Some(*at)) && (on(parent) || is_masters) && f(*at)
            };
            match (0..MAX_INTERFACES).find(is_next) {
                Some(at) => all |= 1 << at,
                None => return all,
            }
        }
    }

    /// Whether interface `number` is a card, whose own MTU is known, or a
    /// link that was made and not taken away.
    fn is_there(&self, number: usize) -> bool {
        self.roles[number].is_some() || self.own_mtu[number].is_some()
    }

    /// Whether a VLAN is on interface `number`.
    fn has_vlans(&self, number: usize) -> bool {
        let on_it = |role: &Option<Role>| matches!(role, Some(Role::Vlan { parent, .. }) if *parent == number);
        self.roles.iter().any(on_it)
    }

    /// Takes `port` out of the bridge or bond `master`: whether that is a
    /// bond which is on another port now ([`bond::moved`]).
    fn leave(&mut self, port: usize, master: usize) -> bool {
        self.master[port] = None;
        // Its own address's frames alone again.
        self.filters_changed(port);
        if let Some(fdb) = self.fdb[master].as_mut() {
            fdb.forget(port);
        }
        self.bond_leave(master, port)
    }
}

/// Gives interface `number`, which has no card of its own, the MAC address
/// `mac`, and with it those above it that had the same as it.
fn rename(number: usize, mac: [u8; 6]) {
    let renamed = {
        let mut state = STATE.lock();
        let was = state.macs[number];
        if was == mac {
            return;
        }
        let renamed = state.above(1 << number, |at| state.macs[at] == was);
        for at in (0..MAX_INTERFACES).filter(|at| renamed & (1 << at) != 0) {
            state.macs[at] = mac;
        }
        renamed
    };
    for at in (0..MAX_INTERFACES).filter(|at| renamed & (1 << at) != 0) {
        if let Some(interface) = numbered(at) {
            readdress(interface, mac);
        }
    }
    lan::rename_ports(renamed, mac);
}

/// What interface `number`'s frames pass through.
pub fn hooks(number: usize) -> Hooks {
    Hooks {
        number,
        sift,
        next,
        admit: super::firewall::admit,
        divert: lan::divert,
        inward: lan::inward,
    }
}

/// Takes `frame`, which interface `number`'s link received, if it is for
/// a VLAN on it or one of its LAN ports alone, or it is a bridge's port.
fn sift(number: usize, frame: &[u8], note: Note) -> bool {
    // What the card is plugged into says of itself is the card's alone.
    if super::lldp::hear(number, frame) {
        return true;
    }
    if !ANY.load(Ordering::Relaxed) {
        return false;
    }
    let now = sched::now_ns();
    let mut state = STATE.lock();
    if let Some(bond) = state.bond_of(number) {
        state.bond_in(bond, number, frame, note, now);
        return true;
    }
    if let Some(id) = layer2::vlan_of(frame) {
        let vlan =
            state.roles.iter().position(|role| *role == Some(Role::Vlan { parent: number, id }));
        if let Some(vlan) = vlan {
            if let Some(packet) = Packet::untagged(frame, note) {
                state.give_up(vlan, &packet);
            }
            return true;
        }
    }
    match state.master.get(number).copied().flatten() {
        Some(bridge) => {
            state.bridge_out(bridge, frame, note, Some(number), now);
            true
        }
        None => state.sift_ports(number, frame, note),
    }
}

/// The next packet of the interfaces above interface `number` for its link
/// to send, copied into `frame`.
fn next(number: usize, frame: &mut [u8]) -> Option<Taken> {
    if !ANY.load(Ordering::Relaxed) {
        return None;
    }
    STATE.lock().out.get_mut(number)?.as_mut()?.pop(frame)
}

/// Wakes the interfaces given frames since the last call: after a poll,
/// once its stack's lock is let go.
pub fn wake_given() {
    lan::wake_ports();
    let given = GIVEN.swap(0, Ordering::Relaxed);
    if given == 0 {
        return;
    }
    for number in 0..MAX_INTERFACES {
        if given & (1 << number) != 0
            && let Some(interface) = numbered(number)
        {
            interface.wake();
        }
    }
}

/// The frames lost to interface `number`'s full queues since the
/// machine started.
pub fn lost(number: usize) -> u64 {
    STATE.lock().lost.get(number).copied().unwrap_or(0)
}

/// What interface `number` is, if a bridge or VLAN.
pub fn role(number: usize) -> Option<Role> {
    STATE.lock().roles.get(number).copied().flatten()
}

/// The bridge or bond interface `number` is a port of, if one.
pub fn master(number: usize) -> Option<usize> {
    STATE.lock().master.get(number).copied().flatten()
}

/// The ports of the bridge or bond `master`, by number, a bit each.
pub fn ports(master: usize) -> u32 {
    let state = STATE.lock();
    (0..MAX_INTERFACES)
        .filter(|&port| state.master[port] == Some(master))
        .fold(0, |all, port| all | 1 << port)
}

/// Calls `f` with each machine bridge `bridge` heard, and where.
pub fn heard(
    bridge: usize,
    mut f: impl FnMut(Heard, u64) -> core::fmt::Result,
) -> core::fmt::Result {
    let now = sched::now_ns();
    let state = STATE.lock();
    let Some(fdb) = state.fdb.get(bridge).and_then(Option::as_ref) else { return Ok(()) };
    for heard in fdb.heard(now) {
        f(heard, now)?;
    }
    Ok(())
}

/// Why a bridge or VLAN could not be made, joined or taken away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// The name is empty, too long, or not one an interface can have.
    Name,
    /// An interface has the name, or the parent has a VLAN with the
    /// number; the interface has LAN ports, or VLANs that a bond's port
    /// cannot have, or another port the MAC address.
    Taken,
    /// There is no such interface, or it is not one that can be a parent
    /// or a port or a bridge.
    NoDevice,
    /// The VLAN number is not 1 to 4094.
    Vlan,
    /// It cannot be done: a bridge in a bridge, itself through its VLANs or
    /// not, a bond of anything but cards, `lo`, or taking a card away.
    NotSupported,
    /// The MTU is not one that the interface can have.
    Mtu,
    /// No room for another interface, or another port of a bond.
    NoRoom,
    /// No memory for its stack or queues.
    NoMemory,
}

/// What a program asked the maker thread to make.
#[derive(Clone)]
struct Asked {
    role: Role,
    name: TextBuf<16>,
}

/// The ask the maker thread works on, and its answer.
static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
static ANSWER: Mutex<Option<Result<usize, LinkError>>> = Mutex::new(None);
/// Whether an ask is under way: one at a time.
static ASKING: AtomicBool = AtomicBool::new(false);
static ANSWERED: AtomicUsize = AtomicUsize::new(0);

/// The pages of the maker thread's stack: a stack is built on it before
/// it goes in its place, as at boot (radix::net::add_interface).
const MAKER_STACK_PAGES: usize = 16;

/// Whether `name` is one an interface may have: 1 to 15 bytes, as Linux's
/// IFNAMSIZ allows, of letters, digits, `.`, `-` and `_`, and not `.` or
/// `..`.
pub fn name_ok(name: &[u8]) -> bool {
    (1..=15).contains(&name.len())
        && name != b"."
        && name != b".."
        && name.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

/// Makes a bridge, or a VLAN on the interface numbered `parent`, named
/// `name`: its number.
///
/// # Errors
///
/// As [`LinkError`] says.
pub fn add(role: Role, name: &[u8]) -> Result<usize, LinkError> {
    if !name_ok(name) {
        return Err(LinkError::Name);
    }
    let text = core::str::from_utf8(name).map_err(|_| LinkError::Name)?;
    let mut buffer = TextBuf::<16>::new();
    let _ = buffer.write_str(text);
    // One ask at a time, which the maker thread answers, so that two
    // cannot both take a name or a VLAN number.
    wait::wait_until(key(), "netlink", || !ASKING.load(Ordering::Acquire));
    while ASKING.swap(true, Ordering::AcqRel) {
        wait::wait_until(key(), "netlink", || !ASKING.load(Ordering::Acquire));
    }
    let result = free(role, text).and_then(|()| ask(Asked { role, name: buffer }));
    ASKING.store(false, Ordering::Release);
    wait::wake_all(key());
    result
}

/// Whether an interface named `name` with role `role` can be made.
fn free(role: Role, name: &str) -> Result<(), LinkError> {
    if super::interfaces().any(|interface| interface.name.as_str() == name) {
        return Err(LinkError::Taken);
    }
    if let Role::Vlan { parent, id } = role {
        let found =
            numbered(parent).filter(|interface| !interface.gone()).ok_or(LinkError::NoDevice)?;
        // A tunnel has no Ethernet frames to tag.
        if found.is_loopback() || self::role(parent) == Some(Role::Tunnel) {
            return Err(LinkError::NotSupported);
        }
        if !(layer2::VLAN_FIRST..=layer2::VLAN_LAST).contains(&id) {
            return Err(LinkError::Vlan);
        }
        let state = STATE.lock();
        // A bond's port hands every frame to the bond.
        if state.bond_of(parent).is_some() {
            return Err(LinkError::NotSupported);
        }
        if state.roles.contains(&Some(role)) {
            return Err(LinkError::Taken);
        }
    }
    Ok(())
}

/// Has the maker thread make what `asked` asks for, while this thread
/// has the one ask: its number.
fn ask(asked: Asked) -> Result<usize, LinkError> {
    *ASKED.lock() = Some(asked);
    let before = ANSWERED.load(Ordering::Acquire);
    let options = Options::new().policy(Policy::Fair { nice: -5 }).stack_pages(MAKER_STACK_PAGES);
    let result = match sched::spawn("netlink", make, 0, options) {
        Ok(thread) => {
            sched::release(&thread);
            wait::wait_until(key(), "netlink", || ANSWERED.load(Ordering::Acquire) != before);
            ANSWER.lock().take().unwrap_or(Err(LinkError::NoMemory))
        }
        Err(_) => Err(LinkError::NoMemory),
    };
    ASKED.lock().take();
    result
}

/// The wait key of the asks.
fn key() -> usize {
    core::ptr::addr_of!(ASKING) as usize
}

/// The maker thread: makes what was asked, and answers.
fn make(_: usize) {
    let asked = ASKED.lock().clone();
    let answer = match asked {
        Some(asked) => make_link(&asked),
        None => Err(LinkError::NoMemory),
    };
    *ANSWER.lock() = Some(answer);
    ANSWERED.fetch_add(1, Ordering::AcqRel);
    wait::wake_all(key());
}

/// Makes the interface `asked` asks for, with its queue and its thread.
fn make_link(asked: &Asked) -> Result<usize, LinkError> {
    let (mac, parent_out) = match asked.role {
        // A tunnel has neither a MAC address nor frames.
        Role::Tunnel => return make_tunnel(&asked.name),
        Role::Bridge | Role::Bond => (super::fallback_mac(), None),
        Role::Vlan { parent, .. } => {
            let parent_mac = numbered(parent)
                .and_then(|interface| interface.stack.lock().mac())
                .ok_or(LinkError::NoDevice)?;
            let out = if STATE.lock().out[parent].is_none() {
                Some(queue(QUEUE_BYTES).ok_or(LinkError::NoMemory)?)
            } else {
                None
            };
            (parent_mac.0, out)
        }
    };
    let up = queue(QUEUE_BYTES).ok_or(LinkError::NoMemory)?;
    let fdb = match asked.role {
        Role::Bridge => {
            let mut entries = Vec::new_in(kmalloc());
            entries.try_reserve_exact(FDB_ENTRIES).map_err(|_| LinkError::NoMemory)?;
            while entries.len() < FDB_ENTRIES && entries.push_within_capacity(None).is_ok() {}
            Some(Fdb::new(entries))
        }
        Role::Vlan { .. } | Role::Tunnel | Role::Bond => None,
    };
    let bond = match asked.role {
        Role::Bond => Some(bond::kept(mac).ok_or(LinkError::NoMemory)?),
        _ => None,
    };
    let interface = super::add_virtual(&asked.name, mac).map_err(|_| LinkError::NoRoom)?;
    let number = interface.number;
    {
        let mut state = STATE.lock();
        // The parent may have been taken away since it was asked for.
        if let Role::Vlan { parent, .. } = asked.role
            && !state.is_there(parent)
        {
            drop(state);
            interface.go();
            return Err(LinkError::NoDevice);
        }
        state.roles[number] = Some(asked.role);
        state.macs[number] = mac;
        state.up[number] = Some(up);
        state.fdb[number] = fdb;
        state.set_bond(number, bond);
        if let Role::Vlan { parent, .. } = asked.role
            && state.out[parent].is_none()
        {
            state.out[parent] = parent_out;
        }
    }
    ANY.store(true, Ordering::Relaxed);
    settle_mtus();
    match asked.role {
        Role::Bridge => info!("Net: {} is a bridge", interface.name),
        Role::Bond => info!("Net: {} is a bond", interface.name),
        Role::Vlan { parent, id } => info!(
            "Net: {} is VLAN {id} on {}",
            interface.name,
            numbered(parent).map_or("?", |parent| parent.name.as_str())
        ),
        // Made by make_tunnel.
        Role::Tunnel => {}
    }
    super::run_thread(interface).map_err(|_| LinkError::NoMemory)?;
    Ok(number)
}

/// Makes a tunnel named `name`, with its pipe and its thread.
fn make_tunnel(name: &TextBuf<16>) -> Result<usize, LinkError> {
    let pipe = super::tunnel::Pipe::new().ok_or(LinkError::NoMemory)?;
    let interface = super::add_tunnel(name).map_err(|_| LinkError::NoRoom)?;
    let number = interface.number;
    {
        let mut state = STATE.lock();
        state.roles[number] = Some(Role::Tunnel);
        state.own_mtu[number] = Some(super::tunnel::MTUS);
    }
    settle_mtus();
    super::tunnel::install(number, pipe);
    info!("Net: {} is a tunnel", interface.name);
    super::run_thread(interface).map_err(|_| LinkError::NoMemory)?;
    Ok(number)
}

/// Makes the interface numbered `port` a port of the bridge or bond
/// `master`, or of none for `None`.
///
/// # Errors
///
/// As [`LinkError`] says.
pub fn set_master(port: usize, master: Option<usize>) -> Result<(), LinkError> {
    let interface =
        numbered(port).filter(|interface| !interface.gone()).ok_or(LinkError::NoDevice)?;
    let role_of = |master| self::role(master);
    let is_bond = master.and_then(role_of) == Some(Role::Bond);
    // A tunnel has no Ethernet frames for a bridge, and a bond is of cards
    // that take the frames for its address too.
    let can = match role(port) {
        None => !interface.is_loopback() && (!is_bond || interface.takes_addresses()),
        Some(Role::Vlan { .. } | Role::Bond) => !is_bond,
        Some(Role::Bridge | Role::Tunnel) => false,
    };
    if !can {
        return Err(LinkError::NotSupported);
    }
    let queue = match master {
        Some(master) => {
            let found = numbered(master).filter(|master| !master.gone());
            if found.is_none() || !matches!(role(master), Some(Role::Bridge | Role::Bond)) {
                return Err(LinkError::NoDevice);
            }
            if STATE.lock().out[port].is_none() {
                Some(queue(QUEUE_BYTES).ok_or(LinkError::NoMemory)?)
            } else {
                None
            }
        }
        None => None,
    };
    let mac = interface.stack.lock().mac().map_or([0; 6], |mac| mac.0);
    let (was, was_moved, is_first) = {
        let mut state = STATE.lock();
        let was = state.master[port];
        if was == master {
            return Ok(());
        }
        // Either may have been taken away since it was looked at.
        if !state.is_there(port) || master.is_some_and(|master| !state.is_there(master)) {
            return Err(LinkError::NoDevice);
        }
        // What a bridge sends out of a VLAN on itself comes back to it with
        // a tag more, to be sent again.
        if master.is_some_and(|master| state.above(1 << master, |_| true) & (1 << port) != 0) {
            return Err(LinkError::NotSupported);
        }
        // A port hands every frame to its bridge or bond: its LAN ports
        // would hear nothing, nor would VLANs on a bond's.
        if master.is_some() && (state.has_ports(port) || (is_bond && state.has_vlans(port))) {
            return Err(LinkError::Taken);
        }
        if state.out[port].is_none() {
            state.out[port] = queue;
        }
        if let Some(bond) = master.filter(|_| is_bond)
            && !state.bond_join(bond, port, mac)
        {
            return Err(LinkError::NoRoom);
        }
        let was_moved = was.is_some_and(|was| state.leave(port, was));
        state.master[port] = master;
        // A card that is a bridge's port takes every frame, as Linux puts
        // it in promiscuous mode, and one that is a bond's those for the
        // bond too.
        state.filters_changed(port);
        let ports = state.master.iter().filter(|other| other.is_some() && **other == master);
        (was, was_moved, ports.count() == 1)
    };
    // A port has no addresses: they are the bridge's, or the bond's.
    if master.is_some() {
        let mut stack = interface.stack.lock();
        stack.configure(&[], None);
        stack.configure_ipv6(None, &[], None);
    }
    let name = |number| numbered(number).map_or("?", |interface| interface.name.as_str());
    match (was, master) {
        (_, Some(master)) => info!("Net: {} is a port of {}", interface.name, name(master)),
        (Some(was), None) => info!("Net: {} is no port of {} now", interface.name, name(was)),
        (None, None) => {}
    }
    if let Some(was) = was.filter(|_| was_moved) {
        bond::moved(was);
    }
    match master {
        Some(master) if is_bond => bond::moved(master),
        // The bridge takes its first port's address.
        Some(master) if is_first => rename(master, mac),
        _ => {}
    }
    settle_mtus();
    wake_given();
    super::changed();
    Ok(())
}

/// Takes the bridge, bond, VLAN or tunnel numbered `number` away: its ports
/// leave it, and so do the VLANs on it; a tunnel's program reads and
/// writes no more packets.
///
/// # Errors
///
/// As [`LinkError`] says: a card cannot be taken away.
pub fn remove(number: usize) -> Result<(), LinkError> {
    let interface =
        numbered(number).filter(|interface| !interface.gone()).ok_or(LinkError::NoDevice)?;
    if role(number).is_none() {
        return Err(LinkError::NotSupported);
    }
    // Its LAN ports' spaces, and those of the VLANs on it, leave their
    // segments first.
    {
        let state = STATE.lock();
        let on_it = |at: usize| match state.roles[at] {
            Some(Role::Vlan { parent, .. }) => parent == number || at == number,
            _ => at == number,
        };
        if (0..MAX_INTERFACES).any(|at| on_it(at) && state.has_ports(at)) {
            return Err(LinkError::Taken);
        }
    }
    // The VLANs on it go first, as far as no space joins one meanwhile.
    let vlans: Vec<usize, Kmalloc> = {
        let state = STATE.lock();
        let mut vlans = Vec::new_in(kmalloc());
        if vlans.try_reserve_exact(MAX_INTERFACES).is_err() {
            return Err(LinkError::NoMemory);
        }
        for (at, role) in state.roles.iter().enumerate() {
            if matches!(role, Some(Role::Vlan { parent, .. }) if *parent == number) {
                let _ = vlans.push_within_capacity(at);
            }
        }
        vlans
    };
    for vlan in vlans {
        remove(vlan)?;
    }
    if role(number) == Some(Role::Tunnel) {
        super::tunnel::remove(number);
    }
    {
        let mut state = STATE.lock();
        if state.roles[number].is_none() {
            return Err(LinkError::NoDevice);
        }
        // A space may have joined it, or a VLAN been made on it, since it
        // was asked above; one that comes from here on finds it gone
        // ([`lan::add_port`], [`make_link`]).
        if state.has_ports(number) || state.has_vlans(number) {
            return Err(LinkError::Taken);
        }
        for port in 0..MAX_INTERFACES {
            if state.master[port] == Some(number) {
                state.leave(port, number);
            }
        }
        if let Some(master) = state.master[number] {
            state.leave(number, master);
        }
        state.roles[number] = None;
        state.set_bond(number, None);
        state.own_mtu[number] = None;
        // It goes by nothing now, so the MTU it was told is within it.
        state.mtus.tell(number, None, u32::MAX);
        state.up[number] = None;
        state.out[number] = None;
        state.inward[number] = None;
        state.fdb[number] = None;
        state.lost[number] = 0;
    }
    wake_given();
    {
        let mut stack = interface.stack.lock();
        stack.configure(&[], None);
        stack.configure_ipv6(None, &[], None);
    }
    settle_mtus();
    super::capture::gone(number);
    // The last of it, as from here on a link of its name may be made in
    // its place.
    interface.go();
    info!("Net: {} was taken away", interface.name);
    super::changed();
    Ok(())
}
