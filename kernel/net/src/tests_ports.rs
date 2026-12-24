// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ports tables: each network's own, the machine's and every network
//! space's (ADR 0638), with the ports shared by reuse or by interface kept
//! to the tables they were taken in.

use std::sync::Arc;
use std::vec::Vec;

use radix_abi::network::EPHEMERAL_FIRST;

use crate::ports::{Held, Protocol, RANGES_MAX, Ranges, Reuse, Tables, Versions};

type Owner = Arc<Tables>;

fn tables() -> Owner {
    Arc::new(Tables::empty())
}

fn take(owner: &Owner, protocol: Protocol, versions: Versions, port: u16) -> Option<Held<Owner>> {
    Tables::take(owner.clone(), protocol, versions, port)
}

fn take_on(owner: &Owner, port: u16, device: u32, reuse: Reuse) -> Option<Held<Owner>> {
    Tables::take_on(owner.clone(), Protocol::Udp, Versions::Ipv4, port, device, reuse)
}

const REUSE_PORT: Reuse = Reuse { address: false, port: true };

#[test]
fn a_port_taken_in_one_table_is_free_in_another() {
    let (machine, space) = (tables(), tables());
    let held = take(&machine, Protocol::Tcp, Versions::Ipv4, 80).unwrap();
    assert_eq!(held.port(), 80);
    assert!(take(&machine, Protocol::Tcp, Versions::Ipv4, 80).is_none());
    let in_space = take(&space, Protocol::Tcp, Versions::Ipv4, 80).unwrap();
    assert_eq!(in_space.port(), 80);
    assert!(take(&space, Protocol::Tcp, Versions::Ipv4, 80).is_none());
}

#[test]
fn dropping_a_held_port_frees_it_in_its_own_table_alone() {
    let (machine, space) = (tables(), tables());
    let on_machine = take(&machine, Protocol::Tcp, Versions::Ipv4, 80).unwrap();
    let in_space = take(&space, Protocol::Tcp, Versions::Ipv4, 80).unwrap();
    drop(on_machine);
    assert!(take(&space, Protocol::Tcp, Versions::Ipv4, 80).is_none());
    let again = take(&machine, Protocol::Tcp, Versions::Ipv4, 80);
    assert!(again.is_some());
    drop(in_space);
    assert!(take(&space, Protocol::Tcp, Versions::Ipv4, 80).is_some());
}

#[test]
fn held_says_which_ports_a_socket_holds_in_these_tables() {
    let (machine, space) = (tables(), tables());
    let alone = take(&space, Protocol::Udp, Versions::Ipv4, 40_000).unwrap();
    let shared = take_on(&space, 5300, 0, REUSE_PORT).unwrap();
    assert!(space.held(Protocol::Udp, false, 40_000));
    assert!(space.held(Protocol::Udp, false, 5300));
    // Another protocol, another version, other tables: not held there.
    assert!(!space.held(Protocol::Tcp, false, 40_000));
    assert!(!space.held(Protocol::Udp, true, 40_000));
    assert!(!machine.held(Protocol::Udp, false, 40_000));
    drop((alone, shared));
    assert!(!space.held(Protocol::Udp, false, 40_000));
    assert!(!space.held(Protocol::Udp, false, 5300));
}

#[test]
fn a_held_port_keeps_its_tables_alive() {
    let space = tables();
    let held = take(&space, Protocol::Udp, Versions::Ipv6, 53).unwrap();
    assert_eq!(Arc::strong_count(&space), 2);
    drop(held);
    assert_eq!(Arc::strong_count(&space), 1);
}

#[test]
fn each_protocol_and_version_has_ports_of_its_own() {
    let space = tables();
    let kept: Vec<_> = [
        (Protocol::Tcp, Versions::Ipv4),
        (Protocol::Tcp, Versions::Ipv6),
        (Protocol::Udp, Versions::Ipv4),
        (Protocol::Udp, Versions::Ipv6),
        (Protocol::Ping, Versions::Ipv4),
        (Protocol::Ping, Versions::Ipv6),
    ]
    .into_iter()
    .map(|(protocol, versions)| take(&space, protocol, versions, 7).unwrap())
    .collect();
    assert_eq!(kept.len(), 6);
}

#[test]
fn a_port_of_both_versions_is_refused_while_either_is_held_and_leaves_the_other_free() {
    let space = tables();
    let v6 = take(&space, Protocol::Tcp, Versions::Ipv6, 22).unwrap();
    assert!(take(&space, Protocol::Tcp, Versions::Both, 22).is_none());
    // The IPv4 port the refused attempt took first went back.
    assert!(take(&space, Protocol::Tcp, Versions::Ipv4, 22).is_some());
    drop(v6);
    let both = take(&space, Protocol::Tcp, Versions::Both, 22).unwrap();
    assert!(take(&space, Protocol::Tcp, Versions::Ipv4, 22).is_none());
    assert!(take(&space, Protocol::Tcp, Versions::Ipv6, 22).is_none());
    drop(both);
    assert!(take(&space, Protocol::Tcp, Versions::Both, 22).is_some());
}

