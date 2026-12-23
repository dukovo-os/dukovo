// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The modes that share the load with nothing asked of the switch.

use super::*;

/// This machine's IPv4 address, and another's.
const OWN: [u8; 4] = [10, 0, 0, 1];
const OTHER: [u8; 4] = [10, 0, 0, 2];

/// An ARP packet of the bond's, whose address is `own`.
fn arp(own: [u8; 6], answers: bool, target_ip: [u8; 4], target_mac: [u8; 6]) -> Vec<u8> {
    let to = if answers { target_mac } else { ALL };
    let sender = (own, OWN);
    made(to, answers, sender, (target_mac, target_ip))
}

fn made(
    to: [u8; 6],
    answers: bool,
    (sender_mac, sender_ip): ([u8; 6], [u8; 4]),
    (target_mac, target_ip): ([u8; 6], [u8; 4]),
) -> Vec<u8> {
    let arp = Arp { to, tag: None, answers, sender_mac, sender_ip, target_mac, target_ip };
    let (frame, len) = arp.write();
    frame[..len].to_vec()
}

/// What the bond tells the machines at `now`: each port, and what it says.
fn told(bond: &mut Bond, now: u64) -> Vec<(usize, Arp)> {
    let ((), sent) = sent(|out| bond.poll(now, out));
    sent.iter().map(|(number, frame)| (*number, Arp::read(frame).unwrap())).collect()
}

#[test]
fn an_arp_packet_is_read_as_it_was_written() {
    let mut out = [0; 64];
    let ip = smoltcp::wire::Ipv4Address::from(OWN);
    let len = layer2::announce_v4(mac(ONE), ip, &mut out).unwrap();
    let arp = Arp::read(&out[..len]).unwrap();
    let ours = (mac(ONE), OWN);
    assert!(!arp.answers);
    assert_eq!((arp.to, arp.tag), (ALL, None));
    assert_eq!((arp.sender_mac, arp.sender_ip), ours);
    assert_eq!((arp.target_mac, arp.target_ip), ([0; 6], OWN));
    let (frame, written) = arp.write();
    assert_eq!(frame[..written], out[..len]);
    // In a VLAN, and cut short.
    let in_vlan = Arp { tag: Some(tag(5)), ..arp };
    let (frame, len) = in_vlan.write();
    assert_eq!(Arp::read(&frame[..len]), Some(in_vlan));
    for cut in 0..len {
        assert_eq!(Arp::read(&frame[..cut]), None);
    }
    // Something else.
    assert_eq!(Arp::read(&tcp(PEER, mac(ONE), 1)), None);
}

#[test]
fn connections_go_where_there_is_room() {
    let mut bond = bond(Mode::SendLoad, &[ONE, TWO]);
    let frames: Vec<_> = (0..200).map(|port| tcp(PEER, mac(ONE), port)).collect();
    let first: Vec<_> = frames.iter().map(|frame| ports_of(&mut bond, frame, 0)[0]).collect();
    // About as many on each, and each stays.
    let on_one = first.iter().filter(|port| **port == ONE).count();
    assert!((60..140).contains(&on_one), "{on_one}");
    let next: Vec<_> = frames.iter().map(|frame| ports_of(&mut bond, frame, 9)[0]).collect();
    assert_eq!(first, next);
    // Two that are busy, on one port: one of them moves, once, and the idle
    // ones do not.
    let busy: Vec<_> = (0..200).filter(|&at| first[at] == ONE).take(2).collect();
    let mut now = 0;
    let mut turn = |bond: &mut Bond| {
        now += 10 * SECOND;
        let large = |at: usize| {
            let mut frame = frames[at].clone();
            frame.resize(50_000, 0);
            frame
        };
        let large: Vec<_> = busy.iter().map(|&at| large(at)).collect();
        let went: Vec<_> = frames.iter().map(|frame| ports_of(bond, frame, now)[0]).collect();
        for _ in 0..8_000 {
            for frame in &large {
                bond.send(frame, Note::MADE, now, &mut |_, _| true);
            }
        }
        went
    };
    assert_eq!(turn(&mut bond), first);
    let moved = turn(&mut bond);
    let differ = (0..200).filter(|&at| moved[at] != first[at]).count();
    assert_ne!(moved[busy[0]], moved[busy[1]]);
    assert!(differ <= 1 + 200 / 50, "{differ}");
    assert_eq!(turn(&mut bond), moved);
    // A port's link goes down: everything goes on the other.
    bond.link(TWO, Link::default(), 0);
    assert!(turn(&mut bond).iter().all(|port| *port == ONE));
}

