// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hardware server`: the picture the console's Server page draws of a
//! server, and `hardware server set`, which changes the two facts the
//! machine cannot tell of itself: where it stands and what its electricity
//! costs (server.toml(5)).
//!
//! It runs as the person and reads only what everyone may: the BMC's
//! snapshot, which metricsd writes (`snapshot`), the firmware's tables and
//! the kernel's files for the machine, the RAID controllers' disks, the
//! slots and the network ports (`places`), and server.toml (`settings`).
//! A part a machine does not have is `null` or an empty list, so a plain
//! virtual machine answers with its machine and nothing else.
//!
//! Where to look when it is wrong: `cat /system/live/metrics/bmc` for what
//! the BMC said, `cat /kernel/firmware/slots` for the slots, `cat
//! /kernel/raid/0/disks` for the bays, and the test of each part.

pub(super) mod places;
mod settings;
pub(super) mod snapshot;

#[cfg(test)]
pub(super) mod fixture;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;

use serde::Serialize;

use self::places::{Onboard, Port, Slot};
use self::settings::Change;
use self::snapshot::{Bmc, LogFill, Power, Supply, Voltage};
use crate::admin_about::{self, Sources, dmi};
use crate::args::{Arg, Args};
use crate::raid::{self, Controller, Disk};
use crate::util::{self, Fail, fail, usage};
use crate::{json, proc};

/// Where metricsd writes what the BMC said.
pub(crate) const SNAPSHOT: &str = "/system/live/metrics/bmc";

/// How many of the BMC's newest events the text shows.
const EVENTS_SHOWN: usize = 10;

/// What `hardware server --json` says.
#[derive(Debug, Serialize)]
pub(crate) struct Server {
    /// The BMC and when it was read; null without one.
    bmc: Option<Bmc>,
    machine: Machine,
    /// `off`, `on` or `timed`; null when the BMC does not say.
    identify: Option<String>,
    bays: Vec<Bay>,
    slots: Vec<Slot>,
    onboard: Vec<Onboard>,
    ports: Vec<Port>,
    supplies: Vec<Supply>,
    /// `redundant`, `not-redundant` or `degraded`; null when no sensor says.
    supplies_redundant: Option<&'static str>,
    power: Option<Power>,
    cooling: snapshot::Cooling,
    log: Option<LogFill>,
    events: Vec<serde_json::Value>,
    voltages: Vec<Voltage>,
}

/// The machine, as the firmware, the kernel and server.toml say.
#[derive(Debug, Serialize)]
struct Machine {
    maker: Option<String>,
    model: Option<String>,
    up_seconds: Option<u64>,
    rack: Option<String>,
    rate: Option<settings::Rate>,
}

/// A bay of the front: what a RAID controller says of the disk in it.
#[derive(Debug, PartialEq, Serialize)]
struct Bay {
    /// `Bay 4`, as the controller's disks name it.
    bay: String,
    slot: u32,
    /// The controller's word: `online`, `failed`, `rebuilding`,
    /// `hot-spare`, `unconfigured-good` and the rest.
    state: String,
    /// The volume it is in, by its name or `volume N`.
    volume: Option<String>,
    level: Option<String>,
    size: Option<u64>,
    media: Option<String>,
    interface: Option<String>,
    model: Option<String>,
    /// How far a rebuild or copy back has come, in percent.
    rebuild: Option<u8>,
}

/// The bay of `disk`, if it has a slot.
fn bay_of(controller: &Controller, disk: &Disk) -> Option<Bay> {
    let volume = controller.volumes.iter().find(|volume| Some(volume.target) == disk.volume);
    let working = matches!(disk.task.as_deref(), Some("rebuild" | "copyback"));
    Some(Bay {
        bay: disk.bay.clone()?,
        slot: disk.slot?,
        state: disk.state.clone().unwrap_or_else(|| "other".to_string()),
        volume: volume.map(|volume| {
            volume.name.clone().unwrap_or_else(|| format!("volume {}", volume.target))
        }),
        level: volume.map(raid::Volume::level_words),
        size: disk.size,
        media: disk.media.clone(),
        interface: disk.interface.clone(),
        model: disk.model.clone(),
        rebuild: disk.percent.filter(|_| working),
    })
}

/// The bays of every controller under `sources`.
fn bays(sources: &Sources) -> Vec<Bay> {
    raid::read(&sources.at(raid::ROOT))
        .iter()
        .flat_map(|controller| controller.disks.iter().filter_map(|disk| bay_of(controller, disk)))
        .collect()
}

