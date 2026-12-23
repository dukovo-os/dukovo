// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LAN ports (ADR 0944): containers' links on the machine's network,
//! through one of its interfaces, as Linux's macvlan and ipvlan links are.
//!
//! A port is a network space's place on a macvlan or ipvlan segment
//! (`net::space`): an Ethernet stack of its own, on a thread of its own,
//! whose frames go through its parent, a card, a VLAN or a bridge, by the
//! hooks VLANs use. It is in no listing of the machine's: its link is the
//! container's. A macvlan port has a MAC address of its own, which the
//! card beneath the parent is told to take ([`filters_due`], radix-nic's
//! `Nic::set_receive`); an ipvlan port has its parent's, and is told apart
//! by its IP addresses.
//!
//! What the parent receives is sorted in its `sift` hook by the parent's
//! [`Demux`]: a frame for a port's MAC address (macvlan), or for the
//! parent's with a port's address in it (ipvlan, `layer2::ipvlan_target`),
//! goes to that port alone; one for a group goes to each port that takes
//! groups, and to the parent too. What a port sends goes out of the
//! parent's link, unless its mode delivers it inside: in macvlan `bridge`
//! and the ipvlan modes, to another port of the parent of its kind, or to
//! the machine's own stack on the parent ([`inward`]), as a frame the
//! machine's stack sends there for such a port is ([`divert`]). So the
//! machine reaches its own LAN containers, which on Linux takes a second
//! macvlan link of the machine's. In `private` mode a port reaches
//! neither the others nor the machine; in `vepa` mode everything goes out,
//! to the switch.
//!
//! Each parent's demux is a set of sorted lists, made anew with no lock
//! held when a port comes, and changed in place under `STATE` when one
//! goes or has new addresses: a frame is sorted with no allocation.
//!
//! When a container on a LAN network reaches nothing, its
//! `/proc/net/dev` (`/processes/<n>/net/dev`) shows whether its port's
//! frames move, and the log names each change to a card's address filter
//! ("Net: net0 takes the frames of 2 more MAC addresses").

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use radix_klog::{info, warn};
use radix_mm::Kmalloc;
use radix_net::layer2::{self, Target};
use radix_net::queue::Packet;
use radix_net::subnet::MEMBERS_MAX;
use radix_net::{IpAddress, Ipv4Address, Ipv6Address, Longer, Note, Taken};

use super::{
    ANY, LinkError, MAX_INTERFACES, QUEUE_BYTES, Queue, Role, STATE, State, kmalloc, queue,
};
use crate::net::{Card, Interface};
use crate::sched::{self, ThreadRef};

/// How a LAN segment's ports reach one another, the machine and the
/// network, as Linux's macvlan and ipvlan modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanMode {
    /// macvlan `bridge`: the parent's ports in this mode reach one another,
    /// and the machine, inside.
    Bridge,
    /// macvlan `private`: a port reaches no other port, nor the machine.
    Private,
    /// macvlan `vepa`: every frame goes out to the switch, which may send
    /// it back.
    Vepa,
    /// ipvlan `l2`: ports share their parent's MAC address and reach one
    /// another and the machine inside.
    L2,
    /// ipvlan `l3`: as `l2`, with no broadcast or multicast but the
    /// neighbor resolution of their own addresses.
    L3,
}

impl LanMode {
    /// Whether its ports have MAC addresses of their own.
    pub fn is_macvlan(self) -> bool {
        matches!(self, LanMode::Bridge | LanMode::Private | LanMode::Vepa)
    }

    /// Whether a port in it delivers inside the machine: to the parent's
    /// other ports that do, and to the machine's own stack.
    fn inside(self) -> bool {
        matches!(self, LanMode::Bridge | LanMode::L2 | LanMode::L3)
    }
}

/// A port, as the table of ports knows it: its place there, and which of
/// the ports that had that place it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortId {
    slot: u16,
    serial: u64,
}

impl PortId {
    /// It, as one word, which a thread's start is given: its serial's low
    /// 48 bits and its slot.
    pub fn packed(self) -> usize {
        // The serial counts ports made, far from 2^48; the slot is below
        // PORTS_MAX. A 64-bit word holds both.
        ((self.serial << 16) | u64::from(self.slot)) as usize
    }

    /// The id `packed` was made from, as far as it holds it.
    fn unpacked(packed: usize) -> (usize, u64) {
        (packed & 0xffff, (packed as u64) >> 16)
    }
}

