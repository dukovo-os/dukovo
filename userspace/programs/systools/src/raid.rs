// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The RAID controllers the kernel shows in `/kernel/raid` (ADR 0664):
//! what `storage raid` says of them, what `diskhealth` reads of the disks
//! behind them, what `hardware check` judges and what metricsd watches.
//!
//! The driver writes a folder for each controller, `/kernel/raid/<n>/`,
//! with the files `controller` and `battery`, whose lines are `key value`,
//! and `volumes`, `disks`, `events` and `foreign`, whose lines are records
//! of `key=value` fields apart by tabs, and `patrol`, a file of `key value`
//! lines (radix-sysfs(5)). [`read`] parses them into [`Controller`]s, which
//! serialize as the JSON of `storage raid --json` and of admind's
//! `storage.raid` route. What a controller is asked to change goes through
//! [`control`] as the lines [`change`] writes; [`levels`] says what volumes
//! its disks can make, and [`find`] which disk or volume a person means.
//!
//! A key this code does not know is ignored, as are the fields in any
//! order, and a line that does not make a record (no target, no ID, no
//! sequence number) is left out: a file the driver writes anew on each
//! read is never refused whole for one bad line. A value that is `-`, or
//! missing, or does not read as the number it should be, is `None`.
//!
//! The binary `health/<device id>` files are read by diskhealth and the
//! `test/<device id>` files by [`crate::selftest`]; [`member`] finds the disk
//! a name such as `raid0:bay4` stands for.
//!
//! When something here looks wrong, read the file itself: `cat
//! /kernel/raid/0/disks`.

pub(crate) mod change;
pub(crate) mod control;
pub(crate) mod find;
pub(crate) mod levels;
mod parse;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use parse::{parse_disks, read_controller};

/// Where the driver shows its controllers.
pub(crate) const ROOT: &str = "/kernel/raid";

/// The most events a controller's answer holds, the newest.
pub(crate) const EVENTS_KEPT: usize = 50;

/// Seconds from 1970 to 2000, which the controller's clock counts from.
const CONTROLLER_EPOCH: i64 = 946_684_800;

/// What a controller says of itself, from its `controller` file. A field
/// the controller does not give is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Info {
    pub(crate) model: Option<String>,
    pub(crate) serial: Option<String>,
    pub(crate) package: Option<String>,
    pub(crate) firmware: Option<String>,
    pub(crate) interface: Option<String>,
    pub(crate) chip: Option<String>,
    pub(crate) pci: Option<String>,
    pub(crate) numa: Option<u32>,
    pub(crate) cache: Option<u64>,
    pub(crate) mode: Option<String>,
    pub(crate) battery: Option<String>,
    pub(crate) temperature: Option<i64>,
    pub(crate) state: Option<String>,
    pub(crate) fault: Option<String>,
    pub(crate) volumes: Option<u64>,
    pub(crate) degraded: Option<u64>,
    pub(crate) offline: Option<u64>,
    pub(crate) disks: Option<u64>,
    pub(crate) critical: Option<u64>,
    pub(crate) failed: Option<u64>,
    pub(crate) commands: Option<u64>,
    /// How many setups of other controllers its disks hold.
    pub(crate) foreign: Option<u64>,
    /// Whether a disk can be used without RAID.
    pub(crate) jbod: Option<bool>,
    /// The levels it makes volumes of: `raid0`, `raid10` and so on.
    pub(crate) levels: Option<Vec<String>>,
    /// The most disks in one array, and the most arrays a volume spans.
    pub(crate) max_disks: Option<u64>,
    pub(crate) max_spans: Option<u64>,
    /// The smallest and the largest stripe, in bytes.
    pub(crate) stripe_min: Option<u64>,
    pub(crate) stripe_max: Option<u64>,
    pub(crate) max_volumes: Option<u64>,
}

/// One volume, a line of `volumes`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Volume {
    pub(crate) target: u32,
    pub(crate) name: Option<String>,
    pub(crate) level: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) stripe: Option<u64>,
    pub(crate) state: Option<String>,
    pub(crate) write: Option<String>,
    pub(crate) default_write: Option<String>,
    pub(crate) read: Option<String>,
    pub(crate) disk_cache: Option<String>,
    /// The device IDs of its disks, in the order of its spans.
    pub(crate) disks: Vec<u32>,
    /// The `sd` name it has as a disk of the system.
    pub(crate) os: Option<String>,
    pub(crate) task: Option<String>,
    pub(crate) percent: Option<u8>,
    pub(crate) elapsed: Option<u64>,
    /// Whether its copies or parity agree with its data.
    pub(crate) consistent: Option<bool>,
}

