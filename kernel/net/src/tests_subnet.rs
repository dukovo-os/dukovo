// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A network space's routes, and the addresses it takes on a segment
//! (ADR 0638): where a packet to each kind of address goes, in IPv4 and
//! IPv6, and which host a member gets.

use std::collections::HashSet;

use smoltcp::socket::{tcp, udp};
use smoltcp::wire::{IpEndpoint, IpListenEndpoint};

use crate::subnet::{
    Choice, GatewayWay, MEMBERS_MAX, Prefixes, RESOLVER, Route, carried, choose_v4, choose_v6,
    gateway_way, on_segment, own_on_segment, route,
};
use crate::tests::{tcp_memory, udp_memory};
use crate::{IpAddress, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};

const fn v4(a: u8, b: u8, c: u8, d: u8) -> Ipv4Address {
    Ipv4Address::new(a, b, c, d)
}

fn v6(last: u16) -> Ipv6Address {
    Ipv6Address::new(0xfd00, 0x88, 0, 0, 0, 0, 0, last)
}

fn ip4(a: u8, b: u8, c: u8, d: u8) -> IpAddress {
    IpAddress::Ipv4(v4(a, b, c, d))
}

fn ip6(last: u16) -> IpAddress {
    IpAddress::Ipv6(v6(last))
}

/// Space routes with the member's own addresses at 10.88.0.2 and
/// fd00:88::2.
fn routed(to: IpAddress, segment: Option<&Prefixes>) -> Route {
    route(to, |address| address == ip4(10, 88, 0, 2) || address == ip6(2), segment)
}

#[test]
fn the_default_segment_is_podmans_with_the_gateway_first() {
    let prefixes = Prefixes::DEFAULT;
    assert_eq!(prefixes.v4(), Ipv4Cidr::new(v4(10, 88, 0, 0), 16));
    assert_eq!(prefixes.v6(), Ipv6Cidr::new(v6(0), 64));
    assert_eq!(prefixes.gateway_v4(), v4(10, 88, 0, 1));
    assert_eq!(prefixes.gateway_v6(), v6(1));
    assert_eq!(prefixes.gateway_for(ip4(1, 2, 3, 4)), ip4(10, 88, 0, 1));
    assert_eq!(prefixes.gateway_for(ip6(9)), ip6(1));
}

#[test]
fn prefixes_have_their_host_bits_cleared() {
    let given = Ipv4Cidr::new(v4(192, 168, 7, 99), 24);
    let given6 = Ipv6Cidr::new(Ipv6Address::new(0xfd12, 0x3456, 0, 7, 0, 0, 0, 0x42), 64);
    let prefixes = Prefixes::new(given, given6).unwrap();
    assert_eq!(prefixes.v4(), Ipv4Cidr::new(v4(192, 168, 7, 0), 24));
    assert_eq!(prefixes.v6().address(), Ipv6Address::new(0xfd12, 0x3456, 0, 7, 0, 0, 0, 0));
    assert_eq!(prefixes.gateway_v4(), v4(192, 168, 7, 1));
    assert_eq!(prefixes.gateway_v6(), Ipv6Address::new(0xfd12, 0x3456, 0, 7, 0, 0, 0, 1));
}

#[test]
fn a_prefix_with_no_room_for_the_gateway_and_a_member_is_refused() {
    let ok6 = Prefixes::DEFAULT.v6();
    for len in [0, 31, 32] {
        assert!(Prefixes::new(Ipv4Cidr::new(v4(10, 1, 0, 0), len), ok6).is_none(), "/{len}");
    }
    assert!(Prefixes::new(Ipv4Cidr::new(v4(10, 1, 0, 0), 30), ok6).is_some());
    assert!(Prefixes::new(Ipv4Cidr::new(v4(10, 1, 0, 0), 1), ok6).is_some());
    let ok4 = Prefixes::DEFAULT.v4();
    for len in [0, 127, 128] {
        assert!(Prefixes::new(ok4, Ipv6Cidr::new(v6(0), len)).is_none(), "/{len}");
    }
    assert!(Prefixes::new(ok4, Ipv6Cidr::new(v6(0), 126)).is_some());
}