#[test]
fn port_zero_is_never_taken() {
    assert!(take(&tables(), Protocol::Tcp, Versions::Ipv4, 0).is_none());
}

#[test]
fn a_picked_port_is_from_the_kernels_range_and_held_in_its_table_alone() {
    let (machine, space) = (tables(), tables());
    let held = Tables::take_any(space.clone(), Protocol::Tcp, Versions::Both, Reuse::NONE).unwrap();
    assert!(u64::from(held.port()) >= EPHEMERAL_FIRST);
    assert!(take(&space, Protocol::Tcp, Versions::Ipv4, held.port()).is_none());
    assert!(take(&space, Protocol::Tcp, Versions::Ipv6, held.port()).is_none());
    assert!(take(&machine, Protocol::Tcp, Versions::Both, held.port()).is_some());
}

#[test]
fn a_table_with_every_picked_port_held_leaves_the_others_theirs() {
    let (machine, space) = (tables(), tables());
    for protocol in [Protocol::Tcp, Protocol::Udp] {
        let mut held = Vec::new();
        while let Some(port) =
            Tables::take_any(space.clone(), protocol, Versions::Ipv4, Reuse::NONE)
        {
            held.push(port);
        }
        assert_eq!(held.len() as u64, 65_536 - EPHEMERAL_FIRST);
        assert!(Tables::take_any(space.clone(), protocol, Versions::Ipv4, Reuse::NONE).is_none());
        assert!(Tables::take_any(machine.clone(), protocol, Versions::Ipv4, Reuse::NONE).is_some());
        // Ports below the range were never the kernel's to pick.
        assert!(take(&space, protocol, Versions::Ipv4, 80).is_some());
    }
}

#[test]
fn a_table_picks_from_the_range_it_was_given_and_the_others_keep_theirs() {
    let (machine, space) = (tables(), tables());
    assert_eq!(machine.range(), (EPHEMERAL_FIRST as u16, 65_535));
    assert!(space.set_range(32_768, 32_771));
    assert_eq!(space.range(), (32_768, 32_771));
    for protocol in [Protocol::Tcp, Protocol::Udp] {
        let held: Vec<_> = (0..4)
            .map(|_| {
                Tables::take_any(space.clone(), protocol, Versions::Ipv4, Reuse::NONE).unwrap()
            })
            .collect();
        let mut ports: Vec<u16> = held.iter().map(Held::port).collect();
        ports.sort_unstable();
        assert_eq!(ports, [32_768, 32_769, 32_770, 32_771]);
        assert!(Tables::take_any(space.clone(), protocol, Versions::Ipv4, Reuse::NONE).is_none());
        let other = Tables::take_any(machine.clone(), protocol, Versions::Ipv4, Reuse::NONE);
        assert!(u64::from(other.unwrap().port()) >= EPHEMERAL_FIRST);
    }
}

#[test]
fn a_range_that_is_not_ports_in_order_is_refused_and_changes_nothing() {
    let space = tables();
    assert!(!space.set_range(0, 10));
    assert!(!space.set_range(20, 10));
    assert_eq!(space.range(), (EPHEMERAL_FIRST as u16, 65_535));
    assert!(space.set_range(7, 7));
    let held = Tables::take_any(space.clone(), Protocol::Udp, Versions::Both, Reuse::NONE);
    assert_eq!(held.unwrap().port(), 7);
}

#[test]
fn datagram_sockets_that_reuse_a_port_share_it_within_their_table() {
    let space = tables();
    let first = take_on(&space, 5353, 0, REUSE_PORT).unwrap();
    let second = take_on(&space, 5353, 0, REUSE_PORT).unwrap();
    assert_eq!((first.port(), second.port()), (5353, 5353));
    assert!(take_on(&space, 5353, 0, Reuse::NONE).is_none());
    let address = Reuse { address: true, port: false };
    assert!(take_on(&space, 5353, 0, address).is_none());
}

#[test]
fn reuse_port_groups_do_not_cross_tables() {
    let (machine, space) = (tables(), tables());
    let _first = take_on(&machine, 5353, 0, REUSE_PORT).unwrap();
    let _second = take_on(&machine, 5353, 0, REUSE_PORT).unwrap();
    // The machine's group holds nothing of the space's: a socket there that
    // reuses nothing has the port to itself, and no other that reuses it
    // joins it.
    let alone = take_on(&space, 5353, 0, Reuse::NONE).unwrap();
    assert!(take_on(&space, 5353, 0, REUSE_PORT).is_none());
    assert!(take_on(&machine, 5353, 0, REUSE_PORT).is_some());
    drop(alone);
    assert!(take_on(&space, 5353, 0, REUSE_PORT).is_some());
}