/// The most ports, of every parent.
const PORTS_MAX: usize = 4096;
/// The bytes a port's queue holds: two TCP windows, as there may be many
/// ports.
const PORT_QUEUE_BYTES: usize = 128 * 1024;

/// A LAN port.
pub(in crate::net) struct Port {
    serial: u64,
    /// The number of the interface it is on.
    parent: usize,
    parent_mac: [u8; 6],
    mode: LanMode,
    mac: [u8; 6],
    v4: Option<Ipv4Address>,
    v6: Option<Ipv6Address>,
    /// The MTU it was made with, which is as much as it has.
    mtu: usize,
    /// The frames for its stack.
    up: Queue,
    /// Its stack, which its thread polls, and that thread.
    stack: Weak<Interface, Kmalloc>,
    thread: Option<ThreadRef>,
    /// Whether it was given frames since its thread was last woken.
    given: bool,
}

impl Port {
    /// Whether it has `address`.
    fn has(&self, address: IpAddress) -> bool {
        match address {
            IpAddress::Ipv4(ip) => self.v4 == Some(ip),
            IpAddress::Ipv6(ip) => self.v6 == Some(ip),
        }
    }

    /// Whether it takes a frame for a group, whose target `target` is, if
    /// the frame has one: every port, but an `l3` one only the neighbor
    /// resolution of its own addresses.
    fn takes_group(&self, target: Option<Target>) -> bool {
        self.mode != LanMode::L3
            || target.is_some_and(|target| target.neighbor && self.has(target.address))
    }
}

/// How an interface's frames are sorted among its ports.
pub(in crate::net) struct Demux {
    /// The interface's MAC address, which its ipvlan ports share.
    parent_mac: [u8; 6],
    /// Every port, by its slot.
    all: Vec<u16, Kmalloc>,
    /// The macvlan ports, by MAC address.
    by_mac: Vec<([u8; 6], u16), Kmalloc>,
    /// The ipvlan ports, by address: room for two of each.
    by_ip: Vec<(IpAddress, u16), Kmalloc>,
}

impl Demux {
    /// The port at the MAC address `mac`, if a macvlan port has it.
    fn by_mac(&self, mac: [u8; 6]) -> Option<usize> {
        let at = self.by_mac.binary_search_by_key(&mac, |&(mac, _)| mac).ok()?;
        Some(usize::from(self.by_mac[at].1))
    }

    /// The ipvlan port that has `address`, if one has it.
    fn by_ip(&self, address: IpAddress) -> Option<usize> {
        let at = self.by_ip.binary_search_by_key(&address, |&(address, _)| address).ok()?;
        Some(usize::from(self.by_ip[at].1))
    }

    /// Puts the ipvlan `port`'s addresses, of the slot `slot`, in
    /// `by_ip`, which has room for them, in order.
    fn add_addresses(&mut self, slot: u16, port: &Port) {
        if port.mode.is_macvlan() {
            return;
        }
        let addresses = [port.v4.map(IpAddress::Ipv4), port.v6.map(IpAddress::Ipv6)];
        for address in addresses.into_iter().flatten() {
            // Room for two of each port's was made with the demux.
            let _ = self.by_ip.push_within_capacity((address, slot));
        }
        self.by_ip.sort_unstable();
    }
}

/// The cards whose address filters are to be set again, a bit each: read
/// by every card's thread at each poll, with no lock.
static FILTERS: AtomicU32 = AtomicU32::new(0);

/// Whether a port was given frames since the ports' threads were last
/// woken.
static PORTS_GIVEN: AtomicBool = AtomicBool::new(false);

/// The interfaces that ever had a LAN port, a bit each: the only stacks
/// whose frames [`divert`] and [`inward`] take `STATE` for, so that the
/// others, a VLAN's or a bridge's parent among them, take no lock more
/// for each frame they send or receive.
static PARENTS: AtomicU32 = AtomicU32::new(0);

/// Whether interface `number` ever had a LAN port.
fn is_parent(number: usize) -> bool {
    number < MAX_INTERFACES && PARENTS.load(Ordering::Relaxed) & (1 << number) != 0
}

impl State {
    /// The port of `id`, if it is still there.
    fn port_mut(&mut self, id: PortId) -> Option<&mut Port> {
        let port = self.ports.get_mut(usize::from(id.slot))?.as_mut()?;
        (port.serial == id.serial).then_some(port)
    }

    /// Puts `packet` in the queue of the port in slot
    /// `slot`, and marks it to be woken: false if it has no room.
    fn give_port(&mut self, slot: usize, packet: &Packet<'_>) -> bool {
        let Some(port) = self.ports.get_mut(slot).and_then(Option::as_mut) else { return false };
        let given = port.up.push(packet);
        if given {
            port.given = true;
            PORTS_GIVEN.store(true, Ordering::Relaxed);
        }
        given
    }