#[test]
fn a_prefix_that_is_no_network_for_members_is_refused() {
    let ok6 = Prefixes::DEFAULT.v6();
    for address in [v4(127, 0, 0, 0), v4(224, 0, 0, 0), v4(0, 0, 0, 0)] {
        assert!(Prefixes::new(Ipv4Cidr::new(address, 16), ok6).is_none(), "{address}");
    }
    let ok4 = Prefixes::DEFAULT.v4();
    for address in [
        Ipv6Address::LOCALHOST,
        Ipv6Address::UNSPECIFIED,
        Ipv6Address::new(0xff02, 0, 0, 0, 0, 0, 0, 0),
    ] {
        assert!(Prefixes::new(ok4, Ipv6Cidr::new(address, 64)).is_none(), "{address}");
    }
}

#[test]
fn a_space_on_no_segment_has_its_loopback_and_nothing_else() {
    assert_eq!(routed(ip4(127, 0, 0, 1), None), Route::Loopback);
    assert_eq!(routed(ip4(127, 0, 0, 53), None), Route::Loopback);
    assert_eq!(routed(IpAddress::Ipv6(Ipv6Address::LOCALHOST), None), Route::Loopback);
    // Its address is its own, on a segment or not.
    assert_eq!(routed(ip4(10, 88, 0, 2), None), Route::Loopback);
    assert_eq!(routed(ip6(2), None), Route::Loopback);
    // The rest has no way out of it: the caller has it unreachable.
    assert_eq!(routed(ip4(10, 88, 0, 3), None), Route::Outside);
    assert_eq!(routed(ip4(10, 88, 0, 1), None), Route::Outside);
    assert_eq!(routed(ip6(3), None), Route::Outside);
}

#[test]
fn a_packet_on_a_segment_goes_loopback_segment_gateway_or_outside_in_ipv4() {
    let prefixes = Prefixes::DEFAULT;
    let on = Some(&prefixes);
    assert_eq!(routed(ip4(127, 0, 0, 1), on), Route::Loopback);
    assert_eq!(routed(ip4(127, 1, 2, 3), on), Route::Loopback);
    assert_eq!(routed(ip4(10, 88, 0, 2), on), Route::Loopback);
    assert_eq!(routed(ip4(10, 88, 0, 3), on), Route::Segment);
    assert_eq!(routed(ip4(10, 88, 255, 254), on), Route::Segment);
    assert_eq!(routed(ip4(10, 88, 0, 1), on), Route::Gateway);
    assert_eq!(routed(ip4(10, 89, 0, 3), on), Route::Outside);
    assert_eq!(routed(ip4(10, 0, 2, 2), on), Route::Outside);
    assert_eq!(routed(ip4(8, 8, 8, 8), on), Route::Outside);
}

#[test]
fn a_packet_on_a_segment_goes_loopback_segment_gateway_or_outside_in_ipv6() {
    let prefixes = Prefixes::DEFAULT;
    let on = Some(&prefixes);
    assert_eq!(routed(IpAddress::Ipv6(Ipv6Address::LOCALHOST), on), Route::Loopback);
    assert_eq!(routed(ip6(2), on), Route::Loopback);
    assert_eq!(routed(ip6(3), on), Route::Segment);
    assert_eq!(routed(ip6(1), on), Route::Gateway);
    let outside = IpAddress::Ipv6(Ipv6Address::new(0xfd00, 0x89, 0, 0, 0, 0, 0, 3));
    assert_eq!(routed(outside, on), Route::Outside);
    let global = IpAddress::Ipv6(Ipv6Address::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1));
    assert_eq!(routed(global, on), Route::Outside);
}

#[test]
fn a_segment_of_another_prefix_routes_by_that_prefix() {
    let prefixes = Prefixes::new(
        Ipv4Cidr::new(v4(192, 168, 7, 0), 24),
        Ipv6Cidr::new(Ipv6Address::new(0xfd12, 0, 0, 0, 0, 0, 0, 0), 64),
    )
    .unwrap();
    let on = Some(&prefixes);
    assert_eq!(routed(ip4(192, 168, 7, 1), on), Route::Gateway);
    assert_eq!(routed(ip4(192, 168, 7, 9), on), Route::Segment);
    // The default segment's addresses are the machine's to reach now.
    assert_eq!(routed(ip4(10, 88, 0, 3), on), Route::Outside);
}

