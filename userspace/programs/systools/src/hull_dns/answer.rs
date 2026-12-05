// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the name server of one network says to a question, from the
//! containers its file lists.
//!
//! The names of the containers on the network, and their aliases, are
//! answered here, with the addresses the file gives and a time to live of
//! [`TTL`], as aardvark-dns answers them: a name with or without
//! `.dns.podman`, in any case, and the address of a container with its
//! names. A name of another network is no name of this one, and goes, as
//! every other question does, to the servers the network or the container
//! that asks names, and without any, to the machine's resolver.

use std::collections::HashMap;
use std::net::IpAddr;

use netproto::dns::{self, Question};

use super::files::Network;

/// How long an answer given here may be kept, as aardvark-dns says.
pub const TTL: u32 = 60;

/// The search domain every name is also known by.
const SEARCH_DOMAIN: &str = "dns.podman";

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

/// What one network holds.
#[derive(Debug, Default, Clone)]
pub struct Zone {
    addresses: HashMap<String, Vec<IpAddr>>,
    names: HashMap<IpAddr, Vec<String>>,
    servers: Vec<IpAddr>,
    by_client: HashMap<IpAddr, Vec<IpAddr>>,
}

impl Zone {
    /// The zone of `network`.
    #[must_use]
    pub fn of(network: &Network) -> Zone {
        let mut zone = Zone { servers: network.servers.clone(), ..Zone::default() };
        for entry in &network.entries {
            let own: Vec<IpAddr> = entry
                .v4
                .iter()
                .copied()
                .map(IpAddr::V4)
                .chain(entry.v6.iter().copied().map(IpAddr::V6))
                .collect();
            for name in &entry.names {
                zone.addresses.entry(name.clone()).or_default().extend(&own);
            }
            for address in &own {
                zone.names.entry(*address).or_default().extend(entry.names.iter().cloned());
                if !entry.servers.is_empty() {
                    zone.by_client.insert(*address, entry.servers.clone());
                }
            }
        }
        zone
    }

    /// The addresses of the container name `name` is, as a question asks
    /// it: lower case, with the search domain or without.
    fn addresses_of(&self, name: &str) -> Option<&[IpAddr]> {
        self.addresses
            .get(name)
            .or_else(|| self.addresses.get(name.strip_suffix(&format!(".{SEARCH_DOMAIN}"))?))
            .map(Vec::as_slice)
    }

    /// What to do with `query`, which came from `client`.
    #[must_use]
    pub fn decide(&self, query: &[u8], client: IpAddr) -> Decision {
        let Some(header) = dns::header(query) else { return Decision::Ignore };
        if header.flags & dns::QR != 0 {
            return Decision::Ignore;
        }
        let Some(question) = dns::question(query) else {
            return dns::format_error(query).map_or(Decision::Ignore, Decision::Reply);
        };
        match self.answer(query, &question) {
            Some(answer) => Decision::Reply(answer),
            None => Decision::Forward(self.by_client.get(&client).unwrap_or(&self.servers).clone()),
        }
    }

    /// The answer to `question`, if the network holds what it asks for.
    fn answer(&self, query: &[u8], question: &Question) -> Option<Vec<u8>> {
        if question.qclass != dns::IN {
            return None;
        }
        if question.qtype == dns::PTR {
            let names = self.names.get(&dns::reverse_address(&question.name)?)?;
            return Some(dns::name_answer(query, question, &with_domain(names), TTL));
        }
        let addresses = self.addresses_of(&question.name)?;
        Some(dns::address_answer(query, question, addresses, TTL))
    }
}

/// The names a pointer record gives for a container: each with the
/// search domain, which is how Podman shows a name inside a network.
fn with_domain(names: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        let full = format!("{name}.{SEARCH_DOMAIN}");
        if !all.contains(&full) {
            all.push(full);
        }
    }
    all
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
            gateways: vec!["10.89.0.1".parse().unwrap()],
            servers: vec!["9.9.9.9".parse().unwrap()],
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
        let zone = Zone::of(&network());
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
    fn a_name_the_network_does_not_hold_goes_to_the_servers_it_names() {
        let zone = Zone::of(&network());
        let nine: IpAddr = "9.9.9.9".parse().unwrap();
        assert_eq!(ask(&zone, "example.com", dns::A, client()), Decision::Forward(vec![nine]));
        // The name of a container of another network is no name here.
        assert_eq!(ask(&zone, "cache", dns::A, client()), Decision::Forward(vec![nine]));
        // A container that asks its own servers asks them first.
        let one: IpAddr = "1.1.1.1".parse().unwrap();
        let db: IpAddr = "10.89.0.3".parse().unwrap();
        assert_eq!(ask(&zone, "example.com", dns::A, db), Decision::Forward(vec![one]));
        // With none named, the machine's resolver is asked for.
        let bare = Zone::of(&Network { servers: Vec::new(), ..network() });
        assert_eq!(ask(&bare, "example.com", dns::A, client()), Decision::Forward(Vec::new()));
    }

    #[test]
    fn an_address_is_looked_up_for_the_names_of_its_container() {
        let zone = Zone::of(&network());
        let answer = reply(ask(&zone, "2.0.89.10.in-addr.arpa", dns::PTR, client()));
        assert_eq!(dns::records(&answer).unwrap().len(), 2);
        let names: Vec<String> = dns::records(&answer)
            .unwrap()
            .iter()
            .map(|r| dns::read_name(&answer, r.data.0).unwrap().0)
            .collect();
        assert_eq!(names, ["web.dns.podman", "frontend.dns.podman"]);
        let v6 = "2.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.9.8.0.0.0.0.d.f.ip6.arpa";
        let answer = reply(ask(&zone, v6, dns::PTR, client()));
        assert_eq!(dns::records(&answer).unwrap().len(), 2);
        // An address that is none of the network's goes on.
        let other = ask(&zone, "8.8.8.8.in-addr.arpa", dns::PTR, client());
        assert!(matches!(other, Decision::Forward(_)), "{other:?}");
    }

    #[test]
    fn what_is_no_query_or_no_question_is_not_answered_as_one() {
        let zone = Zone::of(&network());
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
