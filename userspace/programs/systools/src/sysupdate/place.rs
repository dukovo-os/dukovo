// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the slots and the slot state are: the Dukovo root this system
//! started from, mounted at `/volumes/<disk>` (spark(8)), which Spark
//! records at `/system/live/spark/root` so that nothing here reads a disk
//! to find it (ADR 0473), and the EFI system partitions of the disks it
//! is on, each with its own two copies of the slot state beside GRUB's
//! menu (ADR 0452).
//!
//! GRUB writes the copies of the partition it started from; the system
//! writes every partition's. So the state the system goes by is that of
//! the partition whose newest copy says it started the running slot, or
//! failing that the first partition's, and every write goes to all of
//! them, each over its own older copy, so that a mirror's second disk
//! starts the same slot when the first is gone.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use slots::about::About;
use slots::state::{self, COPIES, Copy};
use slots::{Slot, State};
use spark_api::root::{self, Root as Record};

use crate::util::{self, Fail, fail};
use crate::{blockdev, probe};

/// The kernel's command line, which names the slot that runs.
const CMDLINE: &str = "/kernel/cmdline";

/// Where the root's top level is mounted: `/volumes/<disk>`.
const VOLUMES: &str = "/volumes";

/// The type of an EFI system partition, as `/kernel/block/<name>/parttype`
/// gives it: in a GPT, and in an MBR.
pub(crate) const EFI_SYSTEM: [&str; 2] = ["c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "0xef"];

/// The subvolume a stage builds the spare slot in, until it is sealed.
pub const BUILDING: &str = "@system.new";

/// The lock that keeps two writers of the slot state apart: the stage and
/// the health check. It is in memory, so that a restart frees it, and in
/// the folder the two services hold in common (ADR 0473).
const LOCK: &str = "/system/live/sysupdate/lock";

/// The Dukovo root this system started from.
pub struct Root {
    /// Its name in `/volumes` and `/devices`: `vda3`.
    pub disk: String,
    /// Its Btrfs's UUID.
    pub uuid: String,
    /// The partitions its Btrfs is on, by their names in `/kernel/block`:
    /// one, or one a disk on a mirror.
    pub partitions: Vec<String>,
    /// The slot that runs, which GRUB named on the kernel's command line.
    pub running: Slot,
}

impl Root {
    /// The path of `name` in the root's top level.
    pub fn path(&self, name: &str) -> PathBuf {
        Path::new(VOLUMES).join(&self.disk).join(name)
    }

    /// The path of `slot`'s subvolume.
    pub fn slot(&self, slot: Slot) -> PathBuf {
        self.path(slot.subvolume())
    }

    /// What `slot` says of itself, if it is there and says.
    pub fn about(&self, slot: Slot) -> Option<About> {
        let bytes = std::fs::read(self.slot(slot).join(slots::about::PATH)).ok()?;
        About::decode(&bytes)
    }
}

/// The root this system started from, as Spark recorded it when it
/// mounted the root's Btrfs at `/volumes/<disk>`, which holds the slot GRUB
/// started.
///
/// # Errors
///
/// If there is none, as on the live system.
pub fn root() -> Result<Root, Fail> {
    let line = std::fs::read_to_string(CMDLINE).unwrap_or_default();
    let text = std::fs::read_to_string(root::PATH).unwrap_or_default();
    from_record(Record::parse(&text), slots::cmdline::parse(&line).system())
}

/// Spark's record of the root, if this system has one.
fn record() -> Option<Record> {
    Record::parse(&std::fs::read_to_string(root::PATH).ok()?)
}

/// Whether the running system's root is on an encrypted disk.
pub fn runs_encrypted() -> bool {
    record().is_some_and(|record| record.partitions.iter().any(|on| probe::under(on).is_some()))
}

/// Whether the disk, partition or unlocked device `name` is, or holds, one
/// that the running system's root is on.
pub fn holds_the_root(name: &str) -> bool {
    record().is_some_and(|record| is_of(&record, name))
}

fn is_of(record: &Record, name: &str) -> bool {
    let name = probe::under(name).unwrap_or(name);
    record.partitions.iter().any(|on| {
        let on = probe::under(on).unwrap_or(on);
        name == on || name == probe::disk_of(on)
    })
}

/// The root `record` names, when `running` is the slot that runs.
fn from_record(record: Option<Record>, running: Slot) -> Result<Root, Fail> {
    let Some(Record { disk, uuid, partitions }) = record else {
        return Err(fail(
            "this system did not start from a Dukovo root on a disk, so it has no slots to update"
                .into(),
        ));
    };
    Ok(Root { disk, uuid, partitions, running })
}

/// The EFI system partitions of the disks the root is on, by their names
/// in `/devices`, in order: one, or one a disk on a mirror.
///
/// # Errors
///
/// If the disks cannot be listed.
pub fn partitions(root: &Root) -> Result<Vec<String>, Fail> {
    let devices = probe::devices().map_err(|err| util::failed(&probe::BLOCKS, err))?;
    Ok(efi_partitions(root, &devices, |name| probe::block_text(name, "parttype")))
}

/// The partitions among `devices` (each a name and whether it is a
/// partition) that are on a disk the root is on and whose type, which
/// `parttype` gives by name, is the EFI system partition's.
fn efi_partitions(
    root: &Root,
    devices: &[(String, bool)],
    parttype: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let disks: Vec<&str> = root.partitions.iter().map(|name| probe::disk_of(name)).collect();
    let efi = |name: &str| {
        parttype(name).is_some_and(|kind| EFI_SYSTEM.contains(&kind.to_ascii_lowercase().as_str()))
    };
    devices
        .iter()
        .filter(|(name, partition)| *partition && disks.contains(&probe::disk_of(name)))
        .filter(|(name, _)| efi(name))
        .map(|(name, _)| name.clone())
        .collect()
}

/// An EFI system partition's two copies of the slot state, as read.
#[derive(Clone, Debug)]
pub struct Copies {
    /// The partition's name in `/devices`.
    pub partition: String,
    /// Each copy, if it is whole.
    pub first: Option<State>,
    pub second: Option<State>,
}

impl Copies {
    /// The newer whole copy, and which it is.
    pub fn newest(&self) -> Option<(State, Copy)> {
        state::newest(self.first, self.second)
    }
}

/// The partition `/devices/<name>`, opened as the disk engine's device.
pub(crate) fn device(name: &str, write: bool) -> Result<disk::Device, Fail> {
    let path = format!("/devices/{name}");
    let opened = blockdev::open(OsStr::new(&path), write, None)?;
    if write && !opened.writable {
        return Err(fail(format!("{path} refuses writes")));
    }
    opened.device().map_err(|err| util::failed(&path, err))
}

/// The copies of the slot state on the EFI system partition `name`.
///
/// # Errors
///
/// If the partition cannot be read, or holds no FAT.
pub fn read(name: &str) -> Result<Copies, Fail> {
    let copy = |path: &str| -> Result<Option<State>, Fail> {
        let bytes = disk::esp::read_file(device(name, false)?, path, slots::envblock::BLOCK)
            .map_err(|why| fail(format!("/devices/{name}: {why}")))?;
        Ok(bytes.and_then(|bytes| State::decode(&bytes)))
    };
    Ok(Copies { partition: name.to_string(), first: copy(COPIES[0])?, second: copy(COPIES[1])? })
}

/// The root's EFI system partitions with their copies, and the state the
/// system goes by: the newest of the partition that started the running
/// slot, or of the first with a whole copy, or, with none, the running
/// slot alone, as an install leaves it.
///
/// # Errors
///
/// If the root's disks have no EFI system partition, or one cannot be
/// read.
pub fn state(root: &Root) -> Result<(Vec<Copies>, State), Fail> {
    let copies: Vec<Copies> =
        partitions(root)?.iter().map(|name| read(name)).collect::<Result<_, _>>()?;
    if copies.is_empty() {
        return Err(fail(format!(
            "the disks of the root {} have no EFI system partition, where the slot state is",
            root.uuid
        )));
    }
    let newest: Vec<State> = copies.iter().filter_map(|c| c.newest().map(|(s, _)| s)).collect();
    let state = newest
        .iter()
        .find(|state| state.boot == Some(root.running))
        .or_else(|| newest.first())
        .copied()
        .unwrap_or(State { default: root.running, ..State::installed() });
    Ok((copies, state))
}

/// Writes `state` on each partition of `copies` over its older copy, as
/// the generation after its newer one, or over both when it has no whole
/// one.
///
/// # Errors
///
/// If no partition could be written; those that could not are named.
pub fn write(copies: &[Copies], state: State) -> Result<(), Fail> {
    let mut written = 0;
    let mut problems = Vec::new();
    for esp in copies {
        let done = match esp.newest() {
            Some((newer, copy)) => {
                let next = State { generation: newer.next().generation, ..state };
                put(&esp.partition, copy.other().path(), next)
            }
            None => {
                let first = State { generation: 0, ..state };
                put(&esp.partition, COPIES[0], first)
                    .and_then(|()| put(&esp.partition, COPIES[1], first))
            }
        };
        match done {
            Ok(()) => written += 1,
            Err(err) => problems.push(err.message),
        }
    }
    match (written, problems.is_empty()) {
        (_, true) => Ok(()),
        (0, false) => Err(fail(problems.join("; "))),
        (_, false) => {
            eprintln!("sysupdate: {}", problems.join("; "));
            Ok(())
        }
    }
}

/// Writes `state` over both copies of every partition, one after the
/// other, so that no copy is left that names what it no longer does: a
/// torn second write leaves the first, and a torn first stops before
/// the second. A stage forgets the spare slot this way before it removes
/// what it holds.
///
/// # Errors
///
/// If the copies cannot be read again, or no partition could be written.
pub fn write_both(root: &Root, state: State) -> Result<(), Fail> {
    for _ in 0..2 {
        let (copies, _) = self::state(root)?;
        write(&copies, state)?;
    }
    Ok(())
}

/// Writes `state` as the copy `path` of the partition `name`, in place.
fn put(name: &str, path: &str, state: State) -> Result<(), Fail> {
    disk::esp::overwrite_file(device(name, true)?, path, &state.encode())
        .map_err(|why| fail(format!("/devices/{name}: {path}: {why}")))
}

/// Sets Rescue's count of the starts not seen through back to 0 on each
/// EFI system partition named in `partitions` that has one above 0, so
/// that the boot menu starts Rescue only after three more such starts in
/// a row (ADR 0460). A partition with no count, as an install before
/// Rescue leaves, is passed over. Returns the partitions it could not
/// write, with why.
pub fn reset_rescue<'a>(partitions: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut problems = Vec::new();
    for name in partitions {
        let read = device(name, false).and_then(|device| {
            disk::esp::read_file(device, slots::rescue::COUNT, slots::envblock::BLOCK)
                .map_err(|why| fail(format!("/devices/{name}: {why}")))
        });
        let starts = match read {
            Ok(Some(block)) => slots::rescue::decode(&block),
            Ok(None) => continue,
            Err(why) => {
                problems.push(why.message);
                continue;
            }
        };
        if starts == Some(0) {
            continue;
        }
        let written = device(name, true).and_then(|device| {
            disk::esp::overwrite_file(device, slots::rescue::COUNT, &slots::rescue::encode(0))
                .map_err(|why| fail(format!("/devices/{name}: {}: {why}", slots::rescue::COUNT)))
        });
        if let Err(why) = written {
            problems.push(why.message);
        }
    }
    problems
}

