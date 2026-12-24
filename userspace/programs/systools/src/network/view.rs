// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `network ports`, `network bonds` and `network optics`: each card with
//! where it sits, what its link does and what it is plugged into, each bond
//! with its ports, and each module with what it measures (ADRs 0676 to
//! 0678).
//!
//! They read `/kernel/class/net`, network(5) and what netd made. A module's
//! memory is root's to read, as the kernel says. The JSON is what the web
//! console's Networking page reads, so its fields and their order are the
//! interface.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use serde::Serialize;

use crate::admin_about;
use crate::hardware;
use crate::ip::{self, Interface, Kind};
use crate::lldp;
use crate::net_errors;
use crate::netd::{self, Setup};
use crate::optics::{self, Lane, Reading};
use crate::util::{self, Fail, fail};

/// Where these commands read, so that the tests can read their own.
pub(super) struct Sources {
    /// The kernel's interfaces, and its routes.
    pub interfaces: PathBuf,
    pub routes: PathBuf,
    /// network(5)'s file.
    pub settings: PathBuf,
    /// What netd made.
    pub made: PathBuf,
    /// Where each card sits, by name: `Slot 3, port 1`.
    pub labels: Vec<(String, String)>,
}

impl Sources {
    pub fn system() -> Sources {
        Sources {
            interfaces: PathBuf::from(ip::INTERFACES),
            routes: PathBuf::from(ip::ROUTES),
            settings: PathBuf::from(netd::SETTINGS),
            made: PathBuf::from(netd::MADE),
            labels: hardware::port_labels(&admin_about::Sources::machine()),
        }
    }
}

/// The interfaces and the settings, as they are now.
pub(super) struct Machine {
    dir: PathBuf,
    pub interfaces: Vec<Interface>,
    pub sections: Vec<(String, Setup)>,
    made: String,
    labels: Vec<(String, String)>,
}

impl Machine {
    pub fn read(sources: &Sources) -> Result<Machine, Fail> {
        // Before the interfaces, as [`netd::settle`] asks.
        let made = fs::read_to_string(&sources.made).unwrap_or_default();
        let interfaces = ip::read_interfaces(&sources.interfaces, &sources.routes)
            .map_err(|error| util::failed(&sources.interfaces.display(), error))?;
        let settings = fs::read_to_string(&sources.settings).unwrap_or_default();
        Ok(Machine {
            dir: sources.interfaces.clone(),
            interfaces,
            sections: netd::parse_settings(&settings).0,
            made,
            labels: sources.labels.clone(),
        })
    }

    /// Makes it the machine of a moment later, when netd has read
    /// `sections`: a command that comes right after another must not find
    /// what the first took out of network(5), nor miss what it wrote there.
    pub fn settle(&mut self, sections: &[(String, Setup)]) {
        netd::settle(&mut self.interfaces, sections, &self.made);
    }

    /// What `file` of the interface `name` says, without its newline.
    fn file(&self, name: &str, file: &str) -> Option<String> {
        let text = fs::read_to_string(self.dir.join(name).join(file)).ok()?;
        Some(text.trim_end_matches('\n').to_string())
    }

    fn number<T: std::str::FromStr>(&self, name: &str, file: &str) -> Option<T> {
        self.file(name, file)?.trim().parse().ok()
    }

    /// The network cards.
    pub fn cards(&self) -> impl Iterator<Item = &Interface> {
        self.interfaces.iter().filter(|i| i.kind == Kind::Card && !i.loopback)
    }

    pub fn interface(&self, name: &str) -> Option<&Interface> {
        self.interfaces.iter().find(|interface| interface.name == name)
    }

    /// The card `wanted` names, by its name or its MAC address.
    pub fn card(&self, wanted: &str) -> Option<&Interface> {
        self.cards().find(|card| card.name == wanted || card.own_mac().eq_ignore_ascii_case(wanted))
    }

    /// The most the interface's MTU can be told to be; `None` where the
    /// kernel does not say.
    pub fn mtu_most(&self, name: &str) -> Option<u32> {
        self.number(name, "max_mtu")
    }

    fn label(&self, name: &str) -> Option<String> {
        self.labels.iter().find(|(card, _)| card == name).map(|(_, label)| label.clone())
    }

