// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The key as QEMU sees it: the test plays QEMU's `usb-redir` on a socket.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::time::Duration;

use virtual_key::{Options, VirtualKey};

use super::{SecurityKey, usb};
use crate::usbredir::kind;

/// QEMU's end of the connection.
struct Qemu {
    stream: UnixStream,
}

impl Qemu {
    fn send(&mut self, kind: u32, id: u64, body: &[u8]) {
        let mut packet = kind.to_le_bytes().to_vec();
        packet.extend((body.len() as u32).to_le_bytes());
        packet.extend(id.to_le_bytes());
        packet.extend_from_slice(body);
        self.stream.write_all(&packet).unwrap();
    }

    fn receive(&mut self) -> (u32, u64, Vec<u8>) {
        let mut head = [0; 16];
        self.stream.read_exact(&mut head).unwrap();
        let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let mut body = vec![0; word(4) as usize];
        self.stream.read_exact(&mut body).unwrap();
        (word(0), u64::from_le_bytes(head[8..].try_into().unwrap()), body)
    }

    /// The next packet of `kind`: its id and body.
    fn next(&mut self, kind: u32) -> (u64, Vec<u8>) {
        let (got, id, body) = self.receive();
        assert_eq!(got, kind, "packet {got} {body:?}");
        (id, body)
    }

    /// Writes a report to the key, and reads that it took it.
    fn write_report(&mut self, report: [u8; 64]) {
        let mut body = vec![usb::REPORTS_OUT, 0, 64, 0];
        body.extend(report);
        self.send(kind::INTERRUPT_PACKET, 9, &body);
        let (id, reply) = self.next(kind::INTERRUPT_PACKET);
        assert_eq!((id, &reply[..]), (9, &[usb::REPORTS_OUT, 0, 64, 0][..]));
    }

    /// The next report from the key that is not a keepalive.
    fn read_report(&mut self) -> Vec<u8> {
        loop {
            let (_, body) = self.next(kind::INTERRUPT_PACKET);
            assert_eq!(&body[..4], &[usb::REPORTS_IN, 0, 64, 0]);
            if body[8] != 0xbb {
                return body[4..].to_vec();
            }
        }
    }

    /// Reads the three packets of a plugging in.
    fn plugged_in(&mut self) -> [Vec<u8>; 3] {
        [kind::EP_INFO, kind::INTERFACE_INFO, kind::DEVICE_CONNECT].map(|kind| self.next(kind).1)
    }

    /// Opens a CTAPHID channel, the machine reading the reports.
    fn channel(&mut self) -> [u8; 4] {
        self.send(kind::START_INTERRUPT_RECEIVING, 0, &[usb::REPORTS_IN]);
        let (_, status) = self.next(kind::INTERRUPT_RECEIVING_STATUS);
        assert_eq!(status, [0, usb::REPORTS_IN]);
        self.write_report(report([0xff; 4], 0x86, &[1, 2, 3, 4, 5, 6, 7, 8]));
        let answer = self.read_report();
        assert_eq!(&answer[7..15], &[1, 2, 3, 4, 5, 6, 7, 8]);
        answer[15..19].try_into().unwrap()
    }
}

/// The first report of a CTAPHID message that fits in one.
fn report(channel: [u8; 4], command: u8, data: &[u8]) -> [u8; 64] {
    let mut report = [0; 64];
    report[..4].copy_from_slice(&channel);
    report[4] = command;
    report[6] = data.len() as u8;
    report[7..7 + data.len()].copy_from_slice(data);
    report
}

/// A key plugged into a QEMU the test plays, the hellos exchanged.
fn plugged(name: &str) -> (SecurityKey, Qemu) {
    let dir = std::env::temp_dir().join(format!("ob-key-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("socket");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let qemu = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut hello = kind::HELLO.to_le_bytes().to_vec();
        hello.extend(68u32.to_le_bytes());
        hello.extend([0; 4 + 64]);
        hello.extend(0xffu32.to_le_bytes());
        stream.write_all(&hello).unwrap();
        stream.read_exact(&mut [0; 12 + 68]).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Qemu { stream }
    });
    let key = SecurityKey::plug_in(&path, Options::default()).unwrap();
    let qemu = qemu.join().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    (key, qemu)
}

#[test]
fn the_keys_descriptors_say_the_endpoints_the_plug_serves() {
    let device = usb::Device::of(&VirtualKey::new(Options::default()));
    let addresses: Vec<u8> = device.endpoints.iter().map(|endpoint| endpoint.address).collect();
    let served = [usb::REPORTS_IN, usb::REPORTS_OUT, usb::CARD_OUT, usb::CARD_IN, usb::CARD_EVENTS];
    assert_eq!(addresses, [&[0x00, 0x80][..], &served].concat());
    assert_eq!(device.interfaces, [[0, 0x03, 0, 0], [1, 0x0b, 0, 0]]);
    assert!(device.reads_interrupts(usb::REPORTS_IN) && device.reads_interrupts(usb::CARD_EVENTS));
    assert!(!device.reads_interrupts(usb::CARD_IN) && !device.reads_interrupts(usb::REPORTS_OUT));
    // QEMU refuses an interrupt endpoint without an interval.
    let interrupts = device.endpoints.iter().filter(|endpoint| endpoint.kind == 3);
    assert!(interrupts.clone().count() == 3 && interrupts.clone().all(|at| at.interval != 0));
    let card_only = Options { fido: false, ..Options::default() };
    let device = usb::Device::of(&VirtualKey::new(card_only));
    assert_eq!(device.interfaces, [[0, 0x0b, 0, 0]]);
    assert!(!device.has(usb::REPORTS_IN) && device.has(usb::CARD_IN));
}

