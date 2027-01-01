// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! volumed(8): mounts each volume plugged in after boot at
//! `/volumes/<label>`, as udisks does for a desktop's removable media,
//! and unmounts the volumes of a disk that goes (ADR 0163); eject(1)
//! unmounts one before its disk is pulled out.
//!
//! Spark mounts the disks there at boot, each at `/volumes/<name>`;
//! volumed takes those it finds at its start as done, and looks at
//! `/kernel/block` for disks and partitions that come or go when the
//! kernel says its devices or what is mounted changed
//! (`/kernel/device_changes`, ADR 0821): once they have stayed as they
//! are for half a second, as the kernel shows a disk before its
//! partitions. Between changes it does nothing at all. A partition that
//! comes on a disk that was there already was made by partitioning it
//! (rdisk(8)), not plugged in, and is left unmounted for whoever made
//! it. As disks come and go, volumed keeps the links of `/devices/disk`
//! (ADR 0303).
//!
//! A drive whose medium comes and goes, such as a card reader's slot,
//! stays while it is empty (ADR 0430). The kernel counts each medium that
//! goes in or comes out, in `/kernel/block/<drive>/media_changes`; when
//! the count moves, what was on the drive is gone and what is on it now
//! came, though the names be the same: the old medium's volumes are
//! unmounted, and the new one's mounted. The old medium's volumes are
//! those mounted when volumed last looked: one mounted since, as floppy(1)
//! mounts the disk it formats, is taken to be of the medium in the drive
//! now, and left mounted. A disk that is pulled out and plugged in again
//! before volumed has looked, as one with a loose plug, is told from the
//! one before by its number, `/kernel/block/<disk>/diskseq`, and goes the
//! same way.
//!
//! An optical drive keeps its disc in while it is mounted, and when its
//! eject button is pressed, the kernel counts the press in
//! `/kernel/block/<drive>/eject_requests` (ADR 0432). When that count
//! moves, volumed unmounts the disc's volumes and ejects it, as eject(1)
//! does; a volume that cannot be unmounted keeps the disc in, and
//! volumed says why.
//!
//! A drive on USB whose filesystem keeps no owners of its files, FAT,
//! exFAT or NTFS, is the person's whose session is at the screen when it
//! is plugged in: mounted as theirs, so that they write it without an
//! administrator and no other account reads it (ADR 1223). sessiond(8)
//! says who is there ([`crate::at_screen`]). With nobody there, as at
//! boot, it is mounted as root's, which all may read, and becomes the
//! next person's who comes to the screen, unless something has it open. It
//! then has the place that it would have had if it had been plugged in, so
//! that what goes by its path, as a copy that a power cut ended does, finds
//! it. One that an administrator made everyone's is mounted for all,
//! whoever plugs it in.
//!
//! After each look it writes the list of the drives that Atlas and the
//! desktop show ([`crate::drives`]). Of what a person can pull out, USB
//! disks, memory cards and optical discs, it tells notifyd(8), as the
//! system, when one comes after its start and can be opened or cannot be
//! read (ADR 1209). A notice goes when its volume does. One that says that
//! data may be lost comes when a disk was pulled out with changes that the
//! kernel had not written to it, whoever made them, as `/processes/mounts`
//! says.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use file_work::drives::Kind;
use manifest::unseen::{has_use, shown_as_is};
use notifications::{Action, Does, Send};
use notifications::{Client, Request};
use radix_abi::directory::{self, MountFlags};
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::{Status, startup};
use sysapi::mounts::EVERYONE;

use crate::args::{Arg, Args};
use crate::at_screen::{self, AtScreen};
use crate::device_changes::DeviceChanges;
use crate::df::{self, Space};
use crate::drives::{Changed, Listed};
use crate::probe::{self, BLOCKS};
use crate::proc::{self, Mount};
use crate::sys::{self, SYS};
use crate::sysupdate::place;
use crate::util::{self, Fail};
use crate::{drives, eject, links};

/// How long the devices must have stayed as they are before volumed
/// looks at `/kernel/block`. The kernel shows a disk that is plugged in
/// first and its partitions once it has read their table: a look between
/// the two would take the disk for one with no partitions, and then its
/// partitions for ones made by partitioning it.
const SETTLE: Duration = Duration::from_millis(500);

/// The longest volumed waits for the devices to stay as they are: it
/// looks then, though they still change.
const SETTLE_AT_MOST: Duration = Duration::from_secs(5);

/// The type of an EFI system partition, as `/kernel/block` gives it: in
/// a GPT, and in an MBR. Spark leaves these alone, and so does volumed.
const EFI_SYSTEM: [&str; 2] = ["c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "0xef"];

/// The type of an install stick's DUKOVO_LIVE partition, "Dukovo live"
/// (ADR 0308): the signed release the installer installs, mounted
/// read-only, by Spark and by volumed alike.
const DUKOVO_LIVE: &str = "5894c662-af90-4b47-baaf-2e3396443b25";

/// The filesystems tried, in Spark's order: FAT, exFAT and NTFS before
/// the others, whose superblocks their `mkfs` can leave behind, and discs
/// last, UDF before the ISO 9660 a DVD has as a bridge to it.
pub const KINDS: [(&[u8], &str); 7] = [
    (b"fat", "FAT"),
    (b"exfat", "exFAT"),
    (b"ntfs", "NTFS"),
    (b"btrfs", "Btrfs"),
    (b"ext4", "ext4"),
    (b"udf", "UDF"),
    (b"iso9660", "ISO 9660"),
];

/// Whether a filesystem of `kind` keeps no owners of its files, so that
/// a mount says whose they are.
pub(crate) fn keeps_no_owners(kind: &[u8]) -> bool {
    matches!(kind, b"fat" | b"exfat" | b"ntfs")
}

/// What `/kernel/block` has.
#[derive(Default)]
struct Present {
    /// Its disks and partitions.
    names: BTreeSet<String>,
    /// The number of each disk, which no other disk has had.
    disks: BTreeMap<String, u64>,
    /// For each drive whose medium comes and goes, how many times one went
    /// in or came out.
    changes: BTreeMap<String, u64>,
    /// For each optical drive, how many times its eject button was pressed
    /// while its disc was locked in.
    requests: BTreeMap<String, u64>,
    /// The volumes mounted at `/volumes`, by the device each is from and
    /// the place it is at, as listed before the drives' counts were read:
    /// each is of the medium those counts say is in its drive, or of one
    /// before it.
    mounted: BTreeSet<(String, PathBuf)>,
}

/// A mount at `/volumes`, as [`Present::mounted`] holds it.
fn mount_key(mount: &Mount) -> (String, PathBuf) {
    (mount.source.clone(), df::mount_path(mount))
}

/// The disks and partitions there are now.
fn names() -> BTreeSet<String> {
    std::fs::read_dir(BLOCKS).map_or_else(
        |_| BTreeSet::new(),
        |entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
    )
}

/// The count `/kernel/block/<drive>/<file>` holds for each of `drives`
/// that has it.
fn counts<'a>(drives: impl Iterator<Item = &'a String>, file: &str) -> BTreeMap<String, u64> {
    drives
        .filter_map(|drive| {
            let count = probe::block_text(drive, file)?.parse().ok()?;
            Some((drive.clone(), count))
        })
        .collect()
}