/// One physical disk, a line of `disks`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Disk {
    pub(crate) id: u32,
    pub(crate) enclosure: Option<u32>,
    pub(crate) index: Option<u32>,
    pub(crate) slot: Option<u32>,
    /// Where it sits, in words: "Bay 3", "Bay 3, backplane 2" or "Slot 3".
    pub(crate) bay: Option<String>,
    pub(crate) state: Option<String>,
    pub(crate) interface: Option<String>,
    pub(crate) media: Option<String>,
    pub(crate) vendor: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) serial: Option<String>,
    pub(crate) revision: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) raw_size: Option<u64>,
    pub(crate) media_errors: Option<u64>,
    pub(crate) other_errors: Option<u64>,
    pub(crate) predictive: Option<u64>,
    pub(crate) smart_alert: bool,
    pub(crate) temperature: Option<i64>,
    /// The target of the volume it is in.
    pub(crate) volume: Option<u32>,
    pub(crate) spare: Option<String>,
    /// The `sd` name it has when it is passed through to the system.
    pub(crate) os: Option<String>,
    pub(crate) task: Option<String>,
    pub(crate) percent: Option<u8>,
    pub(crate) elapsed: Option<u64>,
    /// Whether it holds another controller's setup.
    pub(crate) foreign: Option<bool>,
    /// Whether it is spun down to be taken out.
    pub(crate) spun_down: Option<bool>,
    /// Whether the light of its bay was last asked to blink.
    pub(crate) blink: Option<bool>,
}

/// The cache battery or capacitor module, from `battery`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Battery {
    #[serde(rename = "type")]
    pub(crate) kind: Option<String>,
    pub(crate) state: Option<String>,
    pub(crate) charge: Option<u64>,
    pub(crate) temperature: Option<i64>,
    pub(crate) voltage: Option<i64>,
    pub(crate) current: Option<i64>,
    pub(crate) learn: Option<String>,
    /// Whether a volume set to write back writes through now, for the
    /// battery's sake.
    pub(crate) write_through: bool,
    pub(crate) flags: Vec<String>,
}

/// One event of the controller's log, a line of `events`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Event {
    pub(crate) seq: u64,
    /// When it happened, RFC 3339 in UTC; none for an event the controller
    /// stamped with the seconds since its own start.
    pub(crate) time: Option<String>,
    pub(crate) boot_relative: Option<u64>,
    pub(crate) class: Option<String>,
    pub(crate) locale: Vec<String>,
    pub(crate) code: Option<u32>,
    pub(crate) volume: Option<u32>,
    pub(crate) disk: Option<u32>,
    pub(crate) enclosure: Option<u32>,
    pub(crate) slot: Option<u32>,
    pub(crate) bay: Option<String>,
    pub(crate) percent: Option<u8>,
    pub(crate) text: Option<String>,
    /// The same moment in seconds since 1970, for the text of `storage
    /// raid events`.
    #[serde(skip)]
    pub(crate) at: Option<i64>,
}

/// A volume of a setup that moved in from another controller, a line of
/// `foreign`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct ForeignVolume {
    pub(crate) config: u32,
    pub(crate) name: Option<String>,
    pub(crate) level: Option<String>,
    pub(crate) size: Option<u64>,
    /// The device IDs of those of its disks that are here.
    pub(crate) disks: Vec<u32>,
    /// How many disks it was made of, and how many are not here.
    pub(crate) members: Option<u64>,
    pub(crate) missing: Option<u64>,
    /// The state it would be in once imported: `optimal`, `degraded` or
    /// `offline`.
    pub(crate) after: Option<String>,
}

/// When the controller reads its disks for errors by itself, from `patrol`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Patrol {
    /// `auto`, `manual` or `off`.
    pub(crate) mode: Option<String>,
    /// How many seconds apart, unless one follows another.
    pub(crate) every: Option<u64>,
    pub(crate) continuous: bool,
    pub(crate) next_in: Option<u64>,
    /// `stopped`, `ready`, `active` or `aborted`.
    pub(crate) state: Option<String>,
    pub(crate) runs: Option<u64>,
}

/// A controller with all the kernel says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Controller {
    pub(crate) n: u32,
    pub(crate) controller: Info,
    pub(crate) volumes: Vec<Volume>,
    pub(crate) disks: Vec<Disk>,
    /// None for a controller without a battery.
    pub(crate) battery: Option<Battery>,
    /// The newest [`EVENTS_KEPT`], the oldest first.
    pub(crate) events: Vec<Event>,
    pub(crate) foreign: Vec<ForeignVolume>,
    /// None where the kernel does not say.
    pub(crate) patrol: Option<Patrol>,
}

/// What `storage raid --json` and `storage.raid` give.
#[derive(Debug, Serialize)]
pub(crate) struct Report {
    pub(crate) controllers: Vec<Controller>,
}

