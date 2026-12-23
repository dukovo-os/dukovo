// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bonds (ADR 0677): several cards used as one interface, for more
//! bandwidth, or to go on when a cable, a card or a switch fails, as
//! Linux's `bond` links are.
//!
//! A [`Bond`] says which port a frame goes out of and which received frames
//! are the bond's, in each of Linux's seven modes, from how the ports'
//! links are. Its machines are [`lacp`], which agrees with a switch on the
//! ports used together, and `load`, which shares the frames out by how
//! much each port carries, and has the machines on the network send to the
//! port each is to use.
//!
//! The bond has one MAC address, its first port's, which its frames are
//! from. In the modes that a switch knows nothing of and that send on every
//! port, each port's frames are from an address of its own, so that the
//! switch does not learn one address on two ports.
//!
//! Nothing here reads a clock or a card, and nothing is allocated: the
//! kernel says how the links are and what time it is, and is given frames to
//! put in the ports' queues.

pub mod lacp;
mod load;
#[cfg(test)]
mod tests;

use lacp::Lacp;
use load::{Arp, Load};
pub use load::{SLOTS, Slot};

use crate::Note;
use crate::layer2::{self, is_group};
use crate::queue::Packet;

/// ICMPv6's number among the protocols over IPv6.
const ICMPV6: u8 = 58;

/// The most ports a bond has: as many as switches use together.
pub const PORTS: usize = 8;

/// How a bond uses its ports, by Linux's names and numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Each packet on the next port: a connection can have all of them, but
    /// its packets may overtake one another. The switch must be set up for
    /// it.
    RoundRobin,
    /// One port at a time, the others waiting for it to fail: with any
    /// switch, or two.
    #[default]
    ActiveBackup,
    /// Each connection on one port, picked by its addresses. The switch must
    /// be set up for it.
    Xor,
    /// Every packet on every port.
    Broadcast,
    /// As `Xor`, on the ports that LACP agrees on with the switch.
    Lacp,
    /// Each connection on the port with the most bandwidth to spare, and
    /// everything received on one port: with any switch.
    SendLoad,
    /// And machines on the network are told different ports' addresses, so
    /// that what they send is shared out too, over IPv4.
    BothLoad,
}

impl Mode {
    /// Every mode, in the order of Linux's numbers.
    pub const ALL: [Mode; 7] = [
        Mode::RoundRobin,
        Mode::ActiveBackup,
        Mode::Xor,
        Mode::Broadcast,
        Mode::Lacp,
        Mode::SendLoad,
        Mode::BothLoad,
    ];

    /// Linux's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Mode::RoundRobin => "balance-rr",
            Mode::ActiveBackup => "active-backup",
            Mode::Xor => "balance-xor",
            Mode::Broadcast => "broadcast",
            Mode::Lacp => "802.3ad",
            Mode::SendLoad => "balance-tlb",
            Mode::BothLoad => "balance-alb",
        }
    }

    /// Whether one port is the active one, which the others stand in for.
    fn has_active(self) -> bool {
        matches!(self, Mode::ActiveBackup | Mode::SendLoad | Mode::BothLoad)
    }

    /// Whether it sends on every port with addresses of their own.
    fn is_shared(self) -> bool {
        matches!(self, Mode::SendLoad | Mode::BothLoad)
    }
}

/// What picks the port of a connection in the modes `Xor` and `Lacp`, as
/// Linux's `xmit_hash_policy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hash {
    /// The two machines' MAC addresses: one port for all that goes through
    /// a router.
    #[default]
    Layer2,
    /// Their MAC and IP addresses.
    Layer23,
    /// Their IP addresses and TCP's or UDP's ports, so that two connections
    /// between two machines can have a port each.
    Layer34,
}

impl Hash {
    /// Every one, in the order of Linux's numbers.
    pub const ALL: [Hash; 3] = [Hash::Layer2, Hash::Layer34, Hash::Layer23];

    /// Linux's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Hash::Layer2 => "layer2",
            Hash::Layer23 => "layer2+3",
            Hash::Layer34 => "layer3+4",
        }
    }
}

/// How a bond is set up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// How it uses its ports.
    pub mode: Mode,
    /// What picks a connection's port.
    pub hash: Hash,
    /// Whether an LACP partner is to send every second, so that a port that
    /// stops working without its link going down is left after 3 seconds and
    /// not 90.
    pub fast: bool,
    /// The interface number of the port that is the active one whenever its
    /// link is up.
    pub primary: Option<usize>,
}