/// How many times the medium of each of `drives` went in or came out.
fn changes<'a>(drives: impl Iterator<Item = &'a String>) -> BTreeMap<String, u64> {
    counts(drives, "media_changes")
}

/// The number of each disk among `names`. A partition has none.
fn numbers(names: &BTreeSet<String>) -> BTreeMap<String, u64> {
    counts(names.iter(), "diskseq")
}

/// What `/kernel/block` has now. `drives` says of each name seen whether
/// it is a drive whose medium comes and goes, and learns the new ones'.
/// The drives' counts and the disks' numbers are read before the names and
/// after, and all again until they agree, so that the names are those of the
/// media the counts say, and of the disks with those numbers: the kernel
/// changes a drive's medium and its count at once. The
/// volumes mounted are listed first, so that each was mounted before the
/// counts were read.
fn present(drives: &mut BTreeMap<String, bool>) -> Present {
    let is_drive = |name: &String| probe::block_text(name, "removable").as_deref() == Some("1");
    let mut now = Present::default();
    for _ in 0..5 {
        let listed = |drives: &BTreeMap<String, bool>| {
            changes(drives.iter().filter(|(_, drive)| **drive).map(|(name, _)| name))
        };
        now.mounted = volume_mounts().unwrap_or_default().iter().map(mount_key).collect();
        let (before, disks) = (listed(drives), numbers(&names()));
        now.names = names();
        let new: Vec<String> =
            now.names.iter().filter(|n| !drives.contains_key(*n)).cloned().collect();
        for name in new {
            let drive = is_drive(&name);
            drives.insert(name, drive);
        }
        drives.retain(|name, _| now.names.contains(name));
        now.changes = listed(drives);
        now.disks = numbers(&now.names);
        let same =
            |(drive, count): (&String, &u64)| before.get(drive).is_none_or(|was| was == count);
        if now.changes.iter().all(same) && now.disks == disks {
            break;
        }
    }
    let drives = drives.iter().filter(|(_, drive)| **drive).map(|(name, _)| name);
    now.requests = counts(drives, "eject_requests");
    now
}