/// Rescue's count of the starts not seen through, in a row, the most of
/// the EFI system partitions `partitions` hold (ADR 0460); 0 where none
/// can be read.
#[must_use]
pub fn rescue_starts(partitions: &[String]) -> u8 {
    partitions
        .iter()
        .filter_map(|name| {
            let device = device(name, false).ok()?;
            let block = disk::esp::read_file(device, slots::rescue::COUNT, slots::envblock::BLOCK)
                .ok()??;
            slots::rescue::decode(&block)
        })
        .max()
        .unwrap_or(0)
}

/// The lock on the slot state, held while it lives.
pub struct Lock;

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(LOCK);
    }
}

/// The word after the process in the lock's file of a write of Rescue.
const RESCUE_MARK: &str = "rescue";

/// Who holds the lock, as its file says.
struct Held {
    /// The holder's process.
    pid: String,
    /// Whether the holder is a write of Rescue (ADR 0543).
    rescue: bool,
}

impl Held {
    /// What the lock's file `text` says: the process, then
    /// [`RESCUE_MARK`] for a write of Rescue.
    fn read(text: &str) -> Held {
        let mut words = text.split_whitespace();
        let pid = words.next().unwrap_or_default().to_string();
        Held { pid, rescue: words.next() == Some(RESCUE_MARK) }
    }

