// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a computer does with the key, and what a real key refuses it.

mod card;
mod fido;

use crate::{Options, VirtualKey};

fn key(options: Options) -> VirtualKey {
    VirtualKey::new(options)
}

/// A setup packet that reads `length` bytes.
fn read(kind: u8, request: u8, value: u16, index: u16, length: u16) -> [u8; 8] {
    let [v0, v1] = value.to_le_bytes();
    let [i0, i1] = index.to_le_bytes();
    let [l0, l1] = length.to_le_bytes();
    [kind, request, v0, v1, i0, i1, l0, l1]
}

#[test]
fn the_descriptors_name_both_interfaces_and_their_lengths_add_up() {
    let mut key = key(Options::default());
    let device = key.control(read(0x80, 6, 0x0100, 0, 64), &[]).unwrap();
    assert_eq!((device.len(), &device[8..12]), (18, &[0x09, 0x12, 0x01, 0x00][..]));
    let configuration = key.control(read(0x80, 6, 0x0200, 0, 512), &[]).unwrap();
    assert_eq!(configuration, key.configuration_descriptor());
    assert_eq!(
        usize::from(u16::from_le_bytes([configuration[2], configuration[3]])),
        configuration.len()
    );
    let mut rest = &configuration[..];
    let mut kinds = Vec::new();
    while let Some(&length) = rest.first() {
        kinds.push((rest[1], length));
        rest = &rest[usize::from(length)..];
    }
    let interfaces = [(2, 9), (4, 9), (0x21, 9), (5, 7), (5, 7), (4, 9), (0x21, 54)];
    assert_eq!(kinds[..7], interfaces);
    assert_eq!(kinds.len(), 10);
    assert_eq!(key.control(read(0x81, 6, 0x2200, 0, 256), &[]).unwrap().len(), 34);
    // A read is cut at what was asked; what the device lacks stalls.
    assert_eq!(key.control(read(0x80, 6, 0x0200, 0, 9), &[]).unwrap().len(), 9);
    assert_eq!(key.control(read(0x80, 6, 0x0600, 0, 10), &[]), None);
    assert_eq!(key.control(read(0x80, 6, 0x0304, 0, 255), &[]), None);
    assert_eq!(key.control(read(0x81, 6, 0x2200, 1, 256), &[]), None);
}

#[test]
fn a_key_of_one_interface_has_no_other() {
    let mut key = key(Options { fido: false, ..Options::default() });
    assert_eq!(key.configuration_descriptor()[4], 1);
    key.report_from_host(&[0xff; 64]);
    assert_eq!(key.report_to_host(), None);
    assert_eq!(key.card_event(), Some(vec![0x50, 3]));
    assert_eq!(key.card_event(), None);
    key.replug();
    assert_eq!(key.card_event(), Some(vec![0x50, 3]));
}