    /// The bond the interface is a port of.
    pub fn bond_of<'a>(&'a self, interface: &Interface) -> Option<&'a Interface> {
        let master = self.interface(interface.master.as_deref()?)?;
        matches!(master.kind, Kind::Bond { .. }).then_some(master)
    }

    /// The section that sets up `interface`.
    pub fn section(&self, interface: &Interface) -> Option<&Setup> {
        let mac = netd::settings_mac(interface);
        netd::section_of(&self.sections, &interface.name, &mac).map(|(_, setup)| setup)
    }

    fn speed(&self, name: &str) -> Option<u32> {
        self.number::<u32>(name, "speed").filter(|&mbps| mbps > 0)
    }
}

/// The first word of the `bonding` or `bonding_slave` file `file` of
/// `interface`.
fn bonding<'a>(interface: &'a Interface, file: &str) -> Option<&'a str> {
    let value = interface.bonding.iter().find(|(name, _)| *name == file);
    value.map(|(_, value)| value.as_str())
}

/// The other end LACP agrees with.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Partner {
    system: String,
    key: u16,
}

fn partner(interface: &Interface, system: &str) -> Option<Partner> {
    let system = bonding(interface, system)?;
    // A port that heard no one says all zeros.
    if system == "00:00:00:00:00:00" {
        return None;
    }
    let key = bonding(interface, "ad_partner_key")?.parse().ok()?;
    Some(Partner { system: system.to_string(), key })
}

/// `network ports --json`.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Ports {
    ports: Vec<Port>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Port {
    name: String,
    label: Option<String>,
    mac: String,
    driver: Option<String>,
    model: Option<String>,
    bus: Option<String>,
    queues: usize,
    /// Whether the card makes checksums and cuts large packets itself.
    offloads: bool,
    up: bool,
    mbps: Option<u32>,
    fastest: Option<u32>,
    /// While it is down: `no-module` or `no-cable`.
    why: Option<&'static str>,
    mtu: u32,
    mtu_most: Option<u32>,
    bond: Option<String>,
    /// Whether frames go out of it.
    carries: bool,
    bridge: Option<String>,
    lldp: bool,
    blinks: bool,
    cage: bool,
    neighbor: Option<Heard>,
    errors: Errors,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Heard {
    name: Option<String>,
    /// Whether it says that it works as a switch.
    switch: bool,
    port: String,
    description: Option<String>,
    chassis: String,
    vlan: Option<u16>,
    address: Option<String>,
    age: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Errors {
    receive: u64,
    crc: u64,
    dropped: u64,
    send: u64,
}

fn port(machine: &Machine, card: &Interface) -> Port {
    let name = &card.name;
    let about = machine.file(name, "card").unwrap_or_default();
    let said = |key: &str| {
        let line = about.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(' '));
        line.map(|value| value.trim().to_string())
    };
    let features = machine.file(name, "features").unwrap_or_default();
    let feature = |line: &str| features.lines().any(|have| have == line);
    let cage = machine.dir.join(name).join("module").exists();
    let driver = said("driver");
    // A card that stopped with an error reads as one with no link: the
    // kernel shows no difference.
    let why = (!card.carrier).then(|| {
        let empty = || fs::read(machine.dir.join(name).join("module")).is_ok_and(|m| m.is_empty());
        if cage && empty() { "no-module" } else { "no-cable" }
    });
    let bond = machine.bond_of(card);
    let carries = card.carrier && (bond.is_none() || bonding(card, "state") == Some("active"));
    let own = machine.section(card).and_then(|setup| setup.lldp);
    let lldp = own.or_else(|| machine.section(bond?).and_then(|setup| setup.lldp));
    let heard = lldp::read(&machine.file(name, "lldp").unwrap_or_default()).into_iter().next();
    let statistic =
        |file: &str| machine.number(name, &format!("statistics/{file}")).unwrap_or(0_u64);
    Port {
        name: name.clone(),
        label: machine.label(name),
        mac: card.own_mac(),
        model: said("model"),
        bus: said("bus"),
        driver,
        queues: machine.file(name, "queues").map_or(1, |text| text.lines().count().max(1)),
        offloads: feature("checksum-send card") && feature("cut card"),
        up: card.carrier,
        mbps: machine.speed(name),
        fastest: said("fastest").and_then(|mbps| mbps.parse().ok()),
        why,
        mtu: card.mtu,
        mtu_most: machine.mtu_most(name),
        bond: bond.map(|bond| bond.name.clone()),
        carries,
        bridge: card.master.clone().filter(|_| bond.is_none()),
        lldp: lldp == Some(true),
        blinks: feature("blink card"),
        cage,
        neighbor: heard.map(|heard| Heard {
            name: heard.name,
            switch: heard.is_switch,
            port: heard.port,
            description: heard.port_description,
            chassis: heard.chassis,
            vlan: heard.vlan,
            address: heard.address.map(|address| address.to_string()),
            age: heard.age,
        }),
        errors: Errors {
            receive: statistic("rx_errors"),
            crc: statistic("rx_crc_errors"),
            dropped: statistic("rx_dropped"),
            send: statistic("tx_errors"),
        },
    }
}

pub(super) fn ports(machine: &Machine) -> Ports {
    Ports { ports: machine.cards().map(|card| port(machine, card)).collect() }
}

/// `value`, or `-`.
fn or_dash(value: Option<String>) -> String {
    value.unwrap_or_else(|| "-".to_string())
}

/// `rows` in columns as wide as their longest cell, the first the header.
fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.first().map_or(0, Vec::len);
    let widths: Vec<usize> = (0..columns)
        .map(|at| rows.iter().map(|row| row[at].chars().count()).max().unwrap_or(0))
        .collect();
    let mut table = String::new();
    for row in rows {
        let cells: Vec<String> =
            row.iter().zip(&widths).map(|(cell, width)| format!("{cell:width$}")).collect();
        table += cells.join("  ").trim_end();
        table += "\n";
    }
    table
}

