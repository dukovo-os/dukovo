// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LACP, the Link Aggregation Control Protocol (IEEE 802.1AX-2020, clause
//! 6), with which the two ends of several links find out which of them go
//! between the same two systems and use those as one (ADR 0677).
//!
//! Each port has a receive machine, which keeps what the other end, its
//! partner, last said; a selection, the group of ports it belongs to; and a
//! mux machine, which takes it into use in steps that each wait for the
//! partner's, so that no frame is sent to a port that does not take them.
//! What a port sends is due when its own state changed, or its partner
//! should hear it again, at most three times a second.
//!
//! One group is used at a time: ports to a second switch wait, and do not
//! claim to be in sync, so that nothing is sent to them. A port whose other
//! end does not speak LACP is a group of its own, used if there is no other,
//! as Linux does: a machine is reached before its switch is set up.
//!
//! Nothing here reads a clock or a card: the kernel says what time it is,
//! which links are up and what came in, and sends what [`Lacp::poll`] gives
//! it.

use super::PORTS;

/// Where LACP's frames go: to the other end of the link, as no bridge passes
/// them on.
pub const ADDRESS: [u8; 6] = [0x01, 0x80, 0xc2, 0x00, 0x00, 0x02];
/// The type of its frames, which other slow protocols have too.
pub const TYPE: [u8; 2] = [0x88, 0x09];
/// The bytes of one of its frames.
pub const FRAME: usize = 124;

/// The slow protocols' subtypes: LACP's, and the marker protocol's.
const LACP: u8 = 1;
const MARKER: u8 = 2;
/// The marker protocol's questions and answers.
const MARKER_ASKS: u8 = 1;
const MARKER_ANSWERS: u8 = 2;
/// The bytes a frame must have for what is read of it.
const LEAST: usize = 56;

const SECOND: u64 = 1_000_000_000;
/// How often a partner that asked for short timeouts hears from a port, and
/// one that did not.
const FAST: u64 = SECOND;
const SLOW: u64 = 30 * SECOND;
/// How long what a partner said counts, in its own intervals.
const TIMEOUTS: u64 = 3;
/// How long a port waits for others of its group before it is used.
const WAIT: u64 = 2 * SECOND;
/// How many frames a port sends in a second at most.
const MOST: u8 = 3;

/// The bits of a port's state, as the frames carry it.
pub mod state {
    /// It sends without being asked to.
    pub const ACTIVE: u8 = 0x01;
    /// It is to hear every second, and gives up after three.
    pub const SHORT: u8 = 0x02;
    /// It can be used with others.
    pub const GROUPS: u8 = 0x04;
    /// It is in the group that it is to be in.
    pub const IN_SYNC: u8 = 0x08;
    /// It takes frames.
    pub const COLLECTING: u8 = 0x10;
    /// It sends frames.
    pub const DISTRIBUTING: u8 = 0x20;
    /// It never heard its partner, and goes by what it assumes of it.
    pub const DEFAULTED: u8 = 0x40;
    /// It has not heard its partner for too long.
    pub const EXPIRED: u8 = 0x80;
}

use state::{ACTIVE, COLLECTING, DEFAULTED, DISTRIBUTING, EXPIRED, GROUPS, IN_SYNC, SHORT};

/// One end of a link: a port of a system, and how it stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    /// Which of the two systems decides: the lower.
    pub system_priority: u16,
    /// The system, by one of its MAC addresses.
    pub system: [u8; 6],
    /// Ports of a system with one key can be used together.
    pub key: u16,
    /// Which ports are used if not all can be: the lower.
    pub port_priority: u16,
    /// The port, by number.
    pub port: u16,
    /// [`state`]'s bits.
    pub state: u8,
}

impl Side {
    fn read(bytes: &[u8]) -> Side {
        let pair = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        let system = core::array::from_fn(|at| bytes[2 + at]);
        Side {
            system_priority: pair(0),
            system,
            key: pair(8),
            port_priority: pair(10),
            port: pair(12),
            state: bytes[14],
        }
    }

    fn write(&self, bytes: &mut [u8]) {
        bytes[..2].copy_from_slice(&self.system_priority.to_be_bytes());
        bytes[2..8].copy_from_slice(&self.system);
        bytes[8..10].copy_from_slice(&self.key.to_be_bytes());
        bytes[10..12].copy_from_slice(&self.port_priority.to_be_bytes());
        bytes[12..14].copy_from_slice(&self.port.to_be_bytes());
        bytes[14] = self.state;
    }

