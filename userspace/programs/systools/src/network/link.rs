// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The changes network(8) makes to bonds, VLANs, a card's MTU and what it
//! says over LLDP, as words and checked, before anything looks at the
//! machine.
//!
//! [`parse`] reads the words that follow `network`, [`words`] writes them
//! back, and [`check`] refuses a value that can never work. The web
//! console's actions build an [`Edit`], check it and run its words, so
//! that the page, the API and the command refuse the same values with the
//! same words.

use std::collections::HashSet;

use super::set::{Bad, is_card};
use crate::dhcp_server::mac_of;
use crate::util::{Fail, usage};

/// The usage of the commands [`parse`] reads.
pub const USAGE: &str = "network bond add NAME PORT... [mode MODE] [hash HASH] [lacp-rate slow|fast] \
     [primary PORT] [--try SECONDS]\n       \
     network bond set NAME [mode MODE] [hash HASH] [lacp-rate slow|fast] [primary PORT|none] \
     [ports PORT...] [--try SECONDS]\n       \
     network bond remove NAME [--try SECONDS]\n       \
     network vlan add PARENT NUMBER [--try SECONDS]\n       \
     network vlan remove NAME [--try SECONDS]\n       \
     network mtu CARD BYTES|default [--try SECONDS]\n       \
     network lldp CARD yes|no";

/// How a bond uses its ports, by Linux's names, the default first.
pub const MODES: [&str; 7] = [
    "active-backup",
    "802.3ad",
    "balance-xor",
    "balance-rr",
    "balance-tlb",
    "balance-alb",
    "broadcast",
];

/// What picks a connection's port, the default first.
pub const HASHES: [&str; 3] = ["layer2", "layer2+3", "layer3+4"];

/// How often the switch is asked to send LACP's frames.
pub const RATES: [&str; 2] = ["slow", "fast"];

/// The modes that have a port they prefer.
pub const PRIMARY_MODES: [&str; 3] = ["active-backup", "balance-tlb", "balance-alb"];

/// The most ports the kernel gives a bond.
const PORTS_MAX: usize = 8;

/// The longest name of an interface.
const NAME_MAX: usize = 15;

/// The smallest MTU, IPv6's, and the largest an IP packet's length can
/// say. A card's own largest is checked on the machine.
const MTU_RANGE: std::ops::RangeInclusive<u32> = 1280..=65_535;

/// The words that begin a bond's settings.
const BOND_KEYS: [&str; 5] = ["mode", "hash", "lacp-rate", "primary", "ports"];

/// A change to network(5)'s file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// A new bond.
    BondAdd(Bond),
    /// A change of a bond's settings.
    BondSet(BondChange),
    /// A bond taken away.
    BondRemove(String),
    /// A new VLAN on an interface.
    VlanAdd {
        /// The interface it is on.
        parent: String,
        /// Its number.
        number: u16,
    },
    /// A VLAN, by its name, taken away.
    VlanRemove(String),
    /// The longest packet of a card, or its own default.
    Mtu {
        /// The card, or the bond.
        card: String,
        /// The bytes, `None` for the default.
        mtu: Option<u32>,
    },
    /// Whether a card says who the machine is.
    Lldp {
        /// The card.
        card: String,
        /// Whether it does.
        says: bool,
    },
}

/// A bond to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bond {
    /// Its name.
    pub name: String,
    /// Its ports, by their names or MAC addresses.
    pub ports: Vec<String>,
    /// One of [`MODES`].
    pub mode: String,
    /// One of [`HASHES`].
    pub hash: Option<String>,
    /// One of [`RATES`].
    pub rate: Option<String>,
    /// The port it sends on whenever that one's link is up.
    pub primary: Option<String>,
}

/// What to change of a bond; `None` leaves a setting as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BondChange {
    /// The bond.
    pub name: String,
    /// Its ports from now on.
    pub ports: Option<Vec<String>>,
    /// One of [`MODES`].
    pub mode: Option<String>,
    /// One of [`HASHES`].
    pub hash: Option<String>,
    /// One of [`RATES`].
    pub rate: Option<String>,
    /// The port it prefers, or `none` to prefer none.
    pub primary: Option<String>,
}

