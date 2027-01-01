// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the wire reads of QEMU's bytes and writes back.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use super::{Packet, Wire, kind};

/// QEMU's end and this side's wire, the hellos exchanged: QEMU says every
/// capability up to buffered bulk input.
fn pair() -> (Wire<UnixStream>, UnixStream) {
    let (ours, mut qemu) = UnixStream::pair().unwrap();
    let mut hello = Vec::new();
    hello.extend(kind::HELLO.to_le_bytes());
    hello.extend(68u32.to_le_bytes());
    hello.extend(0u32.to_le_bytes());
    hello.extend([0u8; 64]);
    hello.extend(0xffu32.to_le_bytes());
    qemu.write_all(&hello).unwrap();
    let wire = Wire::hello(ours, "test").unwrap();
    let mut theirs = [0u8; 12 + 68];
    qemu.read_exact(&mut theirs).unwrap();
    assert_eq!(&theirs[..12], &[0, 0, 0, 0, 68, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&theirs[12..16], b"test");
    assert_eq!(&theirs[76..80], &0x72u32.to_le_bytes());
    (wire, qemu)
}

#[test]
fn the_wire_says_hello_and_reads_qemus_packets() {
    let (mut wire, mut qemu) = pair();
    // A bulk transfer in of 70,000 bytes, its length in two halves, and a
    // 64-bit id.
    let mut bulk = Vec::new();
    bulk.extend(kind::BULK_PACKET.to_le_bytes());
    bulk.extend(10u32.to_le_bytes());
    bulk.extend((1u64 << 40).to_le_bytes());
    bulk.extend([0x81, 0]);
    bulk.extend((70_000u32 as u16).to_le_bytes());
    bulk.extend(0u32.to_le_bytes());
    bulk.extend(((70_000u32 >> 16) as u16).to_le_bytes());
    qemu.write_all(&bulk).unwrap();
    assert_eq!(
        wire.read().unwrap(),
        Packet::Bulk { id: 1 << 40, endpoint: 0x81, length: 70_000, data: vec![] }
    );
    wire.bulk_reply(1 << 40, 0x81, 0, 3, &[1, 2, 3]).unwrap();
    let mut reply = [0u8; 16 + 10 + 3];
    qemu.read_exact(&mut reply).unwrap();
    assert_eq!(&reply[..8], &[101, 0, 0, 0, 13, 0, 0, 0]);
    assert_eq!(&reply[16..20], &[0x81, 0, 3, 0]);
    assert_eq!(&reply[26..], &[1, 2, 3]);
}

#[test]
fn an_interrupt_endpoint_starts_carries_packets_and_stops() {
    let (mut wire, mut qemu) = pair();
    let mut send = |kind: u32, id: u64, body: &[u8]| {
        let mut packet = kind.to_le_bytes().to_vec();
        packet.extend((body.len() as u32).to_le_bytes());
        packet.extend(id.to_le_bytes());
        packet.extend_from_slice(body);
        qemu.write_all(&packet).unwrap();
    };
    send(kind::START_INTERRUPT_RECEIVING, 0, &[0x81]);
    send(kind::INTERRUPT_PACKET, 7, &[0x01, 0, 2, 0, 0xaa, 0xbb]);
    send(kind::STOP_INTERRUPT_RECEIVING, 0, &[0x81]);
    assert_eq!(wire.read().unwrap(), Packet::StartInterrupt { id: 0, endpoint: 0x81 });
    assert_eq!(
        wire.read().unwrap(),
        Packet::Interrupt { id: 7, endpoint: 0x01, data: vec![0xaa, 0xbb] }
    );
    assert_eq!(wire.read().unwrap(), Packet::StopInterrupt { id: 0, endpoint: 0x81 });
    wire.interrupt_receiving_status(0, 0, 0x81).unwrap();
    wire.interrupt_in(1, 0x81, &[5, 6]).unwrap();
    wire.interrupt_reply(7, 0x01, 0, 2).unwrap();
    let mut said = [0u8; (16 + 2) + (16 + 6) + (16 + 4)];
    qemu.read_exact(&mut said).unwrap();
    assert_eq!((said[0], &said[16..18]), (17, &[0, 0x81][..]));
    assert_eq!((said[18], &said[34..40]), (103, &[0x81, 0, 2, 0, 5, 6][..]));
    assert_eq!((said[40], &said[56..60]), (103, &[0x01, 0, 2, 0][..]));
}
