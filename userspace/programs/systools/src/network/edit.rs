// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `network bond`, `network vlan`, `network mtu` and `network lldp`: each
//! edits network(5)'s file, which netd then reads, at once or as the trial
//! `network` (ADRs 0676 to 0678); and `network blink`, which changes no
//! setting.
//!
//! [`planned`] makes the new file from the old one and the machine, and
//! refuses what netd could not do or what would lose a port's settings.
//! When a change does not come about, the system's log says why netd could
//! not make it.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use super::link::{self, Bond, BondChange, Edit};
use super::sections::File;
use super::set::{need_root, put, wrong_of};
use super::view::{Machine, Sources};
use crate::ip::{self, Interface, Kind, Network};
use crate::net_errors;
use crate::netd::{self, Setup};
use crate::trial;
use crate::util::{self, Fail, fail, usage};

/// The settings of a section that are about its addresses, which a port's
/// section hands to its bond; a port loses every other.
const ADDRESS_KEYS: [&str; 5] = ["address", "router", "dns", "dhcp", "metered"];

/// How long `network blink` blinks unless told, in seconds.
const BLINK_SECONDS: u32 = 300;

/// The longest the kernel blinks a light, in seconds.
const BLINK_MOST: u32 = 3600;

/// `network bond|vlan|mtu|lldp` with `words` after `network`, tried for
/// `seconds` when given.
///
/// # Errors
///
/// A usage error for words that are not a command's; a refusal of a value
/// or of what the machine cannot do (NET-181, NET-186 to NET-189), or while
/// the network settings are being tried (NET-176); or what failed.
pub(super) fn run(words: &[&str], seconds: Option<u32>) -> Result<i32, Fail> {
    let edit = link::parse(words)?;
    link::check(&edit).map_err(|bad| fail(bad.why))?;
    need_root(words.first().copied().unwrap_or_default())?;
    if trial::running(super::set::TRIAL)?.is_some() {
        return Err(net_errors::network_is_tried());
    }
    let machine = Machine::read(&Sources::system())?;
    let settings = Path::new(netd::SETTINGS);
    let text = match fs::read_to_string(settings) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(util::failed(&netd::SETTINGS, error)),
    };
    let new = planned(&machine, &text, &edit)?;
    println!("network: {}", link::words(&edit).join(" "));
    if new == text {
        println!("network: {} says so already", netd::SETTINGS);
        return Ok(0);
    }
    put(settings, &new, seconds)
}

/// network(5)'s file as `edit` leaves it.
fn planned(machine: &Machine, text: &str, edit: &Edit) -> Result<String, Fail> {
    let mut file = File::read(text);
    let plan = Plan { machine, sections: &netd::parse_settings(text).0 };
    match edit {
        Edit::BondAdd(bond) => plan.bond_add(&mut file, bond)?,
        Edit::BondSet(change) => plan.bond_set(&mut file, change)?,
        Edit::BondRemove(name) => plan.bond_remove(&mut file, name)?,
        Edit::VlanAdd { parent, number } => plan.vlan_add(&mut file, parent, *number)?,
        Edit::VlanRemove(name) => plan.vlan_remove(&mut file, name)?,
        Edit::Mtu { card, mtu } => plan.mtu(&mut file, card, *mtu)?,
        Edit::Lldp { card, says } => {
            let section = plan.section_for(card)?;
            file.set(&section, "lldp", Some(if *says { "yes" } else { "no" }));
        }
    }
    let new = file.text();
    let old_wrong = wrong_of(text);
    if let Some(why) = wrong_of(&new).into_iter().find(|why| !old_wrong.contains(why)) {
        return Err(fail(format!("netd would leave out what the change writes: {why}")));
    }
    Ok(new)
}

/// The machine, and the settings as they are before the edit.
struct Plan<'a> {
    machine: &'a Machine,
    sections: &'a [(String, Setup)],
}