#[test]
fn a_pulled_key_disconnects_and_comes_back_as_it_was() {
    let (key, mut qemu) = plugged("replug");
    let first = qemu.plugged_in();
    assert_eq!(&first[1][..4], &2u32.to_le_bytes());
    assert_eq!(&first[2][4..8], &[0x09, 0x12, 0x01, 0x00]);
    key.unplug();
    qemu.next(kind::DEVICE_DISCONNECT);
    key.plug_in_again();
    assert_eq!(qemu.plugged_in(), first);
    qemu.send(kind::SET_CONFIGURATION, 4, &[1]);
    qemu.next(kind::EP_INFO);
    qemu.next(kind::INTERFACE_INFO);
    assert_eq!(qemu.next(kind::CONFIGURATION_STATUS), (4, vec![0, 1]));
    // The report descriptor is read on the control pipe; what the key lacks,
    // a device qualifier, stalls.
    let get = |kind: u8, value: u16| {
        let [low, high] = value.to_le_bytes();
        vec![0x80, 6, kind, 0, low, high, 0, 0, 0, 1]
    };
    qemu.send(kind::CONTROL_PACKET, 5, &get(0x81, 0x2200));
    let (id, reply) = qemu.next(kind::CONTROL_PACKET);
    assert_eq!((id, reply[3], reply.len() - 10), (5, 0, 34));
    qemu.send(kind::CONTROL_PACKET, 6, &get(0x80, 0x0600));
    let (id, reply) = qemu.next(kind::CONTROL_PACKET);
    assert_eq!((id, reply[3], reply.len()), (6, 4, 10));
    drop(key);
    qemu.next(kind::DEVICE_DISCONNECT);
}

#[test]
fn a_request_for_a_touch_blinks_until_the_test_touches() {
    let (key, mut qemu) = plugged("touch");
    qemu.plugged_in();
    let channel = qemu.channel();
    assert!(key.wait_for_touch(Duration::ZERO).is_err());
    // authenticatorSelection: a touch and nothing else.
    qemu.write_report(report(channel, 0x90, &[0x0b]));
    key.wait_for_touch(Duration::from_secs(5)).unwrap();
    key.touch();
    assert_eq!(qemu.read_report()[4..8], [0x90, 0, 1, 0]);
    // By itself, once asked to.
    key.touch_when_it_blinks(true);
    qemu.write_report(report(channel, 0x90, &[0x0b]));
    assert_eq!(qemu.read_report()[4..8], [0x90, 0, 1, 0]);
}

#[test]
fn the_card_says_it_is_there_and_answers_on_its_bulk_pipes() {
    let (_key, mut qemu) = plugged("card");
    qemu.plugged_in();
    qemu.send(kind::START_INTERRUPT_RECEIVING, 0, &[usb::CARD_EVENTS]);
    assert_eq!(qemu.next(kind::INTERRUPT_RECEIVING_STATUS).1, [0, usb::CARD_EVENTS]);
    assert_eq!(qemu.next(kind::INTERRUPT_PACKET).1, [usb::CARD_EVENTS, 0, 2, 0, 0x50, 0x03]);
    // A transfer in waits for the answer to the message that follows:
    // PC_to_RDR_IccPowerOn.
    let bulk = |endpoint, length: u16| {
        let [low, high] = length.to_le_bytes();
        vec![endpoint, 0, low, high, 0, 0, 0, 0, 0, 0]
    };
    qemu.send(kind::BULK_PACKET, 1, &bulk(usb::CARD_IN, 271));
    let mut power_on = bulk(usb::CARD_OUT, 10);
    power_on.extend([0x62, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    qemu.send(kind::BULK_PACKET, 2, &power_on);
    assert_eq!(qemu.next(kind::BULK_PACKET).0, 2);
    let (id, answer) = qemu.next(kind::BULK_PACKET);
    // RDR_to_PC_DataBlock with the card's answer to reset, a 3Bh first.
    assert_eq!((id, answer[10], answer[20]), (1, 0x80, 0x3b));
    // A transfer the machine gives up is answered as cancelled.
    qemu.send(kind::BULK_PACKET, 3, &bulk(usb::CARD_IN, 271));
    qemu.send(kind::CANCEL_DATA_PACKET, 3, &[]);
    assert_eq!(qemu.next(kind::BULK_PACKET).1[1], 1);
}
