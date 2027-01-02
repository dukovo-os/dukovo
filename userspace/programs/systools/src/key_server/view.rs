// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `key-server status`, and which keys `forget` removes.
//!
//! The keys go in pairs, one that signs the list and one that computers ask
//! with, made together and replaced together. A person sees the signing
//! key's thumbprint, which is what another computer shows when it is set up;
//! `forget` takes the pair.
//!
//! Only root reads the keys. Anyone else is shown what the running server
//! tells the whole network anyway.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use key_server::{Advertisement, Held, Keys, Place, Use};
use manifest::service;
use serde::Serialize;

use super::serve::{self, Uses};
use super::{FOLDER, SERVICE, port_of};
use crate::ip::{self, Origin};
use crate::util::{self, Fail, fail};
use crate::{json, servicefiles};

/// How long the server on this computer is waited for.
const WAIT: Duration = Duration::from_secs(2);

/// A pair of keys.
struct Pair<'a> {
    signing: Option<&'a Held>,
    exchange: Option<&'a Held>,
}

impl Pair<'_> {
    fn is_advertised(&self) -> bool {
        self.signing.or(self.exchange).is_some_and(|held| held.is_advertised)
    }

    fn since(&self) -> Option<SystemTime> {
        self.signing.or(self.exchange).and_then(|held| held.since)
    }

    fn names(&self) -> Vec<String> {
        [self.signing, self.exchange].into_iter().flatten().map(|h| h.key.thumbprint()).collect()
    }
}

/// The keys in pairs, the advertised first, then the newest. A pair is a
/// signing key and the exchange key of the same kind whose file is nearest
/// to it in time, which also pairs the keys of a folder that Tang made.
fn pairs(keys: &Keys) -> Vec<Pair<'_>> {
    let of = |purpose| keys.all().iter().filter(move |held| held.key.purpose == purpose);
    let mut left: Vec<&Held> = of(Use::Exchange).collect();
    let apart = |a: Option<SystemTime>, b: Option<SystemTime>| match (a, b) {
        (Some(a), Some(b)) => a.duration_since(b).unwrap_or_else(|e| e.duration()),
        _ => Duration::MAX,
    };
    let mut pairs: Vec<Pair> = of(Use::Signing)
        .map(|signing| {
            let partner = left
                .iter()
                .enumerate()
                .filter(|(_, held)| held.is_advertised == signing.is_advertised)
                .min_by_key(|(_, held)| apart(held.since, signing.since))
                .map(|(at, _)| at);
            Pair { signing: Some(signing), exchange: partner.map(|at| left.remove(at)) }
        })
        .collect();
    pairs.extend(left.into_iter().map(|held| Pair { signing: None, exchange: Some(held) }));
    pairs.sort_by_key(|pair| {
        (std::cmp::Reverse(pair.is_advertised()), std::cmp::Reverse(pair.since()))
    });
    pairs
}

/// The keys that `forget NAME` removes: the old pair that holds it.
///
/// # Errors
///
/// A sentence for the person.
pub fn forgettable(keys: &Keys, name: &str) -> Result<Vec<String>, String> {
    let named = |held: Option<&Held>| held.is_some_and(|held| held.key.is_named(name));
    let pair = pairs(keys)
        .into_iter()
        .find(|pair| named(pair.signing) || named(pair.exchange))
        .ok_or_else(|| format!("no key has the thumbprint {name}: see key-server status"))?;
    if pair.is_advertised() {
        return Err("that is the key in use: make new keys with key-server rotate first".into());
    }
    Ok(pair.names())
}