#[test]
fn the_first_member_takes_the_host_after_the_gateway() {
    let prefix = Prefixes::DEFAULT.v4();
    assert_eq!(choose_v4(prefix, None, |_| false), Ok(v4(10, 88, 0, 2)));
    let prefix = Prefixes::DEFAULT.v6();
    assert_eq!(choose_v6(prefix, None, |_| false), Ok(v6(2)));
}

#[test]
fn each_member_takes_the_next_free_host() {
    let prefix = Prefixes::DEFAULT.v4();
    let mut held: HashSet<Ipv4Address> = HashSet::new();
    // A segment holds as many members as a Linux bridge has ports.
    assert_eq!(MEMBERS_MAX, 1024);
    for expected in 2..2 + MEMBERS_MAX as u32 {
        let address = choose_v4(prefix, None, |a| held.contains(&a)).unwrap();
        let [_, _, third, fourth] = expected.to_be_bytes();
        assert_eq!(address, v4(10, 88, third, fourth));
        held.insert(address);
    }
    // One that left leaves its host to the next.
    held.remove(&v4(10, 88, 0, 4));
    assert_eq!(choose_v4(prefix, None, |a| held.contains(&a)), Ok(v4(10, 88, 0, 4)));
}

#[test]
fn each_member_takes_the_next_free_host_in_ipv6() {
    let prefix = Prefixes::DEFAULT.v6();
    let mut held: HashSet<Ipv6Address> = HashSet::new();
    for expected in 2..2 + MEMBERS_MAX as u16 {
        let address = choose_v6(prefix, None, |a| held.contains(&a)).unwrap();
        assert_eq!(address, v6(expected));
        held.insert(address);
    }
    held.remove(&v6(3));
    assert_eq!(choose_v6(prefix, None, |a| held.contains(&a)), Ok(v6(3)));
    // With every one of the most members in, the next host is still found.
    held.insert(v6(3));
    assert_eq!(choose_v6(prefix, None, |a| held.contains(&a)), Ok(v6(2 + MEMBERS_MAX as u16)));
}

#[test]
fn a_member_is_bound_to_its_own_addresses_and_no_others() {
    let (mine4, mine6) = (v4(10, 88, 0, 2), v6(2));
    // Its own two.
    assert!(own_on_segment(IpAddress::Ipv4(mine4), mine4, mine6));
    assert!(own_on_segment(IpAddress::Ipv6(mine6), mine4, mine6));
    // Another member's, in either version of IP.
    assert!(!own_on_segment(ip4(10, 88, 0, 3), mine4, mine6));
    assert!(!own_on_segment(ip6(3), mine4, mine6));
    // The gateway's, the network's and the broadcast address of the prefix.
    assert!(!own_on_segment(ip4(10, 88, 0, 1), mine4, mine6));
    assert!(!own_on_segment(ip6(1), mine4, mine6));
    assert!(!own_on_segment(ip4(10, 88, 0, 0), mine4, mine6));
    assert!(!own_on_segment(ip4(10, 88, 255, 255), mine4, mine6));
    // A loopback address, and an address of the other version made of its host bits.
    assert!(!own_on_segment(ip4(127, 0, 0, 1), mine4, mine6));
    assert!(!own_on_segment(IpAddress::Ipv6(Ipv6Address::LOCALHOST), mine4, mine6));
    assert!(!own_on_segment(IpAddress::Ipv6(Ipv6Address::UNSPECIFIED), mine4, mine6));
}

#[test]
fn the_gateway_is_never_handed_out() {
    let prefix = Prefixes::DEFAULT.v4();
    assert_eq!(choose_v4(prefix, Some(v4(10, 88, 0, 1)), |_| false), Err(Choice::Occupied));
    let prefix = Prefixes::DEFAULT.v6();
    assert_eq!(choose_v6(prefix, Some(v6(1)), |_| false), Err(Choice::Occupied));
    // The first host after it is the first member's, even in the smallest prefix.
    let small = Ipv4Cidr::new(v4(10, 1, 0, 0), 30);
    assert_eq!(choose_v4(small, None, |_| false), Ok(v4(10, 1, 0, 2)));
}

