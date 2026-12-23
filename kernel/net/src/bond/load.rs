// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sharing a bond's load among its ports with nothing asked of the switch
//! (ADR 0677), as Linux's `balance-tlb` and `balance-alb`.
//!
//! What the bond sends is shared by connection: each goes on the port that
//! has the most bandwidth to spare when it starts, and is looked at again
//! every [`INTERVAL`] by what it sent in the last one.
//!
//! What it receives comes to where the other machines believe it is. Over
//! IPv4 that is what an ARP answer told each of them, so each is told one of
//! the ports' addresses, and again whenever something else may have changed
//! what it believes: another port has to take it over, or the bond itself
//! asked every machine for an address, by its own.

use super::PORTS;
use crate::layer2::is_group;
use crate::layer2::{ADDRESSES, ARP, VLAN_TAG};

/// How many numbers connections are told apart by, and the most machines
/// that are told a port each: the others all send to the active one.
pub const SLOTS: usize = 256;
/// How long what a connection sends is counted before it may move.
const INTERVAL: u64 = 10_000_000_000;
/// A connection moves for this part of its port's bandwidth, so that a
/// little more here or there moves none.
const WORTH: i64 = 16;

/// How long a machine whose ARP is not heard keeps its place from another,
/// so that made-up machines fill the places no longer than this. With all
/// of them taken, one that is only spoken with, which is not asked for its
/// address meanwhile, can lose its own: if the port it was told then fails,
/// nothing tells it so until it asks again, within some minutes.
const FORGET: u64 = 180_000_000_000;
/// How long after the bond's own question the machines are told again: when
/// it has come to all of them.
const AFTER_ASKED: u64 = 2_000_000_000;
/// How often each is told, a second apart, as nothing says that it heard.
const TIMES: u8 = 2;
const AGAIN: u64 = 1_000_000_000;
/// The most that are told at once.
const AT_ONCE: usize = 16;

/// The connections of one number, and a machine that was told a port's
/// address: what a [`Load`] keeps [`SLOTS`] of.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slot {
    flow: Flow,
    client: Option<Client>,
}

/// The connections of one number.
#[derive(Clone, Copy, Debug, Default)]
struct Flow {
    /// The port they go on, once there was one.
    port: Option<u8>,
    /// Whether they sent something in this interval.
    seen: bool,
    /// The bytes they sent in this interval, and in the one before.
    bytes: u64,
    before: u64,
}

/// A machine that was told a port's address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Client {
    ip: [u8; 4],
    mac: [u8; 6],
    /// The address of this machine's that it talks to.
    own_ip: [u8; 4],
    /// The VLAN tag it is spoken with.
    tag: Option<[u8; VLAN_TAG]>,
    /// The port it is to send to.
    port: u8,
    /// How often it is still to be told, and when next.
    tell: u8,
    tell_at: u64,
    heard: u64,
}

/// An ARP packet for IPv4 over Ethernet, in its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arp {
    /// The MAC address that the frame goes to.
    pub to: [u8; 6],
    /// The frame's VLAN tag.
    pub tag: Option<[u8; VLAN_TAG]>,
    /// Whether it answers, or asks.
    pub answers: bool,
    /// The addresses of the machine that sent it.
    pub sender_mac: [u8; 6],
    pub sender_ip: [u8; 4],
    /// Those of the machine it asks for, or answers.
    pub target_mac: [u8; 6],
    pub target_ip: [u8; 4],
}

impl Arp {
    /// The bytes of the longest frame of one.
    pub const FRAME: usize = ADDRESSES + VLAN_TAG + 2 + 28;

    /// The ARP packet in `frame`, if it has one.
    pub fn read(frame: &[u8]) -> Option<Arp> {
        fn at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
            bytes.get(at..at + N)?.try_into().ok()
        }
        let tag: Option<[u8; VLAN_TAG]> = at(frame, ADDRESSES).filter(|tag| tag[..2] == [0x81, 0]);
        let body = frame.get(ADDRESSES + tag.map_or(0, |_| VLAN_TAG)..)?;
        // Ethernet's 6-byte addresses and IPv4's 4-byte ones.
        if body.get(..8)? != [ARP[0], ARP[1], 0, 1, 0x08, 0x00, 6, 4] {
            return None;
        }
        let answers = match at(body, 8)? {
            [0, 1] => false,
            [0, 2] => true,
            _ => return None,
        };
        Some(Arp {
            to: at(frame, 0)?,
            tag,
            answers,
            sender_mac: at(body, 10)?,
            sender_ip: at(body, 16)?,
            target_mac: at(body, 20)?,
            target_ip: at(body, 26)?,
        })
    }

    /// Its frame, and how many bytes that has, from its sender's MAC
    /// address.
    pub fn write(&self) -> ([u8; Arp::FRAME], usize) {
        let mut frame = [0; Arp::FRAME];
        let mut len = 0;
        let mut add = |bytes: &[u8]| {
            frame[len..len + bytes.len()].copy_from_slice(bytes);
            len += bytes.len();
        };
        add(&self.to);
        add(&self.sender_mac);
        if let Some(tag) = &self.tag {
            add(tag);
        }
        add(&ARP);
        add(&[0, 1, 0x08, 0x00, 6, 4, 0, 1 + u8::from(self.answers)]);
        add(&self.sender_mac);
        add(&self.sender_ip);
        add(&self.target_mac);
        add(&self.target_ip);
        (frame, len)
    }
}

