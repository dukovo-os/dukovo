// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! netd(8)'s bonds, VLANs, MTUs and LLDP messages, which network(5) gives
//! and netd makes before it sets any card up (ADRs 0676 to 0678).
//!
//! [`reconcile`] makes what the file has and the machine lacks, changes
//! what differs, and takes away what netd made and the file has no more.
//! What it made is kept in [`MADE`], so that an interface ip(8) made, or
//! an MTU someone set by hand on a card the file says nothing of, is never
//! touched. [`announce`] has each card say who the machine is where the
//! file asks for that.
//!
//! When a bond is not as the file says, the log has a line that says why,
//! and `network bonds` shows what the kernel has.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use radix_abi::Status;
use radix_abi::network::{BondHash, BondMode, BondSettings, LinkKind};

use super::Setup;
use crate::dhcp_server::mac_of;
use crate::ip::{self, Interface, Kind, Network};
use crate::lldp;
use crate::network::link::{self, Bond, Edit};

/// What netd made or set, a line each, which lasts until the machine
/// restarts, as the interfaces do.
pub(crate) const MADE: &str = "/system/live/netd/made";

/// The bond settings of a section, as its lines give them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BondLines {
    /// The ports: `Some` of none when the line does not read, which
    /// leaves the bond as it is.
    pub ports: Option<Vec<String>>,
    /// The `mode`, `hash`, `lacp-rate` and `primary` lines.
    pub mode: Option<String>,
    pub hash: Option<String>,
    pub rate: Option<String>,
    pub primary: Option<String>,
}

impl BondLines {
    /// The bond the section named `name` makes, if it has ports.
    pub fn bond(&self, name: &str) -> Option<Bond> {
        let ports = self.ports.clone()?;
        Some(Bond {
            name: name.to_string(),
            ports,
            mode: self.mode.clone().unwrap_or_else(|| link::MODES[0].to_string()),
            hash: self.hash.clone(),
            rate: self.rate.clone(),
            primary: self.primary.clone(),
        })
    }
}

/// Reads one of the lines of this module into `setup`: whether its value
/// is right and not given before, or `None` if `key` is none of them.
pub(super) fn line(setup: &mut Setup, key: &str, value: &str) -> Option<bool> {
    let bond = &mut setup.bond;
    let one_of = |slot: &mut Option<String>, known: &[&str]| {
        let ok = slot.is_none() && known.contains(&value);
        if ok {
            *slot = Some(value.to_string());
        }
        ok
    };
    let yes_no = |slot: &mut Option<bool>| {
        let ok = slot.is_none() && matches!(value, "yes" | "no");
        if ok {
            *slot = Some(value == "yes");
        }
        ok
    };
    Some(match key {
        "mtu" => {
            let mtu = match value {
                // 0 takes back what was told.
                "default" => Some(0),
                _ => value.parse().ok().filter(|mtu| (1280..=65_535).contains(mtu)),
            };
            let ok = setup.mtu.is_none() && mtu.is_some();
            if ok {
                setup.mtu = mtu;
            }
            ok
        }
        "lldp" => yes_no(&mut setup.lldp),
        "vlan" => yes_no(&mut setup.vlan),
        "ports" => {
            let ports: Vec<String> = value.split_whitespace().map(str::to_string).collect();
            let again = bond.ports.is_some();
            let distinct: BTreeSet<String> = ports.iter().map(|p| p.to_ascii_lowercase()).collect();
            let ok = !again
                && !ports.is_empty()
                && ports.len() <= 8
                && distinct.len() == ports.len()
                && ports.iter().all(|port| crate::network::set::is_card(port));
            if !again {
                bond.ports = Some(if ok { ports } else { Vec::new() });
            }
            ok
        }
        "mode" => one_of(&mut bond.mode, &link::MODES),
        "hash" => one_of(&mut bond.hash, &link::HASHES),
        "lacp-rate" => one_of(&mut bond.rate, &link::RATES),
        "primary" => {
            let ok = bond.primary.is_none() && crate::network::set::is_card(value);
            if ok {
                bond.primary = Some(value.to_string());
            }
            ok
        }
        _ => return None,
    })
}