    /// What a command that cannot wait says of the holder.
    fn refusal(&self) -> Fail {
        fail(format!("another sysupdate is at work, process {}", self.pid))
    }
}

/// Takes the lock on the slot state, marked as a write of Rescue's if
/// `rescue`, or says who holds it. A lock whose process is gone is taken
/// over. The holder may be the stage, which runs in a resource domain of
/// its own, so a service that takes the lock names `/processes` in its
/// file, which shows it every process.
fn take(rescue: bool) -> Result<Result<Lock, Held>, Fail> {
    if let Some(folder) = Path::new(LOCK).parent() {
        std::fs::create_dir_all(folder).map_err(|err| util::failed(&folder.display(), err))?;
    }
    for _ in 0..3 {
        match OpenOptions::new().write(true).create_new(true).open(LOCK) {
            Ok(mut file) => {
                let pid = std::process::id();
                let _ = if rescue {
                    writeln!(file, "{pid} {RESCUE_MARK}")
                } else {
                    writeln!(file, "{pid}")
                };
                return Ok(Ok(Lock));
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                // Where it cannot be read, its holder has just let it go.
                let Ok(mut text) = std::fs::read_to_string(LOCK) else { continue };
                if text.is_empty() {
                    // Its holder has made it and is about to write who it is.
                    std::thread::sleep(LOOK);
                    let Ok(later) = std::fs::read_to_string(LOCK) else { continue };
                    text = later;
                }
                let held = Held::read(&text);
                if !held.pid.is_empty() && Path::new("/processes").join(&held.pid).exists() {
                    return Ok(Err(held));
                }
                let _ = std::fs::remove_file(LOCK);
            }
            Err(err) => return Err(util::failed(&LOCK, err)),
        }
    }
    Err(fail(format!("cannot take the lock {LOCK}")))
}