/// Which port each connection goes on, and which each machine sends to.
#[derive(Debug)]
pub struct Load<S> {
    slots: S,
    /// What the connections seen in this interval sent in the last, by port.
    carried: [u64; PORTS],
    /// When this interval began.
    since: u64,
    /// Whether the machines are shared out by how the ports are now.
    is_shared: bool,
}

impl<S: AsRef<[Slot]> + AsMut<[Slot]>> Load<S> {
    /// Nothing sent, and no machine told, kept in `slots`, all empty.
    pub const fn new(slots: S) -> Load<S> {
        Load { slots, carried: [0; PORTS], since: 0, is_shared: true }
    }

    /// Forgets what was sent and who was told.
    pub fn clear(&mut self) {
        self.slots.as_mut().fill(Slot::default());
        (self.carried, self.since, self.is_shared) = ([0; PORTS], 0, true);
    }

    /// The machines that were told a port.
    fn clients(&mut self) -> impl Iterator<Item = &mut Client> {
        self.slots.as_mut().iter_mut().filter_map(|slot| slot.client.as_mut())
    }

    /// The port that `len` bytes go on at `now`, of the connection with the
    /// number `hash`: `speeds` has each port's megabits a second, 0 for one
    /// that cannot be used. `None` if none can.
    pub fn pick(
        &mut self,
        hash: u32,
        len: usize,
        speeds: &[u32; PORTS],
        now: u64,
    ) -> Option<usize> {
        if now.saturating_sub(self.since) >= INTERVAL {
            self.since = now;
            self.carried = [0; PORTS];
            for Slot { flow, .. } in self.slots.as_mut() {
                *flow = Flow { port: flow.port, seen: false, bytes: 0, before: flow.bytes };
            }
        }
        // What a port can still carry in an interval, in bytes.
        let carried = self.carried;
        let spare = |port: usize| {
            let all = i64::from(speeds[port]) * (1_000_000 / 8) * (INTERVAL / 1_000_000_000) as i64;
            all.saturating_sub_unsigned(carried[port])
        };
        let slots = self.slots.as_mut();
        let at = hash as usize % slots.len().max(1);
        let flow = &mut slots.get_mut(at)?.flow;
        let old = flow.port.map(usize::from).filter(|&port| speeds[port] > 0);
        if let Some(port) = old.filter(|_| flow.seen) {
            flow.bytes += len as u64;
            return Some(port);
        }
        // The first of those with as much to spare.
        let ports = (0..PORTS).rev().filter(|&port| speeds[port] > 0);
        let best = ports.max_by_key(|&port| spare(port))?;
        let port = match old {
            Some(old) if spare(best) - spare(old) <= spare(old).max(0) / WORTH => old,
            _ => best,
        };
        // One byte at least, so that new connections go round the ports.
        self.carried[port] += flow.before.max(1);
        *flow = Flow { port: Some(port as u8), seen: true, bytes: len as u64, before: flow.before };
        Some(port)
    }

    /// The bond is about to send `arp`, which its own stack made: the port
    /// that it goes on instead of the active one, if it answers a machine
    /// that is to send to that.
    pub fn arp_out(&mut self, arp: &Arp, speeds: &[u32; PORTS], now: u64) -> Option<usize> {
        if !arp.answers {
            // Each machine that hears the question learns the bond's address
            // from it, whatever it was told.
            for client in self.clients() {
                if client.own_ip == arp.sender_ip {
                    (client.tell, client.tell_at) = (TIMES, now + AFTER_ASKED);
                }
            }
            return None;
        }
        if is_group(arp.to) {
            return None;
        }
        let client = self.client(arp.target_ip, arp.target_mac, arp.sender_ip, arp.tag, now)?;
        self.share(speeds);
        let client = self.slots.as_mut()[client].client.as_mut()?;
        // This tells it.
        client.tell = 0;
        (speeds[usize::from(client.port)] > 0).then_some(usize::from(client.port))
    }

    /// A machine sent the bond `arp`: if it answers, it learned the bond's
    /// address from the question, and is to be told its port's.
    pub fn arp_in(&mut self, arp: &Arp, now: u64) {
        if arp.answers
            && let Some(at) =
                self.client(arp.sender_ip, arp.sender_mac, arp.target_ip, arp.tag, now)
            && let Some(client) = &mut self.slots.as_mut()[at].client
        {
            (client.tell, client.tell_at) = (TIMES, now);
        }
    }