/// Checks the bonds and VLANs of `sections` as a whole, and says in
/// `wrong` what cannot be, which is left out.
pub(super) fn check(sections: &mut [(String, Setup)], wrong: &mut Vec<String>) {
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for (name, setup) in sections.iter_mut() {
        if name.is_empty() {
            continue;
        }
        if setup.vlan == Some(true) && (link::vlan_of(name).is_none() || setup.bond.ports.is_some())
        {
            wrong.push(format!(
                "{name}: a VLAN's section is named as bond0.20 is, and has no ports"
            ));
            setup.vlan = None;
        }
        if setup.bond.ports.is_none() {
            if setup.bond != BondLines::default() {
                wrong.push(format!(
                    "{name}: its mode, hash, lacp-rate and primary do nothing without ports"
                ));
                setup.bond = BondLines::default();
            }
            continue;
        }
        if !link::is_link_name(name) {
            wrong.push(format!(
                "{name}: is not a bond's name: small letters and digits, as bond0 is"
            ));
            setup.bond = BondLines::default();
            continue;
        }
        if let Some(ports) = &mut setup.bond.ports {
            ports.retain(|port| {
                let free = taken.insert(port.to_ascii_lowercase());
                if !free {
                    wrong.push(format!("{name}: {port} is a port of a bond above already"));
                }
                free
            });
        }
        if setup.bond.primary.is_some()
            && let Some(bond) = setup.bond.bond(name)
            && !bond.ports.is_empty()
            && let Err(bad) = link::check(&Edit::BondAdd(bond))
        {
            wrong.push(format!("{name}: {}", bad.why));
            setup.bond.primary = None;
        }
    }
}

/// An interface as [`reconcile`] looks at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Seen {
    pub name: String,
    pub index: u32,
    pub kind: Kind,
    pub master: Option<String>,
    /// A card's own address, which a bond's port keeps beside the bond's.
    pub mac: String,
    /// A bond's settings as they are.
    pub bond: Option<BondNow>,
}

/// What a bond's `bonding` files say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BondNow {
    pub mode: String,
    pub hash: String,
    pub fast: bool,
    pub primary: String,
}

impl Default for BondNow {
    /// A bond as the kernel makes it.
    fn default() -> BondNow {
        BondNow {
            mode: link::MODES[0].to_string(),
            hash: link::HASHES[0].to_string(),
            fast: false,
            primary: String::new(),
        }
    }
}

/// `interfaces`, of the folder `dir`, with what their bonding files say.
pub(super) fn seen(dir: &Path, interfaces: &[Interface]) -> Vec<Seen> {
    interfaces
        .iter()
        .filter(|interface| !interface.loopback && interface.kind != Kind::Tunnel)
        .map(|interface| {
            let file = |name: &str| {
                let path = dir.join(&interface.name).join(name);
                let text = fs::read_to_string(path).ok()?;
                // `802.3ad 4`: the name, then Linux's number.
                Some(text.split_whitespace().next().unwrap_or_default().to_string())
            };
            let bond = matches!(interface.kind, Kind::Bond { .. }).then(|| BondNow {
                mode: file("bonding/mode").unwrap_or_default(),
                hash: file("bonding/xmit_hash_policy").unwrap_or_default(),
                fast: file("bonding/lacp_rate").as_deref() == Some("fast"),
                primary: file("bonding/primary").unwrap_or_default(),
            });
            Seen {
                name: interface.name.clone(),
                index: interface.index,
                kind: interface.kind.clone(),
                master: interface.master.clone(),
                mac: file("bonding_slave/perm_hwaddr").unwrap_or_else(|| interface.mac.clone()),
                bond,
            }
        })
        .collect()
}

/// What netd made and set, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Made {
    pub bonds: BTreeSet<String>,
    pub vlans: BTreeSet<String>,
    /// The interfaces netd told an MTU.
    pub mtus: BTreeSet<String>,
    /// The cards netd has say who the machine is.
    pub lldp: BTreeSet<String>,
}

impl Made {
    pub fn parse(text: &str) -> Made {
        let mut made = Made::default();
        for line in text.lines() {
            let Some((what, name)) = line.split_once(' ') else { continue };
            let set = match what {
                "bond" => &mut made.bonds,
                "vlan" => &mut made.vlans,
                "mtu" => &mut made.mtus,
                "lldp" => &mut made.lldp,
                _ => continue,
            };
            set.insert(name.to_string());
        }
        made
    }

    pub fn text(&self) -> String {
        let sets = [
            ("bond", &self.bonds),
            ("vlan", &self.vlans),
            ("mtu", &self.mtus),
            ("lldp", &self.lldp),
        ];
        sets.iter()
            .flat_map(|(what, set)| set.iter().map(move |name| format!("{what} {name}\n")))
            .collect()
    }
}

/// A kernel's refusal, in the log.
fn refused(name: &str, what: &str, status: Status) {
    eprintln!("netd: {name}: the kernel refused {what}: {}", crate::sys::status_name(status.0));
}