#[test]
fn a_faster_port_has_more() {
    let mut bond = bond(Mode::SendLoad, &[ONE, TWO]);
    bond.link(TWO, Link { mbps: 10_000, ..GIGABIT }, 0);
    for port in 0..100 {
        assert_eq!(ports_of(&mut bond, &tcp(PEER, mac(ONE), port), 0), [TWO]);
    }
    // One whose card does not say how fast it is can still be used.
    bond.link(ONE, Link::default(), 0);
    bond.link(TWO, Link { mbps: 0, ..GIGABIT }, 0);
    assert_eq!(ports_of(&mut bond, &tcp(PEER, mac(ONE), 1), 0), [TWO]);
}

#[test]
fn each_port_sends_from_an_address_of_its_own() {
    let mut bond = bond(Mode::SendLoad, &[ONE, TWO]);
    let from = |bond: &mut Bond, frame: &[u8]| {
        let (_, sent) = sent(|out| bond.send(frame, Note::MADE, 0, out));
        assert_eq!(sent.len(), 1);
        let (to, from) = layer2::addresses(&sent[0].1).unwrap();
        assert_eq!(to, layer2::addresses(frame).unwrap().0);
        assert!(sent[0].1[12..] == frame[12..]);
        (sent[0].0, from)
    };
    let all = |bond: &mut Bond| -> BTreeSet<_> {
        (0..40).map(|port| from(bond, &tcp(PEER, mac(ONE), port))).collect()
    };
    assert_eq!(all(&mut bond), BTreeSet::from([(ONE, mac(ONE)), (TWO, mac(TWO))]));
    // The other one is the active port now, which has the bond's address:
    // they have each other's.
    bond.link(ONE, Link::default(), 0);
    bond.link(ONE, GIGABIT, 0);
    assert_eq!(bond.active(), Some(TWO));
    assert_eq!(all(&mut bond), BTreeSet::from([(TWO, mac(ONE)), (ONE, mac(TWO))]));
    assert_eq!((bond.takes_for(ONE), bond.takes_for(TWO)), (Some(mac(TWO)), Some(mac(ONE))));
    // What goes to every machine, and what a machine behind the bond sent,
    // stay on the active port, as neighbor discovery does.
    let behind = [6; 6];
    let mut advert = tcp(PEER, mac(ONE), 3);
    advert[12..15].copy_from_slice(&[0x86, 0xdd, 0x60]);
    advert[20] = ICMPV6;
    for port in 0..40 {
        assert_eq!(from(&mut bond, &tcp(ALL, mac(ONE), port)), (TWO, mac(ONE)));
        assert_eq!(from(&mut bond, &tcp(PEER, behind, port)), (TWO, behind));
        advert[50] = port as u8;
        assert_eq!(from(&mut bond, &advert), (TWO, mac(ONE)));
    }
}