    /// The place of the machine at `ip` and `mac` that talks to `own_ip`,
    /// which has one from now on: `None` if there is no room.
    fn client(
        &mut self,
        ip: [u8; 4],
        mac: [u8; 6],
        own_ip: [u8; 4],
        tag: Option<[u8; VLAN_TAG]>,
        now: u64,
    ) -> Option<usize> {
        if is_group(mac) || ip == [0; 4] || own_ip == [0; 4] {
            return None;
        }
        let same = |client: &Client| {
            // A tag's upper four bits are the frame's priority.
            let vlan = |tag: Option<[u8; VLAN_TAG]>| tag.map(|tag| [tag[2] & 0xf, tag[3]]);
            client.ip == ip && client.own_ip == own_ip && vlan(client.tag) == vlan(tag)
        };
        let slots = self.slots.as_mut();
        let found = slots.iter().position(|slot| slot.client.as_ref().is_some_and(same));
        if let Some(client) = found.and_then(|at| slots[at].client.as_mut()) {
            (client.mac, client.heard) = (mac, now);
            return found;
        }
        // One that is empty, or the one not heard for longest.
        let heard = |at: &usize| slots[*at].client.map(|client| client.heard);
        let at = (0..slots.len()).min_by_key(heard)?;
        if heard(&at).is_some_and(|heard| now.saturating_sub(heard) < FORGET) {
            return None;
        }
        // Shared out with the others next.
        let port = PORTS as u8;
        let client = Client { ip, mac, own_ip, tag, port, tell: 0, tell_at: now, heard: now };
        slots[at].client = Some(client);
        self.is_shared = false;
        Some(at)
    }

    /// Port `index` came, went, or is used again: the machines that send to
    /// it are told so, and all are shared out anew.
    pub fn port_changed(&mut self, index: usize) {
        self.is_shared = false;
        for client in self.clients() {
            if usize::from(client.port) == index {
                (client.tell, client.tell_at) = (TIMES, 0);
            }
        }
    }

    /// The ports have other addresses: every machine is told its port's.
    pub fn tell_all(&mut self) {
        for client in self.clients() {
            (client.tell, client.tell_at) = (TIMES, 0);
        }
    }

    /// Has each port sent to by as many machines as its speed is for, moving
    /// no more than it takes.
    fn share(&mut self, speeds: &[u32; PORTS]) {
        if core::mem::replace(&mut self.is_shared, true) {
            return;
        }
        let mut counts = [0u64; PORTS + 1];
        for client in self.clients() {
            counts[usize::from(client.port)] += 1;
        }
        let speed = |port: usize| u64::from(speeds.get(port).copied().unwrap_or(0));
        for client in self.clients() {
            let port = usize::from(client.port);
            // Whether `count` machines at one are fewer for it than `other`
            // at another.
            let fewer = |count: u64, at: usize, other: u64, than: usize| {
                count * speed(than) < other * speed(at)
            };
            let mut best: Option<usize> = None;
            for new in (0..PORTS).filter(|&new| new != port && speed(new) > 0) {
                if best.is_none_or(|best| fewer(counts[new] + 1, new, counts[best] + 1, best)) {
                    best = Some(new);
                }
            }
            if let Some(new) = best.filter(|&new| fewer(counts[new] + 1, new, counts[port], port)) {
                counts[port] -= 1;
                counts[new] += 1;
                client.port = new as u8;
                (client.tell, client.tell_at) = (TIMES, 0);
            }
        }
    }

    /// Tells the machines that are to be told at `now`, by the frames it
    /// gives `send` with the port each goes on: false if there is no room
    /// for it, which is then tried again. `macs` has the ports' addresses.
    pub fn poll(
        &mut self,
        speeds: &[u32; PORTS],
        macs: &[[u8; 6]; PORTS],
        now: u64,
        send: &mut dyn FnMut(usize, &[u8]) -> bool,
    ) {
        self.share(speeds);
        let due = |client: &&mut Client| {
            let can = speeds.get(usize::from(client.port)).is_some_and(|speed| *speed > 0);
            client.tell > 0 && now >= client.tell_at && can
        };
        for client in self.clients().filter(due).take(AT_ONCE) {
            let port = usize::from(client.port);
            let arp = Arp {
                to: client.mac,
                tag: client.tag,
                answers: true,
                sender_mac: macs[port],
                sender_ip: client.own_ip,
                target_mac: client.mac,
                target_ip: client.ip,
            };
            let (frame, len) = arp.write();
            if send(port, &frame[..len]) {
                client.tell -= 1;
                client.tell_at = now + AGAIN;
            }
        }
    }
}
