// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What serves the shares, and who reaches it (ADR 1265). `share set` turns
//! on the service that a share needs and opens its port to one's own
//! network alone, and `share remove` turns off what no share needs any more.
//!
//! The firewall lets every address reach what a service listens on. So the
//! port has rules, in a block of share(1)'s own (ADR 0570): an `allow` for
//! each network and a `deny` for the rest. The block also says that share(1)
//! turned the service on: one that an administrator turned on with `share on`
//! has none, and stays as open as they left it, also with no share.
//!
//! A network is known by its addresses alone, and another one elsewhere may
//! have the same. IPv6's link-local ones are the same on every link, so they
//! are never let in.

use std::io;
use std::net::IpAddr;
use std::path::Path;

use manifest::shares::{Network, Share, Shares};

use super::{NFS_SERVICE, SERVICE, is_on};
use crate::firewall::{self, Rule, SETTINGS, block};
use crate::ip::{self, Interface, Kind, Origin};
use crate::servicefiles;
use crate::util::{Fail, fail};

/// The two lines that hold the block.
const MARKS: block::Marks<'static> = block::Marks {
    start: "# share(1): who reaches the shares from other computers (ADR 1265)",
    end: "# share(1): end",
};

/// Networks, each by an address in it and the length of its prefix.
type Networks = Vec<(IpAddr, u8)>;

/// A service that serves shares.
struct Server {
    service: &'static str,
    port: u16,
    /// Whether it serves this share.
    serves: fn(&Share) -> bool,
}

/// smbd and nfsd.
const SERVERS: [Server; 2] = [
    Server { service: SERVICE, port: 445, serves: |share| share.smb },
    Server { service: NFS_SERVICE, port: 2049, serves: |share| !share.nfs.is_empty() },
];

/// What is to be done so that the shares are served.
#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    off: Vec<&'static str>,
    on: Vec<&'static str>,
    /// The firewall's file.
    firewall: String,
    /// The networks from which each port that share(1) opened is reached.
    open: Vec<(u16, Networks)>,
}

/// The networks from which the block's `rules` open `port`.
fn opened(rules: &[Rule], port: u16) -> Networks {
    let of_port = rules.iter().filter(|rule| rule.ports == Some((port, port)));
    of_port.filter_map(|rule| rule.from).collect()
}

/// What `shares` need: the services that are on as `is_on` says, and the
/// firewall's file, which holds `before`. `set` is the share that was set just
/// now and the networks it is for, and none when one was removed. What does
/// not serve that share stays as it is: off, or as far open.
fn plan(
    shares: &Shares,
    is_on: impl Fn(&str) -> bool,
    before: &str,
    set: Option<(&Share, &[(IpAddr, u8)])>,
) -> Result<Plan, String> {
    let held = block::rules_of(before, MARKS)?.unwrap_or_default();
    let mut plan = Plan::default();
    let mut rules = Vec::new();
    for Server { service, port, serves } in SERVERS {
        let served: Vec<&Share> = shares.shares.iter().filter(|share| serves(share)).collect();
        let held = opened(&held, port);
        let (is_ours, is_on) = (!held.is_empty(), is_on(service));
        if served.is_empty() {
            if is_ours && is_on {
                plan.off.push(service);
            }
            continue;
        }
        let here = set.filter(|(share, _)| serves(share)).map(|(_, here)| here);
        let begins = here.is_some() && !is_on;
        if !begins && !is_ours {
            continue;
        }
        // Each share says who may mount it over NFS.
        let named = served.iter().flat_map(|share| &share.nfs);
        let named = named.filter_map(|network| Network::parse(network).ok());
        let networks: Networks = if service == NFS_SERVICE {
            named.map(|network| (network.address, network.prefix)).collect()
        } else {
            held.into_iter().chain(here.into_iter().flatten().copied()).collect()
        };
        if begins {
            plan.on.push(service);
        }
        rules.extend(block::port_for(port, &networks));
        plan.open.push((port, networks));
    }
    plan.firewall = block::with(before, MARKS, &rules)?;
    Ok(plan)
}

/// Whether an address can be in both networks.
fn meet(one: (IpAddr, u8), other: (IpAddr, u8)) -> bool {
    let holds = |(address, prefix), (of, _)| Network { address, prefix }.contains(of);
    holds(one, other) || holds(other, one)
}

