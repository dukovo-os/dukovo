// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a stack keeps quiet while a network space's connections are
//! checkpointed or made again (radix-network-space(2)'s `set_quiet`, ADR
//! 0958): every packet, on a stack that is the space's own, or those from
//! and to its addresses, on a segment's stack that other spaces share. A
//! packet kept quiet is dropped as it comes and as it goes, as CRIU drops
//! a container's packets both ways while it locks the network, so that
//! neither end of a connection hears anything from the other meanwhile,
//! not even a reset from a socket that is gone or not yet made again.
//!
//! On a loopback link, whose packets all come back to the stack, a packet
//! is looked at only as it is read back: one sent from a quiet address,
//! or to one, is dropped there, never reaching a socket.

use smoltcp::wire::{IpAddress, Ipv4Address, Ipv6Address};

use crate::Medium;

/// The most addresses a stack keeps quiet at once: those of four spaces on
/// one segment, each with an IPv4 and an IPv6 address.
pub const HUSHED_MAX: usize = 8;

/// The bytes of an Ethernet header, and of a VLAN tag in one.
const ETHERNET_HEADER: usize = 14;
const VLAN_TAG: usize = 4;

/// What a stack keeps quiet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hush {
    /// Every packet: the stack is a quiet space's own.
    all: bool,
    /// The packets from or to these addresses.
    addresses: [Option<IpAddress>; HUSHED_MAX],
}

impl Hush {
    /// Whether it keeps anything quiet.
    pub fn is_on(&self) -> bool {
        self.all || self.addresses.iter().any(Option::is_some)
    }

    /// Keeps every packet quiet, or no longer.
    pub fn set_all(&mut self, all: bool) {
        self.all = all;
    }

    /// Keeps the packets from and to `address` quiet: false, and nothing
    /// changes, if [`HUSHED_MAX`] addresses are quiet already.
    pub fn add(&mut self, address: IpAddress) -> bool {
        if self.addresses.contains(&Some(address)) {
            return true;
        }
        match self.addresses.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(address);
                true
            }
            None => false,
        }
    }

    /// Lets the packets from and to `address` go again.
    pub fn remove(&mut self, address: IpAddress) {
        for slot in &mut self.addresses {
            if *slot == Some(address) {
                *slot = None;
            }
        }
    }

    /// Whether `frame`, of a link of `medium`, is to be dropped.
    pub fn hushes(&self, frame: &[u8], medium: Medium) -> bool {
        if self.all {
            return true;
        }
        if !self.is_on() {
            return false;
        }
        let packet = match medium {
            Medium::Ip => frame,
            Medium::Ethernet => match ip_of_ethernet(frame) {
                Some(packet) => packet,
                None => return false,
            },
        };
        let Some((from, to)) = ends(packet) else { return false };
        self.addresses.iter().flatten().any(|&address| address == from || address == to)
    }
}

/// The IP packet an Ethernet frame carries, past a VLAN tag if it has one.
fn ip_of_ethernet(frame: &[u8]) -> Option<&[u8]> {
    let kind = |at: usize| Some(u16::from_be_bytes([*frame.get(at)?, *frame.get(at + 1)?]));
    let mut header = ETHERNET_HEADER;
    let mut ether_type = kind(12)?;
    if ether_type == 0x8100 {
        ether_type = kind(16)?;
        header += VLAN_TAG;
    }
    matches!(ether_type, 0x0800 | 0x86dd).then(|| frame.get(header..)).flatten()
}

/// The source and destination addresses of an IP packet, if it is one.
fn ends(packet: &[u8]) -> Option<(IpAddress, IpAddress)> {
    match packet.first()? >> 4 {
        4 => {
            let from: [u8; 4] = packet.get(12..16)?.try_into().ok()?;
            let to: [u8; 4] = packet.get(16..20)?.try_into().ok()?;
            Some((Ipv4Address::from(from).into(), Ipv4Address::from(to).into()))
        }
        6 => {
            let from: [u8; 16] = packet.get(8..24)?.try_into().ok()?;
            let to: [u8; 16] = packet.get(24..40)?.try_into().ok()?;
            Some((Ipv6Address::from(from).into(), Ipv6Address::from(to).into()))
        }
        _ => None,
    }
}