/// How a port's link is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// Whether it is up.
    pub up: bool,
    /// Its speed in megabits a second, 0 if the card does not say.
    pub mbps: u32,
    /// Whether it sends and receives at once.
    pub full_duplex: bool,
}

/// A port of a bond.
#[derive(Clone, Copy, Debug)]
struct Port {
    /// Its interface's number.
    number: usize,
    /// Its card's MAC address.
    mac: [u8; 6],
    link: Link,
    /// How often its link went down.
    failures: u32,
}

/// How a port stands, for the files that show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Its card's own MAC address.
    pub mac: [u8; 6],
    /// Its link.
    pub link: Link,
    /// Whether the bond sends on it now.
    pub sends: bool,
    /// Whether the bond takes what it receives.
    pub takes: bool,
    /// How often its link went down.
    pub failures: u32,
    /// What LACP says of it, in that mode.
    pub lacp: Option<lacp::Shown>,
}

/// What becomes of a frame that a port received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It is the bond's.
    Take,
    /// It is the bond's, whose address it is to have in place of the port's
    /// that it was sent to.
    TakeAs([u8; 6]),
    /// It is dropped: another port has the same, or it was for the port.
    Drop,
}

/// What puts a frame in the queue of the interface with a number: false if
/// there is no room for it.
pub type Out<'a> = dyn FnMut(usize, &Packet<'_>) -> bool + 'a;

/// A bond: its settings, its ports, and what its mode keeps.
#[derive(Debug)]
pub struct Bond<S> {
    settings: Settings,
    /// Its MAC address.
    mac: [u8; 6],
    ports: [Option<Port>; PORTS],
    /// The active port, in the modes that have one.
    active: Option<usize>,
    /// How often another port became the active one.
    failovers: u32,
    /// The port the next packet goes on, in turn.
    turn: usize,
    lacp: Lacp,
    load: Load<S>,
}

impl<S: AsRef<[Slot]> + AsMut<[Slot]>> Bond<S> {
    /// A bond set up as `settings` say, with no ports, and the MAC address
    /// `mac` until it has one, which keeps what it shares out in `slots`,
    /// [`SLOTS`] of them, all empty.
    pub const fn new(settings: Settings, mac: [u8; 6], slots: S) -> Bond<S> {
        Bond {
            settings,
            mac,
            ports: [None; PORTS],
            active: None,
            failovers: 0,
            turn: 0,
            lacp: Lacp::new(mac, settings.fast),
            load: Load::new(slots),
        }
    }

    /// How it is set up.
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Its MAC address.
    pub fn mac(&self) -> [u8; 6] {
        self.mac
    }

    /// How often another port became the active one.
    pub fn failovers(&self) -> u32 {
        self.failovers
    }

    /// The interface number of the active port, if its mode has one.
    pub fn active(&self) -> Option<usize> {
        self.ports[self.active?].map(|port| port.number)
    }

    /// LACP's partner, in that mode, once it has one.
    pub fn partner(&self) -> Option<lacp::Side> {
        if self.settings.mode == Mode::Lacp { self.lacp.partner() } else { None }
    }

    /// Sets it up as `settings` say from now on: every port is looked at
    /// anew. True if the machines around are to be told where the bond is
    /// ([`Bond::link`]).
    pub fn set(&mut self, settings: Settings, now: u64) -> bool {
        let was = core::mem::replace(&mut self.settings, settings);
        let is_other = was.mode != settings.mode;
        if is_other {
            self.lacp = Lacp::new(self.mac, settings.fast);
            self.load.clear();
            self.active = None;
            for index in 0..PORTS {
                self.start(index, now);
            }
        }
        self.lacp.set(self.mac, settings.fast);
        self.activate() || is_other
    }

    /// Tells LACP of port `index`, as it is.
    fn start(&mut self, index: usize, now: u64) {
        let Some(Port { number, mac, link, .. }) = self.ports[index] else { return };
        // Interfaces are numbered from 1 outside the kernel.
        self.lacp.add(index, number as u16 + 1, mac);
        self.lacp.link(index, link.up, link.mbps, link.full_duplex, now);
    }

    /// Adds the interface numbered `number` with the MAC address `mac`, its
    /// link down until [`Bond::link`] says otherwise: false if there is no
    /// room. The first gives the bond its MAC address.
    pub fn add(&mut self, number: usize, mac: [u8; 6], now: u64) -> bool {
        if self.ports.iter().all(Option::is_none) {
            self.mac = mac;
            self.lacp.set(mac, self.settings.fast);
        }
        let Some(index) = self.ports.iter().position(Option::is_none) else { return false };
        self.ports[index] = Some(Port { number, mac, link: Link::default(), failures: 0 });
        self.start(index, now);
        true
    }