impl Plan<'_> {
    fn setup(&self, name: &str) -> Option<&Setup> {
        self.sections.iter().find(|(section, _)| section == name).map(|(_, setup)| setup)
    }

    /// The bond the section `name` makes.
    fn bond_in_file(&self, name: &str) -> Result<Bond, Fail> {
        let bond = self.setup(name).and_then(|setup| setup.bond.bond(name));
        bond.ok_or_else(|| net_errors::not_in_settings("bond", name))
    }

    /// The name of the section of the card, when it has one.
    fn section_of(&self, card: &Interface) -> Option<String> {
        let mac = card.own_mac();
        netd::section_of(self.sections, &card.name, &mac).map(|(name, _)| name.clone())
    }

    /// The bond of network(5), other than `but`, that has the card.
    fn bond_with(&self, card: &Interface, but: &str) -> Option<&str> {
        let has = |setup: &Setup| setup.bond.ports.iter().flatten().any(|port| is(port, card));
        let found = self.sections.iter().find(|(name, setup)| name != but && has(setup));
        found.map(|(name, _)| name.as_str())
    }

    /// The card a port's name or MAC address means, if no other bond,
    /// bridge or VLAN has it.
    fn free_card(&self, port: &str, bond: &str) -> Result<&Interface, Fail> {
        let card = self.machine.card(port).ok_or_else(|| net_errors::no_such_card(port))?;
        let master = card.master.as_deref().filter(|&master| master != bond);
        if let Some(other) = master.or_else(|| self.bond_with(card, bond)) {
            let why = format!("is a port of {other} already: take it out of {other} first");
            return Err(net_errors::card_is_taken(&card.name, &why));
        }
        let vlan = self
            .machine
            .interfaces
            .iter()
            .find(|i| matches!(&i.kind, Kind::Vlan { parent, .. } if *parent == card.name));
        if let Some(vlan) = vlan {
            let why = format!("has the VLAN {} on it: remove that first", vlan.name);
            return Err(net_errors::card_is_taken(&card.name, &why));
        }
        Ok(card)
    }

    /// The cards of `ports`, each free and given once.
    fn cards(&self, ports: &[String], bond: &str) -> Result<Vec<&Interface>, Fail> {
        let mut cards: Vec<&Interface> = Vec::new();
        for port in ports {
            let card = self.free_card(port, bond)?;
            if cards.iter().any(|have| have.name == card.name) {
                return Err(fail(format!("{} is given twice", card.name)));
            }
            cards.push(card);
        }
        Ok(cards)
    }

    /// Takes each card's own section out of the file, and gives the bond
    /// the address lines of the one that has any.
    fn take_settings(&self, file: &mut File, bond: &str, cards: &[&Interface]) -> Result<(), Fail> {
        let addresses = |key: &str| ADDRESS_KEYS.contains(&key);
        let mut taken: Option<(&str, Vec<String>)> = None;
        for card in cards {
            let Some(section) = self.section_of(card).filter(|section| section != bond) else {
                continue;
            };
            let settings = file.settings(&section);
            if let Some((key, _)) = settings.iter().find(|(key, _)| !addresses(key)) {
                return Err(net_errors::port_has_settings(
                    &card.name,
                    &format!("`{key}` of its own, which a bond's port loses"),
                ));
            }
            let lines: Vec<String> = settings.iter().map(|(_, line)| (*line).to_string()).collect();
            if lines.is_empty() {
                continue;
            }
            let bond_has = file.settings(bond).iter().any(|(key, _)| addresses(key));
            if let Some((other, _)) = taken.as_ref() {
                let why = format!("addresses of its own, and so has {other}: keep one of them");
                return Err(net_errors::port_has_settings(&card.name, &why));
            }
            if bond_has {
                let why = format!("addresses of its own, and so has {bond}: keep one of them");
                return Err(net_errors::port_has_settings(&card.name, &why));
            }
            taken = Some((&card.name, lines));
            file.remove(&section);
        }
        if let Some((_, lines)) = taken {
            file.append(bond, lines);
        }
        Ok(())
    }

    fn bond_add(&self, file: &mut File, bond: &Bond) -> Result<(), Fail> {
        let name = &bond.name;
        if self.setup(name).is_some_and(|setup| setup.bond.ports.is_some()) {
            return Err(fail(format!(
                "there is a bond {name} already: change it with `network bond set {name}`"
            )));
        }
        if self.machine.interface(name).is_some() {
            return Err(fail(format!("there is an interface {name} already")));
        }
        let cards = self.cards(&bond.ports, name)?;
        file.set(name, "ports", Some(&macs(&cards)));
        file.set(name, "mode", Some(&bond.mode));
        file.set(name, "hash", bond.hash.as_deref());
        file.set(name, "lacp-rate", bond.rate.as_deref());
        if let Some(primary) = &bond.primary {
            file.set(name, "primary", Some(&primary_mac(primary, &cards)?));
        }
        self.take_settings(file, name, &cards)
    }

    fn bond_set(&self, file: &mut File, change: &BondChange) -> Result<(), Fail> {
        let name = &change.name;
        let bond = self.bond_in_file(name)?;
        let ports = change.ports.as_ref().unwrap_or(&bond.ports);
        let cards = self.cards(ports, name)?;
        if change.ports.is_some() {
            file.set(name, "ports", Some(&macs(&cards)));
            self.take_settings(file, name, &cards)?;
        }
        for (key, value) in
            [("mode", &change.mode), ("hash", &change.hash), ("lacp-rate", &change.rate)]
        {
            if let Some(value) = value {
                file.set(name, key, Some(value));
            }
        }
        let mode = change.mode.as_ref().unwrap_or(&bond.mode);
        let has_primary = link::PRIMARY_MODES.contains(&mode.as_str());
        match change.primary.as_deref() {
            Some("none") => file.set(name, "primary", None),
            Some(primary) if has_primary => {
                file.set(name, "primary", Some(&primary_mac(primary, &cards)?));
            }
            Some(_) => return Err(fail(format!("a bond in {mode} has no primary port"))),
            // The old one goes when the mode has none, or it left the bond.
            None => {
                let kept = bond.primary.as_deref().is_some_and(|primary| {
                    has_primary && cards.iter().any(|card| is(primary, card))
                });
                if !kept {
                    file.set(name, "primary", None);
                }
            }
        }
        Ok(())
    }

    /// A VLAN of the machine or of the file on `name`.
    fn vlan_on(&self, name: &str) -> Option<String> {
        let made = self
            .machine
            .interfaces
            .iter()
            .find(|i| matches!(&i.kind, Kind::Vlan { parent, .. } if parent == name));
        let said = self.sections.iter().find(|(section, setup)| {
            setup.vlan == Some(true)
                && link::vlan_of(section).is_some_and(|(parent, _)| parent == name)
        });
        made.map(|vlan| vlan.name.clone()).or_else(|| said.map(|(section, _)| section.clone()))
    }

    fn bond_remove(&self, file: &mut File, name: &str) -> Result<(), Fail> {
        self.bond_in_file(name)?;
        if let Some(vlan) = self.vlan_on(name) {
            return Err(fail(format!(
                "{name} has the VLAN {vlan} on it: `network vlan remove {vlan}` first"
            )));
        }
        file.remove(name);
        Ok(())
    }

    fn vlan_add(&self, file: &mut File, parent: &str, number: u16) -> Result<(), Fail> {
        let name = format!("{parent}.{number}");
        if let Some(interface) = self.machine.interface(parent) {
            if let Some(master) = &interface.master {
                let why = format!("is a port of {master}: put the VLAN on {master}");
                return Err(net_errors::card_is_taken(parent, &why));
            }
        } else if self.bond_in_file(parent).is_err() {
            return Err(net_errors::no_such_card(parent));
        }
        if self.setup(&name).is_some_and(|setup| setup.vlan == Some(true))
            || self.machine.interface(&name).is_some()
        {
            return Err(fail(format!("there is a VLAN {name} already")));
        }
        file.set(&name, "vlan", Some("yes"));
        Ok(())
    }

    fn vlan_remove(&self, file: &mut File, name: &str) -> Result<(), Fail> {
        if self.setup(name).is_none_or(|setup| setup.vlan != Some(true)) {
            return Err(net_errors::not_in_settings("VLAN", name));
        }
        file.remove(name);
        Ok(())
    }

    /// The name of the section that sets up `wanted`, a card, or a bond or
    /// VLAN of the machine or of the file; a new card's is its MAC address.
    fn section_for(&self, wanted: &str) -> Result<String, Fail> {
        if let Some(card) = self.machine.card(wanted) {
            return Ok(self.section_of(card).unwrap_or_else(|| card.own_mac()));
        }
        let linked = self
            .machine
            .interface(wanted)
            .is_some_and(|i| matches!(i.kind, Kind::Bond { .. } | Kind::Vlan { .. }));
        let written = self
            .setup(wanted)
            .is_some_and(|setup| setup.bond.ports.is_some() || setup.vlan == Some(true));
        if linked || written {
            return Ok(wanted.to_string());
        }
        Err(net_errors::no_such_card(wanted))
    }

    fn mtu(&self, file: &mut File, wanted: &str, mtu: Option<u32>) -> Result<(), Fail> {
        let section = self.section_for(wanted)?;
        // Only a card is looked for in the bonds of network(5): a bond and a
        // VLAN have the MAC address of a port, and would be taken for it.
        if let Some(card) = self.machine.card(wanted) {
            let bond = card.master.as_deref().or_else(|| self.bond_with(card, ""));
            if let Some(bond) = bond {
                let why = format!("is a port of {bond}, and has its MTU: set {bond}'s");
                return Err(net_errors::card_is_taken(&card.name, &why));
            }
        }
        let interface = self.machine.card(wanted).or_else(|| self.machine.interface(wanted));
        // A bond not made yet takes what each of its ports does.
        let most = match interface {
            Some(interface) => self.machine.mtu_most(&interface.name),
            None => self.setup(wanted).and_then(|setup| {
                let ports = setup.bond.ports.iter().flatten();
                ports.filter_map(|port| self.machine.mtu_most(&self.machine.card(port)?.name)).min()
            }),
        };
        if let (Some(mtu), Some(most)) = (mtu, most)
            && mtu > most
        {
            return Err(net_errors::mtu_too_large(wanted, mtu, most));
        }
        let value = mtu.map_or_else(|| "default".to_string(), |mtu| mtu.to_string());
        file.set(&section, "mtu", Some(&value));
        Ok(())
    }
}