/// Whether `name` is the disk `disk` or one of its partitions: `sdb1` of
/// `sdb`, `mmcblk0p1` of `mmcblk0`; `cd10` is not `cd1`'s.
fn of_disk(disk: &str, name: &str) -> bool {
    let Some(rest) = name.strip_prefix(disk) else { return false };
    let digit = disk.ends_with(|c: char| c.is_ascii_digit());
    let rest = if digit && !rest.is_empty() { rest.strip_prefix('p') } else { Some(rest) };
    rest.is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `name` is a volume: a partition, or a disk with none, that is
/// no EFI system partition. An empty drive, which has no sectors, is none.
pub(crate) fn is_volume(name: &str, present: &BTreeSet<String>) -> bool {
    let partitioned = probe::block_text(name, "partition").is_none()
        && present.iter().any(|other| other != name && probe::disk_of(other) == name);
    let efi = probe::block_text(name, "parttype").is_some_and(|kind| EFI_SYSTEM.contains(&&*kind));
    let empty = probe::block_text(name, "size").as_deref() == Some("0");
    !partitioned && !efi && !empty
}

/// The most bytes of a label in a volume's place. Btrfs and NTFS take
/// labels longer than a file name; with a device's name after it, this one
/// is short enough for the key of a notice ([`notifications::KEY_MAX`]).
const LABEL_MOST: usize = 96;

/// The name a volume is mounted at: its filesystem's label, made a single
/// file name, or the device's name for a volume with none; with the
/// device's name after a dash when another volume has the label.
///
/// Whoever wrote the disk chose the label, and people read it in lists,
/// notices and the log: a character that they would not see there, as one
/// that turns the direction of the text, is `_` like a slash.
pub fn place_for(label: Option<&str>, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let given = label.unwrap_or_default().trim();
    let mut label = String::new();
    for (at, c) in given[..given.floor_char_boundary(LABEL_MOST)].char_indices() {
        let seen = shown_as_is(c) || has_use(&given[..at], c, &given[at + c.len_utf8()..]);
        label.push(if c == '/' || !seen { '_' } else { c });
    }
    if matches!(label.as_str(), "" | "." | "..") {
        return name.to_string();
    }
    if taken(&label) { format!("{label}-{name}") } else { label }
}

/// Whether another volume, or anything else, is at `name` in `volumes`. The
/// empty folder that umount(8) leaves of a volume is not: it is removed, so
/// that a volume comes back where it was. One with a volume on it is in use,
/// and stays.
fn is_taken(volumes: &Path, name: &str) -> bool {
    match std::fs::remove_dir(volumes.join(name)) {
        Ok(()) => false,
        Err(err) => err.kind() != io::ErrorKind::NotFound,
    }
}

/// Opens `/devices/<name>` to write, or to read when it refuses writes or
/// is an install stick's DUKOVO_LIVE.
fn open_device(name: &str) -> io::Result<(File, MountFlags)> {
    let path = format!("/devices/{name}");
    let live = probe::block_text(name, "parttype")
        .is_some_and(|kind| kind.eq_ignore_ascii_case(DUKOVO_LIVE));
    // A device that refuses writes, as a write-protected card or floppy
    // disk does, is mounted read-only, and said to be.
    let refuses = probe::block_text(name, "ro").as_deref() == Some("1");
    if live || refuses {
        return Ok((File::open(&path)?, MountFlags::READ_ONLY));
    }
    match OpenOptions::new().read(true).write(true).open(&path) {
        Ok(file) => Ok((file, MountFlags::NONE)),
        Err(err) if err.raw_os_error() == Some(libc::EROFS) => {
            Ok((File::open(&path)?, MountFlags::READ_ONLY))
        }
        Err(err) => Err(err),
    }
}

/// The directory to mount beneath at the absolute `path`, as a slot, and
/// `path` beneath it: a place Spark handed this program as a descriptor,
/// as its service file's `files.mount` asks, which `MOUNT_PLACES` names
/// in order (ADR 0217), since nothing is mounted through a view; or else
/// the root, as for eject(1) in root's shell. The places follow the
/// sockets Spark holds for it, from descriptor 3, which `LISTEN_FDS`
/// counts (ADR 0477).
pub(crate) fn mount_base(path: &str) -> (u32, String) {
    let places = std::env::var("MOUNT_PLACES").unwrap_or_default();
    let sockets = std::env::var("LISTEN_FDS").ok().and_then(|count| count.parse::<i32>().ok());
    let first = 3 + sockets.unwrap_or(0).max(0);
    for (fd, place) in (first..).zip(places.split(':').filter(|p| !p.is_empty())) {
        if let Some(rest) = path.strip_prefix(place).and_then(|r| r.strip_prefix('/')) {
            return (sys::slot_of(fd), rest.to_string());
        }
    }
    (startup::SLOT_ROOT, path.trim_start_matches('/').to_string())
}

/// Mounts `device` at `/volumes/<at>` as a filesystem of `kind`, read-only
/// if it refuses writes or Radix does not write it, as Spark does; as
/// `owner`'s, if one is given and the filesystem keeps none.
fn mount_as(
    at: &str,
    kind: &[u8],
    device: &File,
    flags: MountFlags,
    owner: Option<u32>,
) -> Result<MountFlags, Status> {
    let (base, path) = mount_base(&format!("/volumes/{at}"));
    let source = sys::slot_of(device.as_raw_fd());
    let owner = owner.filter(|_| keeps_no_owners(kind));
    match sys::mount_disk(base, path.as_bytes(), kind, source, flags, owner) {
        Err(status)
            if !flags.contains(MountFlags::READ_ONLY)
                && (FileError::from_status(status) == Some(FileError::ReadOnly)
                    || Kernel::from_status(status) == Some(Kernel::InvalidArgument)) =>
        {
            let flags = MountFlags::READ_ONLY;
            sys::mount_disk(base, path.as_bytes(), kind, source, flags, owner).map(|()| flags)
        }
        done => done.map(|()| flags),
    }
}

/// Whose the volume `name` with the number `number` is, if its filesystem
/// keeps no owners. One that an administrator made everyone's is
/// everyone's; else a drive on USB, which a person carries, is that of
/// `person`, who is at the screen. A disk inside the machine is nobody's in
/// particular, and so is one for which no person is there: `None`, and all
/// may read it.
fn owner_of(name: &str, number: Option<&str>, person: Option<u32>) -> Option<u32> {
    if number.is_some_and(drives::is_everyones) {
        return Some(EVERYONE);
    }
    let transport = |disk| probe::block_text(disk, "transport");
    person.filter(|_| transport(eject::disk_of(name)).as_deref() == Some("usb"))
}

/// The number of the volume `name`, by which it is known wherever it is
/// plugged in.
pub(crate) fn number_of(name: &str) -> Option<String> {
    probe::reader(name).and_then(|mut read| probe::filesystem(&mut read))?.uuid
}

/// The account `number` for a line of the log: its name, or its number if
/// none has it.
fn account(number: u32) -> String {
    let passwd = std::fs::read_to_string(accounts::PASSWD).unwrap_or_default();
    name_in(&passwd, number)
}

/// The name `passwd` has for `number`, or the number.
fn name_in(passwd: &str, number: u32) -> String {
    let users = accounts::users(passwd);
    let name = users.entries().find(|user| user.uid == number).map(|user| user.name.clone());
    name.unwrap_or_else(|| format!("user {number}"))
}

/// Mounts the volume `name`, which floppy(1) just made, as volumed mounts
/// one that comes: a line of what it did.
pub(crate) fn mount(name: &str) -> String {
    mount_volume(name, |number| owner_of(name, number, at_screen::person())).said
}

/// What became of a volume that was to be mounted.
pub(crate) struct Mounted {
    /// What volumed says of it.
    pub(crate) said: String,
    /// Where it mounted it.
    pub(crate) at: Option<PathBuf>,
    /// Why a person cannot read it, for the desktop's notice.
    unreadable: Option<String>,
}

impl Mounted {
    fn failed(said: String, unreadable: Option<String>) -> Mounted {
        Mounted { said, at: None, unreadable }
    }
}

/// Mounts the volume `name`, which is mounted nowhere, for whom `owner`
/// says by its number, and says what came of it. A locked volume
/// is left for unlock(8), whose unlocked device comes next, and is mounted
/// then (ADRs 0240 and 0975).
pub(crate) fn mount_volume(name: &str, owner: impl FnOnce(Option<&str>) -> Option<u32>) -> Mounted {
    let found = probe::reader(name).and_then(|mut read| probe::filesystem(&mut read));
    if let Some(lock) = found.as_ref().and_then(probe::Filesystem::lock) {
        return Mounted::failed(
            format!("{name} is a locked {lock} volume; `unlock {name}` unlocks it"),
            Some(format!("It is locked with {lock}. `unlock {name}` in the terminal opens it.")),
        );
    }
    let (label, number) = found.map_or_default(|found| (found.label, found.uuid));
    let at = place_for(label.as_deref(), name, |at| is_taken(Path::new("/volumes"), at));
    let (device, flags) = match open_device(name) {
        Ok(opened) => opened,
        Err(err) => {
            let why = util::strip_os_error(&err);
            let said = format!("cannot open /devices/{name}: {why}");
            return Mounted::failed(said, Some(format!("The device cannot be opened: {why}.")));
        }
    };
    let place = PathBuf::from(format!("/volumes/{at}"));
    if let Err(err) = std::fs::create_dir(&place) {
        let why = util::strip_os_error(&err);
        return Mounted::failed(format!("cannot make /volumes/{at}: {why}"), None);
    }
    let owner = owner(number.as_deref());
    let mut last = None;
    for (kind, said) in KINDS {
        match mount_as(&at, kind, &device, flags, owner) {
            Ok(flags) => {
                let ro = if flags.contains(MountFlags::READ_ONLY) { ", read-only" } else { "" };
                let whose = match owner.filter(|_| keeps_no_owners(kind)) {
                    Some(EVERYONE) => ", for everyone here".into(),
                    Some(owner) => format!(", for {}", account(owner)),
                    None => String::new(),
                };
                let said =
                    format!("mounted the {said} filesystem of {name} at /volumes/{at}{ro}{whose}");
                return Mounted { said, at: Some(place), unreadable: None };
            }
            Err(status) if FileError::from_status(status) == Some(FileError::UnknownFilesystem) => {
            }
            Err(status) => {
                last = Some(status);
                break;
            }
        }
    }
    let _ = std::fs::remove_dir(&place);
    match last {
        None => Mounted::failed(
            format!(
                "{name} holds no FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem; \
                 left alone"
            ),
            Some("It has no filesystem that Dukovo reads.".to_string()),
        ),
        Some(status) if FileError::from_status(status) == Some(FileError::InUse) => {
            Mounted::failed(format!("{name} is in use already; left alone"), None)
        }
        Some(status) => {
            let why = util::strip_os_error(&sys::io_error(status));
            Mounted::failed(
                format!("cannot mount {name}: {why}"),
                Some(format!("It cannot be mounted: {why}.")),
            )
        }
    }
}

/// `bytes` for people, in the units disks are sold by, to a tenth as the
/// desktop's own list of the disks has it.
fn size_words(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "kB", "MB", "GB", "TB"];
    let tenths = |scale: u128| (u128::from(bytes) * 10 + scale / 2) / scale;
    let (mut unit, mut scale) = (0, 1);
    while unit + 1 < UNITS.len() && tenths(scale) >= 10_000 {
        (unit, scale) = (unit + 1, scale * 1000);
    }
    let (whole, tenth) = (tenths(scale) / 10, tenths(scale) % 10);
    if tenth == 0 {
        format!("{whole} {}", UNITS[unit])
    } else {
        format!("{whole}.{tenth} {}", UNITS[unit])
    }
}