    /// Takes the interface numbered `number` away: true as [`Bond::link`]
    /// says. If the bond had its MAC address, it has another port's from now
    /// on, as no two machines may have one.
    pub fn remove(&mut self, number: usize) -> bool {
        let Some(index) = self.index(number) else { return false };
        let gone = self.ports[index].take();
        self.lacp.remove(index);
        self.load.port_changed(index);
        if self.active == Some(index) {
            self.active = None;
        }
        let next = self.ports.iter().flatten().next().map(|port| port.mac);
        let renamed = gone.is_some_and(|port| port.mac == self.mac) && next.is_some();
        if let Some(mac) = next.filter(|_| renamed) {
            self.mac = mac;
            self.lacp.set(mac, self.settings.fast);
            self.load.tell_all();
        }
        self.activate() || renamed
    }

    /// The place of the interface numbered `number` among the ports.
    fn index(&self, number: usize) -> Option<usize> {
        self.ports.iter().position(|port| port.is_some_and(|port| port.number == number))
    }

    /// The interface numbered `number` has its link as `link` says. True if
    /// the bond is on another port than it was, which the machines around are
    /// to be told: by the ARP and the neighbor advertisements that say where
    /// each of its addresses is.
    pub fn link(&mut self, number: usize, link: Link, now: u64) -> bool {
        let Some(index) = self.index(number) else { return false };
        let Some(port) = &mut self.ports[index] else { return false };
        let was = core::mem::replace(&mut port.link, link);
        if was == link {
            return false;
        }
        if was.up && !link.up {
            port.failures = port.failures.saturating_add(1);
        }
        self.lacp.link(index, link.up, link.mbps, link.full_duplex, now);
        if was.up != link.up {
            self.load.port_changed(index);
        }
        let had_one = self.active.is_some();
        let moved = self.activate();
        if moved && had_one {
            self.failovers = self.failovers.saturating_add(1);
        }
        moved
    }

    /// Whether port `index`'s link is up.
    fn is_up(&self, index: usize) -> bool {
        self.ports[index].is_some_and(|port| port.link.up)
    }

    /// Picks the active port: the primary one if its link is up, else the
    /// one it is as long as its link is, else the first whose link is. True
    /// if it is another one now.
    fn activate(&mut self) -> bool {
        if !self.settings.mode.has_active() {
            return false;
        }
        let up = |index: &usize| self.is_up(*index);
        let primary = self.settings.primary.and_then(|number| self.index(number)).filter(up);
        let next = primary.or(self.active.filter(up)).or_else(|| (0..PORTS).find(up));
        // The one that failed stays, if no other can take its place, so that
        // it is no failover if it comes back.
        let Some(next) = next.filter(|next| Some(*next) != self.active) else { return false };
        self.active = Some(next);
        if self.settings.mode.is_shared() {
            // The ports' addresses changed.
            self.load.tell_all();
        }
        true
    }

    /// The MAC address that port `index`'s frames are from: the bond's, but
    /// where each port has its own. The active port then has the bond's, and
    /// the one whose card's that is has the active one's in exchange.
    fn mac_of(&self, index: usize) -> [u8; 6] {
        let own = |index: usize| self.ports[index].map_or(self.mac, |port| port.mac);
        match self.active {
            _ if !self.settings.mode.is_shared() => self.mac,
            Some(active) if index == active => self.mac,
            Some(active) if own(index) == self.mac => own(active),
            _ => own(index),
        }
    }

    /// The MAC address that the card of the interface numbered `number` is
    /// to take frames for besides its own, if it is another.
    pub fn takes_for(&self, number: usize) -> Option<[u8; 6]> {
        let index = self.index(number)?;
        let own = self.ports[index]?.mac;
        Some(self.mac_of(index)).filter(|mac| *mac != own)
    }

    /// Whether the bond sends on port `index`, and takes what it receives.
    fn uses(&self, index: usize) -> (bool, bool) {
        if !self.is_up(index) {
            return (false, false);
        }
        match self.settings.mode {
            Mode::ActiveBackup => (self.active == Some(index), self.active == Some(index)),
            Mode::Lacp => {
                let (takes, sends) = self.lacp.uses(index);
                (sends, takes)
            }
            _ => (true, true),
        }
    }