/// Reads the words that follow `network`: `bond add ...`, `bond set ...`,
/// `bond remove NAME`, `vlan add PARENT NUMBER`, `vlan remove NAME`, `mtu
/// CARD BYTES` and `lldp CARD yes`.
///
/// # Errors
///
/// A usage error, which says what the words should be.
pub fn parse(words: &[&str]) -> Result<Edit, Fail> {
    let wrong = |why: &str| usage(format!("{why}\nUsage: {USAGE}"));
    Ok(match words {
        ["bond", "add", name, rest @ ..] => {
            let (ports, rest) = rest.split_at(key_at(rest));
            let change = change(name, rest)?;
            if ports.is_empty() || change.ports.is_some() {
                return Err(wrong("bond add takes the ports after the bond's name"));
            }
            Edit::BondAdd(Bond {
                name: change.name,
                ports: ports.iter().map(ToString::to_string).collect(),
                mode: change.mode.unwrap_or_else(|| MODES[0].to_string()),
                hash: change.hash,
                rate: change.rate,
                primary: change.primary,
            })
        }
        ["bond", "set", name, rest @ ..] if !rest.is_empty() => Edit::BondSet(change(name, rest)?),
        ["bond", "remove", name] => Edit::BondRemove((*name).to_string()),
        ["vlan", "add", parent, number] => Edit::VlanAdd {
            parent: (*parent).to_string(),
            number: number.parse().map_err(|_| wrong("a VLAN's number is 1 to 4094"))?,
        },
        ["vlan", "remove", name] => Edit::VlanRemove((*name).to_string()),
        ["mtu", card, bytes] => Edit::Mtu {
            card: (*card).to_string(),
            mtu: match *bytes {
                "default" => None,
                bytes => Some(bytes.parse().map_err(|_| wrong("an MTU is bytes or `default`"))?),
            },
        },
        ["lldp", card, says @ ("yes" | "no")] => {
            Edit::Lldp { card: (*card).to_string(), says: *says == "yes" }
        }
        _ => return Err(wrong("these words are not a command")),
    })
}

/// Where the first of a bond's keys is in `words`, or their number.
fn key_at(words: &[&str]) -> usize {
    words.iter().position(|word| BOND_KEYS.contains(word)).unwrap_or(words.len())
}

/// The bond `name` with the settings `words` give.
fn change(name: &str, mut words: &[&str]) -> Result<BondChange, Fail> {
    let wrong = |why: String| usage(format!("{why}\nUsage: {USAGE}"));
    let mut change = BondChange { name: name.to_string(), ..BondChange::default() };
    while let Some((&key, rest)) = words.split_first() {
        if key == "ports" {
            let (ports, after) = rest.split_at(key_at(rest));
            if ports.is_empty() || change.ports.is_some() {
                return Err(wrong("ports is given once, with one or more ports".into()));
            }
            change.ports = Some(ports.iter().map(ToString::to_string).collect());
            words = after;
            continue;
        }
        let slot = match key {
            "mode" => &mut change.mode,
            "hash" => &mut change.hash,
            "lacp-rate" => &mut change.rate,
            "primary" => &mut change.primary,
            other => {
                return Err(wrong(format!("`{other}` is not mode, hash, lacp-rate or primary")));
            }
        };
        let Some((&value, after)) = rest.split_first() else {
            return Err(wrong(format!("{key} takes a value")));
        };
        if slot.replace(value.to_string()).is_some() {
            return Err(wrong(format!("{key} is given twice")));
        }
        words = after;
    }
    Ok(change)
}