/// The section of `sections` for `interface`: a card's by its name or its
/// MAC address, another's by its name alone, as a bond and a VLAN have a
/// card's address.
fn section<'a>(sections: &'a [(String, Setup)], interface: &Seen) -> Option<&'a Setup> {
    let mac = if interface.kind == Kind::Card { interface.mac.as_str() } else { "" };
    super::section_of(sections, &interface.name, mac).map(|(_, setup)| setup)
}

/// The card a port's name or MAC address means.
fn card_at<'a>(seen: &'a [Seen], port: &str) -> Option<&'a Seen> {
    seen.iter()
        .filter(|interface| interface.kind == Kind::Card)
        .find(|card| card.name == port || card.mac.eq_ignore_ascii_case(port))
}

/// The settings of `bond` in the kernel's numbers, with the number of its
/// primary port.
pub(crate) fn bond_settings(bond: &Bond, primary: u32) -> BondSettings {
    let mode = match bond.mode.as_str() {
        "balance-rr" => BondMode::RoundRobin,
        "balance-xor" => BondMode::Xor,
        "broadcast" => BondMode::Broadcast,
        "802.3ad" => BondMode::Lacp,
        "balance-tlb" => BondMode::SendLoad,
        "balance-alb" => BondMode::BothLoad,
        _ => BondMode::ActiveBackup,
    };
    let hash = match bond.hash.as_deref() {
        Some("layer3+4") => BondHash::Layer34,
        Some("layer2+3") => BondHash::Layer23,
        _ => BondHash::Layer2,
    };
    BondSettings {
        mode: mode as u32,
        hash: hash as u32,
        fast: u32::from(bond.rate.as_deref() == Some("fast")),
        primary,
    }
}

/// What netd made and `sections` no longer have, VLANs first, by name.
fn leaving(sections: &[(String, Setup)], made: &Made) -> Vec<String> {
    let kept = |name: &str, has: fn(&Setup) -> bool| {
        sections.iter().any(|(section, setup)| section == name && has(setup))
    };
    let vlans = made.vlans.iter().filter(|name| !kept(name, |setup| setup.vlan == Some(true)));
    let bonds = made.bonds.iter().filter(|name| !kept(name, |setup| setup.bond.ports.is_some()));
    vlans.chain(bonds).cloned().collect()
}

/// Makes `interfaces`, as they are now, those of a moment later, when netd
/// has read `sections`: without what it made, as `made` ([`MADE`]'s text)
/// says, and they no longer have, and with the ports of their bonds.
/// `made` is read before the interfaces: read after them, it may lack a
/// link that netd took away in between, which then seems another's.
pub(crate) fn settle(interfaces: &mut Vec<Interface>, sections: &[(String, Setup)], made: &str) {
    for gone in leaving(sections, &Made::parse(made)) {
        interfaces.retain(|interface| {
            let on_it = matches!(&interface.kind, Kind::Vlan { parent, .. } if *parent == gone);
            interface.name != gone && !on_it
        });
        for port in interfaces.iter_mut().filter(|port| port.master.as_deref() == Some(&gone)) {
            port.master = None;
        }
    }
    for (name, setup) in sections {
        for port in setup.bond.ports.iter().flatten() {
            let card = interfaces.iter_mut().find(|interface| {
                interface.kind == Kind::Card
                    && (interface.name == *port || interface.own_mac().eq_ignore_ascii_case(port))
            });
            if let Some(card) = card {
                card.master.get_or_insert_with(|| name.clone());
            }
        }
    }
}

/// Takes away what netd made and `sections` no longer have, VLANs first.
fn take_away(
    sections: &[(String, Setup)],
    now: &mut Vec<Seen>,
    made: &mut Made,
    network: &dyn Network,
) {
    for name in leaving(sections, made) {
        if let Some(at) = now.iter().position(|interface| interface.name == name) {
            if let Err(status) = network.remove_link(now[at].index) {
                refused(&name, "to take it away", status);
                continue;
            }
            eprintln!("netd: {name}: taken away, as network(5) has it no more");
            now.remove(at);
        }
        made.vlans.remove(&name);
        made.bonds.remove(&name);
        made.mtus.remove(&name);
        for port in now.iter_mut().filter(|port| port.master.as_deref() == Some(&name)) {
            port.master = None;
        }
        // The kernel takes the VLANs on it away with it.
        let above = format!("{name}.");
        now.retain(|interface| !interface.name.starts_with(&above));
        made.vlans.retain(|vlan| !vlan.starts_with(&above));
    }
}

