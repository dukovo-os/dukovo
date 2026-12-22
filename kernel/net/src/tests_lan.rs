// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stack whose frames for a LAN port are diverted to it, and which takes
//! what the port sends it past its link (ADR 0944); static routes.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::vec::Vec;

use smoltcp::wire::{IpAddress, IpCidr};

use crate::tests::{End, pair, ping_memory};
use crate::{Hooks, Ipv4Address, Ipv4Cidr, Note, Pinger, Stack, Taken, filter};

std::thread_local! {
    /// The frames the stack's divert hook took.
    static DIVERTED: RefCell<VecDeque<Vec<u8>>> = RefCell::default();
    /// The frames its inward hook gives it.
    static INWARD: RefCell<VecDeque<Vec<u8>>> = RefCell::default();
    /// How many frames reached its sift hook.
    static SIFTED: RefCell<usize> = const { RefCell::new(0) };
}

/// The other end's MAC address, which the divert hook takes frames for.
const PORT: [u8; 6] = [2, 0, 0, 0, 0, 2];

fn sift(_: usize, _: &[u8], _: Note) -> bool {
    SIFTED.with(|sifted| *sifted.borrow_mut() += 1);
    false
}

fn next(_: usize, _: &mut [u8]) -> Option<Taken> {
    None
}

fn admit(_: usize, _: &filter::Inbound, _: u64) -> bool {
    true
}

fn divert(_: usize, frame: &[u8], _: Note) -> bool {
    let taken = frame.get(..6) == Some(&PORT[..]);
    if taken {
        DIVERTED.with(|diverted| diverted.borrow_mut().push_back(frame.to_vec()));
    }
    taken
}

fn inward(_: usize, frame: &mut [u8]) -> Option<Taken> {
    let given = INWARD.with(|inward| inward.borrow_mut().pop_front())?;
    frame[..given.len()].copy_from_slice(&given);
    Some(Taken { len: given.len(), note: Note::MADE })
}

/// Polls both stacks, a millisecond apart, `rounds` times.
fn run(a: &mut Stack<End>, b: &mut Stack<End>, now: &mut u64, rounds: usize) {
    for _ in 0..rounds {
        *now += 1_000_000;
        a.poll(*now);
        b.poll(*now);
    }
}

#[test]
fn frames_for_a_port_are_diverted_and_its_own_come_in_past_the_link() {
    let (mut a, mut b) = pair();
    a.set_hooks(Some(Hooks { number: 1, sift, next, admit, divert, inward }));
    let pinger = Pinger::new(&mut a, ping_memory(), 7).ok().unwrap();
    pinger.send(&mut a, Ipv4Address::new(10, 0, 0, 2), 1).unwrap();
    let mut now = 0;
    // The ARP request to every machine goes on the wire; the request,
    // to the port's MAC address, is diverted.
    run(&mut a, &mut b, &mut now, 3);
    let wire_ipv4 = a.link().sent.borrow().iter().filter(|f| f[12..14] == [8, 0]).count();
    assert_eq!(wire_ipv4, 0, "nothing for the port goes on the wire");
    let diverted: Vec<Vec<u8>> = DIVERTED.with(|d| d.borrow_mut().drain(..).collect());
    assert_eq!(diverted.len(), 1);
    assert_eq!(&diverted[0][12..14], &[8, 0]);
    // The port takes the request; its answer comes to a through the
    // inward hook, which the sift hook never sees.
    b.link().inbox.borrow_mut().extend(diverted);
    now += 1_000_000;
    b.poll(now);
    let answers: Vec<Vec<u8>> = a.link().inbox.borrow_mut().drain(..).collect();
    assert!(!answers.is_empty());
    let sifted = SIFTED.with(|sifted| *sifted.borrow());
    INWARD.with(|inward| inward.borrow_mut().extend(answers));
    now += 1_000_000;
    a.poll(now);
    assert_eq!(SIFTED.with(|s| *s.borrow()), sifted);
    assert_eq!(pinger.reply(&mut a), Some((1, Ipv4Address::new(10, 0, 0, 2))));
}

#[test]
fn a_static_route_takes_its_prefix_from_the_default_route() {
    let (mut a, mut b) = pair();
    a.set_ipv4(
        Ipv4Cidr::new(Ipv4Address::new(10, 0, 0, 1), 24),
        Some(Ipv4Address::new(10, 0, 0, 3)),
    );
    let far = Ipv4Cidr::new(Ipv4Address::new(192, 0, 2, 0), 24);
    let via = IpAddress::Ipv4(Ipv4Address::new(10, 0, 0, 2));
    // A route of no prefix is the default route's, and is left out.
    let default = IpCidr::Ipv4(Ipv4Cidr::new(Ipv4Address::UNSPECIFIED, 0));
    a.set_static_routes(&[(IpCidr::Ipv4(far), via), (default, via)]);
    let mut now = 0;
    let mut asked = |a: &mut Stack<End>, b: &mut Stack<End>, to: Ipv4Address| {
        a.link().sent.borrow_mut().clear();
        let pinger = Pinger::new(a, ping_memory(), 9).ok().unwrap();
        pinger.send(a, to, 1).unwrap();
        // Past smoltcp's second between two requests for one address.
        run(a, b, &mut now, 1_100);
        let sent = a.link().sent.borrow().clone();
        let arp = sent.iter().find(|f| f[12..14] == [8, 6]).expect("an ARP request").clone();
        // The memory comes back, so that the next pinger has it.
        drop(pinger.close(a));
        arp[38..42].to_vec()
    };
    assert_eq!(asked(&mut a, &mut b, Ipv4Address::new(192, 0, 2, 9)), [10, 0, 0, 2]);
    a.forget_neighbors();
    assert_eq!(asked(&mut a, &mut b, Ipv4Address::new(198, 51, 100, 1)), [10, 0, 0, 3]);
    a.set_static_routes(&[]);
    a.forget_neighbors();
    assert_eq!(asked(&mut a, &mut b, Ipv4Address::new(192, 0, 2, 9)), [10, 0, 0, 3]);
}