/// The words that [`parse`] reads as `edit`.
pub fn words(edit: &Edit) -> Vec<String> {
    let owned = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
    let keyed = |words: &mut Vec<String>, settings: [(&str, Option<&String>); 4]| {
        for (key, value) in settings {
            if let Some(value) = value {
                words.extend([key.to_string(), value.clone()]);
            }
        }
    };
    match edit {
        Edit::BondAdd(bond) => {
            let mut words = owned(&["bond", "add", &bond.name]);
            words.extend(bond.ports.iter().cloned());
            keyed(
                &mut words,
                [
                    ("mode", Some(&bond.mode)),
                    ("hash", bond.hash.as_ref()),
                    ("lacp-rate", bond.rate.as_ref()),
                    ("primary", bond.primary.as_ref()),
                ],
            );
            words
        }
        Edit::BondSet(change) => {
            let mut words = owned(&["bond", "set", &change.name]);
            keyed(
                &mut words,
                [
                    ("mode", change.mode.as_ref()),
                    ("hash", change.hash.as_ref()),
                    ("lacp-rate", change.rate.as_ref()),
                    ("primary", change.primary.as_ref()),
                ],
            );
            if let Some(ports) = &change.ports {
                words.push("ports".to_string());
                words.extend(ports.iter().cloned());
            }
            words
        }
        Edit::BondRemove(name) => owned(&["bond", "remove", name]),
        Edit::VlanAdd { parent, number } => owned(&["vlan", "add", parent, &number.to_string()]),
        Edit::VlanRemove(name) => owned(&["vlan", "remove", name]),
        Edit::Mtu { card, mtu } => {
            let bytes = mtu.map_or_else(|| "default".to_string(), |mtu| mtu.to_string());
            owned(&["mtu", card, &bytes])
        }
        Edit::Lldp { card, says } => owned(&["lldp", card, if *says { "yes" } else { "no" }]),
    }
}

/// Whether `name` may name a bond or a VLAN's parent: a short name in
/// small letters, as netd reads a section's, that is no card's to be, no
/// MAC address and no VLAN's.
pub fn is_link_name(name: &str) -> bool {
    let card_like = name
        .strip_prefix("net")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
    is_plain(name) && !card_like
}

/// Whether `name` is a short name in small letters without a dot, other
/// than `lo`.
fn is_plain(name: &str) -> bool {
    name.len() <= NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        && name != "lo"
}

/// The parent and number of a VLAN that netd makes, from its name, as
/// `bond0.20`.
pub fn vlan_of(name: &str) -> Option<(&str, u16)> {
    let (parent, number) = name.split_once('.')?;
    let number: u16 = number.parse().ok().filter(|number| (1..=4094).contains(number))?;
    // Written one way, so that a VLAN has one name.
    let plain = is_plain(parent) && name.len() <= NAME_MAX;
    (plain && name == format!("{parent}.{number}")).then_some((parent, number))
}

/// The checks of `edit` that need no machine.
///
/// # Errors
///
/// The first value that cannot work, by its field: `name`, `ports`,
/// `mode`, `hash`, `rate`, `primary`, `parent`, `number`, `card` or `mtu`.
pub fn check(edit: &Edit) -> Result<(), Bad> {
    match edit {
        Edit::BondAdd(bond) => {
            check_bond_name(&bond.name)?;
            check_ports(&bond.name, &bond.ports)?;
            check_settings(Some(&bond.mode), bond.hash.as_deref(), bond.rate.as_deref())?;
            if let Some(primary) = &bond.primary {
                check_primary(primary, Some(&bond.mode), Some(&bond.ports))?;
            }
        }
        Edit::BondSet(change) => {
            check_bond_name(&change.name)?;
            if let Some(ports) = &change.ports {
                check_ports(&change.name, ports)?;
            }
            let (mode, hash) = (change.mode.as_deref(), change.hash.as_deref());
            check_settings(mode, hash, change.rate.as_deref())?;
            if let Some(primary) = change.primary.as_deref().filter(|&primary| primary != "none") {
                check_primary(primary, mode, change.ports.as_deref())?;
            }
            let nothing = BondChange { name: change.name.clone(), ..BondChange::default() };
            if *change == nothing {
                return Err(Bad::new("name", "say what of the bond to change"));
            }
        }
        Edit::BondRemove(name) => check_bond_name(name)?,
        Edit::VlanAdd { parent, number } => {
            // A card's name is one, though it is no bond's to be.
            if !is_plain(parent) {
                let why = "a VLAN is on a card or a bond, named in small letters";
                return Err(Bad::new("parent", why));
            }
            if !(1..=4094).contains(number) {
                return Err(Bad::new("number", format!("a VLAN is 1 to 4094, not {number}")));
            }
            let name = format!("{parent}.{number}");
            if name.len() > NAME_MAX {
                let why = format!("{name} is longer than the {NAME_MAX} characters a name has");
                return Err(Bad::new("parent", why));
            }
        }
        Edit::VlanRemove(name) => {
            if vlan_of(name).is_none() {
                let why = format!("{name} is not a VLAN's name, as bond0.20 is");
                return Err(Bad::new("name", why));
            }
        }
        Edit::Mtu { card, mtu } => {
            // A VLAN is a section of its own, with an MTU of its own.
            if !is_card(card) {
                return Err(card_name());
            }
            if let Some(mtu) = mtu
                && !MTU_RANGE.contains(mtu)
            {
                let why = format!(
                    "an MTU is {} to {} bytes, not {mtu}",
                    MTU_RANGE.start(),
                    MTU_RANGE.end()
                );
                return Err(Bad::new("mtu", why));
            }
        }
        Edit::Lldp { card, .. } => {
            if !is_card(card) {
                return Err(card_name());
            }
        }
    }
    Ok(())
}