    fn is(&self, bits: u8) -> bool {
        self.state & bits == bits
    }

    fn set(&mut self, bits: u8, on: bool) {
        self.state = if on { self.state | bits } else { self.state & !bits };
    }

    /// Whether `other` is the same port, which can be grouped or not as
    /// this one.
    fn same(&self, other: &Side) -> bool {
        Side { state: self.state & GROUPS, ..*self }
            == Side { state: other.state & GROUPS, ..*other }
    }
}

/// What a frame says: of the port that sent it, and of its partner as that
/// port knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said {
    /// The port that sent it.
    pub actor: Side,
    /// The port it was sent to, as the sender last heard of it.
    pub partner: Side,
}

/// Where the two are in a frame.
const ACTOR: usize = 18;
const PARTNER: usize = 38;

impl Said {
    /// What `frame` says, if it is LACP's. As the standard has it, neither
    /// its version nor the kinds and lengths of its parts are looked at.
    pub fn read(frame: &[u8]) -> Option<Said> {
        let ours = frame.len() >= LEAST && frame[12..14] == TYPE && frame[14] == LACP;
        ours.then(|| Said {
            actor: Side::read(&frame[ACTOR..]),
            partner: Side::read(&frame[PARTNER..]),
        })
    }

    /// The frame that says it, from the MAC address `from`.
    pub fn write(&self, from: [u8; 6]) -> [u8; FRAME] {
        let mut frame = [0; FRAME];
        frame[..6].copy_from_slice(&ADDRESS);
        frame[6..12].copy_from_slice(&from);
        frame[12..14].copy_from_slice(&TYPE);
        // The version, and each part's kind and length.
        frame[14..16].copy_from_slice(&[LACP, 1]);
        frame[ACTOR - 2..ACTOR].copy_from_slice(&[1, 20]);
        self.actor.write(&mut frame[ACTOR..]);
        frame[PARTNER - 2..PARTNER].copy_from_slice(&[2, 20]);
        self.partner.write(&mut frame[PARTNER..]);
        // The collector, which takes frames without delay, and the end.
        frame[56..58].copy_from_slice(&[3, 16]);
        frame
    }
}

/// The answer to `frame` from the MAC address `from`, if it is one that asks
/// for it: the marker protocol's, by which the other end learns that every
/// frame before it has come.
pub fn answer_marker(frame: &[u8], from: [u8; 6]) -> Option<[u8; FRAME]> {
    let asks = frame.len() >= LEAST
        && frame[12..14] == TYPE
        && frame[14] == MARKER
        && frame[16] == MARKER_ASKS;
    let mut answer: [u8; FRAME] = [0; FRAME];
    let len = frame.len().min(FRAME);
    asks.then(|| {
        answer[..len].copy_from_slice(&frame[..len]);
        answer[..6].copy_from_slice(&ADDRESS);
        answer[6..12].copy_from_slice(&from);
        answer[16] = MARKER_ANSWERS;
        answer
    })
}

/// The receive machine: what a port knows of its partner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Receive {
    /// Its link is down.
    Down,
    /// Not heard for too long, or not yet: until then.
    Expired(u64),
    /// Not heard at all: it does not speak LACP.
    Defaulted,
    /// Heard, and believed until then.
    Current(u64),
}

/// The mux machine: how far a port is in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Mux {
    Detached,
    /// For others of its group, until then.
    Waiting(u64),
    Attached,
    Collecting,
    Distributing,
}

/// A port of the bond.
#[derive(Clone, Copy, Debug)]
struct Port {
    actor: Side,
    partner: Side,
    /// The MAC address its frames are from.
    mac: [u8; 6],
    mbps: u32,
    /// Whether it can be grouped: a half-duplex link cannot.
    full_duplex: bool,
    receive: Receive,
    mux: Mux,
    /// The group it is in, by number.
    group: Option<u8>,
    /// Whether its partner needs to hear from it.
    due: bool,
    /// When it is due whatever happens.
    due_at: u64,
    /// How many frames it sent since then.
    sent: (u64, u8),
}

/// What the ports of a group have in common: their key, and their partners'
/// system, its priority and key.
type Common = (u16, u16, [u8; 6], u16);

