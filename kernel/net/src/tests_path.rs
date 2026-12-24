// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TCP over a way that takes shorter packets than the interface: two ends
//! of a tunnel with a router between them, which drops what is too long
//! and says so.

use std::vec::Vec;

use smoltcp::iface::SocketHandle;
use smoltcp::socket::tcp;
use smoltcp::wire::{IpAddress, IpEndpoint, Ipv6Address, TcpSeqNumber};

use crate::path::{Reported, segment};
use crate::reports::TooLong;
use crate::tests::tcp_memory;
use crate::tests_reports::{icmp, icmpv6, ipv4, ipv6};
use crate::tests_tunnel::{Tun, tunnel};
use crate::{Ipv4Address, Stack};

const A: Ipv4Address = Ipv4Address::new(10, 9, 0, 1);
const B: Ipv4Address = Ipv4Address::new(10, 9, 0, 2);
const A6: Ipv6Address = Ipv6Address::new(0xfd09, 0, 0, 0, 0, 0, 0, 1);
const B6: Ipv6Address = Ipv6Address::new(0xfd09, 0, 0, 0, 0, 0, 0, 2);

/// The router's error about `packet`, from a to b, that says the way takes
/// `mtu`, with `off` added to the sequence number it quotes.
fn too_long(packet: &[u8], mtu: u32, off: u32) -> Vec<u8> {
    let v6 = packet[0] >> 4 == 6;
    let header = if v6 { 40 } else { 20 };
    // The least a router quotes: 8 bytes of what the packet carried.
    let mut quote = packet[..header + 8].to_vec();
    let at = header + 4;
    let sequence = u32::from_be_bytes(quote[at..at + 4].try_into().unwrap());
    quote[at..at + 4].copy_from_slice(&sequence.wrapping_add(off).to_be_bytes());
    let word = mtu.to_be_bytes();
    if v6 {
        ipv6(B6, A6, 58, 64, &icmpv6(B6, A6, 2, word, &quote))
    } else {
        ipv4(B.octets(), A.octets(), 1, 64, &icmp(3, 4, word, &quote))
    }
}

/// The two ends of a tunnel with a connection from a to b over it, by IPv6
/// if `v6`, with their sockets.
fn connected(v6: bool) -> (Stack<Tun>, Stack<Tun>, SocketHandle, SocketHandle) {
    let (mut a, mut b) = tunnel();
    let server = b.add_socket(tcp_memory().socket()).ok().unwrap();
    b.socket_mut::<tcp::Socket<'static>>(server).unwrap().listen(8080).unwrap();
    let client = a.add_socket(tcp_memory().socket()).ok().unwrap();
    let to: IpAddress = if v6 { B6.into() } else { B.into() };
    a.connect(client, (to, 8080), None, 49152).unwrap();
    for now in 1..5 {
        a.poll(now * 1_000_000);
        b.poll(now * 1_000_000);
    }
    let state = a.socket_mut::<tcp::Socket<'static>>(client).unwrap().state();
    assert_eq!(state, tcp::State::Established);
    (a, b, client, server)
}

/// Sends 40 KB from a to b by a router that takes packets of `takes`
/// bytes and answers a longer one with `answer`'s error. Returns what
/// came within 100 ms, less than any timeout to send again, and the
/// longest packet that got through.
fn carry(v6: bool, takes: usize, answer: impl Fn(&[u8]) -> Vec<u8>) -> (Vec<u8>, usize) {
    let (mut a, mut b, client, server) = connected(v6);
    let bytes: Vec<u8> = (0..40_000u32).map(|n| (n % 251) as u8).collect();
    let (mut sent, mut got, mut longest) = (0, Vec::new(), 0);
    for step in 0..100 {
        let now = 10_000_000 + step * 1_000_000;
        let socket = a.socket_mut::<tcp::Socket<'static>>(client).unwrap();
        sent += socket.send_slice(&bytes[sent..]).unwrap();
        a.poll(now);
        let packets: Vec<Vec<u8>> = b.link().inbox.borrow_mut().drain(..).collect();
        for packet in packets {
            if packet.len() > takes {
                a.link().inbox.borrow_mut().push_back(answer(&packet));
            } else {
                longest = longest.max(packet.len());
                b.link().inbox.borrow_mut().push_back(packet);
            }
        }
        b.poll(now);
        let mut buffer = [0; 4096];
        let socket = b.socket_mut::<tcp::Socket<'static>>(server).unwrap();
        let len = socket.recv_slice(&mut buffer).unwrap();
        got.extend_from_slice(&buffer[..len]);
        b.poll(now);
    }
    assert_eq!(got, bytes[..got.len()], "in order, and as it was sent");
    (got, longest)
}

#[test]
fn a_connection_sends_what_its_way_takes_once_a_router_says_so() {
    for v6 in [false, true] {
        let (got, longest) = carry(v6, 1300, |packet| too_long(packet, 1300, 0));
        assert_eq!((got.len(), longest), (40_000, 1300), "IPv6 {v6}");
    }
}

#[test]
fn a_router_that_names_no_mtu_or_too_small_a_one_gets_the_least_there_is() {
    for named in [0, 68] {
        let (got, longest) = carry(false, 576, |packet| too_long(packet, named, 0));
        assert_eq!((got.len(), longest), (40_000, 576), "{named}");
    }
    // IPv6 has none below 1280, so that a report of one is no router's.
    let (got, _) = carry(true, 1280, |packet| too_long(packet, 1000, 0));
    assert!(got.is_empty());
}

#[test]
fn an_error_about_no_segment_under_way_changes_nothing() {
    for v6 in [false, true] {
        for off in [10_000, 0x8000_0000, 0u32.wrapping_sub(10_000)] {
            let (got, _) = carry(v6, 1300, |packet| too_long(packet, 1300, off));
            assert!(got.is_empty(), "IPv6 {v6}, {off}");
        }
    }
}

#[test]
fn an_error_that_names_the_interfaces_own_mtu_is_not_believed() {
    let from = |local: IpAddress| TooLong {
        local: IpEndpoint::new(local, 49152),
        remote: IpEndpoint::new(B.into(), 8080),
        sequence: TcpSeqNumber(7),
        mtu: 1500,
    };
    assert_eq!(segment(&from(A.into()), 1500), None);
    assert_eq!(segment(&from(A.into()), 9000), Some(1460));
    assert_eq!(segment(&from(A6.into()), 9000), Some(1440));
    // An interface that itself sends no longer packets than the least.
    let least = TooLong { mtu: 0, ..from(A.into()) };
    assert_eq!(segment(&least, 576), None);
}

#[test]
fn a_poll_keeps_one_report_for_each_connection() {
    let reported = Reported::default();
    let report = |port, sequence| TooLong {
        local: IpEndpoint::new(A.into(), port),
        remote: IpEndpoint::new(B.into(), 8080),
        sequence: TcpSeqNumber(sequence),
        mtu: 1300,
    };
    for sequence in 0..10 {
        reported.keep(report(1, sequence));
    }
    for port in 2..20 {
        reported.keep(report(port, 0));
    }
    let kept: Vec<TooLong> = reported.take().collect();
    assert_eq!(kept.len(), 8);
    assert_eq!(kept[..2], [report(1, 9), report(2, 0)]);
    assert_eq!(reported.take().count(), 0);
}
