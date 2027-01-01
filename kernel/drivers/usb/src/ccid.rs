// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Smart card readers (ADR 0988): the interfaces of the *Specification for
//! Integrated Circuit(s) Cards Interface Devices, Revision 1.1* (CCID),
//! which readers have, and security keys that hold a card as well.
//!
//! Such an interface has a bulk endpoint each way, which carry a message and
//! its answer, and mostly an interrupt endpoint, which tells of a card put in
//! or taken out. Its class descriptor says what the reader does by itself
//! and what it leaves to the host. [`find`] looks for one in a
//! configuration; what its messages hold is for the program that speaks to
//! the card.

use crate::{Configuration, EndpointDescriptor, Interface, TransferType, class};

/// The bytes of the class descriptor (CCID 1.1, 5.1).
pub const DESCRIPTOR_SIZE: usize = 54;
/// Its type, which HID's has too.
const DESCRIPTOR: u8 = 0x21;
/// The protocol of a reader that is spoken to over its bulk endpoints. The
/// others are those of cards with USB of their own (ICCD), without any.
const PROTOCOL: u8 = 0x00;

/// A smart card reader's interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ccid {
    /// bInterfaceNumber.
    pub interface: u8,
    /// The bulk endpoint that brings its answers.
    pub bulk_in: EndpointDescriptor,
    /// The bulk endpoint that takes the messages.
    pub bulk_out: EndpointDescriptor,
    /// The interrupt endpoint that tells of cards that come and go: a reader
    /// whose card never leaves it needs none.
    pub events: Option<EndpointDescriptor>,
    /// Its class descriptor, as it came.
    pub descriptor: [u8; DESCRIPTOR_SIZE],
}

impl Ccid {
    /// What the setting `interface` is, if it is a reader's.
    fn of(interface: &Interface<'_>) -> Option<Ccid> {
        let d = interface.descriptor;
        if d.alternate != 0 || (d.class, d.protocol) != (class::SMART_CARD, PROTOCOL) {
            return None;
        }
        let endpoint = |kind, into: bool| {
            interface
                .endpoints()
                .find(|e| e.transfer_type() == kind && e.is_in() == into && e.max_packet() > 0)
        };
        // Some readers have it after their endpoints.
        let descriptor = interface
            .descriptors()
            .find_map(|(kind, bytes)| bytes.first_chunk().filter(|_| kind == DESCRIPTOR))?;
        Some(Ccid {
            interface: d.number,
            bulk_in: endpoint(TransferType::Bulk, true)?,
            bulk_out: endpoint(TransferType::Bulk, false)?,
            events: endpoint(TransferType::Interrupt, true),
            descriptor: *descriptor,
        })
    }
}

/// The first smart card reader of `config`.
pub fn find(config: &Configuration<'_>) -> Option<Ccid> {
    config.interfaces().find_map(|interface| Ccid::of(&interface))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const BULK_OUT: [u8; 7] = [7, 5, 0x02, 2, 64, 0, 0];
    const BULK_IN: [u8; 7] = [7, 5, 0x82, 2, 64, 0, 0];
    const EVENTS: [u8; 7] = [7, 5, 0x83, 3, 8, 0, 32];

    /// A class descriptor whose last bytes tell it from a zeroed one.
    fn class_descriptor() -> Vec<u8> {
        let mut bytes = std::vec![0; DESCRIPTOR_SIZE];
        bytes[..4].copy_from_slice(&[54, 0x21, 0x10, 0x01]);
        bytes[52..].copy_from_slice(&[0, 1]);
        bytes
    }

    /// What `find` sees in a configuration of one interface of `class`, with
    /// the descriptors `rest` after its own.
    fn found((class, subclass, protocol): (u8, u8, u8), rest: &[&[u8]]) -> Option<Ccid> {
        let mut bytes = std::vec![9, 2, 0, 0, 1, 1, 0, 0x80, 50];
        let endpoints = rest.iter().filter(|bytes| bytes[1] == 5).count() as u8;
        bytes.extend([9, 4, 2, 0, endpoints, class, subclass, protocol, 0]);
        bytes.extend(rest.iter().copied().flatten());
        let length = bytes.len() as u16;
        bytes[2..4].copy_from_slice(&length.to_le_bytes());
        find(&Configuration::parse(&bytes).unwrap())
    }

    #[test]
    fn a_reader_is_known_by_its_class_and_keeps_what_it_says_of_itself() {
        let class = class_descriptor();
        let reader = found((0x0b, 0, 0), &[&class, &BULK_OUT, &BULK_IN, &EVENTS]).unwrap();
        assert_eq!(reader.interface, 2);
        assert_eq!((reader.bulk_in.address, reader.bulk_out.address), (0x82, 0x02));
        assert_eq!(reader.events.map(|e| e.address), Some(0x83));
        assert_eq!(reader.descriptor[..], class);
        // With its descriptor last, and a card that stays in it.
        let other = found((0x0b, 0, 0), &[&BULK_OUT, &BULK_IN, &class]).unwrap();
        assert_eq!((other.events, other.descriptor), (None, reader.descriptor));
    }

    #[test]
    fn what_is_no_whole_reader_is_none() {
        let class = class_descriptor();
        assert_eq!(found((0x0b, 0, 0), &[&class, &BULK_IN, &EVENTS]), None);
        assert_eq!(found((0x0b, 0, 0), &[&BULK_OUT, &BULK_IN, &EVENTS]), None);
        // A card with USB of its own, and a HID interface.
        assert_eq!(found((0x0b, 0, 1), &[&class, &BULK_OUT, &BULK_IN]), None);
        assert_eq!(found((3, 0, 0), &[&class, &BULK_OUT, &BULK_IN]), None);
        // One that ends early: bLength says what is there.
        let mut short = class[..40].to_vec();
        short[0] = 40;
        assert_eq!(found((0x0b, 0, 0), &[&short, &BULK_OUT, &BULK_IN]), None);
    }
}