    /// Puts `packet` in the queue of what interface
    /// `number`'s ports send its own stack, and marks it to be woken.
    fn give_inward(&mut self, number: usize, packet: &Packet<'_>) -> bool {
        let Some(queue) = self.inward.get_mut(number).and_then(Option::as_mut) else {
            return false;
        };
        let given = queue.push(packet);
        if given {
            super::GIVEN.fetch_or(1 << number, Ordering::Relaxed);
        } else {
            self.lost[number] += 1;
        }
        given
    }

    /// The card beneath interface `number`: its parent if it is a VLAN.
    fn card_of(&self, number: usize) -> usize {
        match self.roles.get(number).copied().flatten() {
            Some(Role::Vlan { parent, .. }) => parent,
            _ => number,
        }
    }

    /// Marks the address filter of the card beneath interface `number` to
    /// be set again, and its thread to be woken.
    pub(super) fn filters_changed(&mut self, number: usize) {
        let card = self.card_of(number);
        let cards = match self.roles[card] {
            None => 1 << card,
            // Each of a bond's ports takes what the bond is to.
            Some(Role::Bond) => (0..MAX_INTERFACES)
                .filter(|port| self.master[*port] == Some(card))
                .fold(0, |all, port| all | 1 << port),
            // A bridge takes every frame its ports' cards do.
            Some(_) => 0,
        };
        FILTERS.fetch_or(cards, Ordering::Relaxed);
        super::GIVEN.fetch_or(cards, Ordering::Relaxed);
    }

    /// Whether the card numbered `card`, the bond it is in, or a VLAN on
    /// it, is a bridge's port.
    fn bridged(&self, card: usize) -> bool {
        let card = self.bond_of(card).unwrap_or(card);
        self.master[card].is_some()
            || (0..MAX_INTERFACES).any(|vlan| {
                self.master[vlan].is_some()
                    && matches!(self.roles[vlan], Some(Role::Vlan { parent, .. }) if parent == card)
            })
    }

    /// Whether `mac` is that of a macvlan port of interface `number`.
    pub(super) fn is_port_mac(&self, number: usize, mac: [u8; 6]) -> bool {
        self.demux
            .get(number)
            .and_then(Option::as_ref)
            .is_some_and(|demux| demux.by_mac(mac).is_some())
    }

    /// Gives a copy of `packet`, the frame `frame` for a group, to each port of interface
    /// `parent` that takes it, but `from`'s, in its slot, and only to
    /// those whose mode `reaches`: whether any took it.
    fn give_group(
        &mut self,
        parent: usize,
        frame: &[u8],
        packet: &Packet<'_>,
        from: Option<usize>,
        reaches: impl Fn(LanMode) -> bool,
    ) -> bool {
        let State { demux, ports, .. } = self;
        let Some(demux) = demux.get(parent).and_then(Option::as_ref) else { return false };
        let target = layer2::ipvlan_target(frame);
        let mut given = false;
        for &slot in &demux.all {
            let slot = usize::from(slot);
            let Some(port) = ports.get_mut(slot).and_then(Option::as_mut) else { continue };
            if Some(slot) == from || !reaches(port.mode) || !port.takes_group(target) {
                continue;
            }
            if port.up.push(packet) {
                port.given = true;
                given = true;
            }
        }
        if given {
            PORTS_GIVEN.store(true, Ordering::Relaxed);
        }
        given
    }

    /// The port of interface `parent` a unicast frame to `to` is for, by
    /// its MAC address or, to the parent's, by the address in it.
    fn port_for(&self, parent: usize, to: [u8; 6], frame: &[u8]) -> Option<usize> {
        let demux = self.demux.get(parent)?.as_ref()?;
        if let Some(slot) = demux.by_mac(to) {
            return Some(slot);
        }
        if to != demux.parent_mac || demux.by_ip.is_empty() {
            return None;
        }
        demux.by_ip(layer2::ipvlan_target(frame)?.address)
    }