/// How long a command waits for a holder of the lock that does not say it
/// writes Rescue: the health check holds it for a moment once the system
/// has proved itself, when a stage may well be asked for.
const BRIEFLY: Duration = Duration::from_secs(5);

/// How long a command waits before it looks at the lock again.
const LOOK: Duration = Duration::from_millis(200);

/// Takes the lock on the slot state for a command, or says who holds it
/// once that has lasted [`BRIEFLY`]. A write of Rescue, which holds it for
/// a minute or more once an update proves itself (ADR 0543), is waited out,
/// and that is said, so that a rollback or a stage asked meanwhile goes
/// ahead once it ends; it writes the EFI system partitions the slot state
/// is kept on, which only one writer may have at a time.
///
/// # Errors
///
/// If another sysupdate holds it.
pub fn lock() -> Result<Lock, Fail> {
    wait_out(|| take(false), std::thread::sleep)
}

/// What `take` takes once nothing holds it, looking again after each
/// `sleep`, as [`lock`] waits.
fn wait_out<T>(
    mut take: impl FnMut() -> Result<Result<T, Held>, Fail>,
    mut sleep: impl FnMut(Duration),
) -> Result<T, Fail> {
    let mut said = false;
    let mut waited = Duration::ZERO;
    loop {
        let held = match take()? {
            Ok(taken) => return Ok(taken),
            Err(held) => held,
        };
        if held.rescue {
            if !said {
                println!(
                    "sysupdate: Rescue is being written, by process {}; waiting for it to finish",
                    held.pid
                );
                said = true;
            }
        } else if waited >= BRIEFLY {
            return Err(held.refusal());
        } else {
            waited += LOOK;
        }
        sleep(LOOK);
    }
}

