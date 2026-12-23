// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bonds of the machine's cards (ADR 0677): `radix-net`'s [`Bond`]s, which
//! say what goes where, among the other interfaces.
//!
//! What a port of a bond receives goes to the bond's stack, or is lost, and
//! what the bond's stack sends goes out of its ports. A port has no
//! addresses, VLANs or LAN ports of its own: the bond has them. The bond's
//! thread looks at its ports' links every [`TEND_NS`], and does then what
//! its mode has to do from time to time, as LACP.
//!
//! When the bond goes over to another port, the machines around learn it
//! from the ARP requests and neighbor advertisements that each interface
//! above it sends of its addresses.
//!
//! When a bond carries nothing, `/kernel/class/net/<name>/bonding` says how
//! it is set up and which port it uses, each port's `bonding_slave` whether
//! it sends and takes frames and what LACP agreed on, and the log each link
//! that went down or came back.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use radix_klog::{info, warn};
use radix_mm::Kmalloc;
use radix_net::Note;
use radix_net::bond::lacp::Side;
use radix_net::bond::{Bond, Link, Mode, Out, SLOTS, Settings, Shown, Slot, Verdict};
use radix_net::layer2;
use radix_net::queue::Packet;

use super::{LinkError, MAX_INTERFACES, Role, STATE, State, kmalloc, lan};
use crate::net::{Card, Interface, numbered, values};
use crate::sched;

/// How often a bond's ports are looked at: a link that goes down is noticed
/// within this.
const TEND_NS: u64 = 50_000_000;

/// The ports each bond sent on when it was last looked at, a bit each.
static SENDS: [AtomicU32; MAX_INTERFACES] = [const { AtomicU32::new(0) }; MAX_INTERFACES];

/// A bond, with what it keeps on the heap.
pub(super) type Kept = Box<Bond<Vec<Slot, Kmalloc>>, Kmalloc>;

/// Which interfaces are bonds, a bit each: what the others' threads look at
/// without a lock.
static BONDS: AtomicU32 = AtomicU32::new(0);
/// When each bond's ports are to be looked at next.
static DUE: [AtomicU64; MAX_INTERFACES] = [const { AtomicU64::new(0) }; MAX_INTERFACES];

/// A new bond with the MAC address `mac` until it has a port: `None`
/// without the memory.
pub(super) fn kept(mac: [u8; 6]) -> Option<Kept> {
    let slots = values(Slot::default, SLOTS)?;
    Box::try_new_in(Bond::new(Settings::default(), mac, slots), kmalloc()).ok()
}

/// Whether interface `number` is a bond, without a lock.
fn is_bond(number: usize) -> bool {
    number < MAX_INTERFACES && BONDS.load(Ordering::Relaxed) & (1 << number) != 0
}

impl State {
    /// Puts `bond` in place as interface `number`'s, or takes it away.
    pub(super) fn set_bond(&mut self, number: usize, bond: Option<Kept>) {
        match bond {
            Some(_) => BONDS.fetch_or(1 << number, Ordering::Relaxed),
            None => BONDS.fetch_and(!(1 << number), Ordering::Relaxed),
        };
        SENDS[number].store(0, Ordering::Relaxed);
        self.bonds[number] = bond;
    }

