// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The network links in metricsd(8): what the history keeps of them for 30
//! days, in `links.json` in the state folder, and the alerts about them.
//!
//! Each step it reads `/kernel/class/net` (radix-sysfs(5)) and adds each
//! card's new errors to the hour's, notes each time a bond changed its
//! active port and the fastest each link ran. Once an hour it reads each
//! cage's module, which only root may, and keeps its receive and transmit
//! light and temperature. `metrics network` and the console read the file.
//!
//! The alerts, each raised only after two readings in a row, are:
//!
//! - `net-optics:PORT`: a module past one of its own limits, or whose receive
//!   light is 2 dB under the oldest kept, of 7 days or more of them;
//! - `net-bond:NAME`: a bond of several ports with fewer than two that can carry traffic, or
//!   whose ports answer to two systems;
//! - `net-slow:PORT`: a link slower than it has run and than both its card
//!   and its module can. A card whose link was always so has none.
//!
//! How many readings in a row each has had is kept in the file too, so that
//! a restart of metricsd does not clear an alert and raise it again. When
//! one is missing, `metrics network --json` shows what was kept.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::alerts::protocol::{About, Alert, Severity, key_part};
use crate::optics::{self, DARK, Module};

/// The file's name in the state folder.
pub(crate) const FILE: &str = "links.json";

/// How long anything is kept, in seconds.
const KEPT: i64 = 30 * 86_400;
/// How often a module is read.
const MODULE_EVERY: i64 = 3600;
/// The most failovers of a bond kept, the newest.
const FAILOVERS: usize = 200;
/// How far the receive light falls before it is said to, in dB, and how
/// much history it is judged by.
const FALL_DB: f64 = 2.0;
const FALL_AFTER: i64 = 7 * 86_400;
const OPTICS: &str = "MET-117";
const BOND: &str = "MET-118";
const SLOW: &str = "MET-119";

/// A card as one reading found it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Port {
    pub(crate) name: String,
    pub(crate) up: bool,
    /// Its link's speed in megabits a second, 0 while it is down.
    pub(crate) mbps: u64,
    /// The fastest the card can go, 0 when it does not say.
    pub(crate) fastest: u64,
    /// Received errors, of which CRC, dropped frames and send errors.
    pub(crate) errors: [u64; 4],
    /// The module's memory, when this reading read it.
    pub(crate) module: Option<Module>,
}

/// A bond as one reading found it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bond {
    pub(crate) name: String,
    pub(crate) ports: usize,
    pub(crate) ports_up: usize,
    /// Those that carry traffic or could at once.
    pub(crate) ports_ready: usize,
    /// The LACP systems the ports that are up answer to, none twice.
    pub(crate) partners: Vec<String>,
    /// How often another port became the active one, since the start.
    pub(crate) failovers: u64,
}

/// What the files of `class/net` in `root` say now; the modules of the
/// cages too when `modules` is asked for.
pub(crate) fn read(root: &Path, modules: bool) -> (Vec<Port>, Vec<Bond>) {
    let mut ports = Vec::new();
    let mut bonds = Vec::new();
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in &names {
        let dir = root.join(name);
        let text = |file: &str| fs::read_to_string(dir.join(file)).unwrap_or_default();
        match text("link").lines().next() {
            Some("card") => ports.push(read_port(&dir, name, modules)),
            Some("bond") => bonds.push(read_bond(root, name)),
            _ => {}
        }
    }
    (ports, bonds)
}

fn read_port(dir: &Path, name: &str, modules: bool) -> Port {
    let text = |file: &str| fs::read_to_string(dir.join(file)).unwrap_or_default();
    let number = |file: &str| text(file).trim().parse::<u64>().unwrap_or(0);
    let count = |file: &str| number(&format!("statistics/{file}"));
    let up = text("carrier").trim() == "1";
    let fastest = text("card")
        .lines()
        .find_map(|line| line.strip_prefix("fastest "))
        .and_then(|mbps| mbps.trim().parse().ok())
        .unwrap_or(0);
    let module = modules.then(|| fs::read(dir.join("module")).ok()).flatten();
    Port {
        name: name.into(),
        up,
        // `speed` is -1 while the link is down, which does not parse.
        mbps: if up { number("speed") } else { 0 },
        fastest,
        errors: ["rx_errors", "rx_crc_errors", "rx_dropped", "tx_errors"].map(count),
        module: module.and_then(|bytes| optics::parse(&bytes)),
    }
}