/// The names of those of `shares` that are open to computers on one of the
/// networks `here`: all that serves such a share is on, as `is_on` says, and
/// the firewall, whose file holds `firewall`, lets that network in.
fn opened_to<'s>(
    shares: &'s Shares,
    is_on: impl Fn(&str) -> bool,
    firewall: &str,
    here: &[(IpAddr, u8)],
) -> Result<Vec<&'s str>, String> {
    let held = block::rules_of(firewall, MARKS)?.unwrap_or_default();
    let is_let_in =
        |of: &[(IpAddr, u8)]| here.iter().any(|&here| of.iter().any(|&of| meet(here, of)));
    let servers = SERVERS.map(|server| {
        let opened = opened(&held, server.port);
        // With no rules of share(1) the port is open to all.
        let is_reached = is_on(server.service) && (opened.is_empty() || is_let_in(&opened));
        (server, is_reached)
    });
    let is_open = |share: &&Share| {
        let named = share.nfs.iter().filter_map(|network| Network::parse(network).ok());
        let named: Networks = named.map(|network| (network.address, network.prefix)).collect();
        let mut serving = servers.iter().filter(|(server, _)| (server.serves)(share));
        serving.all(|(server, is_reached)| {
            *is_reached && (server.service != NFS_SERVICE || is_let_in(&named))
        })
    };
    Ok(shares.shares.iter().filter(is_open).map(|share| &share.name[..]).collect())
}

/// The names of those of `shares` that computers on a network of this one
/// open now.
///
/// # Errors
///
/// Why that cannot be said.
pub fn open_here(shares: &Shares) -> Result<Vec<&str>, Fail> {
    let open = opened_to(shares, is_on, &firewall_file()?, &here()?);
    open.map_err(|why| fail(format!("{SETTINGS}: {why}; mend it first")))
}

/// The networks that the computer is on by `interfaces`. What leads only to
/// containers or into a tunnel is none.
fn networks_of(interfaces: &[Interface]) -> Networks {
    let is_network = |interface: &&Interface| {
        let leads_out = match interface.kind {
            Kind::Card | Kind::Bond { .. } | Kind::Vlan { .. } => true,
            Kind::Bridge { .. } => interface.router.is_some(),
            Kind::Loopback | Kind::Tunnel => false,
        };
        leads_out && interface.carrier && interface.master.is_none()
    };
    let mut networks = Networks::new();
    for interface in interfaces.iter().filter(is_network) {
        let v4 = interface.addresses.iter().filter(|cidr| cidr.prefix < 32);
        networks.extend(v4.map(|cidr| (cidr.network().into(), cidr.prefix)));
        let v6 = interface.ipv6.addresses.iter().filter(|address| {
            !address.tentative && address.origin != Origin::LinkLocal && address.cidr.prefix < 128
        });
        networks.extend(v6.map(|address| (address.cidr.network().into(), address.cidr.prefix)));
    }
    let mut known = Networks::new();
    networks.retain(|network| {
        !known.contains(network) && {
            known.push(*network);
            true
        }
    });
    networks
}

/// The networks that the computer is on now.
///
/// # Errors
///
/// There is none.
pub fn here() -> Result<Networks, Fail> {
    let interfaces = ip::read_interfaces(Path::new(ip::INTERFACES), Path::new(ip::ROUTES))
        .map_err(|why| fail(format!("cannot read the network interfaces: {why}")))?;
    let networks = networks_of(&interfaces);
    if networks.is_empty() {
        return Err(fail("the computer is on no network now: connect it to one first".into()));
    }
    Ok(networks)
}

/// The firewall's file.
fn firewall_file() -> Result<String, Fail> {
    match std::fs::read_to_string(SETTINGS) {
        Ok(text) => Ok(text),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(why) => Err(crate::util::failed(&SETTINGS, why)),
    }
}

/// Has the firewall go by `after` where its file holds `before`, or if it
/// does not take that, leaves both as they were.
fn load(before: &str, after: &str) -> Result<(), Fail> {
    if before != after {
        super::write(SETTINGS, after, firewall::MODE)?;
        if let Err(why) = firewall::load(&mut io::sink(), false) {
            let _ = super::write(SETTINGS, before, firewall::MODE);
            return Err(why);
        }
    }
    Ok(())
}

/// What is to change for some shares to be served, and no more than these.
pub struct Change {
    /// The firewall's file as it is.
    before: String,
    plan: Plan,
}

impl Change {
    /// What has `shares` be served, with `set` as [`plan`] takes it. Nothing
    /// is changed yet.
    ///
    /// # Errors
    ///
    /// Why the firewall cannot take it.
    pub fn to(shares: &Shares, set: Option<(&Share, &[(IpAddr, u8)])>) -> Result<Change, Fail> {
        let before = firewall_file()?;
        let plan = plan(shares, is_on, &before, set)
            .map_err(|why| fail(format!("{SETTINGS}: {why}; mend it first")))?;
        if plan.firewall != before {
            firewall::not_tried(None)?;
        }
        Ok(Change { before, plan })
    }