#[test]
fn a_port_takes_what_is_sent_to_its_address() {
    for mode in [Mode::SendLoad, Mode::BothLoad] {
        let mut bond = bond(mode, &[ONE, TWO]);
        let mut take = |number, to| verdict(&mut bond, number, &tcp(to, PEER, 1), 0);
        assert_eq!(take(ONE, mac(ONE)), Verdict::Take);
        assert_eq!(take(TWO, mac(TWO)), Verdict::TakeAs(mac(ONE)));
        // What goes to every port counts once.
        assert_eq!(take(ONE, ALL), Verdict::Take);
        assert_eq!(take(TWO, ALL), Verdict::Drop);
        assert_eq!(take(TWO, mac(ONE)), Verdict::Drop);
        // A machine behind the bond.
        assert_eq!(take(ONE, [6; 6]), Verdict::Take);
    }
    let mut bond = bond(Mode::BothLoad, &[ONE, TWO]);
    assert_eq!(verdict(&mut bond, THREE, &tcp(ALL, PEER, 1), 0), Verdict::Drop);
    assert_eq!(verdict(&mut bond, ONE, &[0; 9], 0), Verdict::Drop);
}

/// Has the bond answer machines 1 to `count`, and gives the port and
/// address that each was told.
fn answer(bond: &mut Bond, count: u8, now: u64) -> Vec<(usize, [u8; 6])> {
    let one = |n: u8| {
        let (ip, theirs) = ([10, 0, 1, n], [6, 0, 0, 0, 0, n]);
        let frame = arp(bond.mac(), true, ip, theirs);
        let (_, sent) = sent(|out| bond.send(&frame, Note::MADE, now, out));
        assert_eq!(sent.len(), 1);
        let arp = Arp::read(&sent[0].1).unwrap();
        assert_eq!((arp.to, arp.target_mac, arp.target_ip), (theirs, theirs, ip));
        // Its frame is from the address that it tells.
        assert_eq!(layer2::addresses(&sent[0].1).unwrap().1, arp.sender_mac);
        (sent[0].0, arp.sender_mac)
    };
    (1..=count).map(one).collect()
}

#[test]
fn machines_are_told_a_port_each() {
    let mut bond = bond(Mode::BothLoad, &[ONE, TWO]);
    let ports = answer(&mut bond, 10, 0);
    for port in [(ONE, mac(ONE)), (TWO, mac(TWO))] {
        assert_eq!(ports.iter().filter(|told| **told == port).count(), 5);
    }
    // Asked again, each hears the same, and nothing more is said.
    assert_eq!(answer(&mut bond, 10, SECOND), ports);
    assert!(told(&mut bond, SECOND).is_empty());

    // The bond asks for someone: everyone hears its own address with the
    // question, and what it is to send to again, twice, once that is over.
    let question = arp(mac(ONE), false, OTHER, [0; 6]);
    assert_eq!(ports_of(&mut bond, &question, 2 * SECOND), [ONE]);
    assert!(told(&mut bond, 4 * SECOND - 1).is_empty());
    for now in [4 * SECOND, 5 * SECOND] {
        let said = told(&mut bond, now);
        assert_eq!(said.len(), 10);
        for (number, arp) in said {
            let machine = usize::from(arp.target_ip[3]) - 1;
            assert_eq!((number, arp.sender_mac), ports[machine]);
            assert_eq!((arp.answers, arp.sender_ip, arp.to), (true, OWN, arp.target_mac));
        }
        assert!(told(&mut bond, now + SECOND - 1).is_empty());
    }
    assert!(told(&mut bond, 60 * SECOND).is_empty());

    // The one that was asked for answers, and is told its port too.
    let heard = made(mac(ONE), true, (PEER, OTHER), (mac(ONE), OWN));
    assert_eq!(verdict(&mut bond, ONE, &heard, 60 * SECOND), Verdict::Take);
    let said = told(&mut bond, 60 * SECOND);
    assert_eq!(said.len(), 1);
    assert_eq!((said[0].1.to, said[0].1.target_ip), (PEER, OTHER));
    // Not so one whose answer is another's.
    let heard = made(ALL, true, ([6; 6], [10, 0, 0, 3]), (ALL, OWN));
    assert_eq!(verdict(&mut bond, ONE, &heard, 90 * SECOND), Verdict::Take);
    assert_eq!(verdict(&mut bond, TWO, &heard, 90 * SECOND), Verdict::Drop);
    assert!(told(&mut bond, 90 * SECOND).len() <= 1);
}

