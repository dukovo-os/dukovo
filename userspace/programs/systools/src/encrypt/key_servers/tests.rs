// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use netproto::cidr::Cidr;

use super::*;

fn card(name: &str, kind: Kind, mac: &str, address: Option<&str>) -> Interface {
    Interface {
        name: name.into(),
        kind,
        mac: mac.into(),
        carrier: true,
        addresses: address.and_then(Cidr::parse).into_iter().collect(),
        router: address.map(|_| Ipv4Addr::new(10, 0, 0, 1)),
        ..Interface::default()
    }
}

const SERVER: Ipv4Addr = Ipv4Addr::new(10, 0, 9, 9);

fn reached(interfaces: &[Interface], settings: &str) -> Result<Network, String> {
    let local = "10.0.0.5".parse().unwrap();
    way(interfaces, &netd::parse_settings(settings).0, local, SERVER, Vec::new())
}

#[test]
fn the_header_says_dhcp_or_the_fixed_address_of_the_card() {
    let cards = [card("net0", Kind::Card, "52:54:00:00:00:01", Some("10.0.0.5/24"))];
    let by_dhcp = reached(&cards, "").unwrap();
    assert_eq!((by_dhcp.card.as_str(), by_dhcp.address), ("52:54:00:00:00:01", None));
    let fixed = reached(&cards, "[net0]\naddress = 10.0.0.5/24\nrouter = 10.0.0.1\n").unwrap();
    let expected = (Cidr::parse("10.0.0.5/24").unwrap(), Some(Ipv4Addr::new(10, 0, 0, 1)));
    assert_eq!(fixed.address, Some(expected));
}

#[test]
fn a_bridge_gives_a_port_with_a_link_and_what_the_start_cannot_do_is_refused() {
    let ports = vec!["net0".to_owned(), "net1".to_owned()];
    let bridge = card(
        "br0",
        Kind::Bridge { ports: ports.clone() },
        "02:00:00:00:00:01",
        Some("10.0.0.5/24"),
    );
    let mut unplugged = card("net0", Kind::Card, "52:54:00:00:00:01", None);
    unplugged.carrier = false;
    let plugged = card("net1", Kind::Card, "52:54:00:00:00:02", None);
    let all = [bridge, unplugged, plugged.clone()];
    assert_eq!(reached(&all, "").unwrap().card, "52:54:00:00:00:02");

    let mut bond = card("bond0", Kind::Bond { ports }, "", Some("10.0.0.5/24"));
    bond.bonding = vec![("mode", "802.3ad".into())];
    assert!(reached(&[bond, plugged], "").unwrap_err().contains("LACP"));
    let tunnel = card("wg0", Kind::Tunnel, "", Some("10.0.0.5/24"));
    assert!(reached(&[tunnel], "").unwrap_err().contains("tunnel"));
    let own = [card("net0", Kind::Card, "52:54:00:00:00:01", Some("10.0.9.9/24"))];
    assert!(reached(&own, "").unwrap_err().contains("this computer"));
}

#[test]
fn only_names_that_the_start_can_ask_for_are_taken() {
    assert_eq!(start_address("10.0.0.2", &[]), Ok(Ipv4Addr::new(10, 0, 0, 2)));
    assert!(start_address("keys.LOCAL.", &[]).unwrap_err().contains("local network"));
    assert!(start_address("fd00::2", &[]).unwrap_err().contains("IPv4"));
    assert!(start_address("keys", &[]).unwrap_err().contains("no DNS server"));
    let resolv = "# netd\nnameserver 127.0.0.1\nnameserver 10.0.0.1\nsearch lan\n";
    assert_eq!(dns_servers(resolv), [IpAddr::from(Ipv4Addr::new(10, 0, 0, 1))]);
}

#[test]
fn a_server_is_warned_of_after_a_week_of_silence() {
    let now = 10 * SILENT;
    assert!(!server("a".into(), Some(now - SILENT + 1), now).silent);
    assert!(server("a".into(), Some(now - SILENT), now).silent);
    assert!(!server("a".into(), None, now).silent);
}