/// What the machine is and how long it has been up.
fn machine(sources: &Sources) -> Machine {
    let file = settings::read_at(&sources.at(settings::PATH)).unwrap_or_default();
    Machine {
        maker: dmi(sources, "sys_vendor"),
        model: dmi(sources, "product_name"),
        up_seconds: sources
            .read(format!("{}/uptime", proc::PROC))
            .and_then(|text| admin_about::uptime(&text)),
        rack: file.rack().map(str::to_string),
        rate: file.rate(),
    }
}

/// The server under `sources`: everything `hardware server` says.
pub(crate) fn gather(sources: &Sources) -> Server {
    let seen = snapshot::read_at(&sources.at(SNAPSHOT));
    let picture =
        seen.as_ref().map_or_else(snapshot::Picture::default, snapshot::Snapshot::picture);
    let places = places::gather(sources);
    Server {
        bmc: seen.as_ref().map(snapshot::Snapshot::bmc),
        machine: machine(sources),
        identify: seen.as_ref().and_then(|seen| seen.identify()).map(str::to_string),
        bays: bays(sources),
        slots: places.slots,
        onboard: places.onboard,
        ports: places.ports,
        supplies: picture.supplies,
        supplies_redundant: picture.supplies_redundant,
        power: picture.power,
        cooling: picture.cooling,
        log: picture.log,
        events: picture.events,
        voltages: picture.voltages,
    }
}

impl Server {
    /// The JSON the command prints, on one line.
    ///
    /// # Errors
    ///
    /// The words of the writer's refusal, which a document of these types
    /// does not give.
    pub(crate) fn json(&self) -> Result<String, Fail> {
        json::line(self)
    }

    /// The picture in lines, a part after another; a part the machine
    /// does not have is left out.
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        self.machine_text(&mut out);
        if let Some(bmc) = &self.bmc {
            let _ = writeln!(out, "BMC: {}", bmc.text());
            if let Some(light) = &self.identify {
                let _ = writeln!(out, "Identify light: {light}");
            }
        }
        self.power_text(&mut out);
        self.cooling_text(&mut out);
        if let Some(log) = &self.log {
            let _ = writeln!(out, "Event log: {}", log.text());
        }
        section(&mut out, "Bays", self.bays.iter().map(Bay::line));
        section(&mut out, "Slots", self.slots.iter().map(Slot::line));
        section(&mut out, "Onboard", self.onboard.iter().map(Onboard::line));
        section(&mut out, "Ports", self.ports.iter().map(Port::line));
        section(&mut out, "Voltages", self.voltages.iter().map(Voltage::line));
        let events = snapshot::event_lines(&self.events, EVENTS_SHOWN);
        section(&mut out, "Newest events of the BMC", events.into_iter());
        if out.is_empty() {
            out.push_str("The machine says nothing of a server's parts.\n");
        }
        out
    }

    fn machine_text(&self, out: &mut String) {
        let machine = &self.machine;
        let name: Vec<&str> =
            [machine.maker.as_deref(), machine.model.as_deref()].into_iter().flatten().collect();
        if !name.is_empty() {
            let _ = writeln!(out, "Machine: {}", name.join(" "));
        }
        if let Some(seconds) = machine.up_seconds {
            let _ = writeln!(out, "Up: {}", up_words(seconds));
        }
        if let Some(rack) = &machine.rack {
            let _ = writeln!(out, "Rack: {rack}");
        }
        if let Some(rate) = &machine.rate {
            let _ = writeln!(out, "Electricity: {} {} per kWh", rate.per_kwh, rate.currency);
        }
    }

    fn power_text(&self, out: &mut String) {
        if let Some(power) = &self.power {
            let _ = writeln!(out, "Power: {}", power.text());
        }
        if self.supplies.is_empty() {
            return;
        }
        let words = snapshot::redundancy_words(self.supplies_redundant);
        let _ = writeln!(out, "Power supplies: {words}");
        for supply in &self.supplies {
            let _ = writeln!(out, "  {}", supply.line());
        }
    }

    fn cooling_text(&self, out: &mut String) {
        let cooling = &self.cooling;
        if let Some(air) = cooling.air_text() {
            let _ = writeln!(out, "Air: {air}");
        }
        if cooling.fans.is_empty() {
            return;
        }
        let words = snapshot::redundancy_words(cooling.fans_redundant);
        let _ = writeln!(out, "Fans: {words}");
        for fan in &cooling.fans {
            let _ = writeln!(out, "  {}", fan.line());
        }
    }
}