#[test]
fn machines_move_when_a_port_fails_and_when_it_is_back() {
    let mut bond = bond(Mode::BothLoad, &[ONE, TWO]);
    let ports = answer(&mut bond, 10, 0);
    // The one that is not the active one fails: its machines are told the
    // other's address at once, and nobody else anything.
    assert!(!bond.link(TWO, Link::default(), SECOND));
    let said = told(&mut bond, SECOND);
    assert_eq!(said.len(), 5);
    for (number, arp) in said {
        assert_eq!((number, arp.sender_mac), (ONE, mac(ONE)));
        assert_eq!(ports[usize::from(arp.target_ip[3]) - 1].0, TWO);
    }
    told(&mut bond, 2 * SECOND);
    // It is back, and has half of them again.
    bond.link(TWO, GIGABIT, 3 * SECOND);
    let said = told(&mut bond, 3 * SECOND);
    assert_eq!(said.iter().filter(|(number, _)| *number == TWO).count(), 5);
    assert!(said.iter().all(|(number, arp)| arp.sender_mac == mac(*number)));
    told(&mut bond, 4 * SECOND);
    // The active one fails: the other has the bond's address now, and
    // everyone is told.
    assert!(bond.link(ONE, Link::default(), 5 * SECOND));
    let said = told(&mut bond, 5 * SECOND);
    assert_eq!(said.len(), 10);
    assert!(said.iter().all(|(number, arp)| (*number, arp.sender_mac) == (TWO, mac(ONE))));
    // No port is left: there is nobody to tell by.
    bond.link(TWO, Link::default(), 6 * SECOND);
    assert!(told(&mut bond, 6 * SECOND).is_empty());
    assert!(ports_of(&mut bond, &arp(mac(ONE), true, OTHER, PEER), 6 * SECOND).is_empty());
}

#[test]
fn a_port_with_no_room_is_tried_again() {
    let mut bond = bond(Mode::BothLoad, &[ONE, TWO]);
    answer(&mut bond, 4, 0);
    ports_of(&mut bond, &arp(mac(ONE), false, OTHER, [0; 6]), 0);
    bond.poll(2 * SECOND, &mut |_, _| false);
    assert_eq!(told(&mut bond, 2 * SECOND).len(), 4);
}

#[test]
fn more_machines_than_there_is_room_for_send_to_the_active_port() {
    // One with room for ten.
    let settings = Settings { mode: Mode::BothLoad, ..Settings::default() };
    let mut bond = Bond::new(settings, [0; 6], vec![Slot::default(); 10]);
    for number in [ONE, TWO] {
        assert!(bond.add(number, mac(number), 0));
        bond.link(number, GIGABIT, 0);
    }
    let ports = answer(&mut bond, 20, 0);
    assert_eq!(ports.iter().filter(|(number, _)| *number == TWO).count(), 5);
    assert!(ports[10..].iter().all(|told| *told == (ONE, mac(ONE))));
    // Those not heard for three minutes make room for others.
    for (now, on_two) in [(179 * SECOND, 0), (180 * SECOND, 5)] {
        let others = (0..20).map(|n| arp(mac(ONE), true, [10, 0, 2, n], PEER));
        let went: Vec<_> = others.map(|frame| ports_of(&mut bond, &frame, now)[0]).collect();
        assert_eq!(went.iter().filter(|number| **number == TWO).count(), on_two);
    }
    // A machine that asks whether an address is free has none yet, and one
    // behind the bond answers for itself.
    let probe = made(PEER, true, (mac(ONE), OWN), (PEER, [0; 4]));
    assert_eq!(ports_of(&mut bond, &probe, 0), [ONE]);
    let behind = made(PEER, true, ([6; 6], [10, 0, 0, 9]), (PEER, OTHER));
    let (_, sent) = sent(|out| bond.send(&behind, Note::MADE, 0, out));
    assert_eq!(sent, [(ONE, behind)]);
}