fn card_name() -> Bad {
    let why = "a card is named by 1 to 15 letters, digits, ., - and _, or by its MAC address";
    Bad::new("card", why)
}

fn check_bond_name(name: &str) -> Result<(), Bad> {
    if is_link_name(name) {
        return Ok(());
    }
    let why = format!(
        "a bond's name is 1 to {NAME_MAX} small letters, digits, - and _, starts with a letter, \
         and is not a card's, as bond0 is"
    );
    Err(Bad::new("name", why))
}

fn check_ports(bond: &str, ports: &[String]) -> Result<(), Bad> {
    let bad = |why: String| Err(Bad::new("ports", why));
    if ports.is_empty() {
        return bad("a bond has at least one port".into());
    }
    if ports.len() > PORTS_MAX {
        return bad(format!("a bond has at most {PORTS_MAX} ports"));
    }
    let mut seen = HashSet::new();
    for port in ports {
        if !is_card(port) || BOND_KEYS.contains(&port.as_str()) || port == bond || port == "lo" {
            return bad(format!("{port} is not a card: name it, or give its MAC address"));
        }
        if !seen.insert(port.to_ascii_lowercase()) {
            return bad(format!("{port} is given twice"));
        }
    }
    Ok(())
}

fn check_settings(mode: Option<&str>, hash: Option<&str>, rate: Option<&str>) -> Result<(), Bad> {
    let one = |field, what: &str, value: Option<&str>, known: &[&str]| match value {
        Some(value) if !known.contains(&value) => {
            let why = format!("{what} is one of {}, not {value}", known.join(", "));
            Err(Bad::new(field, why))
        }
        _ => Ok(()),
    };
    one("mode", "a mode", mode, &MODES)?;
    one("hash", "a hash", hash, &HASHES)?;
    one("rate", "a LACP rate", rate, &RATES)
}