/// The controllers in `root`, by number; none when the folder is not
/// there, as on a machine without one.
pub(crate) fn read(root: &Path) -> Vec<Controller> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let mut numbers: Vec<u32> =
        entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect();
    numbers.sort_unstable();
    numbers.into_iter().map(|n| read_controller(root, n)).collect()
}

/// The serial numbers of the disks behind the controllers in `root`, for a
/// check that lets nothing through that it did not look for: none where
/// there is no controller.
///
/// # Errors
///
/// A folder or a list of disks that is there and cannot be read.
pub(crate) fn serials(root: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut serials = Vec::new();
    for entry in entries {
        match fs::read_to_string(entry?.path().join("disks")) {
            Ok(text) => {
                serials.extend(parse_disks(&text).into_iter().filter_map(|disk| disk.serial));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(serials)
}

impl Volume {
    /// Its level in words: `raid1` is "RAID 1", `raid1e` "RAID 1E".
    pub(crate) fn level_words(&self) -> String {
        match self.level.as_deref().and_then(|level| level.strip_prefix("raid")) {
            Some(number) if !number.is_empty() => format!("RAID {}", number.to_uppercase()),
            _ => "RAID".to_string(),
        }
    }

    /// Whether the volume works with all its disks.
    pub(crate) fn is_optimal(&self) -> bool {
        self.state.as_deref() == Some("optimal")
    }
}

impl Disk {
    /// Whether the controller has given the disk up.
    pub(crate) fn has_failed(&self) -> bool {
        matches!(self.state.as_deref(), Some("failed" | "unconfigured-bad"))
    }

    /// Whether the disk or the controller expects the disk to fail.
    pub(crate) fn is_predicted_to_fail(&self) -> bool {
        self.smart_alert || self.predictive.is_some_and(|count| count > 0)
    }

    /// What the disk is called in `diskhealth`'s list: `bay4`, `bay4-2`
    /// for the fourth bay of the second backplane, or `slot4`.
    pub(crate) fn member_word(&self) -> Option<String> {
        let bay = self.bay.as_deref()?.to_lowercase().replace(", backplane ", "-");
        Some(bay.replace(' ', ""))
    }
}

impl Battery {
    /// Whether the battery cannot hold the cache: it failed or is gone.
    pub(crate) fn has_failed(&self) -> bool {
        matches!(self.state.as_deref(), Some("failed" | "missing"))
    }

    /// Whether it is worn out, or its test of its own capacity failed.
    pub(crate) fn is_worn(&self) -> bool {
        self.state.as_deref() == Some("degraded")
            || matches!(self.learn.as_deref(), Some("failed" | "timed-out"))
    }
}

impl Controller {
    /// Whether the controller reports a fault of its own.
    pub(crate) fn is_in_fault(&self) -> bool {
        self.controller.state.as_deref() == Some("fault")
    }

    /// The name by which `diskhealth` lists a disk of this controller that
    /// the system does not see as a disk of its own: `raid0:bay4`.
    pub(crate) fn member_name(&self, disk: &Disk) -> Option<String> {
        Some(format!("raid{}:{}", self.n, disk.member_word()?))
    }

    /// The disks `diskhealth` lists: those behind the controller. A disk
    /// passed through is a disk of the system, listed by its own name.
    pub(crate) fn members(&self) -> impl Iterator<Item = &Disk> {
        self.disks.iter().filter(|disk| disk.os.is_none())
    }
}

/// The controller and the disk that `name`, such as `raid0:bay4`, stands
/// for in `root`.
pub(crate) fn member(root: &Path, name: &str) -> Option<(Controller, Disk)> {
    let (controller, _) = name.strip_prefix("raid")?.split_once(':')?;
    let controller = read_controller(root, controller.parse().ok()?);
    let disk = controller
        .members()
        .find(|disk| controller.member_name(disk).as_deref() == Some(name))?
        .clone();
    Some((controller, disk))
}

/// Whether `name` is of the form a member disk's is: no disk of the
/// kernel's has a colon in its name.
pub(crate) fn is_member_name(name: &str) -> bool {
    name.starts_with("raid") && name.contains(':')
}

/// The file the driver answers a disk's health from: 1032 bytes, as
/// radix-block(2)'s GET_HEALTH writes them.
pub(crate) fn health_path(root: &Path, controller: u32, disk: u32) -> PathBuf {
    root.join(controller.to_string()).join("health").join(disk.to_string())
}

/// The file the driver answers a disk's self-tests from: 528 bytes, as
/// radix-block(2)'s SELF_TEST writes them.
pub(crate) fn test_path(root: &Path, controller: u32, disk: u32) -> PathBuf {
    root.join(controller.to_string()).join("test").join(disk.to_string())
}

#[cfg(test)]
pub(crate) mod fixture;
#[cfg(test)]
mod tests;
