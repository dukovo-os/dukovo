// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hardware firmware`: the versions of the firmware the machine runs,
//! each with where it was read: the BIOS from the firmware's own tables,
//! the BMC from metricsd's snapshot, each RAID controller and the disks
//! behind it from the controller, the other disks from themselves, the
//! network cards from their drivers, and the processors' microcode from the
//! kernel.
//!
//! Disks that are alike (the same model and the same firmware) are one
//! row: `Bays 2 to 7, SEAGATE ST1200MM0099`. So are network cards' ports. A
//! card whose driver does not say what it runs has no row.
//!
//! Where to look when it is wrong: `cat /kernel/class/dmi/id/bios_version`,
//! `cat /kernel/raid/0/controller`, `cat /kernel/block/sda/device/firmware_rev`,
//! `cat /kernel/class/net/net0/card` and `cat /kernel/firmware/microcode`.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};

use serde::Serialize;

use super::server::{SNAPSHOT, snapshot};
use crate::admin_about::{Sources, dmi};
use crate::args::{Arg, Args};
use crate::json;
use crate::nic;
use crate::raid::{self, Controller};
use crate::util::Fail;

/// Where the kernel lists the disks and the network interfaces, and shows
/// the microcode.
const BLOCKS: &str = "/kernel/block";
const NET: &str = "/kernel/class/net";
const MICROCODE: &str = "/kernel/firmware/microcode";

/// What `hardware firmware --json` says.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Firmware {
    pub(crate) firmware: Vec<Row>,
}

/// A part and the firmware it runs.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Row {
    /// `BIOS`, `RAID controller, PERC H740P Mini`, `Bays 0 and 1, ...`.
    pub(crate) part: String,
    /// Null when the part does not say.
    pub(crate) version: Option<String>,
    /// `2023-06-12`, when it says.
    pub(crate) date: Option<String>,
    /// Who said it: `firmware-tables`, `bmc`, `controller`, `disk`, `card`
    /// or `kernel`.
    pub(crate) from: &'static str,
}

fn row(part: impl Into<String>, version: Option<String>, from: &'static str) -> Row {
    Row { part: part.into(), version, date: None, from }
}

/// A date of the firmware's tables, `07/12/2023`, as `2023-07-12`; any
/// other text as it is.
fn iso_date(text: &str) -> String {
    let parts: Vec<&str> = text.split('/').collect();
    match parts.as_slice() {
        [month, day, year]
            if [*month, *day].iter().all(|part| part.len() == 2 && is_number(part))
                && year.len() == 4
                && is_number(year) =>
        {
            format!("{year}-{month}-{day}")
        }
        _ => text.to_string(),
    }
}