    /// Makes it so, and gives the ports that share(1) opened, and for whom.
    /// Nobody else reaches one at any time: a service is off before its
    /// rules go, and on after they are there.
    ///
    /// # Errors
    ///
    /// What could not be changed. Nothing is served or open then that was
    /// not before.
    pub fn make(self) -> Result<Vec<(u16, Networks)>, Fail> {
        for service in self.plan.off {
            servicefiles::turn(service, false)?;
        }
        load(&self.before, &self.plan.firewall)?;
        let on = &self.plan.on;
        if let Err(why) = on.iter().try_for_each(|service| servicefiles::turn(service, true)) {
            // The first reason is the one to tell.
            for service in on {
                let _ = servicefiles::turn(service, false);
            }
            let _ = load(&self.plan.firewall, &self.before);
            return Err(why);
        }
        Ok(self.plan.open)
    }
}

/// Takes the rules of `service` away, which was turned off by hand, so that
/// `share on` opens it to every network the next time, as it says.
pub fn forget(service: &str) -> Result<(), Fail> {
    let before = firewall_file()?;
    let broken = |why: String| fail(format!("{SETTINGS}: {why}; mend it first"));
    let Some(held) = block::rules_of(&before, MARKS).map_err(broken)? else { return Ok(()) };
    let others = SERVERS.iter().filter(|server| server.service != service);
    let rules = others.flat_map(|server| block::port_for(server.port, &opened(&held, server.port)));
    let after = block::with(&before, MARKS, &rules.collect::<Vec<_>>()).map_err(broken)?;
    if after != before {
        firewall::not_tried(None)?;
    }
    load(&before, &after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ip::{Address6, Cidr, Cidr6, Ipv6};

    fn share(name: &str, smb: bool, nfs: &[&str]) -> Share {
        Share {
            name: name.into(),
            folder: format!("/shared/{name}"),
            inode: None,
            comment: String::new(),
            read_only: false,
            smb,
            nfs: nfs.iter().map(ToString::to_string).collect(),
            nfs_sec: Vec::new(),
        }
    }

    fn network(text: &str) -> (IpAddr, u8) {
        let network = Network::parse(text).unwrap();
        (network.address, network.prefix)
    }

    fn shares(all: &[Share]) -> Shares {
        Shares { shares: all.to_vec() }
    }

    const HOME: &str = "192.168.1.0/24";

    fn block(rules: &str) -> String {
        format!("{}\n{rules}{}\n", MARKS.start, MARKS.end)
    }

    #[test]
    fn the_first_share_turns_its_service_on_for_this_network_alone() {
        let here = [network(HOME)];
        let lake = share("lake", true, &[]);
        let all = shares(std::slice::from_ref(&lake));
        let made = plan(&all, |_| false, "", Some((&lake, &here))).unwrap();
        assert_eq!((&made.on[..], &made.off[..]), (&[SERVICE][..], &[][..]));
        let rules = "allow tcp 445 from 192.168.1.0/24\ndeny tcp 445\n";
        assert_eq!(made.firewall, block(rules));
        assert_eq!(made.open, [(445, here.to_vec())]);
    }

    #[test]
    fn a_share_set_on_another_network_is_reached_from_both() {
        let before = block("allow tcp 445 from 192.168.1.0/24\ndeny tcp 445\n");
        let lake = share("lake", true, &[]);
        let all = shares(std::slice::from_ref(&lake));
        let made = plan(&all, |_| true, &before, Some((&lake, &[network("10.0.0.0/8")]))).unwrap();
        let rules = "allow tcp 445 from 192.168.1.0/24\nallow tcp 445 from 10.0.0.0/8\n\
                     deny tcp 445\n";
        assert_eq!(made.firewall, block(rules));
        assert!(made.on.is_empty());
        // Removing another share opens nothing.
        let kept = plan(&all, |_| true, &before, None).unwrap();
        assert_eq!(kept.firewall, before);
    }

    #[test]
    fn nfs_is_open_to_those_who_may_mount_a_share() {
        let all = [share("lake", false, &[HOME]), share("films", false, &["10.0.0.7"])];
        let here = [network("172.16.0.0/12")];
        let made = plan(&shares(&all), |_| false, "", Some((&all[0], &here))).unwrap();
        assert_eq!(made.on, [NFS_SERVICE]);
        let rules = "allow tcp 2049 from 192.168.1.0/24\nallow tcp 2049 from 10.0.0.7\n\
                     deny tcp 2049\n";
        assert_eq!(made.firewall, block(rules));
        let left = plan(&shares(&all[..1]), |_| true, &made.firewall, None).unwrap();
        assert!(!left.firewall.contains("10.0.0.7") && left.firewall.contains(HOME));
    }

    #[test]
    fn a_share_opens_nothing_that_does_not_serve_it() {
        let (lake, films) = (share("lake", true, &[]), share("films", false, &[HOME]));
        let all = shares(&[lake, films.clone()]);
        let set = [network("10.0.0.0/8")];
        // SMB is off by hand, or lets in the network at home.
        let off = plan(&all, |_| false, "", Some((&films, &set))).unwrap();
        assert_eq!(off.on, [NFS_SERVICE]);
        assert!(!off.firewall.contains("445"), "{}", off.firewall);
        let at_home = "allow tcp 445 from 192.168.1.0/24\ndeny tcp 445\n";
        let on = plan(&all, |_| true, &block(at_home), Some((&films, &set))).unwrap();
        assert_eq!(on.firewall, block(at_home), "nor NFS, which is on by hand");
    }

    #[test]
    fn what_an_administrator_turned_on_stays_as_they_left_it() {
        let mine = "allow tcp 22\n";
        let here = [network(HOME)];
        let lake = share("lake", true, &[]);
        let all = shares(std::slice::from_ref(&lake));
        let made = plan(&all, |_| true, mine, Some((&lake, &here))).unwrap();
        assert_eq!(made, Plan { firewall: mine.into(), ..Plan::default() });
        let none = plan(&shares(&[]), |_| true, mine, None).unwrap();
        assert_eq!(none, Plan { firewall: mine.into(), ..Plan::default() });
        // Off by hand, it stays off when some other share is removed.
        let off = plan(&all, |_| false, mine, None).unwrap();
        assert!(off.on.is_empty());
    }

    #[test]
    fn the_last_share_turns_off_what_share_set_turned_on() {
        let before = format!("allow tcp 22\n\n{}", {
            block("allow tcp 445 from 192.168.1.0/24\ndeny tcp 445\n")
        });
        let made = plan(&shares(&[]), |_| true, &before, None).unwrap();
        assert_eq!((&made.off[..], &made.firewall[..]), (&[SERVICE][..], "allow tcp 22\n"));
        let is_off = plan(&shares(&[]), |_| false, &before, None).unwrap();
        assert_eq!((&is_off.off[..], &is_off.firewall[..]), (&[][..], "allow tcp 22\n"));
    }

    #[test]
    fn a_share_is_open_here_if_all_that_serves_it_is() {
        let all = shares(&[
            share("lake", true, &[]),
            share("films", true, &[HOME]),
            share("notes", false, &["192.168.1.7"]),
            share("songs", false, &["10.0.0.7"]),
        ]);
        let of_home = block(
            "allow tcp 445 from 192.168.1.0/24\ndeny tcp 445\nallow tcp 2049 from \
             192.168.1.0/24\nallow tcp 2049 from 192.168.1.7\nallow tcp 2049 from 10.0.0.7\n\
             deny tcp 2049\n",
        );
        let open = |is_on: fn(&str) -> bool, firewall: &str, here: &str| {
            let open = opened_to(&all, is_on, firewall, &[network("fd00:1::/64"), network(here)]);
            open.unwrap().join(" ")
        };
        assert_eq!(open(|_| true, &of_home, HOME), "lake films notes");
        assert_eq!(open(|_| true, &of_home, "10.0.0.0/24"), "songs");
        assert_eq!(open(|_| true, &of_home, "172.16.0.0/12"), "");
        assert_eq!(open(|service| service == SERVICE, &of_home, HOME), "lake");
        // On by hand, they let everybody in. NFS asks who may mount it.
        assert_eq!(open(|_| true, "", "172.16.0.0/12"), "lake");
        assert_eq!(open(|_| false, "", HOME), "");
    }

    #[test]
    fn a_broken_block_is_not_guessed_at() {
        let broken = format!("{}\n", MARKS.end);
        assert!(plan(&shares(&[]), |_| false, &broken, None).is_err());
    }

    #[test]
    fn the_networks_here_are_those_of_cards_that_are_connected() {
        let address = |text: &str, origin, tentative| Address6 {
            cidr: Cidr6::parse(text).unwrap(),
            origin,
            preferred: None,
            valid: None,
            tentative,
        };
        let card = Interface {
            carrier: true,
            addresses: vec![
                Cidr::parse("192.168.1.7/24").unwrap(),
                Cidr::parse("192.168.1.8/24").unwrap(),
            ],
            ipv6: Ipv6 {
                addresses: vec![
                    address("fe80::1/64", Origin::LinkLocal, false),
                    address("fd00:1::5/64", Origin::Stable, false),
                    address("fd00:2::5/64", Origin::Stable, true),
                ],
                ..Ipv6::default()
            },
            ..Interface::default()
        };
        let with = |kind: Kind| Interface { kind, ..card.clone() };
        let expected = [network(HOME), network("fd00:1::/64")];
        assert_eq!(networks_of(std::slice::from_ref(&card)), expected);
        let containers = with(Kind::Bridge { ports: Vec::new() });
        let unplugged = Interface { carrier: false, ..card.clone() };
        for other in [with(Kind::Loopback), with(Kind::Tunnel), containers, unplugged] {
            assert!(networks_of(&[other]).is_empty());
        }
    }
}