#[test]
fn an_address_asked_for_is_given_if_it_is_free_and_occupied_if_it_is_not() {
    let prefix = Prefixes::DEFAULT.v4();
    let taken = |a: Ipv4Address| a == v4(10, 88, 0, 9);
    assert_eq!(choose_v4(prefix, Some(v4(10, 88, 3, 7)), taken), Ok(v4(10, 88, 3, 7)));
    assert_eq!(choose_v4(prefix, Some(v4(10, 88, 0, 9)), taken), Err(Choice::Occupied));
    let prefix = Prefixes::DEFAULT.v6();
    let taken = |a: Ipv6Address| a == v6(9);
    assert_eq!(choose_v6(prefix, Some(v6(0x77)), taken), Ok(v6(0x77)));
    assert_eq!(choose_v6(prefix, Some(v6(9)), taken), Err(Choice::Occupied));
}

#[test]
fn an_address_asked_for_must_be_a_host_of_the_prefix() {
    let prefix = Prefixes::DEFAULT.v4();
    for address in [v4(10, 88, 0, 0), v4(10, 88, 255, 255), v4(10, 89, 0, 5), v4(192, 168, 0, 5)] {
        assert_eq!(choose_v4(prefix, Some(address), |_| false), Err(Choice::Outside), "{address}");
    }
    assert_eq!(choose_v4(prefix, Some(v4(10, 88, 255, 254)), |_| false), Ok(v4(10, 88, 255, 254)));
    let prefix = Prefixes::DEFAULT.v6();
    for address in [v6(0), Ipv6Address::new(0xfd00, 0x89, 0, 0, 0, 0, 0, 5)] {
        assert_eq!(choose_v6(prefix, Some(address), |_| false), Err(Choice::Outside), "{address}");
    }
}

#[test]
fn a_prefix_with_every_host_taken_has_no_room() {
    // 10.1.0.0/30: the gateway at .1, one member at .2.
    let small = Ipv4Cidr::new(v4(10, 1, 0, 0), 30);
    assert_eq!(choose_v4(small, None, |a| a == v4(10, 1, 0, 2)), Err(Choice::NoRoom));
    // 10.1.0.0/29: .1 the gateway, .2 to .6.
    let eight = Ipv4Cidr::new(v4(10, 1, 0, 0), 29);
    let held: HashSet<Ipv4Address> = (2..=6).map(|d| v4(10, 1, 0, d)).collect();
    assert_eq!(choose_v4(eight, None, |a| held.contains(&a)), Err(Choice::NoRoom));
    assert_eq!(choose_v4(eight, Some(v4(10, 1, 0, 7)), |_| false), Err(Choice::Outside));
    // The IPv6 /126: ::1 the gateway, ::2 and ::3.
    let small = Ipv6Cidr::new(v6(0), 126);
    assert_eq!(choose_v6(small, None, |a| a == v6(2) || a == v6(3)), Err(Choice::NoRoom));
    assert_eq!(choose_v6(small, None, |a| a == v6(2)), Ok(v6(3)));
}

#[test]
fn the_gateway_carries_port_53_to_the_resolver_and_the_rest_to_the_card() {
    let (card4, card6) = (v4(10, 0, 2, 15), Ipv6Address::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 5));
    for v6 in [false, true] {
        assert_eq!(carried(53, v6, Some(card4), Some(card6)), Some(IpAddress::Ipv4(RESOLVER)));
        assert_eq!(carried(53, v6, None, None), Some(IpAddress::Ipv4(RESOLVER)));
    }
    assert_eq!(carried(8080, false, Some(card4), Some(card6)), Some(IpAddress::Ipv4(card4)));
    assert_eq!(carried(8080, true, Some(card4), Some(card6)), Some(IpAddress::Ipv6(card6)));
    // A ping has no port.
    assert_eq!(carried(0, false, Some(card4), None), Some(IpAddress::Ipv4(card4)));
}

#[test]
fn port_53_to_the_gateway_of_a_segment_with_a_name_server_stays_on_the_segment() {
    assert_eq!(gateway_way(53, || true), GatewayWay::Segment);
}

#[test]
fn port_53_to_the_gateway_of_a_segment_with_no_name_server_is_carried() {
    assert_eq!(gateway_way(53, || false), GatewayWay::Carried);
}

