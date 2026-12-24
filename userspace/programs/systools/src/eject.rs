// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! eject(1): unmounts a volume at `/volumes`, writing out what it holds
//! first, so that its disk can be pulled out (ADR 0163), as util-linux's
//! eject does with a mount point or a device. A disk's name unmounts each
//! of its partitions'.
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

use file_work::drives::{Ask, User};
use radix_abi::block;
use radix_abi::errors::{File as FileError, Kernel};

use crate::args::{Arg, Args};
use crate::blockdev;
use crate::df;
use crate::drives::ask::{asks_for, have_done};
use crate::probe;
use crate::proc::{self, Mount};
use crate::sys;
use crate::util::{self, Fail, usage};
use crate::volumed;

/// The volumes `what` names: a label or name under `/volumes`, a path
/// there, or a disk or partition by its name or its path in `/devices`.
pub fn named<'a>(mounts: &'a [Mount], what: &str) -> Vec<&'a Mount> {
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

/// Unmounts the volumes `what` names, and ejects the media of those on
/// drives, telling `said` of each step. An error has the place of the
/// volume that could not be unmounted, if that is what failed.
fn take_out(what: &str, said: &mut dyn FnMut(String)) -> Result<(), (Option<PathBuf>, String)> {
    let mounts = volumed::volume_mounts()
        .map_err(|e| (None, format!("/processes/mounts: {}", util::strip_os_error(&e))))?;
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
    // A drive's medium goes whole: every volume on it is unmounted.
    for mount in &mounts {
        let on_drive = drives.contains(&disk_of(&mount.source));
        if on_drive && !chosen.iter().any(|chose| std::ptr::eq(*chose, mount)) {
            chosen.push(mount);
        }
    }
    for mount in chosen {
        let path = df::mount_path(mount);
        said(format!("unmounting {} (/devices/{})", path.display(), mount.source));
        if let Err(why) = volumed::unmount(&path) {
            let why = format!("{}: cannot unmount: {why}", path.display());
            return Err((Some(path), why));
        }
    }
    for drive in drives {
        said(format!("ejecting the medium of /devices/{drive}"));
        eject(drive).map_err(|why| (None, format!("{drive}: cannot eject: {why}")))?;
    }
    Ok(())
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
    /// These programs still use it.
    Busy(Vec<User>),
    /// Another reason, in words.
    Other(String),
}

impl Unpulled {
    /// What to say of the volume `name`.
    pub(crate) fn words(self, name: &str) -> String {
        match self {
            Unpulled::Busy(programs) => still_use(&programs, name),
            Unpulled::Other(why) => why,
        }
    }
}

/// Ejects the volume `name` of volumed's list, for the desktop (ADR
/// 1209). `app` gives a process's app's name, if it is one's.
pub(crate) fn for_desktop(name: &str, app: impl Fn(u64) -> Option<String>) -> Result<(), Unpulled> {
    let listed = std::fs::read_to_string(volumes::PATH)
        .ok()
        .and_then(|text| volumes::read(&text).ok())
        .unwrap_or_default();
    let volume = listed.iter().find(|volume| volume.name == name).map(|v| PathBuf::from(v.place()));
    let mounts = volumed::volume_mounts().map_err(|e| Unpulled::Other(util::strip_os_error(&e)))?;
    let is_it = |mount: &&Mount| volume.as_ref() == Some(&df::mount_path(mount));
    let Some(mount) = mounts.iter().find(is_it) else {
        return Err(Unpulled::Other("there is no such volume to pull out".to_string()));
    };
    whole(&mount.source, app)
}

/// Makes the disk that the disk, partition or unlocked volume `device` is on
/// safe to pull out: unmounts each of its volumes, and ejects its medium if
/// it comes and goes. While a program uses one of them, none is unmounted.
/// `app` gives a process's app's name, if it is one's.
pub(crate) fn whole(device: &str, app: impl Fn(u64) -> Option<String>) -> Result<(), Unpulled> {
    let disk = disk_of(device);
    let mounts = volumed::volume_mounts().map_err(|e| Unpulled::Other(util::strip_os_error(&e)))?;
    let on_it = mounts.iter().filter(|mount| disk_of(&mount.source) == disk);
    let places: Vec<PathBuf> = on_it.map(df::mount_path).collect();
    // A locked disk, or one that nothing can read, has none.
    if places.is_empty() && !is_drive(disk) {
        return Ok(());
    }
    let users = |places: &[PathBuf]| users(places, &app);
    match users(&places) {
        busy if !busy.is_empty() => return Err(Unpulled::Busy(busy)),
        _ => {}
    }
    // A program can have opened something since.
    take_out(&format!("/devices/{disk}"), &mut |_| {}).map_err(|(busy, why)| match busy {
        Some(place) => match users(&[place]) {
            none if none.is_empty() => Unpulled::Other(why),
            busy => Unpulled::Busy(busy),
        },
        None => Unpulled::Other(why),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