/// The name the notices of volumes go by (drawing 28).
const APP: &str = "USB";
/// The same for a disc's.
const DISC: &str = "Disc";

/// The key of the notice about the volume or device `name`.
fn key(name: &str) -> String {
    format!("volume/{name}")
}

/// The notice that the drive of the kind `kind` called `name` is there, open
/// at `place`, with its `room`; without that where it does not say it.
fn ready(kind: Kind, name: &str, place: &str, room: Option<Space>) -> Send {
    let open = Action {
        id: "open".to_string(),
        label: "Open".to_string(),
        does: Some(Does::OpenFolder(place.to_string())),
    };
    let eject = Action {
        id: "eject".to_string(),
        label: "Eject".to_string(),
        does: Some(Does::Eject(name.to_string())),
    };
    let is_disc = kind == Kind::Disc;
    let body = room.map(|room| match size_words(room.size) {
        // A disc is full from the day it was made.
        size if is_disc => size,
        size => format!("{} free of {size}", size_words(room.available)),
    });
    Send {
        title: format!("{name} is ready"),
        body: body.unwrap_or_default(),
        app: Some(if is_disc { DISC } else { APP }.to_string()),
        key: Some(key(name)),
        actions: vec![open, eject],
        open: Some("open".to_string()),
        ..Send::default()
    }
}

/// The notice that what is on `name` cannot be read, and `why`.
fn unreadable(name: &str, why: &str) -> Send {
    Send {
        title: format!("{name} cannot be read"),
        body: why.to_string(),
        app: Some(APP.to_string()),
        key: Some(key(name)),
        ..Send::default()
    }
}

/// The notice that `mount`, whose disk is gone, was pulled out while it was
/// written: the kernel still holds what the disk never saw.
fn too_soon(mount: &Mount) -> Option<Send> {
    let path = df::mount_path(mount);
    let name = path.file_name().filter(|_| mount.unwritten)?.to_string_lossy();
    Some(Send {
        title: format!("{name} was pulled out too soon"),
        body: "What was being written to it may be lost.".to_string(),
        app: Some(APP.to_string()),
        key: Some(format!("volume-lost/{name}")),
        ..Send::default()
    })
}

fn tell(notice: Send) {
    if let Err(err) = notifications::send(notice, &[]) {
        println!("cannot send a notification: {}", util::strip_os_error(&err));
    }
}

fn withdraw(name: &str) {
    let request = Request::Withdraw { key: key(name) };
    if let Err(err) = Client::connect().and_then(|client| client.ask(&request, &[])) {
        println!("cannot withdraw a notification: {}", util::strip_os_error(&err));
    }
}

/// What the desktop was told.
#[derive(Default)]
struct Desk {
    listed: Listed,
    /// The devices a notice says cannot be read.
    unread: BTreeSet<String>,
}

impl Desk {
    /// Takes back what was said of devices that are no longer among
    /// `present` or whose medium is one of `swapped`, and tells of the
    /// discs among these that cannot be read.
    fn changed(&mut self, present: &BTreeSet<String>, swapped: &BTreeSet<String>) {
        self.unread.retain(|name| {
            let there = present.contains(name) && !swapped.contains(name);
            if !there {
                withdraw(name);
            }
            there
        });
        for drive in swapped {
            if probe::block_text(drive, "disc").as_deref() == Some("unreadable") {
                self.cannot_read(drive, "The disc cannot be read.");
            }
        }
    }

    /// Tells that what is on the device `name` cannot be read, and `why`.
    fn cannot_read(&mut self, name: &str, why: &str) {
        tell(unreadable(name, why));
        self.unread.insert(name.to_string());
    }

    /// Writes the list, takes back the notice of each volume that went, and
    /// tells of each that came and that volumed mounted at one of the places
    /// `made`. One that came otherwise did so by what a person did, as by
    /// label(1), and is no news.
    fn look(&mut self, made: &[PathBuf]) {
        let Changed { came, went } = self.listed.write().unwrap_or_else(|err| {
            println!("cannot write {}: {}", file_work::drives::PATH, util::strip_os_error(&err));
            Changed::default()
        });
        for drive in went {
            withdraw(drive.called());
        }
        for drive in came {
            let Some(place) = drive.place.as_deref() else { continue };
            if made.iter().any(|at| at == Path::new(place)) {
                let room = df::statvfs(place.as_ref()).inspect_err(|err| {
                    println!("cannot see the room on {place}: {}", util::strip_os_error(err));
                });
                tell(ready(drive.kind, drive.called(), place, room.ok()));
            }
        }
    }
}

/// The mounts at `/volumes/<one name>`.
pub fn volume_mounts() -> io::Result<Vec<Mount>> {
    Ok(volumes_of(&proc::mounts()?))
}

/// Those of `mounts` at `/volumes/<one name>`.
pub fn volumes_of(mounts: &[Mount]) -> Vec<Mount> {
    let is_volume = |mount: &&Mount| df::mount_path(mount).parent() == Some(Path::new("/volumes"));
    mounts.iter().filter(is_volume).cloned().collect()
}

/// [`take_away`], with why it could not be done in words.
pub fn unmount(path: &Path) -> Result<(), String> {
    take_away(path).map_err(|err| util::strip_os_error(&err))
}

