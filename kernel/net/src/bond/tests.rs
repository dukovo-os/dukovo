// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bonds in every mode, with nothing behind their ports but the test.

mod lacp;
mod load;

use std::collections::BTreeSet;
use std::vec::Vec;

use super::*;
use crate::layer2::tag;

/// A bond that keeps what it shares out on the heap.
type Bond = super::Bond<Vec<Slot>>;

const SECOND: u64 = 1_000_000_000;

/// Interface numbers of the ports, and what each card's address ends in.
const ONE: usize = 4;
const TWO: usize = 7;
const THREE: usize = 9;

/// Another machine, and every machine.
const PEER: [u8; 6] = [2, 0, 0, 0, 1, 1];
const ALL: [u8; 6] = [0xff; 6];

const GIGABIT: Link = Link { up: true, mbps: 1_000, full_duplex: true };

/// The MAC address of the card that is interface `number`.
fn mac(number: usize) -> [u8; 6] {
    [2, 0, 0, 0, 0, number as u8]
}

/// The memory of a bond.
fn slots() -> Vec<Slot> {
    vec![Slot::default(); SLOTS]
}

/// A bond in `mode` with ports `numbers`, their links up.
fn bond(mode: Mode, numbers: &[usize]) -> Bond {
    let mut bond = Bond::new(Settings { mode, ..Settings::default() }, [2, 9, 9, 9, 9, 9], slots());
    for &number in numbers {
        assert!(bond.add(number, mac(number), 0));
        bond.link(number, GIGABIT, 0);
    }
    bond
}

/// What a bond gave its ports: each port's number and frame.
type Sent = Vec<(usize, Vec<u8>)>;