fn is_number(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The numbers `1, 2, 3, 5` as words: `1 to 3 and 5`. A run of three or
/// more is `A to B`; one or two are listed.
fn numbers_words(numbers: &[u32]) -> String {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for &number in numbers {
        match runs.last_mut() {
            Some((_, last)) if number == *last + 1 => *last = number,
            _ => runs.push((number, number)),
        }
    }
    let mut parts = Vec::new();
    for (first, last) in runs {
        if last >= first + 2 {
            parts.push(format!("{first} to {last}"));
        } else {
            parts.extend((first..=last).map(|number| number.to_string()));
        }
    }
    list_words(&parts)
}

/// `a`, `a and b`, `a, b and c`.
fn list_words(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The BIOS, from the firmware's tables.
fn bios(sources: &Sources) -> Option<Row> {
    let version = dmi(sources, "bios_version")?;
    let mut found = row("BIOS", Some(version), "firmware-tables");
    found.date = dmi(sources, "bios_date").map(|date| iso_date(&date));
    Some(found)
}

/// The BMC, from the snapshot.
fn bmc(sources: &Sources) -> Option<Row> {
    let seen = snapshot::read_at(&sources.at(SNAPSHOT))?;
    let (maker, firmware) = seen.who();
    let part = match maker.filter(|maker| *maker != "Unknown") {
        Some(maker) => format!("BMC, {maker}"),
        None => "BMC".to_string(),
    };
    Some(row(part, firmware.map(str::to_string), "bmc"))
}

/// A disk's maker and model as one name; the `ATA` a SATA disk's
/// controller puts in front of the model is no maker.
fn disk_name(vendor: Option<&str>, model: Option<&str>) -> Option<String> {
    let vendor = vendor.filter(|vendor| *vendor != "ATA");
    let name: Vec<&str> = [vendor, model].into_iter().flatten().collect();
    (!name.is_empty()).then(|| name.join(" "))
}

/// The row of each controller, and of each set of alike disks behind it.
fn controller_rows(controller: &Controller, many: bool, rows: &mut Vec<Row>) {
    let info = &controller.controller;
    let mut part = if many {
        format!("RAID controller {}", controller.n)
    } else {
        "RAID controller".to_string()
    };
    if let Some(model) = &info.model {
        let _ = write!(part, ", {model}");
    }
    rows.push(row(part, info.package.clone().or_else(|| info.firmware.clone()), "controller"));
    let mut sets: Vec<(String, String, Vec<u32>)> = Vec::new();
    for disk in &controller.disks {
        let (Some(slot), Some(revision)) = (disk.slot, &disk.revision) else { continue };
        let Some(name) = disk_name(disk.vendor.as_deref(), disk.model.as_deref()) else {
            continue;
        };
        match sets.iter_mut().find(|(n, r, _)| *n == name && r == revision) {
            Some((_, _, slots)) => slots.push(slot),
            None => sets.push((name, revision.clone(), vec![slot])),
        }
    }
    for (name, revision, mut slots) in sets {
        slots.sort_unstable();
        slots.dedup();
        let noun = if slots.len() == 1 { "Bay" } else { "Bays" };
        let of = if many { format!(" of RAID controller {}", controller.n) } else { String::new() };
        let part = format!("{noun} {}{of}, {name}", numbers_words(&slots));
        rows.push(row(part, Some(revision.clone()), "disk"));
    }
}

/// The disks the system sees whole, and not as a part of a controller's.
fn block_rows(sources: &Sources, behind: &[String], rows: &mut Vec<Row>) {
    let Ok(entries) = fs::read_dir(sources.at(BLOCKS)) else { return };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| !entry.path().join("partition").exists())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !behind.contains(name))
        .collect();
    names.sort();
    let mut sets = Sets::default();
    for name in names {
        let file = |file: &str| {
            let text = fs::read_to_string(sources.at(BLOCKS).join(&name).join("device").join(file));
            text.ok().map(|text| text.trim().to_string()).filter(|text| !text.is_empty())
        };
        let (Some(revision), Some(model)) = (file("firmware_rev"), file("model")) else {
            continue;
        };
        sets.add(&model, &revision, name);
    }
    rows.extend(sets.rows(["Disk", "Disks"], "disk"));
}

/// The network cards whose drivers say which firmware they run.
fn card_rows(sources: &Sources, rows: &mut Vec<Row>) {
    let Ok(interfaces) = nic::all(&sources.at(NET)) else { return };
    let mut sets = Sets::default();
    for interface in &interfaces {
        if let Some((model, version)) = interface.firmware() {
            sets.add(model, version, interface.name.clone());
        }
    }
    rows.extend(sets.rows(["Network port", "Network ports"], "card"));
}

/// The names of the parts of each model that run the same version, by both.
#[derive(Default)]
struct Sets(Vec<(String, String, Vec<String>)>);

impl Sets {
    fn add(&mut self, model: &str, version: &str, name: String) {
        match self.0.iter_mut().find(|(m, v, _)| m == model && v == version) {
            Some((_, _, names)) => names.push(name),
            None => self.0.push((model.to_string(), version.to_string(), vec![name])),
        }
    }