    /// The ports that the bond sends on now, by their places.
    fn senders(&self) -> impl Iterator<Item = usize> + '_ {
        (0..PORTS).filter(|&index| self.uses(index).0)
    }

    /// The bond's own link: up if it can send, as fast as all the ports it
    /// sends on together, or as the one it uses.
    pub fn wire(&self) -> Link {
        let links = || self.senders().filter_map(|index| self.ports[index]).map(|port| port.link);
        let full_duplex = links().all(|link| link.full_duplex);
        let mbps = match self.settings.mode {
            Mode::Broadcast => links().map(|link| link.mbps).min().unwrap_or(0),
            _ => links().map(|link| link.mbps).sum(),
        };
        let up = links().next().is_some();
        Link { up, mbps, full_duplex: up && full_duplex }
    }

    /// How the port that is the interface numbered `number` stands.
    pub fn shown(&self, number: usize) -> Option<Shown> {
        let index = self.index(number)?;
        let Port { mac, link, failures, .. } = self.ports[index]?;
        let (sends, takes) = self.uses(index);
        let lacp = (self.settings.mode == Mode::Lacp).then(|| self.lacp.shown(index)).flatten();
        Some(Shown { mac, link, sends, takes, failures, lacp })
    }

    /// Sends `frame`, of which `note` says what it still needs, out of the
    /// port or ports it is to go on: false if none has room for it.
    pub fn send(&mut self, frame: &[u8], note: Note, now: u64, out: &mut Out<'_>) -> bool {
        let packet = Packet::new(frame, note);
        let count = self.senders().count();
        if count == 0 {
            return false;
        }
        let index = match self.settings.mode {
            Mode::ActiveBackup => self.active,
            Mode::RoundRobin => {
                self.turn = self.turn.wrapping_add(1);
                self.senders().nth(self.turn % count)
            }
            Mode::Xor | Mode::Lacp => {
                self.senders().nth(flow(frame, self.settings.hash) as usize % count)
            }
            Mode::Broadcast => {
                let mut went = false;
                for port in self.ports.iter().flatten().filter(|port| port.link.up) {
                    went |= out(port.number, &packet);
                }
                return went;
            }
            Mode::SendLoad | Mode::BothLoad => return self.send_shared(frame, note, now, out),
        };
        let port = index.and_then(|index| self.ports[index]);
        port.is_some_and(|port| out(port.number, &packet))
    }

    /// Sends `frame` on the port with the most bandwidth to spare, from that
    /// port's address.
    fn send_shared(&mut self, frame: &[u8], note: Note, now: u64, out: &mut Out<'_>) -> bool {
        let Some(active) = self.active else { return false };
        let Some((to, from)) = layer2::addresses(frame) else { return false };
        let speeds = self.speeds();
        // What a machine behind the bond sent, a container's or a bridge's,
        // is from its own address, which the switch is to know on one port.
        let is_own = from == self.mac;
        if self.settings.mode == Mode::BothLoad
            && let Some(asked) = Arp::read(frame).filter(|_| is_own)
        {
            // What the other machines are told of the bond's addresses goes
            // by the port each is to send to.
            if let Some(index) = self.load.arp_out(&asked, &speeds, now)
                && let Some(port) = self.ports[index]
            {
                let (bytes, len) = Arp { sender_mac: self.mac_of(index), ..asked }.write();
                return out(port.number, &Packet::new(&bytes[..len], Note::MADE));
            }
        } else if is_own && !is_group(to) && is_shareable(frame) {
            let hash = flow(frame, Hash::Layer34);
            let index = self.load.pick(hash, frame.len(), &speeds, now);
            if let Some(index) = index.filter(|index| *index != active)
                && let Some(port) = self.ports[index]
            {
                let from = self.mac_of(index);
                let packet = Packet::from_address(frame, note, &from);
                return packet.is_some_and(|packet| out(port.number, &packet));
            }
        }
        // Everything else goes on the active port, whose address is the
        // bond's.
        let port = self.ports[active].filter(|port| port.link.up);
        port.is_some_and(|port| out(port.number, &Packet::new(frame, note)))
    }

    /// Each port's speed, for the load to be shared out by: 0 for one that
    /// is not up, and 1 for one that does not say.
    fn speeds(&self) -> [u32; PORTS] {
        core::array::from_fn(|index| match self.ports[index] {
            Some(port) if port.link.up => port.link.mbps.max(1),
            _ => 0,
        })
    }

    /// What becomes of `frame`, which the port that is the interface
    /// numbered `number` received. LACP's are heard here, and an answer that
    /// one asks for goes to `out`.
    pub fn receive(&mut self, number: usize, frame: &[u8], now: u64, out: &mut Out<'_>) -> Verdict {
        let Some(index) = self.index(number) else { return Verdict::Drop };
        let Some((to, _)) = layer2::addresses(frame) else { return Verdict::Drop };
        if frame.get(12..14) == Some(&lacp::TYPE) {
            // Only the machine at the port's other end is a partner, and
            // no switch passes on what is sent to this address: one sent
            // to another came from anyone on the network.
            if self.settings.mode == Mode::Lacp
                && to == lacp::ADDRESS
                && let Some(answer) = self.lacp.hear(index, frame, now)
            {
                out(number, &Packet::new(&answer, Note::MADE));
            }
            return Verdict::Drop;
        }
        if !self.uses(index).1 {
            return Verdict::Drop;
        }
        if !self.settings.mode.is_shared() {
            return Verdict::Take;
        }
        let is_own = to == self.mac_of(index);
        if self.settings.mode == Mode::BothLoad
            && let Some(heard) = Arp::read(frame).filter(|_| is_own)
        {
            self.load.arp_in(&heard, now);
        }
        // A frame for every machine comes to every port, as does one that
        // the switch does not know the place of: the active port's is the
        // one. Another port's are those sent to its address.
        match self.active == Some(index) {
            true => Verdict::Take,
            false if is_own => Verdict::TakeAs(self.mac),
            false => Verdict::Drop,
        }
    }

    /// Does what is due at `now`, giving `out` the frames to send: to be
    /// called every 10 ms or so.
    pub fn poll(&mut self, now: u64, out: &mut Out<'_>) {
        let ports = self.ports;
        let number = |index: usize| ports[index].map(|port| port.number);
        match self.settings.mode {
            Mode::Lacp => self.lacp.poll(now, &mut |index, frame| {
                number(index).is_some_and(|number| out(number, &Packet::new(frame, Note::MADE)))
            }),
            Mode::BothLoad => {
                let macs = core::array::from_fn(|index| self.mac_of(index));
                let speeds = self.speeds();
                self.load.poll(&speeds, &macs, now, &mut |index, frame| {
                    number(index).is_some_and(|number| out(number, &Packet::new(frame, Note::MADE)))
                });
            }
            _ => {}
        }
    }
}