/// Calls `run` with what takes a bond's frames, and gives them back.
fn sent<T>(run: impl FnOnce(&mut Out<'_>) -> T) -> (T, Sent) {
    let mut sent = Vec::new();
    let result = run(&mut |number, packet| {
        sent.push((number, packet.parts().concat()));
        true
    });
    (result, sent)
}

/// The ports that `frame` goes out of.
fn ports_of(bond: &mut Bond, frame: &[u8], now: u64) -> Vec<usize> {
    let (_, sent) = sent(|out| bond.send(frame, Note::MADE, now, out));
    sent.into_iter().map(|(number, _)| number).collect()
}

/// What becomes of `frame` on port `number`.
fn verdict(bond: &mut Bond, number: usize, frame: &[u8], now: u64) -> Verdict {
    let (verdict, sent) = sent(|out| bond.receive(number, frame, now, out));
    assert!(sent.is_empty());
    verdict
}

/// A TCP segment from port `from_port` of the machine at `from`, 10.0.0.1,
/// to port 80 of `to`, 10.0.0.2.
fn tcp(to: [u8; 6], from: [u8; 6], from_port: u16) -> Vec<u8> {
    let mut frame = [&to[..], &from, &[0x08, 0x00]].concat();
    frame.extend([0x45, 0, 0, 40, 0, 0, 0x40, 0, 64, 6, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2]);
    frame.extend(from_port.to_be_bytes());
    frame.extend([0, 80]);
    frame.extend([0; 16]);
    frame
}

/// `frame` with the tag of VLAN `id`.
fn tagged(mut frame: Vec<u8>, id: u16) -> Vec<u8> {
    frame.splice(12..12, tag(id));
    frame
}

/// What network(5) says of a bond whose section has no such lines, and
/// netd takes a bond just made for.
#[test]
fn a_bond_told_nothing_goes_by_the_settings_documented() {
    let Settings { mode, hash, fast, .. } = Settings::default();
    assert_eq!((mode.name(), hash.name(), fast), ("active-backup", "layer2", false));
}

#[test]
fn a_bond_has_its_first_ports_address_and_all_that_its_ports_have() {
    let mut bond = bond(Mode::Xor, &[ONE, TWO]);
    assert_eq!(bond.mac(), mac(ONE));
    assert_eq!(bond.wire(), Link { up: true, mbps: 2_000, full_duplex: true });
    assert_eq!(bond.takes_for(TWO), Some(mac(ONE)));
    // One of its links goes down, then the other.
    bond.link(ONE, Link::default(), 0);
    assert_eq!(bond.wire(), GIGABIT);
    assert_eq!(bond.shown(ONE).unwrap().failures, 1);
    bond.link(TWO, Link::default(), 0);
    assert_eq!(bond.wire(), Link::default());
    assert!(ports_of(&mut bond, &tcp(PEER, mac(ONE), 1), 0).is_empty());
    // The first port leaves with its address, so the bond has the next's,
    // which the others are to be told.
    assert!(bond.remove(ONE));
    assert_eq!(bond.mac(), mac(TWO));
    assert!(!bond.remove(ONE));
    assert!(!bond.remove(TWO));
    assert_eq!(bond.mac(), mac(TWO));
    // There is room for so many ports.
    for number in 0..PORTS {
        assert!(bond.add(number, mac(number), 0));
    }
    assert!(!bond.add(PORTS, mac(PORTS), 0));
    assert_eq!(bond.mac(), mac(0));
}

#[test]
fn another_port_stands_in_for_the_active_one() {
    let mut bond = bond(Mode::ActiveBackup, &[ONE, TWO, THREE]);
    let frame = tcp(PEER, mac(ONE), 1);
    assert_eq!(bond.active(), Some(ONE));
    assert_eq!(ports_of(&mut bond, &frame, 0), [ONE]);
    assert_eq!(bond.wire(), GIGABIT);
    // What comes to every machine comes to every port, and counts once.
    let to_all = tcp(ALL, PEER, 1);
    assert_eq!(verdict(&mut bond, ONE, &to_all, 0), Verdict::Take);
    assert_eq!(verdict(&mut bond, TWO, &to_all, 0), Verdict::Drop);
    // Its link goes down: the next is used, and stays when it is back.
    assert!(bond.link(ONE, Link::default(), 0));
    assert_eq!(ports_of(&mut bond, &frame, 0), [TWO]);
    assert!(!bond.link(ONE, GIGABIT, 0));
    assert_eq!((bond.active(), bond.failovers()), (Some(TWO), 1));
    // Unless it is the primary one.
    let settings = Settings { primary: Some(ONE), ..bond.settings() };
    assert!(bond.set(settings, 0));
    assert_eq!((bond.active(), bond.failovers()), (Some(ONE), 1));
    assert!(bond.link(ONE, Link::default(), 0));
    assert_eq!(bond.active(), Some(TWO));
    assert!(bond.link(ONE, GIGABIT, 0));
    assert_eq!((bond.active(), bond.failovers()), (Some(ONE), 3));
    // It leaves the bond.
    assert!(bond.remove(ONE));
    assert_eq!(bond.active(), Some(TWO));
    // With no other, the same one is no failover.
    bond.remove(THREE);
    assert!(!bond.link(TWO, Link::default(), 0));
    assert!(ports_of(&mut bond, &frame, 0).is_empty());
    assert!(!bond.link(TWO, GIGABIT, 0));
    assert_eq!(bond.failovers(), 3);
}

#[test]
fn packets_go_round_the_ports_or_to_all_of_them() {
    let frame = tcp(PEER, mac(ONE), 1);
    let mut turns = bond(Mode::RoundRobin, &[ONE, TWO, THREE]);
    turns.link(TWO, Link::default(), 0);
    let went: Vec<_> = (0..4).flat_map(|_| ports_of(&mut turns, &frame, 0)).collect();
    assert!(went == [ONE, THREE, ONE, THREE] || went == [THREE, ONE, THREE, ONE], "{went:?}");
    let mut all = bond(Mode::Broadcast, &[ONE, TWO, THREE]);
    all.link(TWO, Link::default(), 0);
    assert_eq!(ports_of(&mut all, &frame, 0), [ONE, THREE]);
    assert_eq!(all.wire(), GIGABIT);
}

#[test]
fn a_connection_stays_on_its_port() {
    let settings = Settings { mode: Mode::Xor, hash: Hash::Layer34, ..Settings::default() };
    let mut bond = bond(Mode::Xor, &[ONE, TWO, THREE]);
    bond.set(settings, 0);
    let went = |bond: &mut Bond, change: &dyn Fn(Vec<u8>) -> Vec<u8>| -> BTreeSet<usize> {
        (0..64)
            .map(|port| {
                let frame = change(tcp(PEER, mac(ONE), port));
                let ports = ports_of(bond, &frame, 0);
                assert_eq!(ports, ports_of(bond, &frame, 0));
                assert_eq!(ports.len(), 1);
                ports[0]
            })
            .collect()
    };
    // By TCP's ports, also in a VLAN.
    assert_eq!(went(&mut bond, &|frame| frame).len(), 3);
    assert_eq!(went(&mut bond, &|frame| tagged(frame, 5)).len(), 3);
    // Fragments of a datagram have none, and all go one way.
    let fragment = |mut frame: Vec<u8>, more: u8, at: u8| {
        frame[20..22].copy_from_slice(&[more, at]);
        frame
    };
    assert_eq!(went(&mut bond, &|frame| fragment(frame, 0x20, 0)).len(), 1);
    assert_eq!(went(&mut bond, &|frame| fragment(frame, 0, 9)).len(), 1);
    // By the machines' addresses alone, however many connections there are.
    let addresses = |mut frame: Vec<u8>| {
        frame[33] = frame[35];
        frame
    };
    for (hash, by_ip) in [(Hash::Layer23, 3), (Hash::Layer2, 1)] {
        bond.set(Settings { hash, ..settings }, 0);
        assert_eq!(went(&mut bond, &|frame| frame).len(), 1);
        assert_eq!(went(&mut bond, &addresses).len(), by_ip);
    }
}

#[test]
fn a_connections_number_is_of_what_it_has() {
    let frame = tcp(PEER, mac(ONE), 7);
    // A frame cut short anywhere is read no further than it goes.
    for hash in Hash::ALL {
        for len in 0..frame.len() {
            flow(&frame[..len], hash);
            let tagged = tagged(frame.clone(), 5);
            flow(&tagged[..len], hash);
        }
        // A header longer than the packet.
        let mut long = frame.clone();
        long[14] = 0x4f;
        flow(&long, hash);
        // Over IPv6, and with something else.
        let mut other = frame.clone();
        other[12..15].copy_from_slice(&[0x86, 0xdd, 0x60]);
        flow(&other, hash);
        other[12..14].copy_from_slice(&[0x88, 0xcc]);
        flow(&other, hash);
    }
    // Two connections over IPv6 are told apart by their ports, behind its
    // longer header.
    let v6 = |port: u8| {
        let mut frame = [&PEER[..], &mac(ONE), &[0x86, 0xdd, 0x60]].concat();
        frame.extend([0; 5]);
        frame.extend([6, 64]);
        frame.extend([0; 32]);
        frame.extend([0, port, 0, 80]);
        frame
    };
    assert_ne!(flow(&v6(1), Hash::Layer34), flow(&v6(2), Hash::Layer34));
    assert_eq!(flow(&v6(1), Hash::Layer23), flow(&v6(2), Hash::Layer23));
}

#[test]
fn another_mode_starts_anew() {
    let mut bond = bond(Mode::Lacp, &[ONE, TWO]);
    assert_eq!(bond.wire(), Link::default());
    let settings = |mode| Settings { mode, ..Settings::default() };
    assert!(bond.set(settings(Mode::ActiveBackup), 0));
    assert_eq!((bond.active(), bond.wire()), (Some(ONE), GIGABIT));
    assert!(bond.set(settings(Mode::Xor), 0));
    assert_eq!((bond.active(), bond.wire().mbps), (None, 2_000));
    assert!(!bond.set(settings(Mode::Xor), 0));
    assert_eq!(bond.failovers(), 0);
}