    /// A row for each, whose parts are called the first of `nouns`, or the
    /// second if there are several.
    fn rows(self, [one, several]: [&str; 2], from: &'static str) -> impl Iterator<Item = Row> {
        self.0.into_iter().map(move |(model, version, names)| {
            let noun = if names.len() == 1 { one } else { several };
            row(format!("{noun} {}, {model}", list_words(&names)), Some(version), from)
        })
    }
}

/// The processors' microcode, from the kernel.
fn microcode(sources: &Sources) -> Option<Row> {
    let text = sources.read(MICROCODE)?;
    let revision = text.lines().find_map(|line| line.strip_prefix("revision "))?;
    Some(row("Processor microcode", Some(revision.trim().to_string()), "kernel"))
}

/// The firmware of the machine under `sources`.
pub(crate) fn gather(sources: &Sources) -> Firmware {
    let mut rows: Vec<Row> = Vec::new();
    rows.extend(bios(sources));
    rows.extend(bmc(sources));
    let controllers = raid::read(&sources.at(raid::ROOT));
    for controller in &controllers {
        controller_rows(controller, controllers.len() > 1, &mut rows);
    }
    let behind: Vec<String> = controllers
        .iter()
        .flat_map(|controller| controller.disks.iter().filter_map(|disk| disk.os.clone()))
        .collect();
    block_rows(sources, &behind, &mut rows);
    card_rows(sources, &mut rows);
    rows.extend(microcode(sources));
    Firmware { firmware: rows }
}

impl Firmware {
    /// The JSON the command prints, on one line.
    ///
    /// # Errors
    ///
    /// The words of the writer's refusal, which a document of these types
    /// does not give.
    pub(crate) fn json(&self) -> Result<String, Fail> {
        json::line(self)
    }

    /// A line for each part: what it is, what it runs and who said so.
    pub(crate) fn text(&self) -> String {
        if self.firmware.is_empty() {
            return "The machine says nothing of its firmware.\n".to_string();
        }
        let width = self.firmware.iter().map(|row| row.part.chars().count()).max().unwrap_or(0);
        let mut out = String::new();
        for row in &self.firmware {
            let version = row.version.as_deref().unwrap_or("not told");
            let date = row.date.as_ref().map_or_else(String::new, |date| format!(", {date}"));
            let _ = writeln!(out, "{:width$}  {version}{date}  ({})", row.part, row.from);
        }
        out
    }
}