fn read_bond(root: &Path, name: &str) -> Bond {
    let text = |path: PathBuf| fs::read_to_string(path).unwrap_or_default().trim().to_string();
    let own = root.join(name).join("bonding");
    let lacp = text(own.join("mode")).starts_with("802.3ad");
    let mut bond = Bond { name: name.into(), ..Bond::default() };
    for port in text(own.join("slaves")).split_whitespace() {
        let slave = root.join(port).join("bonding_slave");
        bond.ports += 1;
        if text(slave.join("mii_status")) != "up" {
            continue;
        }
        bond.ports_up += 1;
        // With LACP, a port the switch has not agreed to use is no spare.
        bond.ports_ready += usize::from(!lacp || text(slave.join("state")) == "active");
        let partner = text(slave.join("ad_partner_system"));
        // `N/A` in other modes, and all zeros until the switch answers.
        if partner.contains(':')
            && partner.bytes().any(|b| !b"0:".contains(&b))
            && !bond.partners.contains(&partner)
        {
            bond.partners.push(partner);
        }
    }
    bond.failovers = text(own.join("failovers")).parse().unwrap_or(0);
    bond
}

/// One reading of a module's light: when, receive and transmit in dBm and
/// the temperature, each of the worst lane.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Light(pub(crate) i64, pub(crate) f64, pub(crate) f64, pub(crate) Option<f64>);

/// What is kept of one card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct KeptPort {
    pub(crate) light: Vec<Light>,
    /// The new errors of each hour that had any: `[hour, receive, crc,
    /// dropped, send]`.
    pub(crate) errors: Vec<[i64; 5]>,
    /// The fastest the link ran on each day, `[day, megabits a second]`.
    speeds: Vec<(i64, u64)>,
    /// The module's serial number, to start again when it is changed.
    serial: String,
    /// The fastest the module in the cage is for, 0 when it does not say.
    module_mbps: u64,
    /// What was wrong with the module at its last reading, and how many
    /// readings in a row found something wrong.
    optics: Option<(bool, String)>,
    optics_readings: u8,
    slow_readings: u8,
}

/// What is kept of one bond.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct KeptBond {
    /// When it changed its active port, oldest first.
    pub(crate) failovers: Vec<i64>,
    readings: u8,
}

/// The file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Ledger {
    format: u32,
    pub(crate) ports: BTreeMap<String, KeptPort>,
    pub(crate) bonds: BTreeMap<String, KeptBond>,
}

impl Ledger {
    /// The ledger in `file`, or an empty one when there is none or it does
    /// not read as one.
    pub(crate) fn read(file: &Path) -> Ledger {
        fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Ledger>(&text).ok())
            .filter(|ledger| ledger.format == 1)
            .unwrap_or_else(|| Ledger { format: 1, ..Ledger::default() })
    }

    fn write(&self, file: &Path) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = file.with_extension("new");
        let mut out = File::create(&temporary)?;
        out.set_permissions(fs::Permissions::from_mode(0o644))?;
        out.write_all(&serde_json::to_vec(self)?)?;
        out.sync_all()?;
        fs::rename(temporary, file)
    }
}

/// The ledger as metricsd keeps it from one step to the next.
#[derive(Debug, Default)]
pub(crate) struct Keeper {
    file: PathBuf,
    ledger: Option<Ledger>,
    /// What the counters said at the step before.
    errors: BTreeMap<String, [u64; 4]>,
    failovers: BTreeMap<String, u64>,
    /// When the modules were read last.
    modules_at: Option<i64>,
    written: Ledger,
}

impl Keeper {
    /// Keeps the ledger in the folder `state`.
    pub(crate) fn new(state: &Path) -> Keeper {
        Keeper { file: state.join(FILE), ..Keeper::default() }
    }

    /// Whether the reading at `at` is to read the modules too.
    pub(crate) fn modules_due(&self, at: i64) -> bool {
        self.modules_at.is_none_or(|last| at - last >= MODULE_EVERY || at < last)
    }

