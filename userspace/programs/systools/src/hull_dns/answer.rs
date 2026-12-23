// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the name server of one network says to a question, from the
//! containers every network's file lists.
//!
//! A container is on one or more networks, and the name server of each
//! gives a name the addresses its container has on the networks it shares
//! with the one that asks, found by the asker's source address, as
//! aardvark-dns does: a container on network `a` alone does not resolve one
//! on `b` alone, and one on both resolves each by the address on the
//! network they share. A question from an address that no file lists is
//! answered from the server's own network. The names of the containers on
//! the networks that are shared are answered here, with the addresses the
//! files give and a time to live of [`TTL`]: a name with or without
//! `.dns.podman`, in any case. The names of a container are given for its
//! address, as aardvark-dns gives them (see [`Zone::decide`]). A name that
//! no shared network holds goes, as every other question does, to the
//! servers the container that asks names, or else those its networks do,
//! and without any, to the machine's resolver; but a name below
//! `.dns.podman` is answered here alone, and is no name if no shared
//! network holds it. An internal network has no way out, so no question of
//! a container on internal networks alone is passed on, whichever server it
//! asks; one that is on another network too has that one's way out, and as
//! a resolver may ask any of its servers, each gives it the same answer.
//! LAN networks have no file, so no name server and no names.

use std::collections::HashMap;
use std::net::IpAddr;

use netproto::dns::{self, Question};

use super::files::Network;

/// How long a name's addresses given here may be kept.
pub const TTL: u32 = 60;

/// How long the names given for an address may be kept: not at all, as
/// aardvark-dns says of them.
const PTR_TTL: u32 = 0;

/// The search domain every name is also known by.
pub const SEARCH_DOMAIN: &str = "dns.podman";

/// What to do with a query.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Answer it with these bytes.
    Reply(Vec<u8>),
    /// Ask the servers, in order, and give their answer; none for the
    /// machine's resolver.
    Forward(Vec<IpAddr>),
    /// It is no query to answer.
    Ignore,
}

/// A container's addresses on one network.
#[derive(Debug, Clone)]
struct Holding {
    network: String,
    addresses: Vec<IpAddr>,
}

/// A container as the one that asks: the networks it is on, and the
/// servers it names.
#[derive(Debug, Default, Clone)]
struct Client {
    networks: Vec<String>,
    servers: Vec<IpAddr>,
}

/// What a network's name server knows: its own network, and the
/// containers of all of them.
#[derive(Debug, Default, Clone)]
pub struct Zone {
    own: String,
    addresses: HashMap<String, Vec<Holding>>,
    names: HashMap<IpAddr, Vec<String>>,
    /// Who asks from each container address.
    clients: HashMap<IpAddr, Client>,
    /// The network each container address belongs to.
    home: HashMap<IpAddr, String>,
    /// The networks with a way out, those that are not internal, and the
    /// servers each names.
    outside: HashMap<String, Vec<IpAddr>>,
}

impl Zone {
    /// The zone of `network`, which `world` lists with every other
    /// network that has a file.
    #[must_use]
    pub fn of(network: &Network, world: &[Network]) -> Zone {
        let mut zone = Zone { own: network.name.clone(), ..Zone::default() };
        for other in world.iter().filter(|other| !other.internal) {
            zone.outside.insert(other.name.clone(), other.servers.clone());
        }
        // A container is the same one on every network its ID is listed
        // on, whichever of its addresses an asker comes from.
        let mut on: HashMap<&str, Vec<String>> = HashMap::new();
        for other in world {
            for entry in &other.entries {
                let networks = on.entry(entry.id.as_str()).or_default();
                if !networks.contains(&other.name) {
                    networks.push(other.name.clone());
                }
            }
        }
        // Networks whose subnets overlap may each have a container at one
        // address. Who asks here from it is this network's own container,
        // read last so that it stands; aardvark-dns takes it for all of
        // them, and so passes on what an internal network's container asks.
        let (own, others): (Vec<_>, Vec<_>) =
            world.iter().partition(|other| other.name == network.name);
        for other in others.into_iter().chain(own) {
            for entry in &other.entries {
                let own: Vec<IpAddr> = entry
                    .v4
                    .iter()
                    .copied()
                    .map(IpAddr::V4)
                    .chain(entry.v6.iter().copied().map(IpAddr::V6))
                    .collect();
                for name in &entry.names {
                    zone.addresses
                        .entry(name.clone())
                        .or_default()
                        .push(Holding { network: other.name.clone(), addresses: own.clone() });
                }
                for address in &own {
                    zone.names.entry(*address).or_default().extend(entry.names.iter().cloned());
                    zone.home.insert(*address, other.name.clone());
                    let client = Client {
                        networks: on[entry.id.as_str()].clone(),
                        servers: entry.servers.clone(),
                    };
                    zone.clients.insert(*address, client);
                }
            }
        }
        zone
    }