#[test]
fn the_last_of_a_group_to_go_frees_the_port_in_its_own_table_alone() {
    let (machine, space) = (tables(), tables());
    let on_machine = [
        take_on(&machine, 5353, 0, REUSE_PORT).unwrap(),
        take_on(&machine, 5353, 0, REUSE_PORT).unwrap(),
    ];
    let in_space = [
        take_on(&space, 5353, 0, REUSE_PORT).unwrap(),
        take_on(&space, 5353, 0, REUSE_PORT).unwrap(),
    ];
    for held in on_machine {
        assert!(take_on(&machine, 5353, 0, Reuse::NONE).is_none());
        drop(held);
    }
    assert!(take_on(&machine, 5353, 0, Reuse::NONE).is_some());
    assert!(take_on(&space, 5353, 0, Reuse::NONE).is_none());
    drop(in_space);
    assert!(take_on(&space, 5353, 0, Reuse::NONE).is_some());
}

#[test]
fn sockets_bound_to_two_interfaces_share_a_port_in_each_table() {
    let (machine, space) = (tables(), tables());
    for owner in [&machine, &space] {
        let first = take_on(owner, 68, 2, Reuse::NONE).unwrap();
        assert!(first.shared());
        let _second = take_on(owner, 68, 3, Reuse::NONE).unwrap();
        // One on the same interface, or on none, is refused.
        assert!(take_on(owner, 68, 2, Reuse::NONE).is_none());
        assert!(take_on(owner, 68, 0, Reuse::NONE).is_none());
        drop(first);
        assert!(take_on(owner, 68, 3, Reuse::NONE).is_none());
        assert!(take_on(owner, 68, 2, Reuse::NONE).is_some());
    }
}

#[test]
fn a_holder_of_two_ranges_receives_on_each_and_on_no_port_beside_them() {
    // A service given port 80 and the ports from 8000 to 8099.
    let mut ranges = Ranges::of(80, 1);
    ranges.add(8000, 100);
    for port in [80, 8000, 8050, 8099] {
        assert!(ranges.has(port), "port {port}");
    }
    for port in [0, 79, 81, 443, 7999, 8100, u16::MAX] {
        assert!(!ranges.has(port), "port {port}");
    }
}

#[test]
fn every_port_is_one_range_and_an_empty_range_is_none() {
    let every = Ranges::of(0, 65_536);
    assert!(every.has(0) && every.has(u16::MAX));
    let none = Ranges::of(80, 0);
    assert_eq!(none, Ranges::NONE);
    assert!(!none.has(80));
    // A range that starts past the last port holds none.
    assert_eq!(Ranges::of(65_536, 1), Ranges::NONE);
}

#[test]
fn a_range_given_twice_is_kept_once_and_no_more_are_kept_than_a_program_has_slots() {
    let mut ranges = Ranges::of(80, 1);
    ranges.add(80, 1);
    let ports: Vec<u16> = (0..=RANGES_MAX as u16).map(|at| 1000 + at).collect();
    for &port in &ports {
        ranges.add(u64::from(port), 1);
    }
    // Port 80 and the first RANGES_MAX - 1 of the others.
    assert!(ranges.has(80));
    for &port in &ports[..RANGES_MAX - 1] {
        assert!(ranges.has(port), "port {port}");
    }
    for &port in &ports[RANGES_MAX - 1..] {
        assert!(!ranges.has(port), "port {port}");
    }
}

/// One network's sockets that share ports take no room from another's, and
/// find room for as many as they are.
#[test]
fn ports_shared_in_one_table_leave_room_in_another() {
    let (space, machine) = (tables(), tables());
    let held: Vec<_> =
        (0..500).map(|n| take_on(&space, 10_000 + n / 4, 0, REUSE_PORT).unwrap()).collect();
    let on_machine = take_on(&machine, 5353, 0, REUSE_PORT).unwrap();
    assert!(take_on(&machine, 5353, 0, REUSE_PORT).is_some());
    // Each is found again: the port is free when its last holder goes.
    drop(held);
    assert!((10_000..10_125).all(|port| !space.held(Protocol::Udp, false, port)));
    assert!(machine.held(Protocol::Udp, false, 5353));
    drop(on_machine);
    assert!(!machine.held(Protocol::Udp, false, 5353));
}

/// What is published on an address holds its port there alone: another
/// address may have it too, and no socket that would serve them all may.
#[test]
fn a_port_is_held_on_each_address_by_one() {
    let on = |owner: &Owner, address: &str| {
        Tables::take_at(owner.clone(), Protocol::Tcp, 8080, address.parse().unwrap())
    };
    let owner = tables();
    let first = on(&owner, "192.0.2.1").unwrap();
    let second = on(&owner, "127.0.0.1").unwrap();
    let ipv6 = on(&owner, "2001:db8::1").unwrap();
    assert!(on(&owner, "192.0.2.1").is_none());
    assert!(take(&owner, Protocol::Tcp, Versions::Ipv4, 8080).is_none());
    assert!(take(&owner, Protocol::Tcp, Versions::Both, 8080).is_none());
    drop((first, second));
    let every = take(&owner, Protocol::Tcp, Versions::Ipv4, 8080).unwrap();
    assert!(on(&owner, "127.0.0.1").is_none());
    assert!(on(&owner, "2001:db8::1").is_none());
    drop((every, ipv6));
    assert!(take(&owner, Protocol::Tcp, Versions::Both, 8080).is_some());
}