    /// Calls `f` with bond `number` and what puts a packet in its ports'
    /// queues: `None` if it is no bond.
    fn with_bond<T>(
        &mut self,
        number: usize,
        f: impl FnOnce(&mut Kept, &mut Out<'_>) -> T,
    ) -> Option<T> {
        // Out of its place meanwhile, as the queues are the state's too.
        let mut bond = self.bonds.get_mut(number)?.take()?;
        let result = f(&mut bond, &mut |port, packet| self.give_out(port, packet));
        self.bonds[number] = Some(bond);
        Some(result)
    }

    /// The bond that interface `number` is a port of, if it is.
    pub(super) fn bond_of(&self, number: usize) -> Option<usize> {
        let master = self.master.get(number).copied().flatten()?;
        (self.roles[master] == Some(Role::Bond)).then_some(master)
    }

    /// Sends `frame`, bond `number`'s own or one of an interface above it,
    /// out of the port it is to go on: false if it went nowhere.
    pub(super) fn bond_out(&mut self, number: usize, frame: &[u8], note: Note, now: u64) -> bool {
        self.with_bond(number, |bond, out| bond.send(frame, note, now, out)).unwrap_or(false)
    }

    /// Hands `frame`, which `port` received, to bond `number`'s stack, if it
    /// is the bond's.
    pub(super) fn bond_in(
        &mut self,
        number: usize,
        port: usize,
        frame: &[u8],
        note: Note,
        now: u64,
    ) {
        match self.with_bond(number, |bond, out| bond.receive(port, frame, now, out)) {
            Some(Verdict::Take) => {
                self.give_up(number, &Packet::new(frame, note));
            }
            Some(Verdict::TakeAs(mac)) => {
                if let Some(packet) = Packet::to_address(frame, note, &mac) {
                    self.give_up(number, &packet);
                }
            }
            Some(Verdict::Drop) | None => {}
        }
    }

    /// Makes `port`, whose card has the MAC address `mac`, one of bond
    /// `number`'s: false if that has no room for it.
    pub(super) fn bond_join(&mut self, number: usize, port: usize, mac: [u8; 6]) -> bool {
        let now = sched::now_ns();
        // Its link is looked at at once.
        DUE[number].store(0, Ordering::Relaxed);
        super::GIVEN.fetch_or(1 << number, Ordering::Relaxed);
        self.with_bond(number, |bond, _| bond.add(port, mac, now)).unwrap_or(false)
    }

    /// Takes `port` out of bond `number`: whether that is on another port
    /// now, or has another MAC address ([`moved`]).
    pub(super) fn bond_leave(&mut self, number: usize, port: usize) -> bool {
        self.with_bond(number, |bond, _| bond.remove(port)).unwrap_or(false)
    }

    /// The MAC address that the card of `port` is to take frames for besides
    /// its own, for the bond it is in.
    pub(super) fn bond_address(&self, port: usize) -> Option<[u8; 6]> {
        self.bonds[self.bond_of(port)?].as_ref()?.takes_for(port)
    }
}

/// Bond `number`'s own link, as its ports' are: `None` if it is no bond.
pub fn wire(number: usize) -> Option<radix_nic::Link> {
    if !is_bond(number) {
        return None;
    }
    let Link { up, mbps, full_duplex } = STATE.lock().bonds[number].as_ref()?.wire();
    Some(radix_nic::Link { up, mbps, full_duplex })
}

/// How a bond stands, for the files that show it.
pub struct Standing {
    /// How it is set up.
    pub settings: Settings,
    /// The active port, by number, in the modes that have one.
    pub active: Option<usize>,
    /// How often another one took its place.
    pub failovers: u32,
    /// LACP's partner, once there is one.
    pub partner: Option<Side>,
}

/// How bond `number` stands.
pub fn standing(number: usize) -> Option<Standing> {
    let state = STATE.lock();
    let bond = state.bonds.get(number)?.as_ref()?;
    Some(Standing {
        settings: bond.settings(),
        active: bond.active(),
        failovers: bond.failovers(),
        partner: bond.partner(),
    })
}

/// How interface `number` stands as a port of a bond, if it is one.
pub fn bond_port(number: usize) -> Option<Shown> {
    let state = STATE.lock();
    state.bonds[state.bond_of(number)?].as_ref()?.shown(number)
}

/// Sets bond `number` up as `settings` say.
///
/// # Errors
///
/// NoDevice if it is no bond, or the primary port is no interface.
pub fn set_bond(number: usize, settings: Settings) -> Result<(), LinkError> {
    let interface = numbered(number).filter(|it| !it.gone()).ok_or(LinkError::NoDevice)?;
    if settings.primary.is_some_and(|primary| numbered(primary).is_none_or(Interface::gone)) {
        return Err(LinkError::NoDevice);
    }
    let now = sched::now_ns();
    let set = STATE.lock().with_bond(number, |bond, _| bond.set(settings, now));
    let is_moved = set.ok_or(LinkError::NoDevice)?;
    info!("Net: {} is a bond in mode {}", interface.name, settings.mode.name());
    if is_moved {
        moved(number);
    }
    crate::net::changed();
    Ok(())
}

/// Looks at the links of bond `number`'s ports if that is due, and does what
/// is due of its mode: for its thread, at each turn, which holds no stack's
/// lock.
pub fn tend(number: usize) {
    let now = sched::now_ns();
    if !is_bond(number) || now < DUE[number].load(Ordering::Relaxed) {
        return;
    }
    DUE[number].store(now + TEND_NS, Ordering::Relaxed);
    let ports = super::ports(number);
    let mut is_moved = false;
    for port in (0..MAX_INTERFACES).filter(|port| ports & (1 << port) != 0) {
        let Some(interface) = numbered(port) else { continue };
        let wire = interface.stack.lock().link().wire().unwrap_or_default();
        let link = Link { up: wire.up, mbps: wire.mbps, full_duplex: wire.full_duplex };
        let looked = STATE.lock().with_bond(number, |bond, _| {
            let was = bond.shown(port).map(|shown| shown.link.up);
            (was, bond.link(port, link, now))
        });
        let Some((was, changed)) = looked else { return };
        is_moved |= changed;
        match was {
            Some(true) if !link.up => warn!("Net: the link of {} went down", interface.name),
            Some(false) if link.up => {
                info!("Net: the link of {} is up, at {} Mb/s", interface.name, link.mbps);
            }
            _ => {}
        }
    }
    let after = STATE.lock().with_bond(number, |bond, out| {
        bond.poll(now, out);
        let shown = |port: &usize| bond.shown(*port).is_some_and(|shown| shown.sends);
        let sends = (0..MAX_INTERFACES).filter(shown).fold(0, |ports, port| ports | 1 << port);
        (bond.settings().mode, bond.active(), sends)
    });
    let Some((mode, active, sends)) = after else { return };
    let sent = SENDS[number].swap(sends, Ordering::Relaxed);
    if mode == Mode::Lacp {
        // One that left the bond is told of where it leaves.
        let changed = (sends ^ sent) & ports;
        for port in (0..MAX_INTERFACES).filter(|port| changed & (1 << port) != 0) {
            tell_port(number, port, sends & (1 << port) != 0);
        }
    } else if is_moved
        && let (Some(bond), Some(port)) = (numbered(number), active.and_then(numbered))
    {
        info!("Net: {} uses {}", bond.name, port.name);
    }
    if is_moved {
        moved(number);
    }
    super::wake_given();
}

/// Logs that bond `number`, whose ports are LACP's to choose, sends on
/// `port` from now on, or no more though its link is up.
fn tell_port(number: usize, port: usize, sends: bool) {
    let (Some(bond), Some(port)) = (numbered(number), numbered(port)) else { return };
    if sends {
        info!("Net: {} sends on {}", bond.name, port.name);
    } else if port.stack.lock().link().wire().is_some_and(|wire| wire.up) {
        warn!(
            "Net: {} sends on {} no more: its link is up, and LACP does not agree on it with the \
             other end",
            bond.name, port.name
        );
    }
}

/// Bond `number` is on another port, or has another MAC address: its ports'
/// cards take the frames for it, the interfaces above it have its address,
/// and the machines around are told.
pub(super) fn moved(number: usize) {
    let mac = {
        let mut state = STATE.lock();
        let Some(mac) = state.bonds[number].as_ref().map(|bond| bond.mac()) else { return };
        state.filters_changed(number);
        mac
    };
    super::rename(number, mac);
    let above = STATE.lock().above(1 << number, |_| true);
    for at in (0..MAX_INTERFACES).filter(|at| above & (1 << at) != 0) {
        if let Some(interface) = numbered(at) {
            announce(interface);
        }
    }
    lan::announce_on(above);
    super::wake_given();
}

/// Tells the machines around where each of `interface`'s addresses is, as
/// Linux does when a bond goes over to another port: an ARP request and a
/// neighbor advertisement that nobody asked for.
fn announce(interface: &Interface) {
    let mut frame = [0; 128];
    let mut stack = interface.stack.lock();
    let Some(mac) = stack.mac().map(|mac| mac.0) else { return };
    for at in 0.. {
        let ip = stack.ipv4_addresses().nth(at).map(|cidr| cidr.address());
        let Some(ip) = ip else { break };
        if let Some(len) = layer2::announce_v4(mac, ip, &mut frame) {
            stack.send_frame(&frame[..len]);
        }
    }
    for at in 0.. {
        // One that is still tested is no one's yet.
        let ip = stack.ipv6().addresses().filter(|own| !own.tentative()).nth(at);
        let Some(ip) = ip.map(|own| own.cidr.address()) else { break };
        if let Some(len) = layer2::announce_v6(mac, ip, &mut frame) {
            stack.send_frame(&frame[..len]);
        }
    }
}

/// Gives `interface`'s link and stack the MAC address `mac`.
pub(in crate::net) fn readdress(interface: &Interface, mac: [u8; 6]) {
    let mut stack = interface.stack.lock();
    if let Card::Virtual(link) = stack.link() {
        link.mac = mac;
    }
    stack.set_mac(mac);
}
