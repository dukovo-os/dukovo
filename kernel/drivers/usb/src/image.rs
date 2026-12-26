// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Phones and cameras (Phase 26, ADR 1232): the interfaces of the
//! *Universal Serial Bus Still Image Capture Device Definition, Revision
//! 1.0*, which cameras, iPhones and Android phones carry PTP and MTP on.
//!
//! Such an interface has a bulk endpoint each way, which carry the
//! protocol's messages, and an interrupt endpoint, which brings its
//! events. [`find`] looks for one in a configuration. Android up to
//! version 7 gives its MTP interface a vendor's class instead, and only
//! its name, [`NAME`], tells it from others: [`Image::named`] is the string
//! to read then.
//!
//! What the messages hold is for the program that speaks the protocol. The
//! kernel makes the class's requests for it ([`Setup::image_request`]),
//! with the interface's number filled in, so that it reaches no other part
//! of the device. [`carry`] is what passes between the program and the
//! controller's thread.

pub mod carry;

use crate::{
    CLASS, Configuration, DEVICE_TO_HOST, EndpointDescriptor, Interface, Setup, TO_INTERFACE,
    TransferType, class,
};

/// The class's one subclass, still image capture.
pub const SUBCLASS: u8 = 0x01;
/// The class's one protocol, PIMA 15740 over bulk-only transport.
pub const PROTOCOL: u8 = 0x01;
/// What an MTP interface of a vendor's class calls itself.
pub const NAME: &str = "MTP";
/// The most interfaces of a vendor's class whose names are read.
pub const NAMED_MAX: usize = 4;

/// A phone's or camera's interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    /// bInterfaceNumber.
    pub interface: u8,
    /// The string that must read [`NAME`] for it to be one, if its class
    /// does not say so.
    pub named: Option<u8>,
    /// The bulk endpoint that brings the device's messages.
    pub bulk_in: EndpointDescriptor,
    /// The bulk endpoint that takes the host's.
    pub bulk_out: EndpointDescriptor,
    /// The interrupt endpoint that brings its events. The specification
    /// asks for one; an interface of the class works without.
    pub events: Option<EndpointDescriptor>,
}

impl Image {
    /// What the setting `interface` is, if it can be a phone's or camera's.
    fn of(interface: &Interface<'_>) -> Option<Image> {
        let d = interface.descriptor;
        let by_class = (d.class, d.subclass, d.protocol) == (class::IMAGE, SUBCLASS, PROTOCOL);
        if d.alternate != 0 || !by_class && d.class != class::VENDOR {
            return None;
        }
        let endpoint = |kind, into: bool| {
            interface
                .endpoints()
                .find(|e| e.transfer_type() == kind && e.is_in() == into && e.max_packet() > 0)
        };
        let events = endpoint(TransferType::Interrupt, true);
        // A vendor's interface with a name and the three endpoints.
        if !by_class && (events.is_none() || d.string == 0) {
            return None;
        }
        Some(Image {
            interface: d.number,
            named: (!by_class).then_some(d.string),
            bulk_in: endpoint(TransferType::Bulk, true)?,
            bulk_out: endpoint(TransferType::Bulk, false)?,
            events,
        })
    }
}

/// The phone's or camera's interface of `config`: the first of the class
/// alone, or else those of a vendor's that may be one by their names, the
/// first [`NAMED_MAX`] of them.
pub fn find(config: &Configuration<'_>) -> [Option<Image>; NAMED_MAX] {
    let all = || config.interfaces().filter_map(|interface| Image::of(&interface));
    let mut found = [None; NAMED_MAX];
    if let Some(image) = all().find(|image| image.named.is_none()) {
        found[0] = Some(image);
    } else {
        found.iter_mut().zip(all()).for_each(|(place, image)| *place = Some(image));
    }
    found
}