    /// Takes `frame`, which interface `number` received, if it is for one
    /// of its ports: a group's is copied to each that takes it and left for
    /// the interface too.
    pub(super) fn sift_ports(&mut self, number: usize, frame: &[u8], note: Note) -> bool {
        if self.demux.get(number).is_none_or(Option::is_none) {
            return false;
        }
        let Some((to, from)) = layer2::addresses(frame) else { return false };
        let packet = &Packet::new(frame, note);
        if layer2::is_group(to) {
            // One that one of its own macvlan ports sent, which the switch
            // sent back, goes where it did not go on its way out, as
            // Linux's macvlan_process_broadcast sends it: a vepa port's to
            // the machine and every other port but the private ones, a
            // bridge port's to the vepa ports alone, and a private port's
            // nowhere.
            let sender = self.demux[number].as_ref().and_then(|demux| demux.by_mac(from));
            let sent_by = sender.and_then(|slot| self.ports[slot].as_ref()).map(|port| port.mode);
            return match sent_by {
                None => {
                    self.give_group(number, frame, packet, None, |_| true);
                    false
                }
                Some(LanMode::Vepa) => {
                    self.give_group(number, frame, packet, sender, |mode| mode != LanMode::Private);
                    false
                }
                Some(LanMode::Bridge) => {
                    self.give_group(number, frame, packet, sender, |mode| mode == LanMode::Vepa);
                    true
                }
                Some(_) => true,
            };
        }
        match self.port_for(number, to, frame) {
            Some(slot) => {
                self.give_port(slot, packet);
                true
            }
            None => false,
        }
    }

    /// Sends `frame`, which the port in slot `slot` sent, where its mode
    /// says.
    fn port_sends(&mut self, slot: usize, frame: &[u8], note: Note) -> bool {
        let Some(port) = self.ports.get(slot).and_then(Option::as_ref) else { return false };
        let (parent, mode) = (port.parent, port.mode);
        let Some((to, _)) = layer2::addresses(frame) else { return false };
        let packet = &Packet::new(frame, note);
        if !mode.inside() {
            return self.give_out(parent, packet);
        }
        if layer2::is_group(to) {
            // An l3 port sends no broadcast or multicast but its neighbor
            // resolution.
            if mode == LanMode::L3
                && !layer2::ipvlan_target(frame).is_some_and(|target| target.neighbor)
            {
                return false;
            }
            self.give_group(parent, frame, packet, Some(slot), LanMode::inside);
            self.give_inward(parent, packet);
            return self.give_out(parent, packet);
        }
        match self.port_for(parent, to, frame) {
            Some(other) if other != slot => {
                let takes = self.ports[other].as_ref().is_some_and(|other| other.mode.inside());
                if takes {
                    return self.give_port(other, packet);
                }
            }
            Some(_) => {}
            None => {
                let parent_mac = self.demux[parent].as_ref().map(|demux| demux.parent_mac);
                if parent_mac == Some(to) {
                    return self.give_inward(parent, packet);
                }
            }
        }
        self.give_out(parent, packet)
    }
}

/// Takes `frame`, which interface `number`'s own stack sends, if it is for
/// one of its ports that delivers inside; one for a group is copied to each
/// such port and sent on the link too.
pub(super) fn divert(number: usize, frame: &[u8], note: Note) -> bool {
    if !is_parent(number) {
        return false;
    }
    let mut state = STATE.lock();
    if state.demux.get(number).is_none_or(Option::is_none) {
        return false;
    }
    let Some((to, _)) = layer2::addresses(frame) else { return false };
    let packet = &Packet::new(frame, note);
    if layer2::is_group(to) {
        state.give_group(number, frame, packet, None, LanMode::inside);
        return false;
    }
    let Some(slot) = state.port_for(number, to, frame) else { return false };
    let inside = state.ports[slot].as_ref().is_some_and(|port| port.mode.inside());
    inside && state.give_port(slot, packet)
}

/// The next frame interface `number`'s ports sent its own stack, copied
/// into `frame`.
pub(super) fn inward(number: usize, frame: &mut [u8]) -> Option<Taken> {
    if !is_parent(number) {
        return None;
    }
    STATE.lock().inward.get_mut(number)?.as_mut()?.pop(frame)
}

/// The link of a LAN port's stack: the frames its parent's hooks gave it,
/// and those it sends, through them.
pub struct Lan {
    pub id: PortId,
    /// Its MAC address: its own (macvlan) or its parent's (ipvlan).
    pub mac: [u8; 6],
}

impl Lan {
    /// The next packet for its stack, copied into `frame`.
    pub fn receive(&self, frame: &mut [u8]) -> Option<Taken> {
        STATE.lock().port_mut(self.id)?.up.pop(frame)
    }

    /// Sends `frame`, its stack's, with what `note` says it needs, which its
    /// parent's link does: false if it went nowhere.
    pub fn send(&self, frame: &[u8], note: Note) -> bool {
        let mut state = STATE.lock();
        if state.port_mut(self.id).is_none() {
            return false;
        }
        state.port_sends(usize::from(self.id.slot), frame, note)
    }
}

