// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `storage blink`, `storage remove` and `storage rescan`: the light at a
//! disk's bay, letting a disk go so that it can be taken out while the
//! machine runs, and looking for disks that were put in.
//!
//! The kernel says where an NVMe or SATA disk is in `/kernel/block/DISK/bay`
//! and takes `1` in the `locate` and `remove` files beside it, and in
//! `/kernel/bus/pci/rescan` (radix-sysfs(5)). A disk behind a RAID
//! controller has its bay there, so `blink` asks the controller as
//! `storage raid blink` does, and `remove` points to `storage raid remove`.
//!
//! When a disk is not let go of, `cat /kernel/block/DISK/bay` says whether
//! it can be, and `dmesg` what the kernel made of the request.

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde_json::json;

use super::{Group, layout, show};
use crate::util::{self, Fail, fail, failed};
use crate::{blockdev, disk_errors, probe, raid};

/// The file that has the kernel look again for disks.
const RESCAN: &str = "/kernel/bus/pci/rescan";

/// What a disk's `bay` file says, in the order `storage show --json` writes
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Bay {
    /// `slot` or `port`; none for an NVMe disk in no slot whose card may
    /// come and go.
    pub(super) place: Option<&'static str>,
    /// The slot's or port's number, text as a slot may be `3-1`.
    pub(super) number: Option<String>,
    /// The PCI address of the disk's controller.
    pub(super) controller: String,
    /// Whose light the bay has, none without one.
    pub(super) light: Option<&'static str>,
    pub(super) locate: bool,
    pub(super) removable: bool,
}

impl Bay {
    /// Where the disk is, in words, as far as the kernel says.
    fn words(&self) -> String {
        match (self.place, &self.number) {
            (Some("slot"), Some(number)) => format!("slot {number}"),
            (Some("port"), Some(number)) => {
                format!("SATA port {number} of the controller at {}", self.controller)
            }
            _ => format!("the bay of the controller at {}", self.controller),
        }
    }
}

/// The bay of the disk `name` in `blocks`; none for a disk that has no
/// `bay` file, as a virtio or USB disk, or a kernel without the file.
pub(super) fn read(blocks: &Path, name: &str) -> Option<Bay> {
    let text = fs::read_to_string(blocks.join(name).join("bay")).ok()?;
    let value = |word: &str| {
        text.lines().find_map(|line| line.strip_prefix(word)?.strip_prefix(' ').map(str::trim))
    };
    let (place, number) = match (value("slot"), value("port")) {
        (Some(slot), _) => (Some("slot"), Some(slot)),
        (None, Some(port)) => (Some("port"), Some(port)),
        (None, None) => (None, None),
    };
    Some(Bay {
        place,
        number: number.map(str::to_string),
        controller: value("controller")?.to_string(),
        light: ["npem", "slot", "ahci"].into_iter().find(|kind| value("light") == Some(kind)),
        locate: value("locate") == Some("1"),
        removable: value("removable") == Some("1"),
    })
}

/// A disk that a RAID controller has, as `storage raid` names it.
#[derive(Debug, PartialEq, Eq)]
enum Raided {
    /// The disk of the system is a volume of the controller's.
    Volume { controller: u32, word: String },
    /// A disk the controller passes through, in this bay.
    Passed { controller: u32, bay: String },
}

/// What the RAID controllers in `root` have of the disk `name`.
fn raided(root: &Path, name: &str) -> Option<Raided> {
    raid::read(root).into_iter().find_map(|controller| {
        let n = controller.n;
        let mine = Some(name);
        if let Some(volume) = controller.volumes.iter().find(|v| v.os.as_deref() == mine) {
            // By number, as a volume may be called what a disk is.
            let word = format!("raid{n}:vol{}", volume.target);
            return Some(Raided::Volume { controller: n, word });
        }
        let disk = controller.disks.iter().find(|disk| disk.os.as_deref() == mine)?;
        Some(Raided::Passed { controller: n, bay: controller.member_name(disk)? })
    })
}

/// What these commands read and write, so that the tests give them a
/// machine of their own.
struct Machine<'a> {
    /// The kernel's disks and partitions.
    blocks: &'a Path,
    /// The file that has the kernel look for disks.
    rescan: &'a Path,
    /// The RAID controllers.
    raid: &'a Path,
    root: bool,
    /// Writes a number to one of the kernel's files.
    write: &'a dyn Fn(&Path, &str) -> io::Result<()>,
    /// What uses any of these disks and partitions, in words.
    users: &'a dyn Fn(&[String]) -> Vec<String>,
}