impl Ports {
    pub fn text(&self) -> String {
        if self.ports.is_empty() {
            return "no network card\n".to_string();
        }
        let header = ["PORT", "PLACE", "LINK", "SPEED", "PART OF", "PLUGGED INTO"];
        let mut rows = vec![header.map(str::to_string).to_vec()];
        for port in &self.ports {
            let link = match port.why {
                None => "up",
                Some("no-module") => "no module",
                Some(_) => "no cable",
            };
            let plugged = port.neighbor.as_ref().map(|heard| {
                let machine = heard.name.as_deref().unwrap_or(&heard.chassis);
                format!("{machine} {} ({} s ago)", heard.port, heard.age)
            });
            rows.push(vec![
                port.name.clone(),
                or_dash(port.label.clone()),
                link.to_string(),
                or_dash(port.mbps.map(|mbps| format!("{mbps} Mb/s"))),
                or_dash(port.bond.clone().or_else(|| port.bridge.clone())),
                or_dash(plugged),
            ]);
        }
        table(&rows)
    }
}

/// `network bonds --json`.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Bonds {
    bonds: Vec<BondShown>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct BondShown {
    name: String,
    up: bool,
    mode: String,
    hash: String,
    rate: String,
    primary: Option<String>,
    active: Option<String>,
    mbps: Option<u32>,
    mtu: u32,
    addresses: Vec<String>,
    vlans: Vec<String>,
    failovers: u64,
    made_by_settings: bool,
    partner: Option<Partner>,
    /// `partners`, `no-spare`, `down` or none.
    problem: Option<&'static str>,
    ports: Vec<BondPortShown>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct BondPortShown {
    name: String,
    label: Option<String>,
    up: bool,
    carries: bool,
    /// In 802.3ad: `agreed`, `waiting`, `other-partner` or `silent`.
    lacp: Option<&'static str>,
    partner: Option<Partner>,
    failures: u64,
}

/// The bits of a port's LACP state (IEEE 802.1AX, 6.4.2.3).
const COLLECTING: u8 = 1 << 4;
const DISTRIBUTING: u8 = 1 << 5;
const DEFAULTED: u8 = 1 << 6;
const EXPIRED: u8 = 1 << 7;

/// How far LACP got on `port`, of the bond whose partner is `bond`'s.
fn lacp(port: &Interface, bond: Option<&Partner>) -> &'static str {
    let state: u8 =
        bonding(port, "ad_actor_oper_port_state").and_then(|s| s.parse().ok()).unwrap_or(0);
    let theirs = partner(port, "ad_partner_system");
    if state & (DEFAULTED | EXPIRED) != 0 || theirs.is_none() {
        "silent"
    } else if state & (COLLECTING | DISTRIBUTING) == COLLECTING | DISTRIBUTING {
        "agreed"
    } else if bond.is_some_and(|bond| theirs.is_some_and(|theirs| theirs != *bond)) {
        "other-partner"
    } else {
        "waiting"
    }
}

