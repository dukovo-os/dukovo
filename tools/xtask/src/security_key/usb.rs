// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What usbredir says of a device before the machine reads its
//! descriptors: its endpoints, interfaces and numbers, taken from the
//! key's own descriptors, so that a key of one interface or of two is said
//! as it is.

use virtual_key::VirtualKey;

use crate::usbredir::Endpoint;

/// The virtual key's endpoints: the security key's reports, and the card
/// reader's messages and its word that a card is in.
pub const REPORTS_IN: u8 = 0x81;
pub const REPORTS_OUT: u8 = 0x01;
pub const CARD_OUT: u8 = 0x02;
pub const CARD_IN: u8 = 0x82;
pub const CARD_EVENTS: u8 = 0x83;

/// USB's interrupt transfers, as an endpoint descriptor and usbredir number
/// them.
const INTERRUPT: u8 = 3;

/// A device as usbredir says it.
pub struct Device {
    /// The control endpoint's two directions, then those of the
    /// configuration.
    pub endpoints: Vec<Endpoint>,
    /// Each interface's number, class, subclass and protocol.
    pub interfaces: Vec<[u8; 4]>,
    /// The vendor, product and release numbers.
    pub ids: [u16; 3],
}

impl Device {
    pub fn of(key: &VirtualKey) -> Device {
        let control =
            |address| Endpoint { address, kind: 0, interval: 0, interface: 0, max_packet: 64 };
        let mut endpoints = vec![control(0x00), control(0x80)];
        let mut interfaces: Vec<[u8; 4]> = Vec::new();
        let configuration = key.configuration_descriptor();
        let mut rest = &configuration[..];
        // Each descriptor starts with its length and type.
        while let Some(length) = rest.first().map(|&length| usize::from(length))
            && length >= 2
            && length <= rest.len()
        {
            let (descriptor, after) = rest.split_at(length);
            match *descriptor {
                [_, 4, number, _, _, class, subclass, protocol, ..] => {
                    interfaces.push([number, class, subclass, protocol]);
                }
                [_, 5, address, attributes, low, high, interval] => endpoints.push(Endpoint {
                    address,
                    kind: attributes & 3,
                    interval,
                    interface: interfaces.last().map_or(0, |interface| interface[0]),
                    max_packet: u16::from_le_bytes([low, high]),
                }),
                _ => {}
            }
            rest = after;
        }
        let device = key.device_descriptor();
        let word = |at: usize| {
            device.get(at..at + 2).map_or(0, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
        };
        Device { endpoints, interfaces, ids: [word(8), word(10), word(12)] }
    }

    /// Whether it has the endpoint `address`.
    pub fn has(&self, address: u8) -> bool {
        self.endpoints.iter().any(|endpoint| endpoint.address == address)
    }

    /// Whether `address` is an interrupt endpoint in.
    pub fn reads_interrupts(&self, address: u8) -> bool {
        address & 0x80 != 0
            && self.endpoints.iter().any(|at| at.address == address && at.kind == INTERRUPT)
    }
}