impl Machine<'_> {
    fn disks(&self) -> Vec<Group> {
        layout(self.blocks)
    }

    fn names(&self) -> Vec<String> {
        self.disks().into_iter().map(|group| group.disk.name).collect()
    }

    fn need_root(&self, does: &str, command: &str) -> Result<(), Fail> {
        if self.root {
            return Ok(());
        }
        Err(fail(format!("only root {does}; try elevate storage {command}")))
    }

    /// The disk `name`, which is not a partition and is there.
    fn disk(&self, name: &str) -> Result<Group, Fail> {
        let disks = self.disks();
        let of_partition =
            disks.iter().find(|group| group.partitions.iter().any(|part| part.name == name));
        if let Some(group) = of_partition {
            let disk = &group.disk.name;
            return Err(fail(format!("{name} is a partition: name the disk, {disk}")));
        }
        disks
            .into_iter()
            .find(|group| group.disk.name == name && super::is_disk_name(name))
            .ok_or_else(|| disk_errors::no_such_disk(name))
    }

    fn set_light(&self, disk: &str, on: bool) -> io::Result<()> {
        (self.write)(&self.blocks.join(disk).join("locate"), if on { "1" } else { "0" })
    }
}

/// `storage blink`, for a disk in no RAID controller's care: the words of
/// what was done.
fn blink(machine: &Machine, disk: &str, on: bool) -> Result<String, Fail> {
    let Some(bay) = read(machine.blocks, disk) else {
        return Err(fail(format!("{disk} has no light that shows where it is")));
    };
    if bay.light.is_none() {
        return Err(fail(format!(
            "{disk} has no light that shows where it is; it is in {}",
            bay.words()
        )));
    }
    machine
        .set_light(disk, on)
        .map_err(|error| failed(&format_args!("the light of {disk} did not change"), error))?;
    Ok(if on {
        format!("Blinking: {disk}, {}. `storage blink --off {disk}` stops it.", bay.words())
    } else {
        format!("Stopped blinking: {disk}, {}.", bay.words())
    })
}

/// The disks that leave with `disk`: those of its NVMe card, which its
/// slot tells, else it alone.
fn card_of(machine: &Machine, disk: &str, bay: &Bay) -> Vec<Group> {
    machine
        .disks()
        .into_iter()
        .filter(|group| {
            let name = group.disk.name.as_str();
            name == disk
                || (bay.place == Some("slot")
                    && read(machine.blocks, name).is_some_and(|other| {
                        (other.place, &other.number) == (bay.place, &bay.number)
                    }))
        })
        .collect()
}

/// The write of `remove` failed, in words.
fn not_let_go(disk: &str, error: io::Error) -> Fail {
    let why = match error.raw_os_error() {
        Some(libc::EBUSY) => "something uses it, or another disk on its card",
        Some(libc::ENOTSUP) => "it cannot be taken out while the machine runs",
        _ => return failed(&format_args!("{disk} was not let go of (see `dmesg`)"), error),
    };
    fail(format!("{disk} was not let go of: {why}"))
}

/// What `storage remove` did: the disks that left, `disk` first, and what
/// is said of it.
struct Removed {
    disks: Vec<String>,
    said: String,
}

/// `storage remove` of a disk that no RAID controller has.
fn remove(machine: &Machine, disk: &str) -> Result<Removed, Fail> {
    let cannot = || {
        fail(format!(
            "{disk} cannot be taken out while the machine runs: shut the machine down first"
        ))
    };
    let bay = read(machine.blocks, disk).filter(|bay| bay.removable).ok_or_else(cannot)?;
    let devices: Vec<String> = card_of(machine, disk, &bay)
        .iter()
        .flat_map(|group| std::iter::once(&group.disk).chain(&group.partitions))
        .map(|block| block.name.clone())
        .collect();
    let users = (machine.users)(&devices);
    if !users.is_empty() {
        return Err(fail(format!(
            "{disk} cannot be taken out: {}. Stop using it first",
            users.join("; ")
        )));
    }
    let before = machine.names();
    // A light that does not come on is no reason to keep the disk.
    let lit_here = bay.light.is_some() && !bay.locate && machine.set_light(disk, true).is_ok();
    if let Err(error) = (machine.write)(&machine.blocks.join(disk).join("remove"), "1") {
        if lit_here {
            // The disk stays, so its light goes back; the failure to say
            // is the removal's.
            let _ = machine.set_light(disk, false);
        }
        return Err(not_let_go(disk, error));
    }
    let after = machine.names();
    let others: Vec<String> =
        before.into_iter().filter(|name| name != disk && !after.contains(name)).collect();
    let mut said = format!("{disk} can be taken out now.");
    if bay.locate || lit_here {
        said.push_str(&format!(" The light at its bay blinks: {}.", bay.words()));
    } else {
        said.push_str(&format!(" It is in {}.", bay.words()));
    }
    if !others.is_empty() {
        said.push_str(&format!(" {} went with it, on the same card.", others.join(" and ")));
    }
    let mut disks = vec![disk.to_string()];
    disks.extend(others);
    Ok(Removed { disks, said })
}