fn bond(machine: &Machine, bond: &Interface) -> BondShown {
    let name = &bond.name;
    let word = |file: &str| bonding(bond, file).unwrap_or_default().to_string();
    let mode = word("mode");
    let agreed = partner(bond, "ad_partner_mac");
    let ports: Vec<BondPortShown> = machine
        .interfaces
        .iter()
        .filter(|port| port.master.as_deref() == Some(name))
        .map(|port| BondPortShown {
            name: port.name.clone(),
            label: machine.label(&port.name),
            up: port.carrier,
            carries: port.carrier && bonding(port, "state") == Some("active"),
            lacp: (mode == "802.3ad").then(|| lacp(port, agreed.as_ref())),
            partner: partner(port, "ad_partner_system"),
            failures: bonding(port, "link_failure_count").and_then(|n| n.parse().ok()).unwrap_or(0),
        })
        .collect();
    let up = ports.iter().filter(|port| port.up).count();
    let mut systems: Vec<&str> = ports
        .iter()
        .filter(|port| port.up && port.lacp.is_some_and(|lacp| lacp != "silent"))
        .filter_map(|port| Some(port.partner.as_ref()?.system.as_str()))
        .collect();
    systems.sort_unstable();
    systems.dedup();
    // With LACP, a port the switch has not agreed to use is no spare.
    let is_ready = |port: &&BondPortShown| port.up && (port.lacp.is_none() || port.carries);
    let ready = ports.iter().filter(is_ready).count();
    let problem = if up == 0 {
        Some("down")
    } else if systems.len() > 1 {
        Some("partners")
    } else if ready < 2 && ports.len() > 1 {
        Some("no-spare")
    } else {
        None
    };
    let own = bond.addresses.iter().map(ToString::to_string);
    let six = bond.ipv6.addresses.iter().filter(|a| !a.tentative && !ip::link_local(a.cidr.ip));
    BondShown {
        name: name.clone(),
        up: bond.carrier,
        hash: word("xmit_hash_policy"),
        rate: word("lacp_rate"),
        primary: bonding(bond, "primary").map(str::to_string),
        active: bonding(bond, "active_slave").map(str::to_string),
        mbps: machine.speed(name),
        mtu: bond.mtu,
        addresses: own.chain(six.map(|a| a.cidr.to_string())).collect(),
        vlans: machine
            .interfaces
            .iter()
            .filter(|i| matches!(&i.kind, Kind::Vlan { parent, .. } if parent == name))
            .map(|i| i.name.clone())
            .collect(),
        failovers: bonding(bond, "failovers").and_then(|n| n.parse().ok()).unwrap_or(0),
        made_by_settings: machine.made.lines().any(|line| line.strip_prefix("bond ") == Some(name)),
        mode,
        partner: agreed,
        problem,
        ports,
    }
}

pub(super) fn bonds(machine: &Machine) -> Bonds {
    let bonds = machine.interfaces.iter().filter(|i| matches!(i.kind, Kind::Bond { .. }));
    Bonds { bonds: bonds.map(|interface| bond(machine, interface)).collect() }
}

impl Bonds {
    pub fn text(&self) -> String {
        if self.bonds.is_empty() {
            return "no bond\n".to_string();
        }
        let blocks: Vec<String> = self.bonds.iter().map(BondShown::text).collect();
        blocks.join("\n")
    }
}

impl BondShown {
    fn text(&self) -> String {
        let speed = self.mbps.map_or_else(String::new, |mbps| format!(", {mbps} Mb/s"));
        let up = if self.up { "up" } else { "down" };
        let mut block = format!(
            "{}  {}  {up}{speed}, MTU {}, {} failovers\n",
            self.name, self.mode, self.mtu, self.failovers
        );
        if matches!(self.mode.as_str(), "802.3ad" | "balance-xor") {
            let _ = writeln!(block, "  hash       {}", self.hash);
        }
        if !self.addresses.is_empty() {
            let _ = writeln!(block, "  addresses  {}", self.addresses.join(", "));
        }
        if !self.vlans.is_empty() {
            let _ = writeln!(block, "  VLANs      {}", self.vlans.join(", "));
        }
        for port in &self.ports {
            let mut state = if port.up { "up" } else { "down" }.to_string();
            if port.carries {
                state += ", carries";
            }
            if let Some(lacp) = port.lacp {
                let _ = write!(state, ", LACP {}", lacp.replace('-', " "));
            }
            let _ = writeln!(
                block,
                "  {}  {}  {state}",
                port.name,
                port.label.as_deref().unwrap_or("-")
            );
        }
        if let Some(problem) = self.problem {
            let why = match problem {
                "partners" => "its ports answer to two switches",
                "no-spare" => "one port can carry traffic, so none is spare",
                _ => "no port is up",
            };
            let _ = writeln!(block, "  problem    {why}");
        }
        block
    }
}