impl Port {
    /// What it has in common with others of a group: `None` if it can only
    /// be used alone.
    fn common(&self) -> Option<Common> {
        let partner = &self.partner;
        let groups = self.actor.is(GROUPS)
            && partner.is(GROUPS)
            && self.full_duplex
            && !matches!(self.receive, Receive::Defaulted)
            && partner.system != self.actor.system;
        groups.then_some((self.actor.key, partner.system_priority, partner.system, partner.key))
    }

    /// Whether it heard a partner: another machine, and not this one's own
    /// frames, as at a cable from one port of the bond to another.
    fn has_partner(&self) -> bool {
        self.partner.system != [0; 6] && self.partner.system != self.actor.system
    }

    /// Goes by what is assumed of a partner that is not heard: that it is
    /// ready for whatever comes.
    fn assume_partner(&mut self) {
        let was = self.partner;
        self.partner = Side { state: IN_SYNC | COLLECTING | DISTRIBUTING, ..Side::default() };
        if !self.partner.same(&was) {
            self.group = None;
        }
        self.receive = Receive::Defaulted;
        self.actor.set(DEFAULTED, true);
        self.actor.set(EXPIRED, false);
        self.due = true;
    }

    /// Has not heard its partner for too long: it is asked for a word every
    /// second, for three.
    fn expire(&mut self, now: u64) {
        self.partner.set(IN_SYNC, false);
        self.partner.set(SHORT, true);
        self.receive = Receive::Expired(now + TIMEOUTS * FAST);
        self.actor.set(EXPIRED, true);
        self.due_at = now;
    }

    /// Its partner said `said`.
    fn hear(&mut self, said: &Said, now: u64) {
        if !said.actor.same(&self.partner) {
            self.group = None;
        }
        // Its partner is to know it as it is.
        let bits = ACTIVE | SHORT | IN_SYNC | GROUPS;
        let (known, own) = (&said.partner, &self.actor);
        let knows = known.same(own);
        if !knows || (known.state ^ own.state) & bits != 0 {
            self.due = true;
        }
        let was_short = self.partner.is(SHORT);
        self.partner = said.actor;
        // In sync only if it means this port, and will go on saying so.
        let speaks = said.actor.is(ACTIVE) || known.is(ACTIVE);
        let in_sync = said.actor.is(IN_SYNC) && (knows || !said.actor.is(GROUPS)) && speaks;
        self.partner.set(IN_SYNC, in_sync);
        if self.partner.is(SHORT) && !was_short {
            self.due = true;
        }
        let interval = if self.actor.is(SHORT) { FAST } else { SLOW };
        self.receive = Receive::Current(now + TIMEOUTS * interval);
        self.actor.set(DEFAULTED | EXPIRED, false);
    }

    /// Moves to `mux`, and tells its partner if that changes what it is told.
    fn go(&mut self, mux: Mux, chosen: bool) {
        self.mux = mux;
        let was = self.actor.state;
        self.actor.set(IN_SYNC, mux >= Mux::Attached && chosen);
        self.actor.set(COLLECTING, mux >= Mux::Collecting);
        self.actor.set(DISTRIBUTING, mux >= Mux::Distributing);
        self.due |= self.actor.state != was;
    }

    /// How far it can be in use next, in its group's place: `ready` if every
    /// port of its group waited long enough, `chosen` if the group is the
    /// one used.
    fn next(&self, now: u64, ready: bool, chosen: bool) -> Mux {
        let in_sync = self.partner.is(IN_SYNC) && chosen;
        match (self.mux, self.group) {
            (_, None) => Mux::Detached,
            (Mux::Detached, Some(_)) => Mux::Waiting(now + WAIT),
            (Mux::Waiting(_), _) if ready => Mux::Attached,
            (Mux::Attached, _) if in_sync => Mux::Collecting,
            (Mux::Collecting, _) if in_sync && self.partner.is(COLLECTING) => Mux::Distributing,
            (Mux::Collecting | Mux::Distributing, _) if !in_sync => Mux::Attached,
            (Mux::Distributing, _) if !self.partner.is(COLLECTING) => Mux::Collecting,
            (mux, _) => mux,
        }
    }
}

/// How a port stands, for the files that show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The port itself.
    pub actor: Side,
    /// Its other end.
    pub partner: Side,
    /// The group it is in, from 1.
    pub group: Option<u8>,
}

