// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text of the driver's files: the lines of a key file and of a
//! record file, and each file's parser.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::str::FromStr;

use super::{
    Battery, CONTROLLER_EPOCH, Controller, Disk, EVENTS_KEPT, Event, ForeignVolume, Info, Patrol,
    Volume,
};
use crate::json;

/// The fields of one line, by key.
struct Fields<'a>(HashMap<&'a str, &'a str>);

impl<'a> Fields<'a> {
    /// The fields of a record line: `key=value` apart by tabs. A piece
    /// with no `=` is left out; the value is what follows the first one.
    fn of_record(line: &'a str) -> Fields<'a> {
        Fields(line.split('\t').filter_map(|piece| piece.split_once('=')).collect())
    }

    /// The lines of a key file: a key, a space, and the value to the end
    /// of the line, which may be empty.
    fn of_keys(text: &'a str) -> Fields<'a> {
        let lines = text.lines().map(|line| line.split_once(' ').unwrap_or((line, "")));
        Fields(lines.collect())
    }

    /// The value of `key`, none when the kernel does not know it (`-`)
    /// or does not give it.
    fn text(&self, key: &str) -> Option<String> {
        self.0.get(key).filter(|value| **value != "-").map(|value| (*value).to_string())
    }

    fn number<T: FromStr>(&self, key: &str) -> Option<T> {
        self.0.get(key)?.parse().ok()
    }

    /// A code in hex, `0x0051`.
    fn hex(&self, key: &str) -> Option<u32> {
        u32::from_str_radix(self.0.get(key)?.strip_prefix("0x")?, 16).ok()
    }

    fn yes(&self, key: &str) -> bool {
        self.0.get(key) == Some(&"yes")
    }

    /// `yes`, `no`, or not known.
    fn known(&self, key: &str) -> Option<bool> {
        match *self.0.get(key)? {
            "yes" | "on" => Some(true),
            "no" | "off" => Some(false),
            _ => None,
        }
    }

    /// The comma-separated values of `key`, none for `-`.
    fn list(&self, key: &str) -> Vec<String> {
        let Some(value) = self.text(key) else { return Vec::new() };
        value.split(',').filter(|word| !word.is_empty()).map(str::to_string).collect()
    }
}

fn parse_info(text: &str) -> Info {
    let fields = Fields::of_keys(text);
    Info {
        model: fields.text("model"),
        serial: fields.text("serial"),
        package: fields.text("package"),
        firmware: fields.text("firmware"),
        interface: fields.text("interface"),
        chip: fields.text("chip"),
        pci: fields.text("pci"),
        numa: fields.number("numa"),
        cache: fields.number("cache"),
        mode: fields.text("mode"),
        battery: fields.text("battery"),
        temperature: fields.number("temperature"),
        state: fields.text("state"),
        fault: fields.text("fault"),
        volumes: fields.number("volumes"),
        degraded: fields.number("degraded"),
        offline: fields.number("offline"),
        disks: fields.number("disks"),
        critical: fields.number("critical"),
        failed: fields.number("failed"),
        commands: fields.number("commands"),
        foreign: fields.number("foreign"),
        jbod: fields.known("jbod"),
        levels: fields.text("levels").map(|_| fields.list("levels")),
        max_disks: fields.number("max-disks"),
        max_spans: fields.number("max-spans"),
        stripe_min: fields.number("stripe-min"),
        stripe_max: fields.number("stripe-max"),
        max_volumes: fields.number("max-volumes"),
    }
}

fn parse_volumes(text: &str) -> Vec<Volume> {
    text.lines()
        .filter_map(|line| {
            let fields = Fields::of_record(line);
            Some(Volume {
                target: fields.number("target")?,
                name: fields.text("name"),
                level: fields.text("level"),
                size: fields.number("size"),
                stripe: fields.number("stripe"),
                state: fields.text("state"),
                write: fields.text("write"),
                default_write: fields.text("default-write"),
                read: fields.text("read"),
                disk_cache: fields.text("disk-cache"),
                disks: fields.list("disks").iter().filter_map(|id| id.parse().ok()).collect(),
                os: fields.text("os"),
                task: fields.text("task"),
                percent: fields.number("percent"),
                elapsed: fields.number("elapsed"),
                consistent: fields.known("consistent"),
            })
        })
        .collect()
}

/// How a place in an enclosure is said: by its slot when the controller's
/// disks are in one enclosure, which is the machine's backplane, with the
/// backplane's number when they are in more, and as a slot when the disk
/// is attached directly.
fn place(enclosures: usize, index: Option<u32>, slot: Option<u32>, direct: bool) -> Option<String> {
    let slot = slot?;
    if direct {
        return Some(format!("Slot {slot}"));
    }
    match index {
        Some(index) if enclosures > 1 => Some(format!("Bay {slot}, backplane {}", index + 1)),
        _ => Some(format!("Bay {slot}")),
    }
}

pub(super) fn parse_disks(text: &str) -> Vec<Disk> {
    let mut disks: Vec<Disk> = text
        .lines()
        .filter_map(|line| {
            let fields = Fields::of_record(line);
            Some(Disk {
                id: fields.number("id")?,
                enclosure: fields.number("enclosure"),
                index: fields.number("index"),
                slot: fields.number("slot"),
                bay: None,
                state: fields.text("state"),
                interface: fields.text("interface"),
                media: fields.text("media"),
                vendor: fields.text("vendor"),
                model: fields.text("model"),
                serial: fields.text("serial"),
                revision: fields.text("revision"),
                size: fields.number("size"),
                raw_size: fields.number("raw-size"),
                media_errors: fields.number("media-errors"),
                other_errors: fields.number("other-errors"),
                predictive: fields.number("predictive"),
                smart_alert: fields.yes("smart-alert"),
                temperature: fields.number("temperature"),
                volume: fields.number("volume"),
                spare: fields.text("spare"),
                os: fields.text("os"),
                task: fields.text("task"),
                percent: fields.number("percent"),
                elapsed: fields.number("elapsed"),
                foreign: fields.known("foreign"),
                spun_down: fields.known("spun-down"),
                blink: fields.known("blink"),
            })
        })
        .collect();
    disks.sort_by_key(|disk| disk.id);
    let enclosures = enclosures_of(&disks);
    for disk in &mut disks {
        disk.bay = place(enclosures, disk.index, disk.slot, disk.enclosure.is_none());
    }
    disks
}

/// How many enclosures the disks are in.
fn enclosures_of(disks: &[Disk]) -> usize {
    disks.iter().filter_map(|disk| disk.enclosure).collect::<HashSet<_>>().len()
}

fn parse_battery(text: &str) -> Battery {
    let fields = Fields::of_keys(text);
    Battery {
        kind: fields.text("type"),
        state: fields.text("state"),
        charge: fields.number("charge"),
        temperature: fields.number("temperature"),
        voltage: fields.number("voltage"),
        current: fields.number("current"),
        learn: fields.text("learn"),
        write_through: fields.yes("write-through"),
        flags: fields.list("flags"),
    }
}

/// The events of `text`, the newest [`EVENTS_KEPT`], oldest first. `disks`
/// name the bays of the events that name a disk.
fn parse_events(text: &str, disks: &[Disk]) -> Vec<Event> {
    let enclosures = enclosures_of(disks);
    let mut events: Vec<Event> = text
        .lines()
        .filter_map(|line| {
            let fields = Fields::of_record(line);
            let stamp = fields.text("time");
            let boot_relative =
                stamp.as_deref().and_then(|stamp| stamp.strip_prefix("boot+")?.parse().ok());
            let at = match (&stamp, boot_relative) {
                (Some(stamp), None) => {
                    stamp.parse::<i64>().ok().map(|seconds| seconds + CONTROLLER_EPOCH)
                }
                _ => None,
            };
            let (disk, enclosure, slot) =
                (fields.number("disk"), fields.number("enclosure"), fields.number("slot"));
            // A disk the controller still lists says where it is itself.
            let known = disks.iter().find(|known| Some(known.id) == disk);
            let bay = match known {
                Some(known) => known.bay.clone(),
                None => place(enclosures, enclosure, slot, enclosure.is_none()),
            };
            Some(Event {
                seq: fields.number("seq")?,
                time: at.map(json::time),
                boot_relative,
                class: fields.text("class"),
                locale: fields.list("locale"),
                code: fields.hex("code"),
                volume: fields.number("volume"),
                disk,
                enclosure,
                slot,
                bay,
                percent: fields.number("percent"),
                text: fields.text("text"),
                at,
            })
        })
        .collect();
    let extra = events.len().saturating_sub(EVENTS_KEPT);
    events.drain(..extra);
    events
}

fn parse_foreign(text: &str) -> Vec<ForeignVolume> {
    text.lines()
        .filter_map(|line| {
            let fields = Fields::of_record(line);
            Some(ForeignVolume {
                config: fields.number("config")?,
                name: fields.text("name"),
                level: fields.text("level"),
                size: fields.number("size"),
                disks: fields.list("disks").iter().filter_map(|id| id.parse().ok()).collect(),
                members: fields.number("members"),
                missing: fields.number("missing"),
                after: fields.text("after"),
            })
        })
        .collect()
}

fn parse_patrol(text: &str) -> Patrol {
    let fields = Fields::of_keys(text);
    Patrol {
        mode: fields.text("mode"),
        every: fields.number("every"),
        continuous: fields.text("every").as_deref() == Some("continuous"),
        next_in: fields.number("next-in"),
        state: fields.text("state"),
        runs: fields.number("runs"),
    }
}

/// A file of controller `dir`, empty when it is not there: a file the
/// driver does not write is as good as one with nothing in it.
fn file_of(dir: &Path, name: &str) -> Option<String> {
    let bytes = fs::read(dir.join(name)).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn read_controller(root: &Path, n: u32) -> Controller {
    let dir = root.join(n.to_string());
    let text = |name: &str| file_of(&dir, name).unwrap_or_default();
    let disks = parse_disks(&text("disks"));
    let events = parse_events(&text("events"), &disks);
    Controller {
        n,
        controller: parse_info(&text("controller")),
        volumes: parse_volumes(&text("volumes")),
        battery: file_of(&dir, "battery").map(|text| parse_battery(&text)),
        disks,
        events,
        foreign: parse_foreign(&text("foreign")),
        patrol: file_of(&dir, "patrol").map(|text| parse_patrol(&text)),
    }
}