/// `network optics --json`.
#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Optics {
    modules: Vec<ModuleShown>,
}

#[derive(Debug, PartialEq, Serialize)]
struct ModuleShown {
    port: String,
    label: Option<String>,
    what: String,
    maker: String,
    part: String,
    serial: String,
    revision: String,
    made: Option<String>,
    optical: bool,
    temperature: Option<Reading>,
    voltage: Option<Reading>,
    lanes: Vec<Lane>,
}

/// The modules in the cards' cages, or in the one of the card `wanted`.
///
/// # Errors
///
/// NET-181 for a card the machine does not have; a refusal for one that
/// may not read a module, which is root's.
pub(super) fn optics(machine: &Machine, wanted: Option<&str>) -> Result<Optics, Fail> {
    let only = wanted
        .map(|wanted| machine.card(wanted).ok_or_else(|| net_errors::no_such_card(wanted)))
        .transpose()?;
    let mut modules = Vec::new();
    for card in machine.cards().filter(|card| only.is_none_or(|only| only.name == card.name)) {
        let path = machine.dir.join(&card.name).join("module");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {
                return Err(fail(
                    "only root reads a module: run it with elevate, as `elevate network optics`"
                        .into(),
                ));
            }
            // A module that does not answer must not hide the others.
            Err(error) => {
                eprintln!("network: {}: cannot read its module: {error}", card.name);
                continue;
            }
        };
        let Some(module) = optics::parse(&bytes) else { continue };
        modules.push(ModuleShown {
            port: card.name.clone(),
            label: machine.label(&card.name),
            what: module.what,
            maker: module.maker,
            part: module.part,
            serial: module.serial,
            revision: module.revision,
            made: module.made,
            optical: module.is_optical,
            temperature: module.temperature,
            voltage: module.voltage,
            lanes: module.lanes,
        });
    }
    Ok(Optics { modules })
}

/// A reading with its unit, and the bound it is past.
fn measured(reading: Reading, unit: &str) -> String {
    let past = reading.limits.and_then(|limits| {
        let now = reading.now;
        if now < limits.low_alarm || now > limits.high_alarm {
            Some("alarm")
        } else if now < limits.low_warning || now > limits.high_warning {
            Some("warning")
        } else {
            None
        }
    });
    let past = past.map_or_else(String::new, |past| format!(" ({past})"));
    format!("{:.2} {unit}{past}", reading.now)
}

impl Optics {
    pub fn text(&self) -> String {
        if self.modules.is_empty() {
            return "no module\n".to_string();
        }
        let blocks: Vec<String> = self.modules.iter().map(ModuleShown::text).collect();
        blocks.join("\n")
    }
}

impl ModuleShown {
    fn text(&self) -> String {
        let place = self.label.as_deref().map_or_else(String::new, |label| format!("  {label}"));
        let mut block = format!("{}{place}: {}\n", self.port, self.what);
        let _ = write!(block, "  {} {}", self.maker, self.part);
        let _ = write!(block, ", serial {}, revision {}", self.serial, self.revision);
        if let Some(made) = &self.made {
            let _ = write!(block, ", made {made}");
        }
        block.push('\n');
        if let Some(temperature) = self.temperature {
            let _ = writeln!(block, "  temperature  {}", measured(temperature, "C"));
        }
        if let Some(voltage) = self.voltage {
            let _ = writeln!(block, "  voltage      {}", measured(voltage, "V"));
        }
        for (number, lane) in self.lanes.iter().enumerate() {
            let _ = writeln!(
                block,
                "  lane {}       sends {}, receives {}, bias {}",
                number + 1,
                measured(lane.transmit, "dBm"),
                measured(lane.receive, "dBm"),
                measured(lane.bias, "mA"),
            );
        }
        block
    }
}

/// Writes what `show` makes, as JSON or as text.
pub(super) fn print<T: Serialize>(
    shown: &T,
    json: bool,
    text: fn(&T) -> String,
) -> Result<i32, Fail> {
    if json {
        let line = serde_json::to_string(shown).map_err(|error| fail(error.to_string()))?;
        println!("{line}");
    } else {
        print!("{}", text(shown));
    }
    Ok(0)
}

#[cfg(test)]
pub(super) mod tests;