/// Whether `port`, as a `ports` line writes it, is the card.
fn is(port: &str, card: &Interface) -> bool {
    port.eq_ignore_ascii_case(&card.name) || port.eq_ignore_ascii_case(&card.own_mac())
}

/// The `ports` line's value: the cards' MAC addresses, which stay when
/// the cards are numbered differently.
fn macs(cards: &[&Interface]) -> String {
    let macs: Vec<String> = cards.iter().map(|card| card.own_mac()).collect();
    macs.join(" ")
}

/// The MAC address of the port of `cards` that `primary` names.
fn primary_mac(primary: &str, cards: &[&Interface]) -> Result<String, Fail> {
    let card = cards.iter().find(|card| is(primary, card));
    let card = card.ok_or_else(|| {
        fail(format!("{primary} is not one of the bond's ports, as its primary one must be"))
    })?;
    Ok(card.own_mac())
}

/// What the words after `blink PORT` say: how many seconds, 0 to stop.
fn blink_seconds(words: &[&str]) -> Result<u32, Fail> {
    let wrong = || usage("Usage: network blink PORT [SECONDS|stop], 1 to 3600 seconds".into());
    match words {
        [] => Ok(BLINK_SECONDS),
        ["stop"] => Ok(0),
        [seconds] => {
            let seconds = seconds.parse().ok().filter(|s| (1..=BLINK_MOST).contains(s));
            seconds.ok_or_else(wrong)
        }
        _ => Err(wrong()),
    }
}