/// Makes room in the table of ports for one more, with no lock held: no
/// room if it has [`PORTS_MAX`].
fn make_room() -> Result<(), LinkError> {
    loop {
        let wanted = {
            let state = STATE.lock();
            let ports = &state.ports;
            if ports.iter().any(Option::is_none) || ports.capacity() > ports.len() {
                return Ok(());
            }
            if ports.len() >= PORTS_MAX {
                return Err(LinkError::NoRoom);
            }
            (ports.len() * 2 + 16).min(PORTS_MAX)
        };
        let mut bigger = Vec::new_in(kmalloc());
        bigger.try_reserve_exact(wanted).map_err(|_| LinkError::NoMemory)?;
        let mut state = STATE.lock();
        if state.ports.len() >= wanted || state.ports.capacity() > state.ports.len() {
            // Another thread made room meanwhile.
            continue;
        }
        let old = core::mem::replace(&mut state.ports, bigger);
        let mut moved = old.into_iter();
        for port in moved.by_ref() {
            // The new table is larger than the old one was.
            let _ = state.ports.push_within_capacity(port);
        }
        // The old table's memory is let go once the lock is.
        drop(state);
        drop(moved);
        return Ok(());
    }
}

/// Makes a port on interface `parent`, whose MAC address is `parent_mac`,
/// in `mode`, with the MAC address `mac` (`parent_mac` on ipvlan), whose
/// packets are of `mtu` bytes at most: its id.
/// It takes frames once it has addresses ([`set_port_addresses`]) or, on
/// macvlan, at once; its stack is given with [`attach_port`].
///
/// # Errors
///
/// NoDevice for a parent that was taken away; NotSupported for one that is
/// a bridge's port or a tunnel; Taken
/// for a MAC address that is the parent's or another port's on it; NoRoom
/// past [`MEMBERS_MAX`] ports on the parent or [`PORTS_MAX`] in all;
/// NoMemory.
pub fn add_port(
    parent: usize,
    parent_mac: [u8; 6],
    mode: LanMode,
    mac: [u8; 6],
    mtu: usize,
) -> Result<PortId, LinkError> {
    if parent >= MAX_INTERFACES {
        return Err(LinkError::NoDevice);
    }
    let mut up = Some(queue(PORT_QUEUE_BYTES).ok_or(LinkError::NoMemory)?);
    // The parent's queues, made with no lock held if it has none yet.
    let (mut out, mut inward) = (None, None);
    let id = loop {
        make_room()?;
        let mut state = STATE.lock();
        let needs = (state.out[parent].is_none(), state.inward[parent].is_none());
        if (needs.0 && out.is_none()) || (needs.1 && inward.is_none()) {
            drop(state);
            if needs.0 && out.is_none() {
                out = Some(queue(QUEUE_BYTES).ok_or(LinkError::NoMemory)?);
            }
            if needs.1 && inward.is_none() {
                inward = Some(queue(QUEUE_BYTES).ok_or(LinkError::NoMemory)?);
            }
            continue;
        }
        if state.master[parent].is_some() || state.roles[parent] == Some(Role::Tunnel) {
            return Err(LinkError::NotSupported);
        }
        // It may have been taken away since its number was looked up.
        if !state.is_there(parent) {
            return Err(LinkError::NoDevice);
        }
        let on_parent = state.ports.iter().flatten().filter(|port| port.parent == parent);
        if mode.is_macvlan() && (mac == parent_mac || state.is_port_mac(parent, mac)) {
            return Err(LinkError::Taken);
        }
        if on_parent.count() >= MEMBERS_MAX {
            return Err(LinkError::NoRoom);
        }
        let slot = match state.ports.iter().position(Option::is_none) {
            Some(slot) => slot,
            None if state.ports.len() < state.ports.capacity() => state.ports.len(),
            // Another thread took the room meanwhile: made again.
            None => continue,
        };
        let Some(up) = up.take() else { return Err(LinkError::NoMemory) };
        state.serial += 1;
        let serial = state.serial;
        let port = Port {
            serial,
            parent,
            parent_mac,
            mode,
            mac,
            v4: None,
            v6: None,
            mtu,
            up,
            stack: Weak::new_in(kmalloc()),
            thread: None,
            given: false,
        };
        if slot == state.ports.len() {
            // Room was made above.
            let _ = state.ports.push_within_capacity(Some(port));
        } else {
            state.ports[slot] = Some(port);
        }
        if needs.0 {
            state.out[parent] = out.take();
        }
        if needs.1 {
            state.inward[parent] = inward.take();
            PARENTS.fetch_or(1 << parent, Ordering::Relaxed);
        }
        if mode.is_macvlan() {
            state.filters_changed(parent);
        }
        // Below PORTS_MAX, which a u16 holds.
        break PortId { slot: slot as u16, serial };
    };
    ANY.store(true, Ordering::Relaxed);
    if let Err(err) = rebuild(parent) {
        remove_port(id);
        return Err(err);
    }
    super::wake_given();
    Ok(id)
}