impl Setup {
    /// The class's request `request` to the interface `interface`: one that
    /// brings up to `length` bytes if `into_host`, or takes `length`.
    pub fn image_request(interface: u8, request: u8, into_host: bool, length: u16) -> Setup {
        let direction = if into_host { DEVICE_TO_HOST } else { 0 };
        Setup {
            request_type: direction | CLASS | TO_INTERFACE,
            request,
            value: 0,
            index: u16::from(interface),
            length,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const BULK_IN: [u8; 7] = [7, 5, 0x81, 2, 0x00, 0x02, 0];
    const BULK_OUT: [u8; 7] = [7, 5, 0x02, 2, 0x00, 0x02, 0];
    const EVENTS: [u8; 7] = [7, 5, 0x83, 3, 28, 0, 6];

    /// An interface descriptor and its endpoints.
    fn interface(
        number: u8,
        (class, subclass, protocol): (u8, u8, u8),
        string: u8,
        endpoints: &[[u8; 7]],
    ) -> Vec<u8> {
        let count = endpoints.len() as u8;
        let mut bytes = std::vec![9, 4, number, 0, count, class, subclass, protocol, string];
        bytes.extend(endpoints.iter().flatten());
        bytes
    }

    /// What `find` sees in a configuration of `interfaces`.
    fn all_found(interfaces: &[Vec<u8>]) -> [Option<Image>; NAMED_MAX] {
        let mut bytes = std::vec![9, 2, 0, 0, interfaces.len() as u8, 1, 0, 0x80, 250];
        bytes.extend(interfaces.iter().flatten());
        let length = bytes.len() as u16;
        bytes[2..4].copy_from_slice(&length.to_le_bytes());
        find(&Configuration::parse(&bytes).unwrap())
    }

    /// The first of [`all_found`].
    fn found(interfaces: &[Vec<u8>]) -> Option<Image> {
        all_found(interfaces)[0]
    }

    #[test]
    fn a_camera_is_known_by_its_class() {
        let image = found(&[interface(0, (6, 1, 1), 0, &[BULK_IN, BULK_OUT, EVENTS])]).unwrap();
        assert_eq!((image.interface, image.named), (0, None));
        assert_eq!((image.bulk_in.address, image.bulk_out.address), (0x81, 0x02));
        assert_eq!(image.events.map(|e| e.max_packet()), Some(28));
        // One that tells of no events is still read.
        let quiet = found(&[interface(0, (6, 1, 1), 0, &[BULK_IN, BULK_OUT])]).unwrap();
        assert_eq!(quiet.events, None);
    }

    #[test]
    fn an_older_phone_is_known_by_the_name_of_its_interface() {
        // MTP beside ADB, whose interface has no interrupt endpoint.
        let mtp = interface(0, (0xff, 0xff, 0), 5, &[BULK_IN, BULK_OUT, EVENTS]);
        let adb = interface(1, (0xff, 0x42, 1), 6, &[BULK_IN, BULK_OUT]);
        let image = found(&[adb.clone(), mtp.clone()]).unwrap();
        assert_eq!((image.interface, image.named), (0, Some(5)));
        // The maker's own interface, before it, has another name.
        let own = interface(3, (0xff, 0xff, 0), 4, &[BULK_IN, BULK_OUT, EVENTS]);
        let named = all_found(&[own, mtp.clone()]).map(|image| image.and_then(|i| i.named));
        assert_eq!(named, [Some(4), Some(5), None, None]);
        // The class goes before a name.
        let camera = interface(2, (6, 1, 1), 0, &[BULK_IN, BULK_OUT, EVENTS]);
        let both = all_found(&[mtp, camera]).map(|image| image.map(|i| i.interface));
        assert_eq!(both, [Some(2), None, None, None]);
        assert_eq!(found(&[adb]), None);
    }

    #[test]
    fn what_lacks_a_pipe_or_a_name_is_none() {
        assert_eq!(found(&[interface(0, (6, 1, 1), 0, &[BULK_IN, EVENTS])]), None);
        let nameless = interface(0, (0xff, 0xff, 0), 0, &[BULK_IN, BULK_OUT, EVENTS]);
        assert_eq!(found(&[nameless]), None);
        assert_eq!(found(&[interface(0, (8, 6, 0x50), 0, &[BULK_IN, BULK_OUT])]), None);
    }

    #[test]
    fn requests_go_to_the_interface_alone() {
        let cancel = Setup::image_request(3, 0x64, false, 6);
        assert_eq!(cancel.to_u64(), 0x0006_0003_0000_6421);
        let status = Setup::image_request(3, 0x67, true, 32);
        assert_eq!(status.to_u64(), 0x0020_0003_0000_67a1);
        assert!(status.device_to_host());
    }
}