/// Unmounts the volume at `path` and removes its directory.
pub(crate) fn take_away(path: &Path) -> io::Result<()> {
    let (base, relative) = mount_base(&path.to_string_lossy());
    directory::unmount(&SYS, base, relative.as_bytes()).map_err(sys::io_error)?;
    std::fs::remove_dir(path)
}

/// Mounts the volume `mount` at `/volumes` again, as `flags` ask (ADR
/// 0238): unmounted, then mounted from its device with its filesystem; one
/// that refuses writes is mounted read-only, as at its first mount. It
/// stays its owner's. A mount that fails is tried again as it was.
pub fn remount(mount: &Mount, flags: MountFlags) -> Result<MountFlags, String> {
    remount_at(mount, &name_at(mount), flags, mount.owner)
}

/// The name in `/volumes` that `mount` is mounted at.
fn name_at(mount: &Mount) -> String {
    let path = df::mount_path(mount);
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// [`remount`], at `/volumes/<at>` and as `owner`'s from here on.
fn remount_at(
    mount: &Mount,
    at: &str,
    flags: MountFlags,
    owner: Option<u32>,
) -> Result<MountFlags, String> {
    let (device, device_flags) =
        open_device(&mount.source).map_err(|err| util::strip_os_error(&err))?;
    let flags = if device_flags.contains(MountFlags::READ_ONLY) {
        flags.union(MountFlags::READ_ONLY)
    } else {
        flags
    };
    let mounted = |at: &str, flags, owner| {
        let place = Path::new("/volumes").join(at);
        std::fs::create_dir(&place)?;
        mount_as(at, mount.kind.as_bytes(), &device, flags, owner).map_err(|status| {
            let _ = std::fs::remove_dir(&place);
            sys::io_error(status)
        })
    };
    unmount(&df::mount_path(mount))?;
    mounted(at, flags, owner).map_err(|err| {
        let _ = mounted(&name_at(mount), access(mount), mount.owner);
        util::strip_os_error(&err)
    })
}

/// The flags that mount `mount` to be written or only read, as it is.
fn access(mount: &Mount) -> MountFlags {
    if mount.read_only { MountFlags::READ_ONLY } else { MountFlags::NONE }
}

/// Whose `mount` is to become, now that `person` is at the screen, if
/// anybody is: nobody's as it is, though its filesystem keeps no owners, it
/// can be everyone's or theirs.
fn heir_of(mount: &Mount, person: Option<u32>) -> Option<u32> {
    if mount.owner.is_some() || !keeps_no_owners(mount.kind.as_bytes()) {
        return None;
    }
    owner_of(&mount.source, number_of(&mount.source).as_deref(), person)
}

/// The name in `/volumes` that `mount` has once it is given to a person:
/// by its label, as if it had been plugged in, if Spark mounted it by the
/// name of its device, and else the one it has.
fn name_given(mount: &Mount) -> String {
    let now = name_at(mount);
    if now != mount.source {
        return now;
    }
    let found = probe::reader(&mount.source).and_then(|mut read| probe::filesystem(&mut read));
    let label = found.and_then(|found| found.label);
    let taken = |at: &str| at != now && is_taken(Path::new("/volumes"), at);
    place_for(label.as_deref(), &mount.source, taken)
}

/// Gives `person`, who just came to the screen, the volumes that were
/// plugged in while nobody was there: each is mounted again as theirs, one
/// that Spark mounted at boot by its label ([`name_given`]). One of Spark's
/// that is everyone's becomes so, whoever is there. One that something has
/// open stays as it is, for whoever comes next, as does one that is another
/// person's. A line for each.
fn give(person: Option<u32>) -> Vec<String> {
    let mounts = volume_mounts().unwrap_or_default();
    let line = |mount: &Mount| {
        let owner = heir_of(mount, person)?;
        let who = if owner == EVERYONE { "everyone here".into() } else { account(owner) };
        let (now, given) = (name_at(mount), name_given(mount));
        Some(match remount_at(mount, &given, access(mount), Some(owner)) {
            Ok(_) if now == given => format!("mounted /volumes/{now} again, for {who}"),
            Ok(_) => format!("mounted /volumes/{now} again at /volumes/{given}, for {who}"),
            Err(why) => {
                format!("cannot mount /volumes/{now} again for {who}: {why}; left as it was")
            }
        })
    };
    mounts.iter().filter_map(line).collect()
}

/// The mounts of `mounts` whose volumes are gone, as the last look,
/// `known`, and this one, `now`, say: each from a disk or partition that
/// went, and each that `known` had on a drive in `swapped`, whose medium
/// went in or came out since. A mount `known` had not, on a swapped
/// drive, was made since the last look, and is taken to be of the medium
/// in it now, as floppy(1) mounts the disk it formats once it is in.
fn gone<'a>(
    mounts: &'a [Mount],
    known: &Present,
    now: &Present,
    swapped: &BTreeSet<String>,
) -> Vec<&'a Mount> {
    let went = |m: &Mount| known.names.contains(&m.source) && !now.names.contains(&m.source);
    let on_swapped = |m: &Mount| swapped.iter().any(|drive| of_disk(drive, &m.source));
    mounts
        .iter()
        .filter(|m| went(m) || (on_swapped(m) && known.mounted.contains(&mount_key(m))))
        .collect()
}

/// Unmounts the mounts in `gone`: lines of what it did.
fn unmount_gone(gone: &[&Mount]) -> Vec<String> {
    let mut said = Vec::new();
    for mount in gone {
        let path = df::mount_path(mount);
        if let Some(notice) = too_soon(mount) {
            tell(notice);
        }
        said.push(match unmount(&path) {
            Ok(()) => format!("{} is gone; unmounted {}", mount.source, path.display()),
            Err(why) => {
                format!("{} is gone; cannot unmount {}: {why}", mount.source, path.display())
            }
        });
    }
    said
}

/// Whether `name`, which just came, is a partition of a disk that was
/// there before, in `known`: one made by partitioning the disk again.
fn repartitioned(name: &str, known: &BTreeSet<String>) -> bool {
    let disk = probe::disk_of(name);
    // An unlocked device is new because somebody unlocked it.
    probe::under(name).is_none() && disk != name && known.contains(disk)
}

/// The drives in `now` whose count moved since `known`: one new to `now`
/// has not moved.
fn moved(known: &BTreeMap<String, u64>, now: &BTreeMap<String, u64>) -> BTreeSet<String> {
    let moved = |(drive, count): (&String, &u64)| known.get(drive).is_some_and(|was| was != count);
    now.iter().filter(|&entry| moved(entry)).map(|(drive, _)| drive.clone()).collect()
}

