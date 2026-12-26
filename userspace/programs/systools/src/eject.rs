// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! eject(1): unmounts a volume at `/volumes`, writing out what it holds
//! first, so that its disk can be pulled out (ADR 0163), as util-linux's
//! eject does with a mount point or a device. A disk's name unmounts each
//! of its partitions'. A USB disk is pulled out whole, so a volume of it
//! takes the disk's others along (ADR 1209).
//!
//! On a drive whose medium comes and goes, such as a card reader's slot
//! (ADR 0430), it unmounts every volume of the medium, as util-linux's
//! eject unmounts every partition of the disk, and then ejects the
//! medium (radix-block(2)'s EJECT): a tray opens, and a card can be taken
//! out. The drive stays, empty. A drive's name ejects it with nothing
//! mounted from it too.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use file_work::drives::{Ask, Drive, User};
use radix_abi::block;
use radix_abi::errors::{File as FileError, Kernel};

use crate::args::{Arg, Args};
use crate::blockdev;
use crate::df;
use crate::drives;
use crate::drives::ask::{asks_for, have_done};
use crate::probe;
use crate::proc::{self, Mount};
use crate::sys;
use crate::util::{self, Fail, usage};
use crate::volumed;

/// The volumes `what` names: a label or name under `/volumes`, a path
/// there, or a disk or partition by its name or its path in `/devices`.
pub fn named<'a>(mounts: &'a [Mount], what: &str) -> Vec<&'a Mount> {
    named_on(mounts, what, disk_of)
}

/// The same, where `disk_of` gives the disk that each device is on.
fn named_on<'a>(mounts: &'a [Mount], what: &str, disk_of: impl Fn(&str) -> &str) -> Vec<&'a Mount> {
    let device = what.strip_prefix("/devices/").unwrap_or(what);
    let path =
        if what.starts_with('/') { PathBuf::from(what) } else { Path::new("/volumes").join(what) };
    let by_path: Vec<&Mount> = mounts.iter().filter(|m| df::mount_path(m) == path).collect();
    if !by_path.is_empty() {
        return by_path;
    }
    mounts.iter().filter(|m| m.source == device || disk_of(&m.source) == device).collect()
}

/// The disk that the disk, partition or unlocked BitLocker volume `name`
/// is on: `sdb` for `sdb1` and `sdb1-unlocked`.
pub(crate) fn disk_of(name: &str) -> &str {
    let name = name.strip_suffix("-unlocked").unwrap_or(name);
    match probe::block_text(name, "partition") {
        Some(_) => probe::disk_of(name),
        None => name,
    }
}

/// Whether the disk `name` is a drive whose medium comes and goes.
fn is_drive(name: &str) -> bool {
    probe::block_text(name, "removable").as_deref() == Some("1")
}

/// Whether the disk `name` is taken out with all that is on it: the medium
/// of a drive, or a disk on USB, few of which say that they come and go.
fn goes_whole(name: &str) -> bool {
    is_drive(name) || probe::block_text(name, "transport").as_deref() == Some("usb")
}

/// Where `disk` is mounted by `mounts` besides `/volumes`, if it is, as the
/// disk that the system runs from is at `/system`: ejecting its volumes makes
/// it no safer to pull out.
fn elsewhere(mounts: &[Mount], disk: &str, disk_of: impl Fn(&str) -> &str) -> Option<PathBuf> {
    let its = mounts.iter().filter(|mount| disk_of(&mount.source) == disk);
    its.map(df::mount_path).find(|path| !path.starts_with("/volumes"))
}

/// Adds to the volumes `chosen` of `mounts` the others of their disks, as
/// `disk_of` has it, that go `whole`.
fn with_their_disks<'a>(
    mounts: &'a [Mount],
    chosen: &mut Vec<&'a Mount>,
    disk_of: impl Fn(&str) -> &str,
    whole: impl Fn(&str) -> bool,
) {
    let named: Vec<&str> = chosen.iter().map(|mount| disk_of(&mount.source)).collect();
    let along = mounts.iter().filter(|mount| {
        let disk = disk_of(&mount.source);
        named.contains(&disk) && whole(disk)
    });
    for mount in along {
        if !chosen.iter().any(|chose| std::ptr::eq(*chose, mount)) {
            chosen.push(mount);
        }
    }
}