/// LACP on the ports of a bond.
#[derive(Debug)]
pub struct Lacp {
    system: [u8; 6],
    fast: bool,
    ports: [Option<Port>; PORTS],
    /// The group that is used.
    chosen: Option<u8>,
}

impl Lacp {
    /// The system's priority and each port's, Linux's.
    const SYSTEM_PRIORITY: u16 = 65_535;
    const PORT_PRIORITY: u16 = 255;

    /// LACP without ports, for the system whose MAC address is `system`,
    /// whose partners are to send every second if `fast`, or every 30.
    pub const fn new(system: [u8; 6], fast: bool) -> Lacp {
        Lacp { system, fast, ports: [None; PORTS], chosen: None }
    }

    /// Goes on as the system `system`, or with another rate: every port
    /// starts anew where that changes what its partner knows.
    pub fn set(&mut self, system: [u8; 6], fast: bool) {
        for port in self.ports.iter_mut().flatten() {
            if port.actor.system != system {
                port.actor.system = system;
                port.group = None;
                port.due = true;
            }
            port.due |= port.actor.is(SHORT) != fast;
            port.actor.set(SHORT, fast);
        }
        (self.system, self.fast) = (system, fast);
    }

    /// Adds port `index`, whose number in the frames is `number` and whose
    /// MAC address is `mac`, with its link down.
    pub fn add(&mut self, index: usize, number: u16, mac: [u8; 6]) {
        let fast = if self.fast { SHORT } else { 0 };
        let actor = Side {
            system_priority: Lacp::SYSTEM_PRIORITY,
            system: self.system,
            key: 0,
            port_priority: Lacp::PORT_PRIORITY,
            port: number,
            state: ACTIVE | GROUPS | DEFAULTED | fast,
        };
        self.ports[index] = Some(Port {
            actor,
            partner: Side::default(),
            mac,
            mbps: 0,
            full_duplex: false,
            receive: Receive::Down,
            mux: Mux::Detached,
            group: None,
            due: false,
            due_at: 0,
            sent: (0, 0),
        });
    }

    /// Takes port `index` away.
    pub fn remove(&mut self, index: usize) {
        self.ports[index] = None;
    }

    /// Port `index`'s link is up at `mbps`, 0 if the card does not say, or
    /// down.
    pub fn link(&mut self, index: usize, up: bool, mbps: u32, full_duplex: bool, now: u64) {
        let Some(port) = &mut self.ports[index] else { return };
        let was_up = port.receive != Receive::Down;
        // Links of one speed can be used together.
        let key = if mbps == 0 { 1 } else { ((mbps / 100) << 1 | u32::from(full_duplex)).max(2) };
        let key = u16::try_from(key).unwrap_or(u16::MAX);
        if key != port.actor.key {
            (port.actor.key, port.group) = (key, None);
            port.due = true;
        }
        (port.mbps, port.full_duplex) = (mbps, full_duplex || mbps == 0);
        if up && !was_up {
            port.expire(now);
        } else if !up && was_up {
            port.receive = Receive::Down;
            port.partner.set(IN_SYNC, false);
            port.group = None;
            port.go(Mux::Detached, false);
        }
    }

    /// Port `index` received `frame`: the answer to send on it, if the frame
    /// asks for one.
    pub fn hear(&mut self, index: usize, frame: &[u8], now: u64) -> Option<[u8; FRAME]> {
        let port = self.ports[index].as_mut().filter(|port| port.receive != Receive::Down)?;
        if let Some(said) = Said::read(frame) {
            port.hear(&said, now);
        }
        answer_marker(frame, port.mac)
    }

    /// Whether port `index` takes frames, and whether it sends them.
    pub fn uses(&self, index: usize) -> (bool, bool) {
        let is_used = |port: &Port| port.group.is_some() && port.group == self.chosen;
        let mux = self.ports[index].filter(is_used).map(|port| port.mux);
        (mux >= Some(Mux::Collecting), mux == Some(Mux::Distributing))
    }

    /// The partner that the ports in use have: its system and key.
    pub fn partner(&self) -> Option<Side> {
        let chosen = self.chosen?;
        let mut ports = self.ports.iter().flatten();
        let port = ports.find(|port| port.group == Some(chosen) && port.has_partner())?;
        Some(port.partner)
    }