    /// Takes in a reading made at `at`, `modules` saying whether it read
    /// them.
    ///
    /// # Errors
    ///
    /// If the file cannot be written; the next change tries again.
    pub(crate) fn take(
        &mut self,
        at: i64,
        ports: &[Port],
        bonds: &[Bond],
        modules: bool,
    ) -> io::Result<()> {
        if modules {
            self.modules_at = Some(at);
        }
        let ledger = self.ledger.get_or_insert_with(|| {
            let ledger = Ledger::read(&self.file);
            self.written = ledger.clone();
            ledger
        });
        for port in ports {
            let kept = ledger.ports.entry(port.name.clone()).or_default();
            if let Some(before) = self.errors.insert(port.name.clone(), port.errors) {
                add_errors(kept, at, before, port.errors);
            }
            if modules {
                take_module(kept, at, port);
            }
            take_speed(kept, at, port);
        }
        for bond in bonds {
            let kept = ledger.bonds.entry(bond.name.clone()).or_default();
            if let Some(before) = self.failovers.insert(bond.name.clone(), bond.failovers) {
                let new = bond.failovers.saturating_sub(before).min(FAILOVERS as u64);
                kept.failovers.extend((0..new).map(|_| at));
            }
            kept.failovers.retain(|&when| at - when < KEPT);
            let excess = kept.failovers.len().saturating_sub(FAILOVERS);
            kept.failovers.drain(..excess);
            let wrong = bond_trouble(bond).is_some();
            kept.readings = if wrong { kept.readings.saturating_add(1).min(2) } else { 0 };
        }
        // A card or a bond that is gone for good leaves once nothing of it
        // is new enough to show.
        ledger.ports.retain(|name, kept| {
            ports.iter().any(|port| port.name == *name)
                || kept.light.last().is_some_and(|light| at - light.0 < KEPT)
        });
        ledger.bonds.retain(|name, _| bonds.iter().any(|bond| bond.name == *name));
        if *ledger != self.written {
            ledger.write(&self.file)?;
            self.written = ledger.clone();
        }
        Ok(())
    }

    /// The alerts of the last reading.
    pub(crate) fn alerts(&self, bonds: &[Bond]) -> Vec<Alert> {
        let Some(ledger) = &self.ledger else { return Vec::new() };
        let mut alerts = Vec::new();
        for (name, port) in &ledger.ports {
            if port.optics_readings >= 2
                && let Some((alarm, what)) = &port.optics
            {
                alerts.push(optics_alert(name, *alarm, what));
            }
            if port.slow_readings >= 2 {
                alerts.push(slow_alert(name));
            }
        }
        for bond in bonds {
            if ledger.bonds.get(&bond.name).is_some_and(|kept| kept.readings >= 2)
                && let Some(what) = bond_trouble(bond)
            {
                alerts.push(bond_alert(&bond.name, what));
            }
        }
        alerts
    }
}

fn add_errors(kept: &mut KeptPort, at: i64, before: [u64; 4], now: [u64; 4]) {
    // A counter that went back is a card that started again.
    let new: [u64; 4] = std::array::from_fn(|n| now[n].saturating_sub(before[n]));
    kept.errors.retain(|hour| at - hour[0] < KEPT);
    if new == [0; 4] {
        return;
    }
    let hour = at - at.rem_euclid(3600);
    if kept.errors.last().is_none_or(|last| last[0] != hour) {
        kept.errors.push([hour, 0, 0, 0, 0]);
    }
    if let Some(last) = kept.errors.last_mut() {
        for (sum, new) in last[1..].iter_mut().zip(new) {
            *sum = sum.saturating_add(i64::try_from(new).unwrap_or(i64::MAX));
        }
    }
}

/// The least of `now` over the lanes' readings that `of` picks.
fn least(module: &Module, of: impl Fn(&optics::Lane) -> &optics::Reading) -> Option<f64> {
    module.lanes.iter().map(|lane| of(lane).now).min_by(f64::total_cmp)
}

/// The fastest a module is for, from its words: "10GBASE-SR, ..." is 10000.
fn module_mbps(what: &str) -> u64 {
    let Some((number, _)) = what.split_once("BASE") else { return 0 };
    let (number, unit) = match number.strip_suffix('G') {
        Some(number) => (number, 1000.0),
        None => (number, 1.0),
    };
    // A speed a module names is small and not negative.
    number.parse::<f64>().map_or(0, |n| (n * unit) as u64)
}

fn take_module(kept: &mut KeptPort, at: i64, port: &Port) {
    kept.light.retain(|light| at - light.0 < KEPT);
    let Some(module) = &port.module else {
        kept.optics = None;
        kept.optics_readings = 0;
        return;
    };
    // Another module's light and speed say nothing of this one.
    if kept.serial != module.serial {
        kept.light.clear();
        kept.speeds.clear();
        kept.serial.clone_from(&module.serial);
    }
    kept.module_mbps = module_mbps(&module.what);
    let receive = least(module, |lane| &lane.receive);
    if let Some(receive) = receive {
        let transmit = least(module, |lane| &lane.transmit).unwrap_or(DARK);
        let temperature = module.temperature.as_ref().map(|reading| reading.now);
        kept.light.push(Light(at, receive, transmit, temperature));
    }
    // A cage with a module and no fiber reads as dark for ever: that is
    // trouble only where there has been light or a link.
    let lit = port.up || kept.light.iter().any(|light| light.1 > DARK);
    let found = past_limits(module, lit).or_else(|| {
        let fall = fall(&kept.light)?;
        Some((false, format!("receive light {fall:.1} dB under what it was")))
    });
    kept.optics_readings =
        if found.is_some() { kept.optics_readings.saturating_add(1).min(2) } else { 0 };
    kept.optics = found;
}