/// Makes or changes the bond `bond`, and has its ports join and leave.
fn bring_up(bond: &Bond, now: &mut Vec<Seen>, made: &mut Made, network: &dyn Network) {
    let name = &bond.name;
    let existing = now.iter().position(|interface| interface.name == *name);
    let at = match existing {
        Some(at) if made.bonds.contains(name) && matches!(now[at].kind, Kind::Bond { .. }) => at,
        Some(_) => {
            eprintln!("netd: {name}: not made from network(5), so it is left as it is");
            return;
        }
        None => match network.add_link(LinkKind::Bond, 0, 0, name) {
            Ok(index) => {
                eprintln!("netd: {name}: made, in mode {}", bond.mode);
                made.bonds.insert(name.clone());
                now.push(Seen {
                    name: name.clone(),
                    index,
                    kind: Kind::Bond { ports: Vec::new() },
                    bond: Some(BondNow::default()),
                    ..Seen::default()
                });
                now.len() - 1
            }
            Err(status) => return refused(name, "to make it", status),
        },
    };
    let index = now[at].index;
    let mut wanted = Vec::new();
    for port in &bond.ports {
        match card_at(now, port) {
            Some(card) => wanted.push((card.index, card.name.clone())),
            None => eprintln!("netd: {name}: there is no card {port}"),
        }
    }
    let primary = bond.primary.as_deref().and_then(|port| card_at(now, port));
    let primary = primary.map(|card| (card.index, card.name.clone()));
    let want = BondNow {
        mode: bond.mode.clone(),
        hash: bond.hash.clone().unwrap_or_else(|| link::HASHES[0].to_string()),
        fast: bond.rate.as_deref() == Some("fast"),
        primary: primary.as_ref().map_or_else(String::new, |(_, name)| name.clone()),
    };
    if now[at].bond.as_ref() != Some(&want) {
        let settings = bond_settings(bond, primary.map_or(0, |(index, _)| index));
        if let Err(status) = network.set_bond(index, &settings) {
            refused(name, "its settings", status);
        }
    }
    for port in now.iter_mut().filter(|port| port.master.as_deref() == Some(name)) {
        if wanted.iter().any(|(index, _)| *index == port.index) {
            continue;
        }
        match network.set_master(port.index, None) {
            Ok(()) => port.master = None,
            Err(status) => refused(&port.name, "to leave its bond", status),
        }
    }
    for (port, port_name) in wanted {
        let Some(seen) = now.iter_mut().find(|interface| interface.index == port) else { continue };
        match seen.master.as_deref() {
            Some(master) if master == name => {}
            Some(master) => eprintln!("netd: {name}: {port_name} is a port of {master} already"),
            None => match network.set_master(port, Some(index)) {
                Ok(()) => seen.master = Some(name.clone()),
                Err(status) => refused(&port_name, "to join the bond", status),
            },
        }
    }
}

/// Tells `interface` the MTU its section gives, or takes back the one netd
/// told it before. A bond's port has the bond's.
fn set_mtu(sections: &[(String, Setup)], interface: &Seen, made: &mut Made, network: &dyn Network) {
    let name = &interface.name;
    let told = section(sections, interface).and_then(|setup| setup.mtu);
    if let Some(master) = &interface.master {
        if told.is_some() {
            eprintln!("netd: {name}: its mtu is {master}'s, whose port it is");
        }
        return;
    }
    let mtu = match told {
        Some(mtu) => mtu,
        None if made.mtus.contains(name) => 0,
        None => return,
    };
    match network.set_mtu(interface.index, mtu) {
        Ok(()) if told.is_some_and(|told| told != 0) => {
            made.mtus.insert(name.clone());
        }
        Ok(()) => {
            made.mtus.remove(name);
        }
        Err(status) => refused(name, &format!("an MTU of {mtu}"), status),
    }
}