/// `storage rescan`: the disks that are there now and were not.
fn rescan(machine: &Machine) -> Result<Vec<String>, Fail> {
    machine.need_root("looks for disks", "rescan")?;
    let before = machine.names();
    (machine.write)(machine.rescan, "1")
        .map_err(|error| failed(&"no disk was looked for", error))?;
    Ok(machine.names().into_iter().filter(|name| !before.contains(name)).collect())
}

/// What uses `devices` on this machine: the volumes mounted that hold one,
/// and else what GET_IN_USE says of it.
fn users(devices: &[String]) -> Vec<String> {
    let members = show::members();
    devices
        .iter()
        .filter_map(|name| {
            let is_it = |member: &&show::Member| {
                member.device == *name || probe::under(&member.device) == Some(name.as_str())
            };
            if let Some(member) = members.iter().find(is_it) {
                return Some(member.words());
            }
            // A device that does not open is the kernel's to refuse.
            let path = format!("/devices/{name}");
            let uses = blockdev::open(path.as_ref(), false, None).map_or(0, |opened| opened.uses());
            (uses != 0).then(|| blockdev::in_use(name, uses))
        })
        .collect()
}

/// Runs `with` on the machine this runs on.
fn on_this_machine<T>(with: impl FnOnce(&Machine) -> T) -> T {
    with(&Machine {
        blocks: Path::new(probe::BLOCKS),
        rescan: Path::new(RESCAN),
        raid: Path::new(raid::ROOT),
        root: util::own_user() == 0,
        write: &|path, number| fs::write(path, number),
        users: &users,
    })
}

/// `storage blink [--off] DISK [--json]`.
pub(super) fn run_blink(disk: &str, on: bool, json: bool) -> Result<i32, Fail> {
    on_this_machine(|machine| {
        machine.need_root("turns a disk's light on and off", &format!("blink {disk}"))?;
        machine.disk(disk)?;
        if let Some(raided) = raided(machine.raid, disk) {
            let (controller, word) = match raided {
                Raided::Volume { controller, word } => (controller, word),
                Raided::Passed { controller, bay } => (controller, bay),
            };
            let mut options = vec![("c", controller.to_string())];
            if !on {
                options.push(("off", String::new()));
            }
            return super::raid::main(&["blink", &word], json, options);
        }
        let said = blink(machine, disk, on)?;
        if json {
            println!("{}", json!({ "disk": disk, "locate": on }));
        } else {
            println!("{said}");
        }
        Ok(0)
    })
}

/// `storage remove DISK [--json]`.
pub(super) fn run_remove(disk: &str, json: bool) -> Result<i32, Fail> {
    on_this_machine(|machine| {
        machine.need_root("takes a disk out", &format!("remove {disk}"))?;
        machine.disk(disk)?;
        match raided(machine.raid, disk) {
            Some(Raided::Volume { .. }) => Err(fail(format!(
                "{disk} is a RAID volume: take one of its disks out with `storage raid remove \
                 BAY` (`storage raid` shows the bays)"
            ))),
            Some(Raided::Passed { bay, .. }) => Err(fail(format!(
                "{disk} is behind a RAID controller: take it out with `storage raid remove {bay}`"
            ))),
            None => {
                let removed = remove(machine, disk)?;
                if json {
                    println!("{}", json!({ "removed": removed.disks }));
                } else {
                    println!("{}", removed.said);
                }
                Ok(0)
            }
        }
    })
}

/// `storage rescan [--json]`.
pub(super) fn run_rescan(json: bool) -> Result<i32, Fail> {
    let new = on_this_machine(rescan)?;
    if json {
        println!("{}", json!({ "new": new }));
    } else if new.is_empty() {
        println!("No new disk was found.");
    } else {
        println!("New: {}.", new.join(", "));
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