    /// How port `index` stands.
    pub fn shown(&self, index: usize) -> Option<Shown> {
        let port = self.ports[index].as_ref()?;
        let group = port.group.map(|group| group + 1);
        Some(Shown { actor: port.actor, partner: port.partner, group })
    }

    /// Does what is due at `now`, giving `send` each frame and the index of
    /// the port it goes out of: false if the port has no room for it, which
    /// is then due again. To be called every 10 ms or so.
    pub fn poll(&mut self, now: u64, send: &mut dyn FnMut(usize, &[u8; FRAME]) -> bool) {
        for port in self.ports.iter_mut().flatten() {
            match port.receive {
                Receive::Current(until) if now >= until => port.expire(now),
                Receive::Expired(until) if now >= until => port.assume_partner(),
                _ => {}
            }
        }
        self.group();
        self.choose();
        for index in 0..PORTS {
            // More than one step may be possible at once.
            for _ in 0..4 {
                let Some(port) = self.ports[index] else { break };
                let chosen = port.group.is_some() && port.group == self.chosen;
                let mux = port.next(now, self.ready(port.group, now), chosen);
                let settled =
                    mux == port.mux && port.actor.is(IN_SYNC) == (mux >= Mux::Attached && chosen);
                if settled {
                    break;
                }
                if let Some(port) = &mut self.ports[index] {
                    port.go(mux, chosen);
                }
            }
        }
        for (index, port) in self.ports.iter_mut().enumerate() {
            let Some(port) = port.as_mut().filter(|port| port.receive != Receive::Down) else {
                continue;
            };
            let interval = if port.partner.is(SHORT) { FAST } else { SLOW };
            port.due_at = port.due_at.min(now + interval);
            if !port.due && now < port.due_at {
                continue;
            }
            if now.saturating_sub(port.sent.0) >= SECOND {
                port.sent = (now, 0);
            }
            if port.sent.1 == MOST {
                continue;
            }
            let said = Said { actor: port.actor, partner: port.partner };
            if send(index, &said.write(port.mac)) {
                port.sent.1 += 1;
                port.due = false;
                port.due_at = now + interval;
            }
        }
    }

    /// Gives each port that has none its group: that of the ports it can be
    /// used with, or one of its own.
    fn group(&mut self) {
        for index in 0..PORTS {
            let Some(port) = &self.ports[index] else { continue };
            let known = matches!(port.receive, Receive::Current(_) | Receive::Defaulted);
            if port.group.is_some() || !known {
                continue;
            }
            // It leaves its old group before it is in another.
            if port.mux != Mux::Detached {
                continue;
            }
            let common = port.common();
            let others = || self.ports.iter().flatten();
            let joins = common.and_then(|common| {
                others().find(|other| other.group.is_some() && other.common() == Some(common))
            });
            let taken = |group: u8| others().any(|other| other.group == Some(group));
            let group = match joins {
                Some(other) => other.group,
                None => (0..PORTS as u8).find(|&group| !taken(group)),
            };
            if let Some(port) = &mut self.ports[index] {
                port.group = group;
            }
        }
    }

    /// Picks the group to use: the one there is, as long as it has a port
    /// and is not one without a partner where another has one; else the one
    /// with the most bandwidth.
    fn choose(&mut self) {
        // A group counts once a port of it waited for the others.
        let rank = |group: u8| {
            let ports =
                || self.ports.iter().flatten().filter(move |port| port.group == Some(group));
            let ready = ports().any(|port| port.mux >= Mux::Attached);
            let mbps: u64 = ports().map(|port| u64::from(port.mbps.max(1))).sum();
            ready.then(|| (ports().any(Port::has_partner), mbps))
        };
        let best = (0..PORTS as u8)
            .rev()
            .filter_map(|group| Some((rank(group)?, group)))
            .max_by_key(|&(rank, _)| rank);
        let now = self.chosen.and_then(rank);
        self.chosen = match (now, best) {
            (Some((partner, _)), Some(((other, _), _))) if partner || !other => self.chosen,
            (_, best) => best.map(|(_, group)| group),
        };
    }

    /// Whether every port of `group` waited long enough for the others.
    fn ready(&self, group: Option<u8>, now: u64) -> bool {
        let mut ports = self.ports.iter().flatten().filter(|port| port.group == group);
        ports.all(|port| {
            !matches!(port.mux, Mux::Waiting(until) if now < until) && port.mux != Mux::Detached
        })
    }
}