/// Whether `frame` may go out of any port, from that port's address: an IP
/// packet, but for ICMPv6's, which neighbor discovery is, by which others
/// learn where the bond is.
fn is_shareable(frame: &[u8]) -> bool {
    let ip = radix_packet::ip_at(frame).and_then(|at| frame.get(at..));
    ip.is_some_and(|ip| ip.len() >= 20 && !(ip[0] >> 4 == 6 && ip[6] == ICMPV6))
}

/// A number for the connection that `frame` is of, the same for all of its
/// frames, from what `hash` says to look at: the addresses alone if the
/// frame has nothing else.
pub fn flow(frame: &[u8], hash: Hash) -> u32 {
    let mut mix = Mix(0x811c_9dc5);
    let Some(addresses) = frame.get(..12) else { return 0 };
    let ip = radix_packet::ip_at(frame);
    let (addresses_at, protocol, header) = match ip.and_then(|at| Some((at, *frame.get(at)? >> 4)))
    {
        Some((at, 4)) => (at + 12..at + 20, frame.get(at + 9), usize::from(frame[at] & 0xf) * 4),
        Some((at, 6)) => (at + 8..at + 40, frame.get(at + 6), 40),
        _ => (0..0, None, 0),
    };
    let ip_addresses = frame.get(addresses_at).filter(|bytes| !bytes.is_empty());
    if hash != Hash::Layer34 || ip_addresses.is_none() {
        mix.add(addresses);
    }
    let Some((at, ip_addresses)) = ip.zip(ip_addresses).filter(|_| hash != Hash::Layer2) else {
        return mix.done();
    };
    mix.add(ip_addresses);
    // Not all of a datagram's fragments have its ports.
    let whole = frame[at] >> 4 == 6 || (frame[at + 6] & 0x3f == 0 && frame[at + 7] == 0);
    let has_ports = matches!(protocol, Some(6 | 17)) && whole && hash == Hash::Layer34;
    if let Some(ports) = frame.get(at + header..at + header + 4).filter(|_| has_ports) {
        mix.add(ports);
    }
    mix.done()
}

/// FNV-1a, with its bits stirred at the end, as only some of them are used.
struct Mix(u32);

impl Mix {
    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
        }
    }

    fn done(&self) -> u32 {
        let stirred = (self.0 ^ (self.0 >> 16)).wrapping_mul(0x7feb_352d);
        stirred ^ (stirred >> 15)
    }
}