/// `network blink` with the words after `blink`.
///
/// # Errors
///
/// A usage error; a refusal for a card the machine does not have (NET-181)
/// or whose lights cannot blink; the kernel's refusal.
pub(super) fn blink(words: &[&str]) -> Result<i32, Fail> {
    let Some((&port, rest)) = words.split_first() else {
        return Err(usage("Usage: network blink PORT [SECONDS|stop]".into()));
    };
    let seconds = blink_seconds(rest)?;
    need_root("blink")?;
    let sources = Sources::system();
    let machine = Machine::read(&sources)?;
    blink_on(&machine, &sources.interfaces, &ip::Slots, port, seconds)
}

fn blink_on(
    machine: &Machine,
    interfaces: &Path,
    network: &dyn Network,
    port: &str,
    seconds: u32,
) -> Result<i32, Fail> {
    let card = machine.card(port).ok_or_else(|| net_errors::no_such_card(port))?;
    let features = fs::read_to_string(interfaces.join(&card.name).join("features"));
    if !features.is_ok_and(|text| text.lines().any(|line| line == "blink card")) {
        return Err(fail(format!("{}'s card has no light it can blink", card.name)));
    }
    network.blink(card.index, seconds).map_err(|status| {
        let why = crate::sys::status_name(status.0);
        fail(format!("{}: the kernel refused to blink it: {why}", card.name))
    })?;
    match seconds {
        0 => println!("network: {}: stopped blinking", card.name),
        _ => println!("network: {}: blinking for {seconds} seconds", card.name),
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
