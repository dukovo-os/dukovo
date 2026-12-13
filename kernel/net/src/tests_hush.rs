// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stack keeping a network space quiet (ADR 0958): nothing comes to its
//! quiet addresses and nothing goes from them, either way, until the hush
//! is lifted, and then a connection goes on by its retransmissions.

use smoltcp::iface::SocketHandle;
use smoltcp::socket::tcp;
use smoltcp::wire::IpAddress;

use crate::tests::{loopback, pair, tcp_memory};
use crate::{Hush, Ipv4Address, Ipv4Cidr, Link, Medium, Stack};

const A: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
const B: Ipv4Address = Ipv4Address::new(10, 0, 0, 2);

/// Polls both stacks, `step_ns` apart, `rounds` times.
fn run<L: Link, M: Link>(a: &mut Stack<L>, b: &mut Stack<M>, now: &mut u64, step_ns: u64) {
    for _ in 0..20 {
        *now += step_ns;
        a.poll(*now);
        b.poll(*now);
    }
}

fn tcp<L: Link>(stack: &mut Stack<L>, handle: SocketHandle) -> &mut tcp::Socket<'static> {
    stack.socket_mut::<tcp::Socket<'static>>(handle).unwrap()
}

/// What `handle` has to read, read.
fn read<L: Link>(stack: &mut Stack<L>, handle: SocketHandle) -> std::vec::Vec<u8> {
    let mut got = [0u8; 64];
    let len = tcp(stack, handle).recv_slice(&mut got).unwrap();
    got[..len].to_vec()
}

#[test]
fn a_quiet_address_hears_nothing_and_says_nothing_until_the_hush_is_lifted() {
    let (mut a, mut b) = pair();
    let server = b.add_socket(tcp_memory().socket()).ok().unwrap();
    tcp(&mut b, server).listen(7).unwrap();
    let client = a.add_socket(tcp_memory().socket()).ok().unwrap();
    a.connect(client, (B.into(), 7), None, 49152).unwrap();
    let mut now = 0;
    run(&mut a, &mut b, &mut now, 1_000_000);
    assert_eq!(tcp(&mut a, client).state(), tcp::State::Established);

    assert!(b.hush_mut().add(B.into()));
    tcp(&mut a, client).send_slice(b"hello").unwrap();
    tcp(&mut b, server).send_slice(b"pong").unwrap();
    run(&mut a, &mut b, &mut now, 100_000_000);
    assert_eq!(tcp(&mut b, server).recv_queue(), 0, "nothing comes to a quiet address");
    assert_eq!(tcp(&mut a, client).recv_queue(), 0, "nothing goes from one");

    b.hush_mut().remove(B.into());
    run(&mut a, &mut b, &mut now, 100_000_000);
    assert_eq!(read(&mut b, server), b"hello");
    assert_eq!(read(&mut a, client), b"pong");
}

#[test]
fn a_quiet_stack_sends_no_reset_for_a_socket_that_went() {
    let (mut a, mut b) = pair();
    let server = b.add_socket(tcp_memory().socket()).ok().unwrap();
    tcp(&mut b, server).listen(7).unwrap();
    let client = a.add_socket(tcp_memory().socket()).ok().unwrap();
    a.connect(client, (B.into(), 7), None, 49152).unwrap();
    let mut now = 0;
    run(&mut a, &mut b, &mut now, 1_000_000);

    b.hush_mut().set_all(true);
    // Aborted, its reset goes nowhere; taken out, what comes for it is
    // not answered with one either.
    tcp(&mut b, server).abort();
    run(&mut a, &mut b, &mut now, 1_000_000);
    assert_eq!(tcp(&mut a, client).state(), tcp::State::Established);
    b.remove_tcp(server).unwrap();
    tcp(&mut a, client).send_slice(b"anyone?").unwrap();
    run(&mut a, &mut b, &mut now, 100_000_000);
    assert_eq!(tcp(&mut a, client).state(), tcp::State::Established);
}

#[test]
fn a_quiet_address_on_a_loopback_link_leaves_the_others_be() {
    let mut lo = loopback();
    let (one, other) = (Ipv4Address::new(127, 0, 0, 1), Ipv4Address::new(10, 1, 0, 1));
    lo.configure(&[Ipv4Cidr::new(one, 8), Ipv4Cidr::new(other, 32)], None);
    let mut pairs = [one, other].map(|address| {
        let server = lo.add_socket(tcp_memory().socket()).ok().unwrap();
        tcp(&mut lo, server).listen((IpAddress::from(address), 80)).unwrap();
        let client = lo.add_socket(tcp_memory().socket()).ok().unwrap();
        lo.connect(client, (address.into(), 80), Some(address.into()), 49152).unwrap();
        (client, server)
    });
    let mut now = 1_000_000;
    lo.poll(now);
    for (client, _) in pairs {
        assert_eq!(tcp(&mut lo, client).state(), tcp::State::Established);
    }

    assert!(lo.hush_mut().add(one.into()));
    for (client, _) in &mut pairs {
        tcp(&mut lo, *client).send_slice(b"hello").unwrap();
    }
    now += 1_000_000;
    lo.poll(now);
    let [(_, quiet), (_, heard)] = pairs;
    assert_eq!(tcp(&mut lo, quiet).recv_queue(), 0);
    assert_eq!(read(&mut lo, heard), b"hello");

    lo.hush_mut().remove(one.into());
    for _ in 0..20 {
        now += 100_000_000;
        lo.poll(now);
    }
    assert_eq!(read(&mut lo, quiet), b"hello");
}

#[test]
fn a_hush_names_packets_by_their_addresses() {
    let mut hush = Hush::default();
    let packet = |from: [u8; 4], to: [u8; 4]| {
        let mut packet = [0u8; 20];
        packet[0] = 0x45;
        packet[12..16].copy_from_slice(&from);
        packet[16..20].copy_from_slice(&to);
        packet
    };
    let (from_b, to_b) =
        (packet([10, 0, 0, 2], [10, 0, 0, 1]), packet([10, 0, 0, 1], [10, 0, 0, 2]));
    let elsewhere = packet([10, 0, 0, 1], [10, 0, 0, 3]);
    assert!(!hush.is_on() && !hush.hushes(&to_b, Medium::Ip));
    assert!(hush.add(B.into()));
    assert!(hush.hushes(&from_b, Medium::Ip) && hush.hushes(&to_b, Medium::Ip));
    assert!(!hush.hushes(&elsewhere, Medium::Ip));
    // In an Ethernet frame, past a VLAN tag.
    let mut frame = std::vec![0u8; 18];
    frame[12..14].copy_from_slice(&[0x81, 0x00]);
    frame[16..18].copy_from_slice(&[0x08, 0x00]);
    frame.extend_from_slice(&to_b);
    assert!(hush.hushes(&frame, Medium::Ethernet));
    // An ARP frame names no address it keeps quiet.
    frame[16..18].copy_from_slice(&[0x08, 0x06]);
    assert!(!hush.hushes(&frame, Medium::Ethernet));
    // Room for eight, the same one once.
    assert!(hush.add(B.into()));
    for last in 3..10 {
        assert!(hush.add(Ipv4Address::new(10, 0, 0, last).into()));
    }
    assert!(!hush.add(A.into()));
    hush.set_all(true);
    assert!(hush.hushes(&elsewhere, Medium::Ip));
}