/// The first reading past a limit, the worst first: whether it is an
/// alarm, and what reads how much.
fn past_limits(module: &Module, lit: bool) -> Option<(bool, String)> {
    let mut readings = Vec::new();
    for lane in &module.lanes {
        if lit || lane.receive.now > DARK {
            readings.push(("receive light", " dBm", &lane.receive));
        }
        if lit || lane.transmit.now > DARK {
            readings.push(("transmit light", " dBm", &lane.transmit));
        }
        readings.push(("bias current", " mA", &lane.bias));
    }
    readings.extend(module.temperature.iter().map(|r| ("temperature", " °C", r)));
    readings.extend(module.voltage.iter().map(|r| ("voltage", " V", r)));
    let mut found = None;
    for (name, unit, reading) in readings {
        let Some(limits) = &reading.limits else { continue };
        let now = reading.now;
        let alarm = now <= limits.low_alarm || now >= limits.high_alarm;
        let warning = now <= limits.low_warning || now >= limits.high_warning;
        if (alarm || warning) && found.as_ref().is_none_or(|(worst, _)| alarm && !worst) {
            found = Some((alarm, format!("{name} of {now:.1}{unit}")));
        }
    }
    found
}

/// How far the receive light fell, in dB, if it fell enough over enough
/// history.
fn fall(light: &[Light]) -> Option<f64> {
    let first = light.iter().find(|one| one.1 > DARK)?;
    let last = light.last()?;
    let fall = first.1 - last.1;
    (last.0 - first.0 >= FALL_AFTER && fall >= FALL_DB).then_some(fall)
}

fn take_speed(kept: &mut KeptPort, at: i64, port: &Port) {
    let day = at.div_euclid(86_400);
    kept.speeds.retain(|&(when, _)| day - when < 30);
    if !port.up || port.mbps == 0 {
        kept.slow_readings = 0;
        return;
    }
    let most = kept.speeds.iter().map(|&(_, mbps)| mbps).max().unwrap_or(0);
    match kept.speeds.iter_mut().find(|(when, _)| *when == day) {
        Some((_, mbps)) => *mbps = (*mbps).max(port.mbps),
        None => kept.speeds.push((day, port.mbps)),
    }
    // What both ends could do: the card, and the module where it says.
    let can = [port.fastest, kept.module_mbps].into_iter().filter(|&mbps| mbps > 0).min();
    let slow = port.mbps < most && can.is_some_and(|can| port.mbps < can);
    kept.slow_readings = if slow { kept.slow_readings.saturating_add(1).min(2) } else { 0 };
}

/// What is wrong with a bond, for its alert.
fn bond_trouble(bond: &Bond) -> Option<&'static str> {
    if bond.ports < 2 {
        None
    } else if bond.partners.len() > 1 {
        Some("its ports answer to two switches")
    } else if bond.ports_up == 0 {
        Some("none of its ports has a link")
    } else if bond.ports_ready < 2 {
        Some("it has no spare port")
    } else {
        None
    }
}

fn optics_alert(port: &str, alarm: bool, what: &str) -> Alert {
    let severity = if alarm { Severity::Critical } else { Severity::Warning };
    let title = format!("The optical module in {port} reads a {what}");
    let detail = format!(
        "`elevate network optics {port}` shows its readings and limits. Clean the connectors \
         and check the fiber, or replace the module. ({OPTICS})"
    );
    Alert::new(format!("net-optics:{}", key_part(port)), severity, &title, &detail)
        .about(About::Hardware)
}

fn slow_alert(port: &str) -> Alert {
    let title = format!("{port} runs at less than it did");
    let detail = format!(
        "`network ports` shows its speed. Check the cable, the module and the switch port. \
         ({SLOW})"
    );
    Alert::new(format!("net-slow:{}", key_part(port)), Severity::Warning, &title, &detail)
        .about(About::Hardware)
}

fn bond_alert(name: &str, what: &str) -> Alert {
    let title = format!("{name}: {what}");
    let detail = format!("`network bonds` shows each port and its partner. ({BOND})");
    Alert::new(format!("net-bond:{}", key_part(name)), Severity::Warning, &title, &detail)
        .about(About::Hardware)
}

#[cfg(test)]
mod tests;