/// The drives of `now` whose medium went in or came out since `known`, and
/// the disks that others have come in the place of, under their names.
fn swapped(known: &Present, now: &Present) -> BTreeSet<String> {
    let mut swapped = moved(&known.changes, &now.changes);
    swapped.extend(moved(&known.disks, &now.disks));
    swapped
}

/// The optical drives of `now` whose eject button was pressed since
/// `known`.
fn pressed(known: &Present, now: &Present) -> BTreeSet<String> {
    moved(&known.requests, &now.requests)
}

/// Unmounts the volumes of the disc in the optical drive `drive`, whose
/// eject button was pressed while the disc was locked in, and ejects it,
/// as eject(1) does (ADR 0432): what volumed says of it. A volume that
/// cannot be unmounted keeps the disc in.
fn eject_pressed(drive: &str) -> String {
    let pressed = format!("the eject button of {drive} was pressed");
    let mut unmounted = Vec::new();
    let mounts = volume_mounts().unwrap_or_default();
    for mount in mounts.iter().filter(|mount| of_disk(drive, &mount.source)) {
        let path = df::mount_path(mount);
        if let Err(why) = unmount(&path) {
            let path = path.display();
            return format!("{pressed}, but {path} cannot be unmounted: {why}; the disc stays in");
        }
        unmounted.push(path.display().to_string());
    }
    let said = if unmounted.is_empty() {
        pressed
    } else {
        format!("{pressed}; unmounted {}", unmounted.join(", "))
    };
    match eject::eject(drive) {
        Ok(()) => said,
        Err(why) => format!("{said}, but cannot eject the disc: {why}"),
    }
}

/// What volumed says of `drive`, whose medium went in or came out, or which
/// is another disk than the one that had its name.
fn swap_note(drive: &str) -> String {
    let empty = probe::block_text(drive, "size").as_deref() == Some("0");
    disc_note(drive, empty, probe::block_text(drive, "disc").as_deref()).unwrap_or_else(|| {
        if empty {
            format!("{drive} has no medium in it now")
        } else if probe::block_text(drive, "removable").as_deref() != Some("1") {
            format!("{drive} was plugged in again")
        } else {
            format!("a medium went in {drive}")
        }
    })
}

/// What volumed says of the optical drive `drive`, `empty` or not, whose
/// disc went in or came out, as its `/kernel/block/<drive>/disc` says
/// what is in it (ADR 0431): `none`, a disc's kind and what it holds
/// (`dvd-rom data`, `cd-rom audio`, `dvd+r blank`), or `unreadable`.
/// `None` for another drive.
fn disc_note(drive: &str, empty: bool, disc: Option<&str>) -> Option<String> {
    let disc = disc?.trim();
    let (kind, holds) = disc.split_once(' ').unwrap_or((disc, ""));
    Some(match (kind, holds) {
        ("none", _) => format!("{drive} has no disc in it now"),
        ("unreadable", _) => format!("a disc went in {drive}, but it cannot be read"),
        (_, "audio") => {
            format!("a music CD went in {drive}; its tracks are not files, and it is not mounted")
        }
        (kind, "blank") => format!("a blank disc ({kind}) went in {drive}; nothing to mount"),
        (kind, _) if !empty => format!("a disc ({kind}) went in {drive}"),
        // A disc of data the kernel could not set up: its log says why.
        (kind, _) => format!("a disc ({kind}) went in {drive}, but it is not used"),
    })
}

/// Watches `/kernel/block`, and who is at the screen, for good.
fn watch() -> Result<i32, Fail> {
    let mut out = io::stdout().lock();
    let mut said = Vec::new();
    let mut changes = DeviceChanges::open(|line| said.push(line.to_string()));
    let mut at_screen = AtScreen::open(|line| said.push(line.to_string()));
    for line in said {
        writeln!(out, "{line}")?;
    }
    // Before the first look, so that what changes during it ends the
    // first wait.
    changes.note();
    let mut drives = BTreeMap::new();
    let mut known = present(&mut drives);
    if let Err(err) = links::refresh() {
        writeln!(out, "cannot make the links of /devices/disk: {}", util::strip_os_error(&err))?;
    }
    writeln!(out, "watching for volumes; {} disks and partitions now", known.names.len())?;
    // Who was there at the last look; `None` before the first.
    let mut before = None;
    let mut desk = Desk::default();
    loop {
        // Who is there at the start, as after volumed was restarted, comes
        // too: what Spark mounted at boot becomes theirs.
        let person = at_screen.read();
        if before != Some(person) && (before.is_none() || person.is_some()) {
            for line in give(person) {
                writeln!(out, "{line}")?;
            }
            // Whose each is stands in the list. Those there at the start
            // are told of to nobody.
            desk.look(&[]);
        }
        before = Some(person);
        // A volume that was mounted or unmounted is a change too: the
        // look after it is what tells a later one, when a medium has
        // gone, that the volume was of that medium.
        if changes.wait_or(at_screen.changes()) {
            changes.settle(SETTLE, SETTLE_AT_MOST);
            known = look(&mut out, &mut desk, &mut drives, &known, person)?;
        }
    }
}