/// Makes interface `parent`'s demux anew, with room for every port it has
/// now, and swaps it in.
fn rebuild(parent: usize) -> Result<(), LinkError> {
    loop {
        let count = STATE.lock().ports.iter().flatten().filter(|p| p.parent == parent).count();
        let mut all = Vec::new_in(kmalloc());
        let mut by_mac = Vec::new_in(kmalloc());
        let mut by_ip = Vec::new_in(kmalloc());
        all.try_reserve_exact(count).map_err(|_| LinkError::NoMemory)?;
        by_mac.try_reserve_exact(count).map_err(|_| LinkError::NoMemory)?;
        by_ip.try_reserve_exact(2 * count).map_err(|_| LinkError::NoMemory)?;
        let mut state = STATE.lock();
        let ports = state.ports.iter().enumerate().filter_map(|(slot, port)| {
            let port = port.as_ref().filter(|port| port.parent == parent)?;
            // Below PORTS_MAX.
            Some((slot as u16, port))
        });
        if ports.clone().count() > count {
            // A port came meanwhile: made again, with room for it.
            continue;
        }
        let mut parent_mac = [0; 6];
        let mut demux = Demux { parent_mac, all, by_mac, by_ip };
        for (slot, port) in ports {
            parent_mac = port.parent_mac;
            let _ = demux.all.push_within_capacity(slot);
            if port.mode.is_macvlan() {
                let _ = demux.by_mac.push_within_capacity((port.mac, slot));
            }
            demux.add_addresses(slot, port);
        }
        demux.parent_mac = parent_mac;
        demux.by_mac.sort_unstable();
        let fresh = (!demux.all.is_empty()).then_some(demux);
        let old = core::mem::replace(&mut state.demux[parent], fresh);
        drop(state);
        drop(old);
        return Ok(());
    }
}

/// Gives the port `id` its stack and the thread that polls it.
pub fn attach_port(id: PortId, stack: &Arc<Interface, Kmalloc>, thread: ThreadRef) {
    let mut state = STATE.lock();
    if let Some(port) = state.port_mut(id) {
        port.stack = Arc::downgrade(stack);
        port.thread = Some(thread);
    }
    drop(state);
    // The parent's MTU may have changed since the stack was made.
    settle_port(id.slot.into());
}

/// Gives the port in slot `slot` its MTU, no more than its parent's: false
/// past the last slot.
fn settle_port(slot: usize) -> bool {
    let stack = match STATE.lock().ports.get(slot) {
        Some(port) => port.as_ref().and_then(|port| port.stack.upgrade()),
        None => return false,
    };
    if let Some(interface) = stack {
        let mut stack = interface.stack.lock();
        let state = STATE.lock();
        let port = state.ports.get(slot).and_then(Option::as_ref);
        if let Some(port) = port.filter(|port| port.stack.as_ptr() == Arc::as_ptr(&interface)) {
            let mtu = port.mtu.min(state.mtus.now(port.parent) as usize);
            drop(state);
            stack.set_mtu(mtu, Longer::default());
        }
    }
    true
}

/// Gives every port its MTU, after an interface's changed.
pub(super) fn settle_ports() {
    let mut slot = 0;
    while settle_port(slot) {
        slot += 1;
    }
}

/// The stack of the port whose id `packed` is ([`PortId::packed`]), if it
/// is still there: for its thread, which polls it.
pub fn port_stack(packed: usize) -> Option<Arc<Interface, Kmalloc>> {
    let (slot, serial) = PortId::unpacked(packed);
    let state = STATE.lock();
    let port = state.ports.get(slot)?.as_ref()?;
    // The serial's low 48 bits, which the word holds.
    (port.serial & ((1 << 48) - 1) == serial).then(|| port.stack.upgrade())?
}

/// Whether an ipvlan port of interface `parent`, of any segment there, has
/// `address`: every frame for it is that port's.
pub fn is_port_address(parent: usize, address: IpAddress) -> bool {
    let state = STATE.lock();
    let demux = state.demux.get(parent).and_then(Option::as_ref);
    demux.is_some_and(|demux| demux.by_ip(address).is_some())
}