/// The old keys that no computer has asked for since new ones took their
/// place.
pub fn unused(keys: &Keys, uses: &Uses) -> Vec<String> {
    let pairs = pairs(keys);
    let replaced = pairs.iter().filter(|p| p.is_advertised()).filter_map(Pair::since).min();
    let replaced = replaced.map_or(u64::MAX, seconds);
    let asked = |pair: &Pair| {
        pair.names().iter().any(|name| uses.get(name).is_some_and(|used| used.last >= replaced))
    };
    let old = pairs.iter().filter(|pair| !pair.is_advertised() && !asked(pair));
    old.flat_map(Pair::names).collect()
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// A key as `status` shows it.
#[derive(Debug, Serialize)]
struct Key {
    /// The thumbprint to compare.
    thumbprint: String,
    /// Whether new computers are set up with it.
    in_use: bool,
    since: Option<String>,
    last_used: Option<String>,
    asked_today: Option<u32>,
}

/// What `status` shows.
#[derive(Debug, Serialize)]
struct Status {
    /// Whether it starts with the computer.
    on: bool,
    running: bool,
    port: u16,
    addresses: Vec<String>,
    /// Whether every key is listed with its times, which only an
    /// administrator sees.
    complete: bool,
    keys: Vec<Key>,
}

/// The URLs at which `interfaces` can be reached on `port`.
fn addresses(interfaces: &[ip::Interface], port: u16) -> Vec<String> {
    let mut found: Vec<IpAddr> = Vec::new();
    let reachable = |one: &&ip::Interface| {
        !one.loopback && one.carrier && one.master.is_none() && one.kind != ip::Kind::Tunnel
    };
    for interface in interfaces.iter().filter(reachable) {
        found.extend(interface.addresses.iter().map(|cidr| IpAddr::V4(cidr.ip)));
        let v6 =
            interface.ipv6.addresses.iter().filter(|a| {
                !a.tentative && !matches!(a.origin, Origin::LinkLocal | Origin::Temporary)
            });
        found.extend(v6.map(|a| IpAddr::V6(a.cidr.ip)));
    }
    let url =
        |address: &IpAddr| Place { host: address.to_string(), port, prefix: String::new() }.url();
    found.iter().map(url).collect()
}

/// The keys of the folder, as `status` shows them.
fn listed(keys: &Keys, uses: &Uses, now: u64) -> Vec<Key> {
    let time = |time: u64| json::time(i64::try_from(time).unwrap_or(0));
    pairs(keys)
        .iter()
        .filter_map(|pair| {
            let held = pair.signing.or(pair.exchange)?;
            let used = pair.exchange.and_then(|held| uses.get(&held.key.thumbprint()));
            Some(Key {
                thumbprint: held.key.thumbprint(),
                in_use: pair.is_advertised(),
                since: pair.since().map(|since| time(seconds(since))),
                last_used: used.map(|used| time(used.last)),
                asked_today: Some(used.map_or(0, |used| used.today(now))),
            })
        })
        .collect()
}

/// The keys the server on `port` of this computer advertises; `None` if it
/// does not answer.
fn asked(port: u16) -> Option<Vec<String>> {
    let place = Place { host: "localhost".into(), port, prefix: String::new() };
    let list = place.ask(Ipv4Addr::LOCALHOST.into(), &Advertisement::request(None), WAIT).ok()?;
    Advertisement::read(&list).ok().map(|list| list.thumbprints())
}

/// Gathers what `status` shows.
fn gather() -> Result<Status, Fail> {
    let file = servicefiles::text(SERVICE)?;
    let on = service::from_toml(&file).is_ok_and(|file| file.enabled);
    let port = port_of(&file);
    let interfaces = ip::read_interfaces(Path::new(ip::INTERFACES), Path::new(ip::ROUTES))
        .map_err(|why| fail(format!("cannot read the network interfaces: {why}")))?;
    let advertised = asked(port);
    let complete = util::own_user() == 0 && Path::new(FOLDER).is_dir();
    let keys = if complete {
        let folder = Path::new(FOLDER);
        let keys = Keys::open(folder).map_err(|why| util::failed(&FOLDER, why))?;
        listed(&keys, &serve::read_uses(folder), serve::now())
    } else {
        let told = advertised.iter().flatten();
        told.map(|thumbprint| Key {
            thumbprint: thumbprint.clone(),
            in_use: true,
            since: None,
            last_used: None,
            asked_today: None,
        })
        .collect()
    };
    let addresses = addresses(&interfaces, port);
    Ok(Status { on, running: advertised.is_some(), port, addresses, complete, keys })
}

/// What `status` prints without `--json`.
fn words(status: &Status) -> String {
    let mut text = match (status.on, status.running) {
        (true, true) => "The key server is on.\n".to_owned(),
        (true, false) => "The key server is on but does not answer. \
                          See: sudo service key-server status\n"
            .to_owned(),
        (false, true) => "The key server runs, and does not start with the computer.\n".to_owned(),
        (false, false) => "The key server is off. Turn it on with: sudo key-server on\n".to_owned(),
    };
    if status.on || status.running {
        text += "Address to give another computer:\n";
        if status.addresses.is_empty() {
            text += "  none: this computer is on no network now\n";
        }
        for address in &status.addresses {
            text += &format!("  {address}\n");
        }
    }
    let (now, old): (Vec<&Key>, Vec<&Key>) = status.keys.iter().partition(|key| key.in_use);
    for (title, keys) in [("Key", now), ("Old keys that still answer", old)] {
        if keys.is_empty() {
            continue;
        }
        text += &match title {
            "Key" => "Key (compare this with what the other computer shows):\n".to_owned(),
            title => format!("{title}:\n"),
        };
        for key in keys {
            text += &format!("  {}\n", key.thumbprint);
            if let Some(since) = &key.since {
                let used = key.last_used.as_deref().unwrap_or("never");
                let today = key.asked_today.unwrap_or(0);
                text += &format!("    since {since}, last used {used}, {today} today\n");
            }
        }
    }
    if !status.complete {
        text += "For when the keys were used, run: sudo key-server status\n";
    }
    text
}

/// `key-server status [--json]`.
pub fn show(json: bool) -> Result<i32, Fail> {
    let status = gather()?;
    if json {
        json::print(&status)?;
    } else {
        print!("{}", words(&status));
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