#[test]
fn any_other_port_of_the_gateway_is_carried_without_asking_for_a_name_server() {
    // A ping has port 0.
    for port in [0, 80, 853, 5353, 8053] {
        let asked = || panic!("port {port} asked whether the segment has a name server");
        assert_eq!(gateway_way(port, asked), GatewayWay::Carried, "port {port}");
    }
}

#[test]
fn a_name_server_is_on_the_segment_at_port_53_alone() {
    assert!(on_segment(53, true));
    // A socket that is not bound has port 0.
    for port in [0, 80, 853, 5353, 8053] {
        assert!(!on_segment(port, true), "port {port}");
    }
}

#[test]
fn a_member_is_on_the_segment_at_every_port() {
    for port in [0, 53, 80, 8053] {
        assert!(on_segment(port, false), "port {port}");
    }
}

#[test]
fn the_gateway_has_nowhere_to_carry_to_when_the_machine_has_no_address() {
    let card4 = v4(10, 0, 2, 15);
    assert_eq!(carried(80, false, None, Some(Ipv6Address::LOCALHOST)), None);
    assert_eq!(carried(80, true, Some(card4), None), None);
}

/// A segment's stack as the kernel makes it: the gateway's two addresses
/// of the prefixes and no others, taking every packet as its own.
fn segment_stack() -> crate::Stack<crate::Loopback> {
    let prefixes = Prefixes::DEFAULT;
    let mut stack = crate::tests::loopback();
    stack.set_ipv4_addresses(&[Ipv4Cidr::new(prefixes.gateway_v4(), prefixes.v4().prefix_len())]);
    stack.set_ipv6_addresses(&[Ipv6Cidr::new(prefixes.gateway_v6(), prefixes.v6().prefix_len())]);
    stack.set_any_ip(true);
    stack
}

/// Polls `stack` for a while, as a sender and a timer thread would.
fn run(stack: &mut crate::Stack<crate::Loopback>) {
    for round in 1..=8u64 {
        stack.poll(round * 1_000_000);
    }
}

/// Makes a TCP socket on `stack` that listens at `at`, port 80, and one
/// that connects from `from` to `to`, port 80; the state of each.
fn connection(
    stack: &mut crate::Stack<crate::Loopback>,
    at: IpAddress,
    from: IpAddress,
    to: IpAddress,
) -> (tcp::State, tcp::State) {
    let listener = stack.add_socket(tcp_memory().socket()).ok().unwrap();
    let on = IpListenEndpoint { addr: Some(at), port: 80 };
    stack.socket_mut::<tcp::Socket<'static>>(listener).unwrap().listen(on).unwrap();
    let client = stack.add_socket(tcp_memory().socket()).ok().unwrap();
    stack.connect(client, (to, 80), Some(from), 49152).unwrap();
    run(stack);
    (
        stack.socket_mut::<tcp::Socket<'static>>(listener).unwrap().state(),
        stack.socket_mut::<tcp::Socket<'static>>(client).unwrap().state(),
    )
}

#[test]
fn a_segment_stack_that_holds_only_the_gateway_carries_a_member_to_another() {
    // The gateway is all it holds, and the members' addresses are on the
    // prefix.
    let mut stack = segment_stack();
    assert!(stack.ipv4_addresses().eq([Ipv4Cidr::new(v4(10, 88, 0, 1), 16)]));
    assert!(stack.ipv6_addresses().eq([Ipv6Cidr::new(v6(1), 64)]));
    let (served, client) =
        connection(&mut stack, ip4(10, 88, 0, 3), ip4(10, 88, 0, 2), ip4(10, 88, 0, 3));
    assert_eq!((served, client), (tcp::State::Established, tcp::State::Established));
    let mut stack = segment_stack();
    let (served, client) = connection(&mut stack, ip6(3), ip6(2), ip6(3));
    assert_eq!((served, client), (tcp::State::Established, tcp::State::Established));
}

#[test]
fn a_socket_bound_to_a_member_takes_the_packets_of_that_member_alone() {
    // A listener at another member's address does not take what goes to a
    // third's: the connection is refused, in either version of IP.
    let mut stack = segment_stack();
    let (served, client) =
        connection(&mut stack, ip4(10, 88, 0, 4), ip4(10, 88, 0, 2), ip4(10, 88, 0, 3));
    assert_eq!((served, client), (tcp::State::Listen, tcp::State::Closed));
    let mut stack = segment_stack();
    let (served, client) = connection(&mut stack, ip6(4), ip6(2), ip6(3));
    assert_eq!((served, client), (tcp::State::Listen, tcp::State::Closed));
}