/// A preferred port is a port of the bond, in a mode that has one. What a
/// change leaves as it is, the machine's settings say.
fn check_primary(primary: &str, mode: Option<&str>, ports: Option<&[String]>) -> Result<(), Bad> {
    let bad = |why: String| Err(Bad::new("primary", why));
    if let Some(mode) = mode
        && !PRIMARY_MODES.contains(&mode)
    {
        return bad(format!("only {} have a primary port", PRIMARY_MODES.join(", ")));
    }
    if !is_card(primary) || primary == "none" {
        return bad(format!("{primary} is not a card: name it, or give its MAC address"));
    }
    // A name and a MAC address may be the same card, which only the
    // machine can tell.
    let is_mac = |port: &str| mac_of(port).is_some();
    if let Some(ports) = ports
        && ports.iter().all(|port| is_mac(port) == is_mac(primary))
        && !ports.iter().any(|port| port.eq_ignore_ascii_case(primary))
    {
        return bad(format!("{primary} is not one of the bond's ports"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(line: &str) -> Edit {
        parse(&line.split_whitespace().collect::<Vec<_>>()).unwrap()
    }

    fn bad(line: &str) -> (&'static str, String) {
        let bad = check(&edit(line)).unwrap_err();
        (bad.field, bad.why)
    }

    #[test]
    fn each_command_reads_back_from_the_words_it_writes() {
        for line in [
            "bond add bond0 net0 net1",
            "bond add bond0 net0 mode 802.3ad hash layer3+4 lacp-rate fast",
            "bond add bond0 net0 52:54:00:12:34:56 primary net0",
            "bond set bond0 mode balance-xor",
            "bond set bond0 primary none ports net2 net3",
            "bond remove bond0",
            "vlan add bond0 20",
            "vlan remove bond0.20",
            "mtu net0 9000",
            "mtu bond0 default",
            "lldp net0 yes",
            "lldp net0 no",
        ] {
            let read = edit(line);
            assert_eq!(check(&read), Ok(()), "{line}");
            let written = words(&read);
            let again: Vec<&str> = written.iter().map(String::as_str).collect();
            assert_eq!(parse(&again).unwrap(), read, "{line}");
        }
    }

    #[test]
    fn a_bond_is_active_backup_unless_told() {
        let Edit::BondAdd(bond) = edit("bond add bond0 net0 net1") else { panic!() };
        assert_eq!((bond.mode.as_str(), bond.ports.len()), ("active-backup", 2));
        assert_eq!((bond.hash, bond.rate, bond.primary), (None, None, None));
    }

    #[test]
    fn words_that_are_no_command_are_a_usage_error() {
        for line in [
            "bond",
            "bond add bond0",
            "bond add bond0 mode 802.3ad",
            "bond add bond0 net0 ports net1",
            "bond add bond0 net0 mode",
            "bond add bond0 net0 mode xor mode xor",
            "bond set bond0",
            "bond set bond0 ports",
            "bond set bond0 net1",
            "bond remove",
            "vlan add bond0 twenty",
            "vlan add bond0",
            "mtu net0 jumbo",
            "lldp net0 maybe",
        ] {
            let error = parse(&line.split_whitespace().collect::<Vec<_>>()).unwrap_err();
            assert!(error.usage && error.message.contains("Usage: network bond"), "{line}");
        }
    }

    #[test]
    fn a_value_that_can_never_work_is_refused_by_its_field() {
        for (line, field) in [
            ("bond add net0 net1", "name"),
            ("bond add Bond0 net1", "name"),
            ("bond add bond0.1 net1", "name"),
            ("bond add lo net1", "name"),
            ("bond add a-name-that-is-long net1", "name"),
            ("bond add bond0 net1 net1", "ports"),
            ("bond add bond0 bond0", "ports"),
            ("bond add bond0 ../x", "ports"),
            ("bond add bond0 n1 n2 n3 n4 n5 n6 n7 n8 n9", "ports"),
            ("bond add bond0 net1 mode fast", "mode"),
            ("bond add bond0 net1 hash layer4", "hash"),
            ("bond add bond0 net1 lacp-rate 1", "rate"),
            ("bond add bond0 net1 primary net2", "primary"),
            ("bond add bond0 net1 primary none", "primary"),
            ("bond add bond0 net1 mode 802.3ad primary net1", "primary"),
            ("bond set bond0 ports net1 primary net2", "primary"),
            ("vlan add bond0 0", "number"),
            ("vlan add bond0 4095", "number"),
            ("vlan add bond0.20 5", "parent"),
            ("vlan add a-long-parent 4094", "parent"),
            ("vlan remove bond0", "name"),
            ("vlan remove bond0.020", "name"),
            ("mtu net0 1279", "mtu"),
            ("mtu net0 70000", "mtu"),
            ("mtu ../x 1500", "card"),
            ("lldp ../x yes", "card"),
        ] {
            assert_eq!(bad(line).0, field, "{line}");
        }
        assert_eq!(bad("vlan add bond0 5000").1, "a VLAN is 1 to 4094, not 5000");
        let empty = Edit::BondSet(BondChange { name: "bond0".into(), ..BondChange::default() });
        assert_eq!(check(&empty).unwrap_err().field, "name");
    }

    #[test]
    fn a_vlans_name_gives_its_parent_and_number() {
        assert_eq!(vlan_of("bond0.20"), Some(("bond0", 20)));
        assert_eq!(vlan_of("net0.4094"), Some(("net0", 4094)));
        for name in ["net0", "net0.0", "net0.+5", ".5", "net0.5.6"] {
            assert_eq!(vlan_of(name), None, "{name}");
        }
    }
}