/// Ejects the medium of the drive `disk`, as volumed(8) does too when an
/// optical drive's eject button is pressed.
pub fn eject(disk: &str) -> Result<(), String> {
    let device = File::open(format!("/devices/{disk}")).map_err(|e| util::strip_os_error(&e))?;
    match blockdev::control(&device, block::EJECT, &mut []) {
        Ok(()) => Ok(()),
        Err(status) if FileError::from_status(status) == Some(FileError::InUse) => {
            Err("it, or a partition of it, is in use outside /volumes".into())
        }
        // Not a drive after all: there is nothing to eject.
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotSupported) => Ok(()),
        Err(status) => Err(util::strip_os_error(&sys::io_error(status))),
    }
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (mut verbose, mut what) = (false, None::<String>);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('v') => verbose = true,
            Arg::Long(long) if long == "verbose" => verbose = true,
            Arg::Operand(operand) if what.is_none() => {
                what = Some(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let Some(what) = what else { return Err(usage("no volume given".into())) };
    if let Some(drive) = asks_for(&what) {
        have_done(&Ask::Eject { name: drive.clone() }, &drive)?;
        if verbose {
            println!("eject: {drive} can be pulled out");
        }
        return Ok(0);
    }
    let mut out = io::stdout().lock();
    take_out(&what, &mut |line| {
        if verbose {
            // Nothing is lost when a line of what is done cannot be shown.
            let _ = writeln!(out, "eject: {line}");
        }
    })
    .map_err(|(_, why)| util::fail(why))?;
    Ok(0)
}

/// Unmounts the volumes `what` names, with the others of a disk that goes
/// whole, and ejects the media of those on drives, telling `said` of each
/// step: the places it unmounted. An error has the place of the volume that
/// could not be unmounted, if that is what failed.
fn take_out(
    what: &str,
    said: &mut dyn FnMut(String),
) -> Result<Vec<PathBuf>, (Option<PathBuf>, String)> {
    let unread = |e| (None, format!("/processes/mounts: {}", util::strip_os_error(&e)));
    let everywhere = proc::mounts().map_err(unread)?;
    let mounts = volumed::volumes_of(&everywhere);
    let mut chosen = named(&mounts, what);
    let mut disks: Vec<&str> = chosen.iter().map(|mount| disk_of(&mount.source)).collect();
    // A drive named with nothing of it mounted is ejected all the same.
    let device = what.strip_prefix("/devices/").unwrap_or(what);
    if chosen.is_empty() && is_drive(device) {
        disks.push(device);
    }
    if disks.is_empty() {
        return Err((None, format!("{what}: no volume at /volumes")));
    }
    disks.sort_unstable();
    disks.dedup();
    let drives: Vec<&str> = disks.into_iter().filter(|disk| is_drive(disk)).collect();
    // The volumes of a disk that is in use elsewhere are not all of it: it is
    // not pulled out, and those that nobody named stay.
    let whole = |disk: &str| goes_whole(disk) && elsewhere(&everywhere, disk, disk_of).is_none();
    with_their_disks(&mounts, &mut chosen, disk_of, whole);
    let mut unmounted = Vec::new();
    for mount in chosen {
        let path = df::mount_path(mount);
        said(format!("unmounting {} (/devices/{})", path.display(), mount.source));
        if let Err(why) = volumed::unmount(&path) {
            let why = format!("{}: cannot unmount: {why}", path.display());
            return Err((Some(path), why));
        }
        unmounted.push(path);
    }
    for drive in drives {
        said(format!("ejecting the medium of /devices/{drive}"));
        eject(drive).map_err(|why| (None, format!("{drive}: cannot eject: {why}")))?;
    }
    Ok(unmounted)
}

/// The programs that have something beneath one of `places` open, or work in
/// a folder there: by the app's name where `app` knows one, else the
/// process's. Each name is there once, and they are in its order.
pub(crate) fn users(places: &[PathBuf], app: impl Fn(u64) -> Option<String>) -> Vec<User> {
    let beneath = |path: &Option<std::ffi::OsString>| {
        path.as_ref().is_some_and(|path| places.iter().any(|at| Path::new(path).starts_with(at)))
    };
    let mut users: Vec<User> = proc::processes()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            beneath(&p.directory)
                || proc::files(p.number).unwrap_or_default().iter().any(|h| beneath(&h.path))
        })
        .map(|p| User { name: app(p.number).unwrap_or(p.name), process: p.number as u32 })
        .collect();
    users.sort_by(|one, other| one.name.cmp(&other.name));
    users.dedup_by(|one, other| one.name == other.name);
    users
}

/// That the programs `users` still use the volume `volume`: the first two,
/// and how many more.
pub(crate) fn still_use(users: &[User], volume: &str) -> String {
    let titled: Vec<String> = users
        .iter()
        .map(|user| {
            let mut letters = user.name.chars().filter(|c| !c.is_control());
            letters.next().map_or_default(|c| c.to_uppercase().chain(letters).collect())
        })
        .collect();
    match titled.as_slice() {
        [one] => format!("{one} still uses {volume}."),
        [one, two] => format!("{one} and {two} still use {volume}."),
        [one, two, more @ ..] => {
            format!("{one}, {two} and {} more still use {volume}.", more.len())
        }
        [] => format!("{volume} is still in use."),
    }
}

/// Why a volume cannot be pulled out yet.
pub(crate) enum Unpulled {
    /// `volume`, which is it or another of its disk, is still in use by the
    /// programs `users`.
    Busy { volume: String, users: Vec<User> },
    /// Another reason, in words.
    Other(String),
}

impl Unpulled {
    /// What to say.
    pub(crate) fn words(self) -> String {
        match self {
            Unpulled::Busy { volume, users } => still_use(&users, &volume),
            Unpulled::Other(why) => why,
        }
    }
}