    /// The networks `client` is on: its own network for an address no file
    /// lists.
    fn shared_with(&self, client: IpAddr) -> Vec<&str> {
        match self.clients.get(&client) {
            Some(client) => client.networks.iter().map(String::as_str).collect(),
            None => vec![self.own.as_str()],
        }
    }

    /// The servers to ask for `client` what its networks do not hold, none
    /// for the machine's resolver; or `None` when each of its networks is
    /// internal.
    fn servers_for(&self, client: IpAddr) -> Option<Vec<IpAddr>> {
        let networks = self.shared_with(client);
        let mut outside = networks.iter().filter_map(|name| self.outside.get(*name)).peekable();
        outside.peek()?;
        if let Some(client) = self.clients.get(&client).filter(|client| !client.servers.is_empty())
        {
            return Some(client.servers.clone());
        }
        let mut servers = Vec::new();
        for server in outside.flatten() {
            if !servers.contains(server) {
                servers.push(*server);
            }
        }
        Some(servers)
    }

    /// The holdings of the container name `name` is, as a question asks
    /// it: lower case, with the search domain or without.
    fn held(&self, name: &str) -> Option<&[Holding]> {
        self.addresses
            .get(name)
            .or_else(|| self.addresses.get(without_domain(name)?))
            .map(Vec::as_slice)
    }

    /// What to do with `query`, which came from `client`.
    ///
    /// A name is answered with the addresses its container has on the
    /// networks it shares with `client`. A PTR question is answered, as
    /// aardvark-dns answers it, only for a client that is a container of a
    /// network and an address of a network it is on, and with the names
    /// the file gives for the address, as they are in it, without the
    /// search domain and with a time to live of 0. A question about a name
    /// below the search domain that the client's networks do not hold is
    /// answered with NXDOMAIN and never passed on; any other they do not
    /// hold is passed on, as one about a name of no network is. For a client
    /// on internal networks alone nothing is passed on: whatever those
    /// networks do not hold is NXDOMAIN.
    #[must_use]
    pub fn decide(&self, query: &[u8], client: IpAddr) -> Decision {
        let Some(header) = dns::header(query) else { return Decision::Ignore };
        if header.flags & dns::QR != 0 {
            return Decision::Ignore;
        }
        let Some(question) = dns::question(query) else {
            return dns::format_error(query).map_or(Decision::Ignore, Decision::Reply);
        };
        if let Some(answer) = self.answer(query, &question, client) {
            return Decision::Reply(answer);
        }
        match self.servers_for(client) {
            Some(servers) if without_domain(&question.name).is_none() => Decision::Forward(servers),
            _ => Decision::Reply(dns::failure(query, &question, dns::NXDOMAIN)),
        }
    }

    /// The answer to `question`, if the networks `client` is on hold what
    /// it asks for.
    fn answer(&self, query: &[u8], question: &Question, client: IpAddr) -> Option<Vec<u8>> {
        if question.qclass != dns::IN {
            return None;
        }
        let shared = self.shared_with(client);
        if question.qtype == dns::PTR {
            if !self.names.contains_key(&client) {
                return None;
            }
            let target = dns::reverse_address(&question.name)?;
            let home = self.home.get(&target)?;
            if !shared.contains(&home.as_str()) {
                return None;
            }
            let names = self.names.get(&target)?;
            return Some(dns::name_answer(query, question, names, PTR_TTL));
        }
        let mut addresses: Vec<IpAddr> = Vec::new();
        let holdings = self.held(&question.name)?;
        for holding in holdings.iter().filter(|holding| shared.contains(&holding.network.as_str()))
        {
            for address in &holding.addresses {
                if !addresses.contains(address) {
                    addresses.push(*address);
                }
            }
        }
        if addresses.is_empty() {
            return None;
        }
        Some(dns::address_answer(query, question, &addresses, TTL))
    }
}