/// Gives the port `id` the addresses `v4` and `v6`, which an ipvlan port's
/// frames are sorted by. False, with nothing changed, if it is an ipvlan
/// port and another of its parent's has one of them.
pub fn set_port_addresses(id: PortId, v4: Option<Ipv4Address>, v6: Option<Ipv6Address>) -> bool {
    let mut state = STATE.lock();
    let slot = id.slot;
    let Some(port) = state.port_mut(id) else { return true };
    let (parent, ipvlan) = (port.parent, !port.mode.is_macvlan());
    let State { demux, ports, .. } = &mut *state;
    let mut addresses = [v4.map(IpAddress::Ipv4), v6.map(IpAddress::Ipv6)].into_iter().flatten();
    let demux = demux[parent].as_mut();
    let taken = |address| {
        demux.as_ref().and_then(|demux| demux.by_ip(address)).is_some_and(|at| at != slot.into())
    };
    if ipvlan && addresses.any(taken) {
        return false;
    }
    let Some(Some(port)) = ports.get_mut(usize::from(slot)) else { return true };
    port.v4 = v4;
    port.v6 = v6;
    if let Some(demux) = demux {
        demux.by_ip.retain(|&(_, at)| at != slot);
        demux.add_addresses(slot, port);
    }
    true
}

/// Takes the port `id` away: it takes no more frames, and its stack's
/// thread is let go of.
pub fn remove_port(id: PortId) {
    let (port, old) = {
        let mut state = STATE.lock();
        if state.port_mut(id).is_none() {
            return;
        }
        let Some(port) = state.ports[usize::from(id.slot)].take() else { return };
        let parent = port.parent;
        let mut empty = false;
        if let Some(demux) = state.demux[parent].as_mut() {
            demux.all.retain(|&at| at != id.slot);
            demux.by_mac.retain(|&(_, at)| at != id.slot);
            demux.by_ip.retain(|&(_, at)| at != id.slot);
            empty = demux.all.is_empty();
        }
        // Its memory is let go below, with the lock let go.
        let old = if empty { state.demux[parent].take() } else { None };
        if port.mode.is_macvlan() {
            state.filters_changed(parent);
        }
        (port, old)
    };
    drop(port);
    drop(old);
    super::wake_given();
}

/// Sends the gratuitous ARP and the unsolicited neighbor advertisement of
/// the port `id`'s addresses (ADR 0944), as Linux sends them when a link
/// comes up, so that the network's caches move them to its MAC address:
/// a container started again on another one is reached at once.
pub fn announce(id: PortId) {
    let mut frame = [0u8; 128];
    let mut state = STATE.lock();
    let Some(port) = state.port_mut(id) else { return };
    let (mac, v4, v6) = (port.mac, port.v4, port.v6);
    let slot = usize::from(id.slot);
    if let Some(len) = v4.and_then(|v4| layer2::announce_v4(mac, v4, &mut frame)) {
        state.port_sends(slot, &frame[..len], Note::MADE);
    }
    if let Some(len) = v6.and_then(|v6| layer2::announce_v6(mac, v6, &mut frame)) {
        state.port_sends(slot, &frame[..len], Note::MADE);
    }
    drop(state);
    super::wake_given();
}

/// Announces the addresses of every port on the interfaces `parents`, a bit
/// each, as [`announce`] does.
pub(super) fn announce_on(parents: u32) {
    for slot in 0.. {
        let id = match STATE.lock().ports.get(slot) {
            Some(Some(port)) if parents & (1 << port.parent) != 0 => {
                // Below PORTS_MAX, which a u16 holds.
                PortId { slot: slot as u16, serial: port.serial }
            }
            Some(_) => continue,
            None => return,
        };
        announce(id);
    }
}

/// The interfaces `parents`, a bit each, have the MAC address `mac` now, and
/// so have the ipvlan ports on them.
pub(super) fn rename_ports(parents: u32, mac: [u8; 6]) {
    for slot in 0.. {
        let stack = {
            let mut state = STATE.lock();
            let State { demux, ports, .. } = &mut *state;
            let port = match ports.get_mut(slot) {
                Some(Some(port)) if parents & (1 << port.parent) != 0 => port,
                Some(_) => continue,
                None => return,
            };
            port.parent_mac = mac;
            if let Some(demux) = &mut demux[port.parent] {
                demux.parent_mac = mac;
            }
            if port.mode.is_macvlan() {
                continue;
            }
            port.mac = mac;
            port.stack.upgrade()
        };
        if let Some(interface) = stack {
            let mut stack = interface.stack.lock();
            if let Card::Lan(link) = stack.link() {
                link.mac = mac;
            }
            stack.set_mac(mac);
        }
    }
}