#[test]
fn an_address_no_member_holds_is_refused_not_taken_by_the_gateway() {
    // The gateway's own sockets are not those of the members: a listener at
    // the gateway's address does not take the connection to a member's.
    let mut stack = segment_stack();
    let (served, client) =
        connection(&mut stack, ip4(10, 88, 0, 1), ip4(10, 88, 0, 2), ip4(10, 88, 0, 9));
    assert_eq!((served, client), (tcp::State::Listen, tcp::State::Closed));
}

#[test]
fn without_any_ip_a_stack_takes_only_the_addresses_it_holds() {
    // Why a segment's stack is set to take every address: holding the
    // gateway's alone, it would drop what goes to a member.
    let mut stack = segment_stack();
    stack.set_any_ip(false);
    let (served, client) =
        connection(&mut stack, ip4(10, 88, 0, 3), ip4(10, 88, 0, 2), ip4(10, 88, 0, 3));
    assert_ne!((served, client), (tcp::State::Established, tcp::State::Established));
}

/// A UDP socket on `stack` bound to `at`, port `port`: its handle.
fn udp_bound(
    stack: &mut crate::Stack<crate::Loopback>,
    at: IpAddress,
    port: u16,
) -> smoltcp::iface::SocketHandle {
    let socket = stack.add_socket(udp_memory().socket()).ok().unwrap();
    let on = IpListenEndpoint { addr: Some(at), port };
    stack.socket_mut::<udp::Socket<'static>>(socket).unwrap().bind(on).unwrap();
    socket
}

/// Sends `payload` on `stack`'s socket `on` from `from` to `to`, then lets
/// the stack carry it.
fn send_udp(
    stack: &mut crate::Stack<crate::Loopback>,
    on: smoltcp::iface::SocketHandle,
    payload: &[u8],
    from: IpAddress,
    to: IpEndpoint,
) {
    let meta = udp::UdpMetadata { local_address: Some(from), ..to.into() };
    stack.socket_mut::<udp::Socket<'static>>(on).unwrap().send_slice(payload, meta).unwrap();
    run(stack);
}

/// What `stack`'s socket `on` received: its payload, where it came from and
/// the address it was sent to.
fn received_udp(
    stack: &mut crate::Stack<crate::Loopback>,
    on: smoltcp::iface::SocketHandle,
) -> (Vec<u8>, IpEndpoint, Option<IpAddress>) {
    let socket = stack.socket_mut::<udp::Socket<'static>>(on).unwrap();
    let (data, meta) = socket.recv().unwrap();
    (data.to_vec(), meta.endpoint, meta.local_address)
}

#[test]
fn a_name_server_at_the_gateway_answers_a_member_from_the_gateways_address() {
    // The name server's socket on any address is on the segment at its
    // place's address there, which is the gateway's, and it sends from it;
    // a member's socket is at the member's own address. The answer comes
    // from the gateway's port 53, so that a member's socket connected there
    // takes it.
    for (gateway, member) in [(ip4(10, 88, 0, 1), ip4(10, 88, 0, 2)), (ip6(1), ip6(2))] {
        let mut stack = segment_stack();
        let server = udp_bound(&mut stack, gateway, 53);
        let client = udp_bound(&mut stack, member, 40000);
        send_udp(&mut stack, client, b"question", member, IpEndpoint::new(gateway, 53));
        let (question, asker, at) = received_udp(&mut stack, server);
        assert_eq!(question, b"question");
        assert_eq!((asker, at), (IpEndpoint::new(member, 40000), Some(gateway)));
        send_udp(&mut stack, server, b"answer", gateway, asker);
        let (answer, from, to) = received_udp(&mut stack, client);
        assert_eq!(answer, b"answer");
        assert_eq!((from, to), (IpEndpoint::new(gateway, 53), Some(member)));
        // And a member's connection to the gateway's address reaches a
        // listener of the name server's there.
        let (served, client) = connection(&mut stack, gateway, member, gateway);
        assert_eq!((served, client), (tcp::State::Established, tcp::State::Established));
    }
}