/// A disk's size as its maker counts it, in thousands: `480 GB`, `1.2 TB`.
fn size_words(bytes: u64) -> String {
    if bytes >= 1_000_000_000_000 {
        format!("{:.1} TB", bytes as f64 / 1e12)
    } else if bytes >= 1_000_000_000 {
        format!("{:.0} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

/// How long the machine has been up, in days, hours and minutes.
fn up_words(seconds: u64) -> String {
    let mut parts = Vec::new();
    for (count, unit) in [
        (seconds / 86400, "day"),
        (seconds % 86400 / 3600, "hour"),
        (seconds % 3600 / 60, "minute"),
    ] {
        match count {
            0 => {}
            1 => parts.push(format!("1 {unit}")),
            _ => parts.push(format!("{count} {unit}s")),
        }
    }
    if parts.is_empty() { "less than a minute".to_string() } else { parts.join(" ") }
}

/// A heading and its lines, indented; nothing when there are none.
fn section(out: &mut String, title: &str, lines: impl Iterator<Item = String>) {
    let lines: Vec<String> = lines.collect();
    if lines.is_empty() {
        return;
    }
    let _ = writeln!(out, "{title}");
    for line in lines {
        let _ = writeln!(out, "  {line}");
    }
}

impl Bay {
    fn line(&self) -> String {
        let mut line = format!("{}: {}", self.bay, self.state);
        if let Some(percent) = self.rebuild {
            let _ = write!(line, " {percent}%");
        }
        if let (Some(volume), Some(level)) = (&self.volume, &self.level) {
            let _ = write!(line, ", {level} {volume}");
        }
        let disk: Vec<String> = [
            self.size.map(size_words),
            self.media.as_ref().map(|media| media.to_uppercase()),
            self.interface.as_ref().map(|interface| interface.to_uppercase()),
            self.model.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !disk.is_empty() {
            let _ = write!(line, ", {}", disk.join(" "));
        }
        line
    }
}

impl Slot {
    fn line(&self) -> String {
        let mut line = format!("{}: {}", self.name, self.usage.replace('-', " "));
        if let Some(width) = &self.width {
            let _ = write!(line, ", {width}");
        }
        if let Some(device) = &self.device {
            let _ = write!(line, ", {device}");
        }
        if let Some(address) = &self.address {
            let _ = write!(line, " ({address})");
        }
        if !self.ports.is_empty() {
            let _ = write!(line, ", ports {}", self.ports.join(", "));
        }
        line
    }
}

impl Onboard {
    fn line(&self) -> String {
        format!("{}: {}, ports {}", self.name, self.device, self.ports.join(", "))
    }
}

impl Port {
    fn line(&self) -> String {
        let link = match (self.link, self.speed_mbps) {
            (false, _) => "no link".to_string(),
            (true, Some(speed)) => format!("link up at {speed} Mb/s"),
            (true, None) => "link up".to_string(),
        };
        format!("{}: {}, {link}", self.name, self.label)
    }
}

/// `hardware server [--json]` and `hardware server set`.
pub(crate) fn command(args: &mut Args) -> Result<i32, Fail> {
    if let Some(word) = args.subcommand() {
        if word != "set" {
            return Err(usage(format!(
                "no server command named {}: it is set, or none",
                word.to_string_lossy()
            )));
        }
        return set_command(args);
    }
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let found = gather(&Sources::machine());
    let mut out = io::stdout().lock();
    if json {
        writeln!(out, "{}", found.json()?)?;
    } else {
        write!(out, "{}", found.text())?;
    }
    Ok(0)
}

const SET_USAGE: &str = "usage: hardware server set rack TEXT|--none\n       hardware server \
                         set rate N CURRENCY|--none";

/// What `hardware server set` was asked.
fn parse_set(args: &mut Args) -> Result<Change, Fail> {
    let mut words = Vec::new();
    let mut none = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "none" => none = true,
            Arg::Operand(word) => words.push(
                word.into_string()
                    .map_err(|word| usage(format!("'{}' is not UTF-8", word.to_string_lossy())))?,
            ),
            other => return Err(args.unknown(&other)),
        }
    }
    let mut words = words.into_iter();
    let wrong = || usage(SET_USAGE.to_string());
    let kind = words.next().ok_or_else(wrong)?;
    let rest: Vec<String> = words.collect();
    let said = |why: String| usage(format!("{kind}: {why}"));
    match (kind.as_str(), none, rest.as_slice()) {
        ("rack", true, []) => Ok(Change::Rack(None)),
        ("rack", false, [rack]) => {
            settings::check_rack(rack).map_err(said)?;
            Ok(Change::Rack(Some(rack.clone())))
        }
        ("rate", true, []) => Ok(Change::Rate(None)),
        ("rate", false, [price, currency]) => {
            let price = settings::check_rate(price).map_err(said)?;
            settings::check_currency(currency).map_err(said)?;
            Ok(Change::Rate(Some((price, currency.clone()))))
        }
        _ => Err(wrong()),
    }
}

/// Whether `hardware server set` with `words` after it leaves a server.toml
/// that says `text` as it is: what the web console's check mode tells. None
/// when the command would fail on either.
pub(crate) fn keeps(words: &[String], text: &str) -> Option<bool> {
    let words = words.iter().map(OsString::from).collect();
    settings::says(text, &parse_set(&mut Args::new("hardware", words)).ok()?)
}

/// `hardware server set`: root changes server.toml.
fn set_command(args: &mut Args) -> Result<i32, Fail> {
    let change = parse_set(args)?;
    if util::own_user() != 0 {
        return Err(fail(
            "hardware server set needs an administrator: run elevate hardware server set".into(),
        ));
    }
    settings::apply(Path::new(settings::PATH), &change)?;
    println!("{}", set_words(&change));
    Ok(0)
}

/// What a change did, in a sentence.
fn set_words(change: &Change) -> String {
    match change {
        Change::Rack(Some(rack)) => format!("The rack location is {rack}."),
        Change::Rack(None) => "The rack location is not set.".to_string(),
        Change::Rate(Some((price, currency))) => {
            format!("The electricity rate is {price} {currency} per kWh.")
        }
        Change::Rate(None) => "The electricity rate is not set.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;

    use serde_json::{Value, json};

    use super::fixture::{self, Machine};
    use super::*;

    fn document(machine: &Machine) -> Value {
        serde_json::from_str(&gather(&machine.sources()).json().unwrap()).unwrap()
    }

    fn parsed(items: &[&str]) -> Result<Change, Fail> {
        parse_set(&mut Args::new("hardware", items.iter().map(OsString::from).collect()))
    }

    #[test]
    fn the_server_of_a_rack_machine_is_told_whole() {
        let machine = fixture::r740();
        let line = gather(&machine.sources()).json().unwrap();
        json::assert_golden(&line, include_str!("../../tests/json/hardware-server-r740.json"));
    }

    #[test]
    fn a_virtual_machine_with_a_bmc_has_the_bmc_and_no_parts() {
        let machine = fixture::qemu();
        let line = gather(&machine.sources()).json().unwrap();
        json::assert_golden(&line, include_str!("../../tests/json/hardware-server-qemu.json"));
    }

    #[test]
    fn a_machine_with_no_snapshot_has_no_bmc() {
        let machine = fixture::r740();
        fs::remove_file(machine.path("system/live/metrics/bmc")).unwrap();
        let found = document(&machine);
        for member in ["bmc", "identify", "power", "supplies_redundant", "log"] {
            assert_eq!(found[member], Value::Null, "{member}");
        }
        assert_eq!(found["supplies"], json!([]));
        assert_eq!(found["events"], json!([]));
        assert_eq!(found["cooling"]["fans"], json!([]));
        assert_eq!(found["machine"]["model"], "PowerEdge R740");
        assert_eq!(found["bays"].as_array().unwrap().len(), 8);
    }

    #[test]
    fn a_snapshot_that_is_not_one_is_no_bmc() {
        let machine = fixture::qemu();
        for text in ["", "not json", "[1]", "{\"sensors\": 5}"] {
            machine.put("system/live/metrics/bmc", text);
            assert_eq!(document(&machine)["bmc"], Value::Null, "{text:?}");
        }
        machine.put("system/live/metrics/bmc", "{}");
        assert_eq!(document(&machine)["bmc"]["read"], Value::Null);
    }

    #[test]
    fn the_bays_name_the_volume_the_level_and_how_far_a_rebuild_is() {
        let found = document(&fixture::r740());
        let bays = found["bays"].as_array().unwrap();
        let word = |at: usize| {
            let bay = &bays[at];
            (
                bay["bay"].as_str().unwrap(),
                bay["state"].as_str().unwrap(),
                &bay["volume"],
                &bay["level"],
                &bay["rebuild"],
            )
        };
        assert_eq!(word(0), ("Bay 0", "online", &json!("boot"), &json!("RAID 1"), &Value::Null));
        assert_eq!(word(4), ("Bay 4", "failed", &json!("data"), &json!("RAID 5"), &Value::Null));
        assert_eq!(word(6), ("Bay 6", "rebuilding", &json!("data"), &json!("RAID 5"), &json!(42)));
        assert_eq!(
            word(7),
            ("Bay 7", "unconfigured-good", &Value::Null, &Value::Null, &Value::Null)
        );
        assert_eq!(bays[2]["size"], 1_200_243_695_616_u64);
        assert_eq!(bays[2]["model"], "ST1200MM0099");
        assert_eq!((&bays[0]["media"], &bays[0]["interface"]), (&json!("ssd"), &json!("sata")));
    }

    #[test]
    fn a_volume_with_no_name_is_called_by_its_target_and_a_disk_with_no_slot_has_no_bay() {
        let machine = Machine::new();
        machine.put("kernel/raid/0/volumes", "target=3\tlevel=raid10\tstate=optimal\n");
        machine.put(
            "kernel/raid/0/disks",
            "id=0\tenclosure=32\tindex=0\tslot=1\tstate=online\tvolume=3\tpercent=50\ttask=patrol\n\
             id=1\tenclosure=32\tindex=0\tstate=online\tvolume=3\n",
        );
        let found = document(&machine);
        let bays = found["bays"].as_array().unwrap();
        assert_eq!(bays.len(), 1);
        assert_eq!(
            (&bays[0]["volume"], &bays[0]["level"]),
            (&json!("volume 3"), &json!("RAID 10"))
        );
        // A patrol read's progress is not a rebuild's.
        assert_eq!(bays[0]["rebuild"], Value::Null);
    }

    #[test]
    fn the_machine_says_what_the_firmware_and_server_toml_say() {
        let machine = fixture::r740();
        let found = document(&machine);
        assert_eq!(
            found["machine"],
            json!({
                "maker": "Dell Inc.", "model": "PowerEdge R740", "up_seconds": 1_036_800,
                "rack": "Rack B4, U12", "rate": {"per_kwh": 0.25, "currency": "EUR"}
            })
        );
        machine.put("system/settings/server.toml", "rate = 0.25\n");
        let found = document(&machine);
        assert_eq!(
            (&found["machine"]["rack"], &found["machine"]["rate"]),
            (&Value::Null, &Value::Null)
        );
        machine.put("system/settings/server.toml", "rack = [broken\n");
        assert_eq!(document(&machine)["machine"]["rack"], Value::Null);
    }

    #[test]
    fn the_text_of_a_rack_machine_says_each_part_in_a_line() {
        let text = gather(&fixture::r740().sources()).text();
        for line in [
            "Machine: Dell Inc. PowerEdge R740\n",
            "Up: 12 days\n",
            "Rack: Rack B4, U12\n",
            "Electricity: 0.25 EUR per kWh\n",
            "BMC: Dell, firmware 3.40, IPMI 2.0, address 10.0.30.41, read 2026-11-30T14:05:00Z\n",
            "Identify light: off\n",
            "Power: 312 W, from the BMC's power reading; no cap\n",
            "Power supplies: not redundant\n  PSU 1: on, 312 W out, 229 V in\n  PSU 2: no-power, 0 W out, 0 V in\n",
            "Air: inlet 23 °C, exhaust 38 °C (the inlet alerts at 42 °C)\n",
            "Fans: redundant\n  Fan 1: 5520 RPM, ok\n",
            "Event log: 348 of 1024 entries\n",
            "Bays\n  Bay 0: online, RAID 1 boot, 480 GB SSD SATA INTEL SSDSC2KB48\n",
            "  Bay 6: rebuilding 42%, RAID 5 data, 1.2 TB HDD SAS ST1200MM0099\n",
            "  Bay 7: unconfigured-good, 1.2 TB HDD SAS ST1200MM0099\n",
            "Slots\n  Slot 1: available, x8\n  Slot 2: in use, x8, Mellanox ConnectX-4 Lx (0000:3b:00.0), ports net4, net5\n",
            "Onboard\n  Integrated NIC 1: Broadcom BCM5720, ports net0, net1, net2, net3\n",
            "Ports\n  net0: Integrated NIC 1, port 1, link up at 1000 Mb/s\n",
            "  net2: Integrated NIC 1, port 3, no link\n",
            "Voltages\n  PS1 Voltage 1: 229 V, ok\n",
            "Newest events of the BMC\n  2026-11-29T22:47:00Z  PS Redundancy: redundancy lost (warning)\n",
        ] {
            assert!(text.contains(line), "{line:?} is not in\n{text}");
        }
    }

    #[test]
    fn the_text_of_a_machine_with_nothing_to_say_says_so() {
        let machine = Machine::new();
        assert_eq!(
            gather(&machine.sources()).text(),
            "The machine says nothing of a server's parts.\n"
        );
        let text = gather(&fixture::qemu().sources()).text();
        assert!(
            text.starts_with(
                "Machine: QEMU Standard PC (Q35 + ICH9, 2009)\nUp: 2 hours\nBMC: Unknown, firmware 0.1"
            ),
            "{text}"
        );
        assert!(
            !text.contains("Bays") && !text.contains("Slots") && !text.contains("Fans"),
            "{text}"
        );
    }

    #[test]
    fn a_size_is_told_as_the_maker_counts_it() {
        assert_eq!(size_words(480_103_981_056), "480 GB");
        assert_eq!(size_words(1_200_243_695_616), "1.2 TB");
        assert_eq!(size_words(16_000_000), "16 MB");
    }

    #[test]
    fn the_time_up_is_said_in_days_hours_and_minutes() {
        assert_eq!(up_words(0), "less than a minute");
        assert_eq!(up_words(60), "1 minute");
        assert_eq!(up_words(86_400 + 3600 + 120), "1 day 1 hour 2 minutes");
        assert_eq!(up_words(12 * 86_400), "12 days");
    }

    #[test]
    fn set_reads_a_rack_a_rate_and_none() {
        assert_eq!(
            parsed(&["rack", "Rack B4, U12"]).unwrap(),
            Change::Rack(Some("Rack B4, U12".into()))
        );
        assert_eq!(parsed(&["rack", "--none"]).unwrap(), Change::Rack(None));
        assert_eq!(parsed(&["--none", "rack"]).unwrap(), Change::Rack(None));
        assert_eq!(
            parsed(&["rate", "0.25", "EUR"]).unwrap(),
            Change::Rate(Some((0.25, "EUR".into())))
        );
        assert_eq!(parsed(&["rate", "--none"]).unwrap(), Change::Rate(None));
    }

    #[test]
    fn set_refuses_what_is_not_a_rack_a_rate_or_a_currency_and_says_why() {
        let said = |items: &[&str]| parsed(items).unwrap_err().message;
        assert_eq!(
            said(&["rack", "two\nlines"]),
            "rack: a rack location is 1 to 64 characters with no control character"
        );
        assert_eq!(
            said(&["rack", ""]),
            "rack: a rack location is 1 to 64 characters with no control character"
        );
        assert!(
            said(&["rate", "free", "EUR"])
                .starts_with("rate: a rate is a number from 0.001 to 100")
        );
        assert!(said(&["rate", "101", "EUR"]).starts_with("rate: a rate is a number"));
        assert_eq!(
            said(&["rate", "1", "eur"]),
            "rate: a currency is three capital letters, as EUR or USD (ISO 4217)"
        );
        for wrong in [
            &[][..],
            &["rack"],
            &["rack", "A1", "B2"],
            &["rack", "A1", "--none"],
            &["rate", "1"],
            &["rate", "1", "EUR", "--none"],
            &["rate", "--none", "EUR"],
            &["size", "1"],
        ] {
            assert!(said(wrong).starts_with("usage: hardware server set rack"), "{wrong:?}");
        }
        assert_eq!(said(&["rack", "A1", "--now"]), "unrecognized option '--now'");
    }

    #[test]
    fn set_says_what_it_did() {
        assert_eq!(set_words(&Change::Rack(Some("A1".into()))), "The rack location is A1.");
        assert_eq!(set_words(&Change::Rack(None)), "The rack location is not set.");
        assert_eq!(
            set_words(&Change::Rate(Some((0.25, "EUR".into())))),
            "The electricity rate is 0.25 EUR per kWh."
        );
        assert_eq!(set_words(&Change::Rate(None)), "The electricity rate is not set.");
    }
}