/// Wakes the threads of the ports given frames since the last call.
pub(super) fn wake_ports() {
    // Looked at first: every interface's thread calls this after each
    // poll, and most machines have no LAN port.
    if !PORTS_GIVEN.load(Ordering::Relaxed) || !PORTS_GIVEN.swap(false, Ordering::Relaxed) {
        return;
    }
    let mut state = STATE.lock();
    for port in state.ports.iter_mut().flatten().filter(|port| port.given) {
        port.given = false;
        if let Some(thread) = &port.thread {
            sched::wake(thread);
        }
    }
}

/// What a card is to take besides its own address's frames.
pub enum Wanted {
    /// Those alone.
    Own,
    /// Those of these MAC addresses, its macvlan ports' and its bond's.
    Extra(Vec<[u8; 6], Kmalloc>),
    /// Every frame: it is a bridge's port.
    All,
}

/// What the card numbered `number` is to take, if that changed since it
/// was last asked: the MAC addresses of the macvlan ports on it and on its
/// VLANs, and its bond's; or every frame if one of those is a bridge's
/// port. For its thread, which tells the card with no lock of the links held.
pub fn filters_due(number: usize) -> Option<Wanted> {
    let bit = 1u32.checked_shl(u32::try_from(number).ok()?)?;
    // Looked at first, as every card's thread asks at each poll, and a
    // change is rare.
    if FILTERS.load(Ordering::Relaxed) & bit == 0 {
        return None;
    }
    // Taken first: a change after this marks the card again.
    if FILTERS.fetch_and(!bit, Ordering::Relaxed) & bit == 0 {
        return None;
    }
    loop {
        let count = {
            let state = STATE.lock();
            if state.bridged(number) {
                return Some(Wanted::All);
            }
            state.addresses_on(number).count()
        };
        let mut macs = Vec::new_in(kmalloc());
        if macs.try_reserve_exact(count).is_err() {
            warn!("Net: out of memory for the address filter of interface {number}");
            // Asked again at the card's next poll.
            FILTERS.fetch_or(bit, Ordering::Relaxed);
            return None;
        }
        let state = STATE.lock();
        if state.addresses_on(number).count() > count {
            // A port came meanwhile: room is made again.
            continue;
        }
        for mac in state.addresses_on(number) {
            let _ = macs.push_within_capacity(mac);
        }
        drop(state);
        return Some(if macs.is_empty() { Wanted::Own } else { Wanted::Extra(macs) });
    }
}

impl State {
    /// The MAC addresses that card `number` is to take frames for besides
    /// its own: those of the macvlan ports on it or on its bond, and the
    /// bond's.
    fn addresses_on(&self, number: usize) -> impl Iterator<Item = [u8; 6]> + '_ {
        let top = self.bond_of(number).unwrap_or(number);
        let is_on = move |port: &&Port| port.mode.is_macvlan() && self.card_of(port.parent) == top;
        let ports = self.ports.iter().flatten().filter(is_on).map(|port| port.mac);
        ports.chain(self.bond_address(number))
    }

    /// Whether interface `number` has LAN ports: in the table, where a
    /// port is from the moment it is made, before its parent's demux is
    /// made anew with it.
    pub(super) fn has_ports(&self, number: usize) -> bool {
        self.ports.iter().flatten().any(|port| port.parent == number)
    }
}

/// Logs what the card of interface `name` took of `wanted`.
pub fn log_filter(
    name: &str,
    wanted: &Wanted,
    result: Result<radix_nic::Filtered, radix_nic::Error>,
) {
    match (wanted, result) {
        (Wanted::Extra(macs), Ok(radix_nic::Filtered::Exact)) => {
            info!("Net: {name} takes the frames of {} more MAC addresses", macs.len());
        }
        (Wanted::Extra(macs), Ok(radix_nic::Filtered::Promiscuous)) => info!(
            "Net: {name} takes every frame: its card has too few address slots for {} more",
            macs.len()
        ),
        (Wanted::All, Ok(_)) => info!("Net: {name} takes every frame, as a bridge's port"),
        (Wanted::Own, Ok(_)) => info!("Net: {name} takes the frames of its own address alone"),
        (_, Err(err)) => warn!("Net: {name}: its card's address filter was not set: {err}"),
    }
}