/// The name of the volume at `place`.
fn name_at(place: &Path) -> String {
    place.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Ejects the volume `name` of volumed's list, for the desktop (ADR
/// 1209), and the others of its disk, whose names it returns. `app` gives a
/// process's app's name, if it is one's.
pub(crate) fn for_desktop(
    name: &str,
    app: impl Fn(u64) -> Option<String>,
) -> Result<Vec<String>, Unpulled> {
    let listed = drives::listed().unwrap_or_default();
    let Some(drive) = listed.carried().find(|drive| drive.called() == name) else {
        return Err(Unpulled::Other("there is no such volume to pull out".to_string()));
    };
    whole(drive, app)
}

/// Makes the disk that `drive` is on safe to pull out: unmounts each of its
/// volumes, and ejects its medium if it comes and goes. Returns the names of
/// the others. While a program uses one of them, none is unmounted. `app`
/// gives a process's app's name, if it is one's.
pub(crate) fn whole(
    drive: &Drive,
    app: impl Fn(u64) -> Option<String>,
) -> Result<Vec<String>, Unpulled> {
    let disk = disk_of(&drive.device);
    let everywhere = proc::mounts().map_err(|err| Unpulled::Other(util::strip_os_error(&err)))?;
    if let Some(at) = elsewhere(&everywhere, disk, disk_of) {
        let (name, at) = (drive.called(), at.display());
        return Err(Unpulled::Other(format!("The disk of {name} is in use at {at} too.")));
    }
    let volumes = volumed::volumes_of(&everywhere);
    let on_it = volumes.iter().filter(|mount| disk_of(&mount.source) == disk);
    let mut places: Vec<PathBuf> = on_it.map(df::mount_path).collect();
    // A locked disk, or one that nothing can read, has none.
    if places.is_empty() && !is_drive(disk) {
        return Ok(Vec::new());
    }
    // The person hears first of the one they asked for.
    places.sort_by_key(|place| name_at(place) != drive.called());
    let busy = |place: &PathBuf| {
        let users = users(std::slice::from_ref(place), &app);
        let volume = name_at(place);
        (!users.is_empty()).then_some(Unpulled::Busy { volume, users })
    };
    if let Some(busy) = places.iter().find_map(busy) {
        return Err(busy);
    }
    let names = places.iter().map(|place| name_at(place));
    let others = names.filter(|name| name != drive.called()).collect();
    // A program can have opened something since.
    take_out(&format!("/devices/{disk}"), &mut |_| {})
        .map(|_| others)
        .map_err(|(place, why)| place.as_ref().and_then(busy).unwrap_or(Unpulled::Other(why)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_takes_the_others_of_a_disk_that_goes_whole_along() {
        let mounts = proc::parse_mounts(
            b"sda3 / btrfs rw\nsdb1 /volumes/BACKUP exfat rw\nsdb2 /volumes/MEDIA exfat rw\n\
              sdc1 /volumes/OTHER exfat rw\nsdd1 /volumes/INSIDE exfat rw\n\
              sdd2 /volumes/BESIDE exfat rw\n",
        );
        let ejected = |what: &str| {
            let mut chosen = named_on(&mounts, what, probe::disk_of);
            let on_usb = |disk: &str| ["sdb", "sdc"].contains(&disk);
            with_their_disks(&mounts, &mut chosen, probe::disk_of, on_usb);
            chosen.iter().map(|mount| name_at(&df::mount_path(mount))).collect::<Vec<_>>()
        };
        assert_eq!(ejected("MEDIA"), ["MEDIA", "BACKUP"]);
        assert_eq!(ejected("sdb"), ["BACKUP", "MEDIA"]);
        assert_eq!(ejected("OTHER"), ["OTHER"]);
        // A disk that stays in the machine loses only what is asked for.
        assert_eq!(ejected("INSIDE"), ["INSIDE"]);
    }

    #[test]
    fn a_disk_in_use_elsewhere_is_known() {
        let mounts = proc::parse_mounts(
            b"sda3 /volumes/sda3 btrfs rw\nsda3 /system btrfs ro\nsda4 /volumes/DATA exfat rw\n\
              sdb1 /volumes/STICK exfat rw\n",
        );
        let at = |disk: &str| elsewhere(&mounts, disk, probe::disk_of);
        assert_eq!(at("sda"), Some(PathBuf::from("/system")));
        assert_eq!((at("sdb"), at("sdc")), (None, None));
    }

    #[test]
    fn a_volume_in_use_names_two_programs_and_counts_the_rest() {
        let say = |names: &[&str]| {
            let user = |name: &&str| User { name: name.to_string(), process: 1 };
            still_use(&names.iter().map(user).collect::<Vec<_>>(), "HOLIDAY")
        };
        assert_eq!(say(&["terminal"]), "Terminal still uses HOLIDAY.");
        assert_eq!(say(&["cat", "terminal"]), "Cat and Terminal still use HOLIDAY.");
        assert_eq!(say(&["a", "b", "c", "d", "e"]), "A, B and 3 more still use HOLIDAY.");
        assert_eq!(say(&[]), "HOLIDAY is still in use.");
    }
}