/// `hardware firmware [--json]`.
pub(crate) fn command(args: &mut Args) -> Result<i32, Fail> {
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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::server::fixture::{self, Machine};
    use super::*;

    fn rows(machine: &Machine) -> Vec<(String, Option<String>, Option<String>, &'static str)> {
        gather(&machine.sources())
            .firmware
            .into_iter()
            .map(|row| (row.part, row.version, row.date, row.from))
            .collect()
    }

    fn row_of(
        part: &str,
        version: &str,
        from: &'static str,
    ) -> (String, Option<String>, Option<String>, &'static str) {
        (part.to_string(), Some(version.to_string()), None, from)
    }

    #[test]
    fn the_firmware_of_a_rack_machine_is_told_whole() {
        let machine = fixture::r740();
        let line = gather(&machine.sources()).json().unwrap();
        json::assert_golden(&line, include_str!("../../tests/json/hardware-firmware.json"));
    }

    #[test]
    fn each_part_has_its_row_from_where_it_was_read() {
        let found = rows(&fixture::r740());
        assert_eq!(
            found[0],
            ("BIOS".into(), Some("2.19.1".into()), Some("2023-06-12".into()), "firmware-tables")
        );
        assert_eq!(found[1], row_of("BMC, Dell", "3.40", "bmc"));
        assert_eq!(
            found[2],
            row_of("RAID controller, PERC H740P Mini", "51.16.0-5150", "controller")
        );
        assert_eq!(found[3], row_of("Bays 0 and 1, INTEL SSDSC2KB48", "XCV10132", "disk"));
        assert_eq!(found[4], row_of("Bays 2 to 7, SEAGATE ST1200MM0099", "ST31", "disk"));
        assert_eq!(
            found[5],
            row_of("Network ports net6 and net7, Intel X710 SFP+", "9.53", "card")
        );
        assert_eq!(found[6], row_of("Processor microcode", "0x2007006", "kernel"));
        assert_eq!(found.len(), 7);
    }

    #[test]
    fn a_virtual_machine_has_its_bios_and_its_bmc() {
        let found = rows(&fixture::qemu());
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, "BIOS");
        assert_eq!(found[0].2.as_deref(), Some("2014-04-01"));
        assert_eq!(found[1], row_of("BMC", "0.1", "bmc"));
        assert_eq!(rows(&Machine::new()), []);
        assert_eq!(
            gather(&Machine::new().sources()).text(),
            "The machine says nothing of its firmware.\n"
        );
    }

    #[test]
    fn disks_with_one_model_and_two_firmwares_are_two_rows() {
        let machine = Machine::new();
        let disk = |id: u32, revision: &str| {
            format!(
                "id={id}\tenclosure=32\tindex=0\tslot={id}\tstate=online\tvendor=SEAGATE\t\
                 model=ST1200MM0099\trevision={revision}\n"
            )
        };
        let disks: String =
            [(0, "ST31"), (1, "ST32"), (2, "ST31"), (4, "ST31"), (5, "ST31"), (7, "ST31")]
                .iter()
                .map(|(id, revision)| disk(*id, revision))
                .collect();
        machine.put("kernel/raid/0/disks", &disks);
        machine.put("kernel/raid/0/controller", "model PERC\nfirmware 5.1\n");
        let found = rows(&machine);
        assert_eq!(found[0], row_of("RAID controller, PERC", "5.1", "controller"));
        assert_eq!(found[1], row_of("Bays 0, 2, 4, 5 and 7, SEAGATE ST1200MM0099", "ST31", "disk"));
        assert_eq!(found[2], row_of("Bay 1, SEAGATE ST1200MM0099", "ST32", "disk"));
    }

    #[test]
    fn a_second_controller_is_named_by_its_number_and_so_are_its_bays() {
        let machine = fixture::r740();
        machine.put("kernel/raid/1/controller", "model HBA330\npackage 16.17\n");
        machine.put("kernel/raid/1/disks", "id=0\tslot=3\tstate=jbod\tmodel=WD40\trevision=80.0\n");
        let found = rows(&machine);
        assert_eq!(found[2].0, "RAID controller 0, PERC H740P Mini");
        assert_eq!(found[3].0, "Bays 0 and 1 of RAID controller 0, INTEL SSDSC2KB48");
        assert!(found.contains(&row_of("RAID controller 1, HBA330", "16.17", "controller")));
        assert!(found.contains(&row_of("Bay 3 of RAID controller 1, WD40", "80.0", "disk")));
    }

    #[test]
    fn a_disk_with_no_revision_or_no_slot_or_no_name_has_no_row_and_a_controller_with_no_package_says_its_firmware()
     {
        let machine = Machine::new();
        machine.put("kernel/raid/0/controller", "model PERC\nfirmware 5.1\n");
        machine.put(
            "kernel/raid/0/disks",
            "id=0\tslot=0\tmodel=A\n\
             id=1\tmodel=A\trevision=1\n\
             id=2\tslot=2\trevision=1\n",
        );
        assert_eq!(rows(&machine), [row_of("RAID controller, PERC", "5.1", "controller")]);
        machine.put("kernel/raid/0/controller", "serial 1\n");
        assert_eq!(rows(&machine), [("RAID controller".to_string(), None, None, "controller")]);
    }

    #[test]
    fn the_disks_the_system_sees_are_grouped_by_model_and_firmware_and_a_passed_through_disk_is_not_twice()
     {
        let machine = Machine::new();
        for (name, model, revision) in [
            ("sda", "Samsung SSD 860", "RVT04B6Q"),
            ("sdb", "Samsung SSD 860", "RVT04B6Q"),
            ("sdc", "WDC WD40", "80.0"),
            ("sdd", "Passed Through", "1"),
            ("nvme0n1", "Samsung 980", "5B2QGXA7"),
        ] {
            machine.put(&format!("kernel/block/{name}/device/model"), &format!("{model}\n"));
            machine
                .put(&format!("kernel/block/{name}/device/firmware_rev"), &format!("{revision}\n"));
        }
        machine.put("kernel/block/sda1/partition", "1\n");
        machine.put("kernel/block/sda1/device/model", "Samsung SSD 860\n");
        machine.put("kernel/block/sda1/device/firmware_rev", "RVT04B6Q\n");
        machine.put("kernel/block/loop0/size", "0\n");
        machine
            .put("kernel/raid/0/disks", "id=4\tslot=4\tstate=jbod\tos=sdd\tmodel=PT\trevision=1\n");
        let found = rows(&machine);
        let parts: Vec<&str> = found.iter().map(|row| row.0.as_str()).collect();
        assert_eq!(
            parts,
            [
                "RAID controller",
                "Bay 4, PT",
                "Disk nvme0n1, Samsung 980",
                "Disks sda and sdb, Samsung SSD 860",
                "Disk sdc, WDC WD40"
            ]
        );
    }

    #[test]
    fn bays_are_told_as_runs() {
        assert_eq!(numbers_words(&[3]), "3");
        assert_eq!(numbers_words(&[0, 1]), "0 and 1");
        assert_eq!(numbers_words(&[0, 1, 2]), "0 to 2");
        assert_eq!(numbers_words(&[2, 3, 4, 5, 6, 7]), "2 to 7");
        assert_eq!(numbers_words(&[0, 2, 3]), "0, 2 and 3");
        assert_eq!(numbers_words(&[0, 1, 2, 5, 7, 8]), "0 to 2, 5, 7 and 8");
        assert_eq!(numbers_words(&[]), "");
    }

    #[test]
    fn a_date_of_the_tables_is_iso_and_any_other_is_as_it_is() {
        assert_eq!(iso_date("07/12/2023"), "2023-07-12");
        assert_eq!(iso_date("2023-07-12"), "2023-07-12");
        assert_eq!(iso_date("7/12/23"), "7/12/23");
        assert_eq!(iso_date("ab/cd/efgh"), "ab/cd/efgh");
    }

    #[test]
    fn the_microcode_is_its_revision_and_a_file_with_none_has_no_row() {
        let machine = Machine::new();
        machine.put("kernel/firmware/microcode", "size 0\nresult unmatched\n");
        assert_eq!(rows(&machine), []);
        machine.put("kernel/firmware/microcode", "result applied\nrevision 0xb4\n");
        assert_eq!(rows(&machine), [row_of("Processor microcode", "0xb4", "kernel")]);
    }

    #[test]
    fn the_text_has_a_line_for_each_part_in_columns() {
        let text = gather(&fixture::r740().sources()).text();
        assert_eq!(
            text,
            "BIOS                                          2.19.1, 2023-06-12  (firmware-tables)\n\
             BMC, Dell                                     3.40  (bmc)\n\
             RAID controller, PERC H740P Mini              51.16.0-5150  (controller)\n\
             Bays 0 and 1, INTEL SSDSC2KB48                XCV10132  (disk)\n\
             Bays 2 to 7, SEAGATE ST1200MM0099             ST31  (disk)\n\
             Network ports net6 and net7, Intel X710 SFP+  9.53  (card)\n\
             Processor microcode                           0x2007006  (kernel)\n"
        );
    }

    #[test]
    fn a_part_that_says_no_version_has_null_in_its_place() {
        let none: Value = serde_json::to_value(Row {
            part: "BMC".into(),
            version: None,
            date: None,
            from: "bmc",
        })
        .unwrap();
        assert_eq!(none, json!({"part": "BMC", "version": null, "date": null, "from": "bmc"}));
    }
}