/// Takes the lock on the slot state if nobody holds it, a write of Rescue
/// included: for work the next start does if it cannot now.
///
/// # Errors
///
/// If another sysupdate holds it.
pub fn lock_now() -> Result<Lock, Fail> {
    take(false)?.map_err(|held| held.refusal())
}

/// Takes the lock on the slot state once its holder lets it go, waiting
/// up to `most`: the health check waits out a stage started soon after
/// the system came up.
///
/// # Errors
///
/// If it is held all that time.
pub fn lock_within(most: Duration) -> Result<Lock, Fail> {
    within(most, false)
}

/// Takes the lock on the slot state for a write of Rescue, as
/// [`lock_within`] does, marked so that a command asking for it meanwhile
/// waits for the write rather than fails ([`lock`]).
///
/// # Errors
///
/// If it is held all that time.
pub fn lock_for_rescue(most: Duration) -> Result<Lock, Fail> {
    within(most, true)
}

/// Takes the lock, marked as a write of Rescue's if `rescue`, waiting up
/// to `most` for its holder.
fn within(most: Duration, rescue: bool) -> Result<Lock, Fail> {
    let start = Instant::now();
    loop {
        let why = match take(rescue) {
            Ok(Ok(lock)) => return Ok(lock),
            Ok(Err(held)) => held.refusal(),
            Err(why) => why,
        };
        if start.elapsed() >= most {
            return Err(why);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// What `slot` is called in messages: `slot B (Dukovo 0.15.0)`.
pub fn named(root: &Root, slot: Slot) -> String {
    let letter = slot.letter().to_ascii_uppercase();
    match (root.about(slot), super::firmware::named(&root.slot(slot))) {
        (Some(about), None) => format!("slot {letter} (Dukovo {})", about.version),
        (Some(about), Some(set)) => {
            format!("slot {letter} (Dukovo {}, firmware {})", about.version, set.set)
        }
        (None, _) => format!("slot {letter}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";

    #[test]
    fn the_root_s_partitions_and_their_disks_are_the_system_s_own() {
        let record = Record {
            disk: "sda3-unlocked".into(),
            uuid: String::new(),
            partitions: vec!["sda3-unlocked".into(), "nvme0n1p2-unlocked".into()],
        };
        for name in ["sda3", "sda3-unlocked", "sda", "nvme0n1p2", "nvme0n1"] {
            assert!(is_of(&record, name), "{name}");
        }
        for name in ["sda1", "sda4", "sdb", "nvme0n1p3", "sdb3-unlocked"] {
            assert!(!is_of(&record, name), "{name}");
        }
    }

    #[test]
    fn the_lock_says_whether_a_write_of_rescue_holds_it() {
        let rescue = Held::read("79 rescue\n");
        assert_eq!((rescue.pid.as_str(), rescue.rescue), ("79", true));
        let stage = Held::read("80\n");
        assert_eq!((stage.pid.as_str(), stage.rescue), ("80", false));
        let other = Held::read("81 something\n");
        assert_eq!((other.pid.as_str(), other.rescue), ("81", false));
        let none = Held::read("");
        assert_eq!((none.pid.as_str(), none.rescue), ("", false));
        assert_eq!(stage.refusal().message, "another sysupdate is at work, process 80");
    }

    #[test]
    fn a_command_waits_briefly_for_the_lock_and_as_long_as_rescue_is_written() {
        // What a command that finds `text` in the lock's file for its first
        // `looks` looks comes to, and how long it slept.
        let ask = |text: &str, looks: u32| {
            let (mut looked, mut slept) = (0, Duration::ZERO);
            let taken = wait_out(
                || {
                    looked += 1;
                    Ok(if looked > looks { Ok(looked) } else { Err(Held::read(text)) })
                },
                |time| slept += time,
            );
            (taken.map_err(|why| why.message), slept)
        };
        assert_eq!(ask("80\n", 0), (Ok(1), Duration::ZERO));
        assert_eq!(ask("80\n", 3), (Ok(4), 3 * LOOK));
        let refused = "another sysupdate is at work, process 80".to_string();
        assert_eq!(ask("80\n", 1000), (Err(refused), BRIEFLY));
        assert_eq!(ask("79 rescue\n", 1000), (Ok(1001), 1000 * LOOK));
    }

    fn root(partitions: &[&str]) -> Root {
        Root {
            disk: partitions[0].into(),
            uuid: UUID.into(),
            partitions: partitions.iter().map(|&name| name.into()).collect(),
            running: Slot::A,
        }
    }

    fn devices(names: &[&str]) -> Vec<(String, bool)> {
        names
            .iter()
            .map(|&name| (name.into(), name.ends_with(|c: char| c.is_ascii_digit())))
            .collect()
    }

    #[test]
    fn the_root_is_what_spark_recorded_and_the_slot_that_runs() {
        let text = format!("disk vda3\nuuid {UUID}\npartitions vda3 vdb3\n");
        let found = from_record(Record::parse(&text), Slot::B).unwrap();
        assert_eq!(found.disk, "vda3");
        assert_eq!(found.uuid, UUID);
        assert_eq!(found.partitions, ["vda3", "vdb3"]);
        assert_eq!(found.running, Slot::B);
        assert_eq!(found.slot(Slot::B), Path::new("/volumes/vda3/@system.b"));
    }

    #[test]
    fn a_system_without_a_record_has_no_root_to_update() {
        for text in ["", "disk vda3\n", "disk vda3\nuuid nonsense\npartitions vda3\n"] {
            let why = from_record(Record::parse(text), Slot::A).err().unwrap();
            assert!(why.message.contains("no slots to update"), "{}", why.message);
        }
    }

    #[test]
    fn the_efi_partitions_are_those_of_the_roots_disks_by_type() {
        let all = devices(&["sda", "sda1", "sda2", "sdb", "sdb1", "sdb2", "sdc", "sdc1"]);
        // A mirror on sda and sdb: each one's EFI partition, by either
        // table's type, in either case; sdc's is not the root's.
        let kind = |name: &str| {
            let kind = match name {
                "sda1" | "sdc1" => "C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
                "sdb1" => "0xef",
                _ => "0x83",
            };
            Some(kind.to_string())
        };
        let found = efi_partitions(&root(&["sda2", "sdb2"]), &all, kind);
        assert_eq!(found, ["sda1", "sdb1"]);
        // A partition with no type is none.
        assert!(efi_partitions(&root(&["sda2"]), &all, |_| None).is_empty());
    }

    #[test]
    fn the_efi_partition_of_an_nvme_disk_is_found_by_its_disk() {
        let all = devices(&["nvme0n1", "nvme0n1p1", "nvme0n1p2", "nvme1n1", "nvme1n1p1"]);
        let efi = |name: &str| (name.ends_with("p1")).then(|| "0xef".to_string());
        let found = efi_partitions(&root(&["nvme0n1p2"]), &all, efi);
        assert_eq!(found, ["nvme0n1p1"]);
    }
}