/// Makes the machine's bonds, VLANs and MTUs those of `sections`: bonds
/// with their settings and ports, then the MTUs, then VLANs on them.
pub(super) fn reconcile(
    sections: &[(String, Setup)],
    seen: &[Seen],
    made: &mut Made,
    network: &dyn Network,
) {
    let mut now = seen.to_vec();
    take_away(sections, &mut now, made, network);
    for (name, setup) in sections {
        if let Some(bond) = setup.bond.bond(name).filter(|bond| !bond.ports.is_empty()) {
            bring_up(&bond, &mut now, made, network);
        }
    }
    for port in now.iter().filter(|port| port.master.is_some()) {
        let own = section(sections, port);
        if own.is_some_and(|setup| {
            !setup.addresses.is_empty() || !setup.addresses6.is_empty() || setup.dhcp == Some(true)
        }) {
            let master = port.master.as_deref().unwrap_or_default();
            eprintln!(
                "netd: {}: a port of {master} has no addresses; its settings for them are left out",
                port.name
            );
        }
    }
    for interface in now.iter().filter(|i| !matches!(i.kind, Kind::Vlan { .. })) {
        set_mtu(sections, interface, made, network);
    }
    for (name, setup) in sections {
        if setup.vlan != Some(true) {
            continue;
        }
        let Some((parent, number)) = link::vlan_of(name) else { continue };
        let existing = now.iter().find(|interface| interface.name == *name).cloned();
        let vlan = match existing {
            Some(vlan) => vlan,
            None => {
                let Some(parent) = now.iter().find(|interface| interface.name == parent) else {
                    eprintln!("netd: {name}: there is no {parent} to make it on");
                    continue;
                };
                match network.add_link(LinkKind::Vlan, parent.index, number, name) {
                    Ok(index) => {
                        eprintln!("netd: {name}: made");
                        made.vlans.insert(name.clone());
                        let kind = Kind::Vlan { id: number, parent: parent.name.clone() };
                        Seen { name: name.clone(), index, kind, ..Seen::default() }
                    }
                    Err(status) => {
                        refused(name, "to make it", status);
                        continue;
                    }
                }
            }
        };
        set_mtu(sections, &vlan, made, network);
    }
}

/// Has each card whose section, or whose bond's, says `lldp = yes` say who
/// the machine `host` is, and stops those netd had say it that no longer
/// should. `said` holds what each was told last, so that nothing is told
/// twice.
pub(super) fn announce(
    sections: &[(String, Setup)],
    seen: &[Seen],
    host: &str,
    said: &mut HashMap<u32, Vec<u8>>,
    made: &mut Made,
    network: &dyn Network,
) {
    for card in seen.iter().filter(|interface| interface.kind == Kind::Card) {
        let master = card.master.as_deref();
        let bond = master.and_then(|master| sections.iter().find(|(name, _)| name == master));
        let says = section(sections, card)
            .and_then(|setup| setup.lldp)
            .or_else(|| bond.and_then(|(_, setup)| setup.lldp));
        let unit = match (says, mac_of(&card.mac)) {
            (Some(true), Some(mac)) => lldp::unit(mac, &card.name, host),
            _ if made.lldp.contains(&card.name) => Vec::new(),
            _ => continue,
        };
        if said.get(&card.index) == Some(&unit) {
            continue;
        }
        match network.announce(card.index, &unit) {
            Ok(()) => {
                if unit.is_empty() {
                    made.lldp.remove(&card.name);
                } else {
                    made.lldp.insert(card.name.clone());
                }
                said.insert(card.index, unit);
            }
            Err(status) => refused(&card.name, "what it says over LLDP", status),
        }
    }
}

/// The links netd looks after, between its looks at the cards.
#[derive(Debug, Default)]
pub(super) struct Links {
    made: Made,
    /// The cards netd has seen, by number: one that is new may be a port.
    known: BTreeSet<u32>,
    said: HashMap<u32, Vec<u8>>,
    /// The text [`MADE`] has.
    kept: String,
}

impl Links {
    /// As netd starts: with what it made before it was started again.
    pub fn read() -> Links {
        let kept = fs::read_to_string(MADE).unwrap_or_default();
        Links { made: Made::parse(&kept), kept, ..Links::default() }
    }

    /// Has the next look make the links anew, after the settings were read
    /// again.
    pub fn forget(&mut self) {
        self.known.clear();
    }

    /// Looks at the cards `interfaces`: makes the links of `sections` if
    /// there is a card netd has not seen, and says over LLDP what is due.
    /// True if it made the links, so that the interfaces are to be read
    /// again.
    pub fn look(
        &mut self,
        sections: &[(String, Setup)],
        interfaces: &[Interface],
        network: &dyn Network,
    ) -> bool {
        let dir = Path::new(ip::INTERFACES);
        let cards = interfaces.iter().filter(|i| i.kind == Kind::Card && !i.loopback);
        let new = cards.fold(false, |new, card| self.known.insert(card.index) | new);
        if new {
            reconcile(sections, &seen(dir, interfaces), &mut self.made, network);
        }
        let read = ip::read_interfaces(dir, Path::new(ip::ROUTES));
        let now = seen(dir, read.as_deref().unwrap_or(interfaces));
        let host = crate::util::hostname();
        announce(sections, &now, &host, &mut self.said, &mut self.made, network);
        let text = self.made.text();
        if text != self.kept {
            if let Err(err) = super::write_synced(MADE, &text, 0o644) {
                eprintln!("netd: cannot write {MADE}: {}", crate::util::strip_os_error(&err));
            }
            self.kept = text;
        }
        new
    }
}

#[cfg(test)]
mod tests;