/// The name before the search domain, if `name` is below it: `web` for
/// `web.dns.podman`. The domain itself is no name below it.
fn without_domain(name: &str) -> Option<&str> {
    name.strip_suffix(SEARCH_DOMAIN)?.strip_suffix('.')
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;
    use crate::hull_dns::files::Entry;

    fn network() -> Network {
        Network {
            name: "lab".into(),
            segment: "podman1".into(),
            subnets: vec!["10.89.0.0/24".into(), "fd00:89::/64".into()],
            gateways: vec!["10.89.0.1".parse().unwrap(), "fd00:89::1".parse().unwrap()],
            servers: vec!["9.9.9.9".parse().unwrap()],
            internal: false,
            entries: vec![
                Entry {
                    id: "ab12".into(),
                    v4: vec!["10.89.0.2".parse().unwrap()],
                    v6: vec!["fd00:89::2".parse().unwrap()],
                    names: vec!["web".into(), "frontend".into()],
                    servers: Vec::new(),
                },
                Entry {
                    id: "cd34".into(),
                    v4: vec![Ipv4Addr::new(10, 89, 0, 3)],
                    v6: Vec::new(),
                    names: vec!["db".into()],
                    servers: vec!["1.1.1.1".parse().unwrap()],
                },
            ],
        }
    }

    fn client() -> IpAddr {
        "10.89.0.2".parse().unwrap()
    }

    /// The zone of a network that is the only one with a file.
    fn alone(network: &Network) -> Zone {
        Zone::of(network, std::slice::from_ref(network))
    }

    fn ask(zone: &Zone, name: &str, qtype: u16, from: IpAddr) -> Decision {
        zone.decide(&dns::query(name, qtype, 7, 512).unwrap(), from)
    }

    fn reply(decision: Decision) -> Vec<u8> {
        match decision {
            Decision::Reply(bytes) => bytes,
            other => panic!("not an answer: {other:?}"),
        }
    }

    fn texts(answer: &[u8]) -> Vec<String> {
        dns::records(answer).unwrap().iter().map(|r| dns::data_text(answer, r)).collect()
    }

    #[test]
    fn a_name_and_its_aliases_are_answered_with_the_containers_addresses() {
        let zone = alone(&network());
        for name in ["web", "WEB", "frontend", "web.dns.podman", "Frontend.DNS.Podman."] {
            let answer = reply(ask(&zone, name, dns::A, client()));
            assert_eq!(texts(&answer), ["10.89.0.2"], "{name}");
            let header = dns::header(&answer).unwrap();
            assert_eq!((header.id, header.rcode()), (7, dns::NOERROR), "{name}");
            assert_eq!(dns::records(&answer).unwrap()[0].ttl, 60, "{name}");
        }
        let answer = reply(ask(&zone, "web", dns::AAAA, client()));
        assert_eq!(texts(&answer), ["fd00:89::2"]);
        // A container with no IPv6 address: the name is there, the type is not.
        let answer = reply(ask(&zone, "db", dns::AAAA, client()));
        let header = dns::header(&answer).unwrap();
        assert_eq!((header.rcode(), header.answers), (dns::NOERROR, 0));
    }

    #[test]
    fn an_internal_networks_server_asks_no_one() {
        let zone = alone(&Network { internal: true, ..network() });
        for from in [client(), "10.89.0.3".parse().unwrap()] {
            let answer = reply(ask(&zone, "example.com", dns::A, from));
            assert_eq!(dns::header(&answer).unwrap().rcode(), dns::NXDOMAIN);
        }
        assert_eq!(texts(&reply(ask(&zone, "web", dns::A, client()))), ["10.89.0.2"]);
    }

    #[test]
    fn a_name_the_network_does_not_hold_goes_to_the_servers_it_names() {
        let zone = alone(&network());
        let nine: IpAddr = "9.9.9.9".parse().unwrap();
        assert_eq!(ask(&zone, "example.com", dns::A, client()), Decision::Forward(vec![nine]));
        // The name of a container of another network is no name here.
        assert_eq!(ask(&zone, "cache", dns::A, client()), Decision::Forward(vec![nine]));
        // A container that names servers asks those alone.
        let one: IpAddr = "1.1.1.1".parse().unwrap();
        let db: IpAddr = "10.89.0.3".parse().unwrap();
        assert_eq!(ask(&zone, "example.com", dns::A, db), Decision::Forward(vec![one]));
        // With none named, the machine's resolver is asked for.
        let bare = alone(&Network { servers: Vec::new(), ..network() });
        assert_eq!(ask(&bare, "example.com", dns::A, client()), Decision::Forward(Vec::new()));
    }

    #[test]
    fn an_address_is_looked_up_for_the_names_of_its_container_as_aardvark_gives_them() {
        let zone = alone(&network());
        let answer = reply(ask(&zone, "2.0.89.10.in-addr.arpa", dns::PTR, client()));
        let records = dns::records(&answer).unwrap();
        // The names as the file has them, with no search domain, and not
        // kept: aardvark-dns's PTR records have a time to live of 0.
        let names: Vec<String> =
            records.iter().map(|r| dns::read_name(&answer, r.data.0).unwrap().0).collect();
        assert_eq!(names, ["web", "frontend"]);
        assert!(records.iter().all(|r| r.ttl == 0));
        assert_eq!(dns::read_name(&answer, records[0].owner).unwrap().0, "2.0.89.10.in-addr.arpa");
        let v6 = "2.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.9.8.0.0.0.0.d.f.ip6.arpa";
        let answer = reply(ask(&zone, v6, dns::PTR, client()));
        assert_eq!(dns::records(&answer).unwrap().len(), 2);
        // An address that is none of the network's goes on.
        let other = ask(&zone, "8.8.8.8.in-addr.arpa", dns::PTR, client());
        assert!(matches!(other, Decision::Forward(_)), "{other:?}");
        // So does a question from a client that is no container of it.
        let stranger: IpAddr = "10.89.0.99".parse().unwrap();
        let asked = ask(&zone, "2.0.89.10.in-addr.arpa", dns::PTR, stranger);
        assert!(matches!(asked, Decision::Forward(_)), "{asked:?}");
    }

    #[test]
    fn a_name_below_the_search_domain_that_the_network_lacks_is_nxdomain_and_never_passed_on() {
        let zone = alone(&network());
        for (name, qtype) in [
            ("cache.dns.podman", dns::A),
            ("Cache.DNS.Podman.", dns::AAAA),
            ("web.other.dns.podman", dns::A),
        ] {
            let answer = match ask(&zone, name, qtype, client()) {
                Decision::Reply(answer) => answer,
                other => panic!("{name} is not answered: {other:?}"),
            };
            let header = dns::header(&answer).unwrap();
            assert_eq!(
                (header.id, header.rcode(), header.answers),
                (7, dns::NXDOMAIN, 0),
                "{name}"
            );
        }
        // A name the network holds, of a type it has no records of, is not
        // a name that is missing.
        let answer = reply(ask(&zone, "web.dns.podman", dns::TXT, client()));
        let header = dns::header(&answer).unwrap();
        assert_eq!((header.rcode(), header.answers), (dns::NOERROR, 0));
        // The domain alone, and a name that only ends like it, are other
        // names and go on.
        for name in ["dns.podman", "web.xdns.podman", "web.podman"] {
            let other = ask(&zone, name, dns::A, client());
            assert!(matches!(other, Decision::Forward(_)), "{name}: {other:?}");
        }
    }

    /// Two networks and three containers, as boot case `containers-network`
    /// has them: `x` is on `a` and `b`, `y` on `a` alone and `z` on `b`
    /// alone.
    fn two_networks() -> Vec<Network> {
        let entry = |id: &str, v4: &str, names: &[&str]| Entry {
            id: id.into(),
            v4: vec![v4.parse().unwrap()],
            v6: Vec::new(),
            names: names.iter().map(|name| (*name).to_string()).collect(),
            servers: Vec::new(),
        };
        let net = |name: &str, subnet: &str, gateway: &str, entries: Vec<Entry>| Network {
            name: name.into(),
            segment: format!("seg-{name}"),
            subnets: vec![subnet.into()],
            gateways: vec![gateway.parse().unwrap()],
            servers: Vec::new(),
            internal: false,
            entries,
        };
        vec![
            net(
                "a",
                "10.89.0.0/24",
                "10.89.0.1",
                vec![entry("x", "10.89.0.2", &["x"]), entry("y", "10.89.0.3", &["y"])],
            ),
            net(
                "b",
                "10.90.0.0/24",
                "10.90.0.1",
                vec![entry("x", "10.90.0.2", &["x", "xb"]), entry("z", "10.90.0.3", &["z"])],
            ),
        ]
    }

    #[test]
    fn a_name_is_answered_with_the_addresses_on_the_networks_it_shares_with_the_asker() {
        let world = two_networks();
        let on_a = Zone::of(&world[0], &world);
        let on_b = Zone::of(&world[1], &world);
        let (x_a, y, z): (IpAddr, IpAddr, IpAddr) = (
            "10.89.0.2".parse().unwrap(),
            "10.89.0.3".parse().unwrap(),
            "10.90.0.3".parse().unwrap(),
        );
        let x_b: IpAddr = "10.90.0.2".parse().unwrap();
        let addresses = |zone: &Zone, name: &str, from: IpAddr| {
            let answer = reply(ask(zone, name, dns::A, from));
            let header = dns::header(&answer).unwrap();
            (header.rcode(), texts(&answer))
        };
        // A name no shared network holds is no answer of these, and goes on
        // to the machine's resolver as aardvark-dns sends it on.
        let elsewhere = |zone: &Zone, name: &str, from: IpAddr| {
            ask(zone, name, dns::A, from) == Decision::Forward(Vec::new())
        };
        // y is on a alone: it resolves x by its a address, and never z.
        assert_eq!(addresses(&on_a, "x", y), (dns::NOERROR, vec!["10.89.0.2".to_string()]));
        assert!(elsewhere(&on_a, "z", y));
        assert_eq!(addresses(&on_a, "z.dns.podman", y), (dns::NXDOMAIN, Vec::new()));
        // z is on b alone: x by its b address, y not at all.
        assert_eq!(addresses(&on_b, "x", z), (dns::NOERROR, vec!["10.90.0.2".to_string()]));
        assert!(elsewhere(&on_b, "y", z));
        // x is on both and asks either server: the name of each is its
        // address on the network they share, and x itself has both.
        assert_eq!(addresses(&on_a, "y", x_a), (dns::NOERROR, vec!["10.89.0.3".to_string()]));
        assert_eq!(addresses(&on_b, "z", x_b), (dns::NOERROR, vec!["10.90.0.3".to_string()]));
        assert_eq!(addresses(&on_a, "z", x_b), (dns::NOERROR, vec!["10.90.0.3".to_string()]));
        let mut both = addresses(&on_a, "x", x_a);
        both.1.sort();
        assert_eq!(both.1, ["10.89.0.2", "10.90.0.2"]);
        // An alias held on b alone is not known to a container on a alone.
        assert!(elsewhere(&on_a, "xb", y));
        assert_eq!(addresses(&on_b, "xb", z).1, ["10.90.0.2"]);
        // A client no file lists is the server's own network's.
        let stranger: IpAddr = "10.89.0.99".parse().unwrap();
        assert_eq!(addresses(&on_a, "y", stranger).1, ["10.89.0.3"]);
        assert!(elsewhere(&on_a, "z", stranger));
    }

    #[test]
    fn a_container_on_an_internal_network_and_another_asks_outside_by_either_server() {
        let mut world = two_networks();
        world[0].internal = true;
        // An internal network's servers are asked for no one.
        world[0].servers = vec!["9.9.9.9".parse().unwrap()];
        world[1].servers = vec!["1.1.1.1".parse().unwrap()];
        let on_a = Zone::of(&world[0], &world);
        let on_b = Zone::of(&world[1], &world);
        let outside = |zone: &Zone, from: &str| {
            ask(zone, "example.com", dns::A, from.parse::<IpAddr>().unwrap())
        };
        let nxdomain = |zone: &Zone, from: &str| {
            dns::header(&reply(outside(zone, from))).unwrap().rcode() == dns::NXDOMAIN
        };
        // x is on both, y on a alone, z on b alone.
        let passed_on = Decision::Forward(vec!["1.1.1.1".parse().unwrap()]);
        for (zone, from) in [(&on_a, "10.89.0.2"), (&on_b, "10.90.0.2"), (&on_b, "10.90.0.3")] {
            assert_eq!(outside(zone, from), passed_on, "{from}");
        }
        assert!(nxdomain(&on_a, "10.89.0.3") && nxdomain(&on_b, "10.89.0.3"));
        // Its own servers come first, and give a container on internal
        // networks alone no way out.
        for entry in world.iter_mut().flat_map(|network| &mut network.entries) {
            entry.servers = vec!["8.8.8.8".parse().unwrap()];
        }
        let on_a = Zone::of(&world[0], &world);
        let own = Decision::Forward(vec!["8.8.8.8".parse().unwrap()]);
        assert_eq!(outside(&on_a, "10.89.0.2"), own);
        assert!(nxdomain(&on_a, "10.89.0.3"));
        // x leaves b: a's server passes on nothing more of its.
        world[1].entries.remove(0);
        assert!(nxdomain(&Zone::of(&world[0], &world), "10.89.0.2"));
        // An address no file lists is on the server's own network.
        assert!(nxdomain(&on_a, "10.89.0.99"));
    }

    #[test]
    fn an_address_on_two_networks_is_the_container_of_the_network_that_is_asked() {
        let mut world = two_networks();
        world[0].internal = true;
        // z has on b the address y has on a.
        let y: IpAddr = "10.89.0.3".parse().unwrap();
        world[1].entries[1].v4 = vec![Ipv4Addr::new(10, 89, 0, 3)];
        for world in [world.clone(), world.into_iter().rev().collect()] {
            let at = |name: &str| world.iter().find(|network| network.name == name).unwrap();
            let (on_a, on_b) = (Zone::of(at("a"), &world), Zone::of(at("b"), &world));
            let answer = reply(ask(&on_a, "example.com", dns::A, y));
            assert_eq!(dns::header(&answer).unwrap().rcode(), dns::NXDOMAIN);
            assert_eq!(ask(&on_b, "example.com", dns::A, y), Decision::Forward(Vec::new()));
        }
    }

    #[test]
    fn an_address_is_looked_up_only_for_a_container_that_shares_a_network_with_the_asker() {
        let world = two_networks();
        let on_a = Zone::of(&world[0], &world);
        let y: IpAddr = "10.89.0.3".parse().unwrap();
        let x_a = "2.0.89.10.in-addr.arpa";
        let x_b = "2.0.90.10.in-addr.arpa";
        let rcode = |name: &str, from: IpAddr| {
            let answer = reply(ask(&on_a, name, dns::PTR, from));
            let header = dns::header(&answer).unwrap();
            (header.rcode(), header.answers)
        };
        assert_eq!(rcode(x_a, y), (dns::NOERROR, 1));
        // x's address on b is no address of y's networks: it goes on.
        assert_eq!(ask(&on_a, x_b, dns::PTR, y), Decision::Forward(Vec::new()));
        // x asks about its own b address and about z's.
        let x: IpAddr = "10.89.0.2".parse().unwrap();
        assert_eq!(rcode(x_b, x), (dns::NOERROR, 2));
        assert_eq!(rcode("3.0.90.10.in-addr.arpa", x), (dns::NOERROR, 1));
        // An address that is no container's goes on.
        let other = ask(&on_a, "8.8.8.8.in-addr.arpa", dns::PTR, y);
        assert!(matches!(other, Decision::Forward(_)), "{other:?}");
    }

    #[test]
    fn what_is_no_query_or_no_question_is_not_answered_as_one() {
        let zone = alone(&network());
        let mut response = dns::query("web", dns::A, 1, 512).unwrap();
        response[2] |= 0x80;
        assert_eq!(zone.decide(&response, client()), Decision::Ignore);
        assert_eq!(zone.decide(&[1, 2, 3], client()), Decision::Ignore);
        // Two questions: a format error, with the id kept.
        let mut two = dns::query("web", dns::A, 9, 512).unwrap();
        two[5] = 2;
        let formerr = reply(zone.decide(&two, client()));
        assert_eq!(
            (dns::header(&formerr).unwrap().id, dns::header(&formerr).unwrap().rcode()),
            (9, 1)
        );
        // A class other than IN is not the network's to answer.
        let chaos = dns::query_with("web", dns::A, 3, 4, dns::RD, None).unwrap();
        assert!(matches!(zone.decide(&chaos, client()), Decision::Forward(_)));
    }
}