/// Looks at the disks and partitions as they are, and does what those that
/// came or went since `known` ask for, with `person` at the screen: a line
/// to `out` for each, and a notice on `desk` where one is due. What there
/// is, for the look after it.
fn look(
    out: &mut impl Write,
    desk: &mut Desk,
    drives: &mut BTreeMap<String, bool>,
    known: &Present,
    person: Option<u32>,
) -> io::Result<Present> {
    let mut now = present(drives);
    // What was on a drive whose medium changed is gone, and what is on it
    // now came, though the names be the same.
    let swapped = swapped(known, &now);
    let on_swapped = |name: &String| swapped.iter().any(|drive| of_disk(drive, name));
    // Nothing is gone while every disk and partition is still there and no
    // drive's medium changed: the mounts are not read then.
    let mounts = if swapped.is_empty() && known.names.is_subset(&now.names) {
        Vec::new()
    } else {
        volume_mounts().unwrap_or_default()
    };
    for line in unmount_gone(&gone(&mounts, known, &now, &swapped)) {
        writeln!(out, "{line}")?;
    }
    for drive in &swapped {
        writeln!(out, "{}", swap_note(drive))?;
        // It may be another kind of drive than the one that had its name.
        drives.remove(drive);
    }
    desk.changed(&now.names, &swapped);
    let came: Vec<&String> = now
        .names
        .iter()
        .filter(|name| !known.names.contains(*name) || on_swapped(name))
        .filter(|name| is_volume(name, &now.names))
        // The system's own are Spark's and the system's to mount: a disk
        // that joins its mirror comes unlocked while the system runs.
        .filter(|name| !place::holds_the_root(name))
        .collect();
    // A volume that came and is mounted already, as floppy(1) mounts the
    // disk it formats, is left as it is.
    let mounts = if came.is_empty() { Vec::new() } else { volume_mounts().unwrap_or_default() };
    let mut made = Vec::new();
    for name in came {
        if let Some(mount) = mounts.iter().find(|mount| mount.source == *name) {
            writeln!(out, "{name} is mounted at {} already", df::mount_path(mount).display())?;
            continue;
        }
        if !on_swapped(name) && repartitioned(name, &known.names) {
            let disk = probe::disk_of(name);
            writeln!(out, "{name} is new on {disk}, which was partitioned again; left unmounted")?;
            continue;
        }
        let mounted = mount_volume(name, |number| owner_of(name, number, person));
        writeln!(out, "{}", mounted.said)?;
        if let Some(why) = mounted.unreadable
            && drives::is_carried(name)
        {
            desk.cannot_read(name, &why);
        }
        made.extend(mounted.at.map(|at| (name.clone(), at)));
    }
    // What volumed mounted is of the medium this look's counts say, or of
    // a later one: the next look that finds the drive's count moved takes
    // it as gone, as it does what this look listed.
    let places: Vec<PathBuf> = made.iter().map(|(_, at)| at.clone()).collect();
    now.mounted.extend(made);
    if now.names != known.names || !swapped.is_empty() {
        links::refresh_quietly();
    }
    // The eject button: the disc's volumes are unmounted and it is
    // ejected; the next look finds the drive empty.
    for drive in pressed(known, &now) {
        writeln!(out, "{}", eject_pressed(&drive))?;
    }
    desk.look(&places);
    Ok(now)
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let mut once = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(long) if long == "list" => once = true,
            other => return Err(args.unknown(&other)),
        }
    }
    if !once {
        return watch();
    }
    let mounts = volume_mounts().map_err(|e| util::failed(&"/processes/mounts", e))?;
    let mut out = io::stdout().lock();
    for mount in &mounts {
        let ro = if mount.read_only { " (read-only)" } else { "" };
        let whose = mount.owner.map_or_default(|owner| format!(" ({}'s)", account(owner)));
        let path = df::mount_path(mount).display().to_string();
        writeln!(out, "{path}  /devices/{}  {}{ro}{whose}", mount.source, mount.kind)?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_say_the_room_and_offer_only_what_can_be_done() {
        let at = "/volumes/HOLIDAY";
        let room = |available| Some(Space { size: 32_010_000_000, available, ..Space::default() });
        let disc = ready(Kind::Disc, "HOLIDAY", at, room(0));
        assert_eq!((disc.app.as_deref(), &*disc.body), (Some("Disc"), "32 GB"));
        assert_eq!(ready(Kind::Usb, "HOLIDAY", at, None).body, "");
        let notice = ready(Kind::Usb, "HOLIDAY", at, room(12_000_000_000));
        assert_eq!(notice.title, "HOLIDAY is ready");
        assert_eq!(notice.body, "12 GB free of 32 GB");
        assert_eq!(notice.key.as_deref(), Some("volume/HOLIDAY"));
        assert_eq!(notice.app.as_deref(), Some("USB"));
        assert_eq!(notice.open.as_deref(), Some("open"));
        let does: Vec<_> = notice.actions.iter().filter_map(|a| a.does.clone()).collect();
        assert_eq!(
            does,
            [Does::OpenFolder("/volumes/HOLIDAY".into()), Does::Eject("HOLIDAY".into())]
        );
        assert!(unreadable("sdb", "No.").actions.is_empty());
        assert_eq!(size_words(1_500_000_000), "1.5 GB");
        assert_eq!(size_words(999), "999 bytes");
    }

    #[test]
    fn a_volume_comes_back_to_the_empty_folder_that_umount_left() {
        let volumes = std::env::temp_dir().join(format!("volumes-{}", std::process::id()));
        std::fs::create_dir_all(volumes.join("DATA")).unwrap();
        std::fs::create_dir_all(volumes.join("USED/photos")).unwrap();
        assert!(!is_taken(&volumes, "DATA"));
        assert!(!volumes.join("DATA").exists(), "the mount makes its own");
        assert!(!is_taken(&volumes, "NEVER"));
        assert!(is_taken(&volumes, "USED"));
        std::fs::remove_dir_all(volumes).unwrap();
    }

    #[test]
    fn places_come_from_labels() {
        let free = |_: &str| false;
        assert_eq!(place_for(Some("DUKOVO"), "sdb1", free), "DUKOVO");
        assert_eq!(place_for(Some("  My Stick "), "sdb1", free), "My Stick");
        assert_eq!(place_for(Some("a/b"), "sdb1", free), "a_b");
        assert_eq!(place_for(None, "sdb1", free), "sdb1");
        assert_eq!(place_for(Some(".."), "sdb1", free), "sdb1");
        assert_eq!(place_for(Some("DUKOVO"), "sdc", |at| at == "DUKOVO"), "DUKOVO-sdc");
    }

    #[test]
    fn a_volume_with_an_owner_or_that_keeps_owners_is_given_to_nobody_else() {
        let kept = KINDS.iter().filter(|(kind, _)| keeps_no_owners(kind));
        assert_eq!(kept.map(|(_, said)| *said).collect::<Vec<_>>(), ["FAT", "exFAT", "NTFS"]);
        let mount = |kind: &str, owner| Mount {
            source: "sdb1".into(),
            path: "/volumes/STICK".into(),
            kind: kind.into(),
            read_only: false,
            label: None,
            owner,
            unwritten: false,
        };
        assert_eq!(heir_of(&mount("fat", Some(1000)), Some(1001)), None);
        assert_eq!(heir_of(&mount("fat", Some(EVERYONE)), Some(1000)), None);
        assert_eq!(heir_of(&mount("ext4", None), Some(1000)), None);
        // A disk that says not that it is on USB, as those inside the
        // machine, is nobody's either.
        assert_eq!(owner_of("no-such-disk", None, Some(1000)), None);
    }

    #[test]
    fn the_log_names_an_owner_or_gives_their_number() {
        let passwd = "root:x:0:0::/root:/bin/sh\nalice:x:1000:1000:Alice:/users/alice:/bin/sh\n";
        assert_eq!(name_in(passwd, 1000), "alice");
        assert_eq!(name_in(passwd, 1001), "user 1001");
    }

    #[test]
    fn a_label_hides_and_turns_round_no_words_and_fits_a_notice() {
        let free = |_: &str| false;
        assert_eq!(place_for(Some("GPJ.\u{202e}PHOTOS"), "sdb1", free), "GPJ._PHOTOS");
        assert_eq!(place_for(Some("a\u{200b}b\u{2028}c\n"), "sdb1", free), "a_b_c");
        assert_eq!(place_for(Some("Ferien-Fotos \u{2600}\u{fe0f}"), "sdb1", free).len(), 19);
        let long = place_for(Some(&"\u{e9}".repeat(200)), "nvme0n1p10", |at| !at.contains('-'));
        assert_eq!(ready(Kind::Usb, &long, &format!("/volumes/{long}"), None).check(), Ok(()));
        assert_eq!(too_soon(&gone_mount(&long)).unwrap().check(), Ok(()));
    }

    /// The mount of a disk that went with something unwritten.
    fn gone_mount(at: &str) -> Mount {
        let line = format!("sdb1 /volumes/{at} fat rw label=x unwritten\n");
        crate::proc::parse_mounts(line.as_bytes()).remove(0)
    }

    #[test]
    fn a_disk_pulled_out_is_told_of_only_when_it_had_not_seen_all() {
        let notice = too_soon(&gone_mount("HOLIDAY")).unwrap();
        assert_eq!(notice.title, "HOLIDAY was pulled out too soon");
        let written = Mount { unwritten: false, ..gone_mount("HOLIDAY") };
        assert_eq!(too_soon(&written), None);
        // A label is no such word.
        let named = crate::proc::parse_mounts(b"sdb1 /volumes/x fat rw label=unwritten\n");
        assert!(!named[0].unwritten);
    }

    #[test]
    fn a_disk_has_its_partitions() {
        assert!(of_disk("sdb", "sdb"));
        assert!(of_disk("sdb", "sdb1"));
        assert!(of_disk("mmcblk0", "mmcblk0p2"));
        assert!(!of_disk("sdb", "sdc1"));
        assert!(!of_disk("sdb", "sdb1-unlocked"));
        assert!(of_disk("cd1", "cd1"));
        assert!(!of_disk("cd1", "cd10"));
        assert!(!of_disk("nvme0n1", "nvme0n10"));
        assert!(of_disk("nvme0n1", "nvme0n1p10"));
    }

    #[test]
    fn only_drives_whose_count_moved_are_swapped() {
        let counts = |pairs: &[(&str, u64)]| Present {
            changes: pairs.iter().map(|&(d, c)| (d.to_string(), c)).collect(),
            ..Present::default()
        };
        let known = counts(&[("sdb", 0), ("sdc", 2)]);
        let now = counts(&[("sdb", 1), ("sdc", 2), ("sdd", 0)]);
        assert_eq!(swapped(&known, &now), BTreeSet::from(["sdb".to_string()]));
        assert!(pressed(&known, &now).is_empty());
        let disks = |numbers: Present| Present { disks: numbers.changes, ..Present::default() };
        assert_eq!(swapped(&disks(known), &disks(now)), BTreeSet::from(["sdb".to_string()]));
    }

    #[test]
    fn a_swapped_drive_loses_only_what_the_last_look_had_mounted() {
        let mount = |source: &str, at: &str| Mount {
            source: source.to_string(),
            path: format!("/volumes/{at}").into(),
            kind: "fat".to_string(),
            read_only: false,
            label: None,
            owner: None,
            unwritten: false,
        };
        let names = |list: &[&str]| list.iter().map(ToString::to_string).collect();
        let known = Present {
            names: names(&["fd0", "sdb", "sdb1", "sdc", "sdc1", "vda", "vda2"]),
            mounted: [mount("sdc1", "OLDCARD"), mount("vda2", "DATA")]
                .iter()
                .map(mount_key)
                .collect(),
            ..Present::default()
        };
        let now =
            Present { names: names(&["fd0", "sdc", "sdc1", "vda", "vda2"]), ..Present::default() };
        let mounts = [
            // Its stick was pulled out: gone, though mounted since.
            mount("sdb1", "STICK"),
            // Mounted at the last look, and its card has been swapped.
            mount("sdc1", "OLDCARD"),
            // Mounted since the disk went in, as floppy(1) mounts the disk
            // it formats: of the disk in the drive now.
            mount("fd0", "LABFMT"),
            // On no drive whose medium changed.
            mount("vda2", "DATA"),
        ];
        let swapped = names(&["fd0", "sdc"]);
        let gone: Vec<PathBuf> =
            gone(&mounts, &known, &now, &swapped).into_iter().map(df::mount_path).collect();
        assert_eq!(gone, [PathBuf::from("/volumes/STICK"), PathBuf::from("/volumes/OLDCARD")]);
    }

    #[test]
    fn only_drives_whose_button_count_moved_were_pressed() {
        let counts = |pairs: &[(&str, u64)]| Present {
            requests: pairs.iter().map(|&(d, c)| (d.to_string(), c)).collect(),
            ..Present::default()
        };
        let known = counts(&[("cd0", 0), ("cd1", 3)]);
        let now = counts(&[("cd0", 0), ("cd1", 4), ("cd2", 1)]);
        assert_eq!(pressed(&known, &now), BTreeSet::from(["cd1".to_string()]));
        assert!(swapped(&known, &now).is_empty());
    }

    #[test]
    fn a_drive_says_what_disc_went_in() {
        let note = |empty, disc| disc_note("cd0", empty, disc);
        assert_eq!(note(true, None), None);
        assert_eq!(note(true, Some("none\n")).unwrap(), "cd0 has no disc in it now");
        assert_eq!(note(false, Some("dvd-rom data")).unwrap(), "a disc (dvd-rom) went in cd0");
        assert!(note(true, Some("cd-rom audio")).unwrap().starts_with("a music CD went in cd0"));
        assert_eq!(
            note(true, Some("dvd+r blank")).unwrap(),
            "a blank disc (dvd+r) went in cd0; nothing to mount"
        );
        assert!(note(true, Some("unreadable")).unwrap().contains("cannot be read"));
        assert!(note(true, Some("bd-rom data")).unwrap().ends_with("but it is not used"));
    }

    #[test]
    fn partitions_new_on_a_disk_there_before_are_repartitioned() {
        let known: BTreeSet<String> = ["vda", "vda1", "nvme0n1"].map(String::from).into();
        assert!(repartitioned("vda2", &known));
        assert!(repartitioned("nvme0n1p1", &known));
        assert!(!repartitioned("sdb1", &known));
        assert!(!repartitioned("sdb", &known));
    }
}
