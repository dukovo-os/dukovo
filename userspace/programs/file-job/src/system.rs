// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The computer's own files.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{FileExt, fchown};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use acl::{ACCESS, DEFAULT};
use file_inside::unpack::Unpacking;
use file_types::marks;
use file_work::archive::Unpack;
use file_work::names::Names;
use file_work::plan::{Moment, Seen};
use file_work::said::NotKept;
use sysapi::dir::Dir;
use sysapi::fs::Time;
use sysapi::mounts::Mount;

use crate::files::{
    Ahead, Dress, Drive, Facts, Files, Held, Kind, Lists, ListsFrom, Marks, NewRights, stores_in,
};
use crate::why::error;

/// How much is read ahead at once.
const READ_AHEAD: usize = 1 << 20;
/// The largest file FAT holds: its sizes have 32 bits.
const FAT_FILE_MAX: u64 = (1 << 32) - 1;

/// For how long the list of a drive's top counts at the most while the time of
/// its last change is the same: another drive may have its number since.
const LISTED_FOR: Duration = Duration::from_secs(2);

/// The folders of versions at the top of a drive ([`Files::stores`]).
#[derive(Clone, Debug)]
struct Listed {
    names: Vec<String>,
    /// When something of the top was changed last before that.
    changed: Moment,
    at: Instant,
}

/// Those of the drives that apps have files on, by the numbers of their tops:
/// each way of an app to a file asks for them.
static STORES: Mutex<BTreeMap<(u64, u64), Listed>> = Mutex::new(BTreeMap::new());

/// The files of the computer this runs on.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Files for System {
    type Folder = Dir;
    type File = File;

    fn top(&self) -> io::Result<Dir> {
        Dir::open("/")
    }

    fn enter(&self, folder: &Dir, name: &str) -> io::Result<Dir> {
        folder.dir_at(name)
    }

    fn names(&self, folder: &Dir) -> io::Result<Vec<String>> {
        let names = folder.entries()?;
        Ok(names.into_iter().filter_map(|name| name.into_string().ok()).collect())
    }

    fn kinds(&self, folder: &Dir) -> io::Result<Vec<(String, Option<Kind>)>> {
        let entries = folder.typed_entries()?.into_iter();
        let named = |(name, mode): (OsString, Option<libc::mode_t>)| {
            Some((name.into_string().ok()?, mode.map(kind)))
        };
        Ok(entries.filter_map(named).collect())
    }

    fn facts(&self, folder: &Dir, name: &str) -> io::Result<Option<Facts>> {
        Ok(folder.stat_at(name)?.as_ref().map(facts))
    }

    fn facts_of(&self, held: Held<'_, System>) -> io::Result<Facts> {
        sysapi::dir::stat(fd(held)).as_ref().map(facts).map_err(|e| error(errno(e)))
    }

    fn real(&self, path: &str) -> io::Result<String> {
        let path = std::fs::canonicalize(path)?.into_os_string();
        path.into_string().map_err(|_| error(libc::EILSEQ))
    }

    fn umask(&self) -> u32 {
        // Its type is not this one on every target.
        sysapi::process::current_umask() as u32
    }

    fn drive(&self, path: &str) -> Drive {
        let mut drive = drive_of(&file_work::mounts::mounts(), path, &block);
        if drive.removable {
            drive.number = std::fs::read_to_string(file_work::drives::PATH)
                .ok()
                .and_then(|list| number_at(&list, &drive.top));
        }
        drive
    }

    fn disks(&self, folders: &[String]) -> BTreeSet<String> {
        let mounts = file_work::mounts::mounts();
        let disk =
            |path: &String| Some(disk_of(&mount_of(&mounts, path)?.source, &block).to_owned());
        folders.iter().filter_map(disk).collect()
    }

    fn tops(&self) -> Vec<String> {
        let mounts = file_work::mounts::mounts();
        let here = |mount: &Mount| {
            let is_disk = block(disk_of(&mount.source, &block), "size").is_some();
            let top = mount.path.to_str().filter(|_| is_disk && !mount.read_only)?;
            Some(top.to_owned())
        };
        let tops: BTreeSet<String> = mounts.iter().filter_map(here).collect();
        tops.into_iter().collect()
    }

    fn stores(&self, top: &Dir) -> io::Result<Vec<String>> {
        let facts = self.facts_of(Held::Folder(top))?;
        let is_so = |listed: &Listed| {
            listed.changed == facts.seen.changed && listed.at.elapsed() < LISTED_FOR
        };
        let known = STORES.lock().unwrap_or_else(PoisonError::into_inner).get(&facts.id()).cloned();
        if let Some(listed) = known.filter(is_so) {
            return Ok(listed.names);
        }
        let at = Instant::now();
        let names = stores_in(self, top)?;
        let listed = Listed { names: names.clone(), changed: facts.seen.changed, at };
        let mut stores = STORES.lock().unwrap_or_else(PoisonError::into_inner);
        stores.retain(|_, listed| listed.at.elapsed() < LISTED_FOR);
        stores.insert(facts.id(), listed);
        Ok(names)
    }

    fn room(&self, folder: &Dir) -> Option<u64> {
        let stats = folder.statvfs().ok()?;
        // A filesystem that has no size of its own says 0 blocks.
        (stats.f_blocks > 0).then(|| stats.f_bavail.saturating_mul(stats.f_frsize))
    }

    fn write_out(&self, folder: &Dir) -> io::Result<()> {
        folder.sync_filesystem()
    }

    fn save(&self, file: &File) -> io::Result<()> {
        file.sync_all()
    }

    fn make_folder(&self, folder: &Dir, name: &str, mode: u32) -> io::Result<()> {
        folder.make(name, mode)
    }

    fn make_link(&self, folder: &Dir, name: &str, target: &str) -> io::Result<()> {
        folder.symlink(target, name)
    }

    fn target(&self, folder: &Dir, name: &str) -> io::Result<String> {
        let target = folder.read_link(name)?.ok_or_else(|| error(libc::EINVAL))?;
        target.into_string().map_err(|_| error(libc::EILSEQ))
    }

    fn add_name(&self, folder: &Dir, name: &str, to: &Dir, new: &str) -> io::Result<()> {
        folder.link_to(name, to, new)
    }

    fn rename(&self, folder: &Dir, name: &str, to: &Dir, new: &str) -> io::Result<()> {
        folder.move_new(name, to, new)
    }

    fn replace(&self, folder: &Dir, new: &str, name: &str) -> io::Result<()> {
        folder.move_to(new, folder, name)
    }

    fn remove(&self, folder: &Dir, name: &str) -> io::Result<()> {
        folder.unlink(name)
    }

    fn remove_folder(&self, folder: &Dir, name: &str) -> io::Result<()> {
        folder.remove_dir(name)
    }

    fn open(&self, folder: &Dir, name: &str) -> io::Result<File> {
        folder.open_at(name, false).map(File::from)
    }

    fn create(&self, folder: &Dir, name: &str, mode: u32) -> io::Result<File> {
        folder.create_new(name, mode).map(File::from)
    }

    fn append(&self, folder: &Dir, name: &str, lines: &[u8]) -> io::Result<()> {
        let mut file = File::from(folder.open_to_append(name, 0o600)?);
        let size = file.metadata()?.len();
        let mut last = *b"\n";
        if size > 0 {
            file.read_exact_at(&mut last, size - 1)?;
        }
        // At once, as another job may add to it too.
        let lines = if last == *b"\n" { lines } else { &[b"\n", lines].concat() };
        file.write_all(lines)?;
        file.sync_all()?;
        if size == 0 { folder.sync() } else { Ok(()) }
    }

    fn read(&self, file: &File, at: u64, to: &mut [u8]) -> io::Result<usize> {
        loop {
            match file.read_at(to, at) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                read => return read,
            }
        }
    }

    fn read_ahead(&self, next: &[Ahead<'_, System>], most: u64, enough: &AtomicBool) {
        let mut buffer = vec![0; READ_AHEAD];
        let mut left = most;
        for &Ahead { folder, name, mut at } in next {
            if !matches!(self.facts(folder, name), Ok(Some(facts)) if facts.kind == Kind::File) {
                continue;
            }
            let Ok(file) = self.open(folder, name) else { continue };
            loop {
                if left == 0 || enough.load(Ordering::Relaxed) {
                    return;
                }
                let piece = usize::try_from(left).unwrap_or(READ_AHEAD).min(READ_AHEAD);
                let Ok(read @ 1..) = self.read(&file, at, &mut buffer[..piece]) else { break };
                at += read as u64;
                left = left.saturating_sub(read as u64);
            }
        }
    }

    fn write(&self, file: &File, at: u64, bytes: &[u8]) -> io::Result<()> {
        file.write_all_at(bytes, at)
    }

    fn set_size(&self, file: &File, size: u64) -> io::Result<()> {
        file.set_len(size)
    }

    fn forget(&self, file: &File) -> io::Result<()> {
        sysapi::fs::forget_pages(file)
    }

    fn share_data(&self, from: &File, to: &File) -> io::Result<()> {
        sysapi::fs::clone_data(to, from)
    }

    fn dress(
        &self,
        from: Option<Held<'_, System>>,
        to: Held<'_, System>,
        dress: &Dress,
    ) -> io::Result<Vec<NotKept>> {
        let mut not_kept = Vec::new();
        let to = fd(to);
        if let Some((uid, gid)) = dress.owner {
            kept(fchown(to, Some(uid), Some(gid)), NotKept::Rights, &mut not_kept)?;
        }
        if let Some(from) = from.map(fd) {
            if dress.lists == ListsFrom::SourceAlone {
                for list in [ACCESS, DEFAULT] {
                    kept(sysapi::fs::set_xattr_of(to, list, None), NotKept::Rights, &mut not_kept)?;
                }
            }
            let is_list = |name: &OsStr| name == ACCESS || name == DEFAULT;
            let is_note = |name: &OsStr| name.as_encoded_bytes().starts_with(b"user.");
            let lists = dress.lists != ListsFrom::Folder;
            let is_copied = |name: &OsStr| is_note(name) || lists && is_list(name);
            let copied = sysapi::fs::copy_xattrs_or(from, to, is_copied, |name, e| {
                let what = if is_list(name) { NotKept::Rights } else { NotKept::Notes };
                kept(as_too_large(e), what, &mut not_kept)
            });
            kept(copied, NotKept::Notes, &mut not_kept)?;
        }
        kept(sysapi::fs::set_mode(to, dress.mode), NotKept::Rights, &mut not_kept)?;
        let (accessed, modified) = (time(dress.accessed), time(dress.modified));
        kept(sysapi::fs::set_times_of(to, accessed, modified), NotKept::Times, &mut not_kept)?;
        Ok(not_kept)
    }

    fn become_like(&self, from: &File, to: &File) -> io::Result<()> {
        let stat = sysapi::dir::stat(from)?;
        fchown(to, Some(stat.st_uid), Some(stat.st_gid))?;
        // A new owner takes the bits away that have a program run as its
        // owner, and an access list sets the middle ones: in this order all
        // of it stands in the end.
        sysapi::fs::copy_xattrs(from, to, |_| true)?;
        sysapi::fs::set_mode(to, stat.st_mode & 0o7777)?;
        let list = |file| if_any(sysapi::fs::xattr_of(file, ACCESS));
        if list(from)? == list(to)? { Ok(()) } else { Err(error(libc::EOPNOTSUPP)) }
    }

    fn sync(&self, held: Held<'_, System>) -> io::Result<()> {
        match held {
            Held::File(file) => file.sync_all(),
            Held::Folder(folder) => folder.sync(),
        }
    }

    fn dress_link(&self, folder: &Dir, name: &str, dress: &Dress) -> io::Result<Vec<NotKept>> {
        let mut not_kept = Vec::new();
        if let Some((uid, gid)) = dress.owner {
            kept(folder.set_owner_at(name, uid, gid), NotKept::Rights, &mut not_kept)?;
        }
        let (accessed, modified) = (time(dress.accessed), time(dress.modified));
        kept(folder.set_times_at(name, accessed, modified), NotKept::Times, &mut not_kept)?;
        Ok(not_kept)
    }

    fn inherited(&self, folder: &Dir) -> io::Result<Option<Vec<u8>>> {
        if_any(sysapi::fs::xattr_of(folder, DEFAULT))
    }

    fn marks(&self, file: &File) -> io::Result<Marks> {
        let mut marks = Marks::new();
        for mark in [marks::URL, marks::ZONE] {
            match sysapi::fs::xattr_of(file, mark) {
                Ok(value) => marks.push((mark, value)),
                Err(e) if matches!(errno(&e), libc::ENODATA | libc::EOPNOTSUPP) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(marks)
    }

    fn mark(&self, file: &File, marks: &Marks) -> io::Result<()> {
        for (mark, value) in marks {
            match sysapi::fs::set_xattr_of(file, mark, Some(value)) {
                Err(e) if errno(&e) == libc::EOPNOTSUPP => return Ok(()),
                set => set?,
            }
        }
        Ok(())
    }

    fn lists(&self, folder: &Dir, name: &str) -> io::Result<Lists> {
        let list = |attribute| if_any(folder.xattr_at(name, attribute));
        Ok(Lists { access: list(ACCESS)?, inherited: list(DEFAULT)? })
    }

    fn set_rights(
        &self,
        folder: &Dir,
        name: &str,
        id: (u64, u64),
        rights: &NewRights,
    ) -> io::Result<()> {
        // By a descriptor, so that all of it is done to the file that was
        // looked at and not to one that took its name since. A file has to
        // be open to write for that (ADR 0213), which the person may not do
        // with one of their own that only can be read: that goes by its
        // name, with their own rights and no more.
        let held = match folder.stat_at(name)?.map(|st| facts(&st).kind) {
            None => return Err(error(libc::ENOENT)),
            Some(Kind::Folder) => folder.open_at(name, true),
            Some(Kind::File) => folder.open_writable(name),
            Some(Kind::Link | Kind::Special) => return Err(error(libc::EOPNOTSUPP)),
        };
        let held: Option<OwnedFd> = match held {
            Ok(held) => Some(held),
            Err(e) if errno(&e) == libc::EACCES && sysapi::process::euid() != 0 => None,
            Err(e) => return Err(e),
        };
        let is_it = match &held {
            Some(held) => Some(sysapi::dir::stat(held)?),
            None => folder.stat_at(name)?,
        };
        if is_it.map(|st| facts(&st).id()) != Some(id) {
            return Err(error(libc::ESTALE));
        }
        let NewRights { owner, group, mode, lists } = rights;
        if owner.is_some() || group.is_some() {
            match &held {
                Some(held) => fchown(held, *owner, *group)?,
                None => {
                    let same = u32::MAX;
                    folder.set_owner_at(name, owner.unwrap_or(same), group.unwrap_or(same))?;
                }
            }
        }
        let set_mode = || match &held {
            Some(held) => sysapi::fs::set_mode(held, *mode),
            None => folder.set_mode_at(name, *mode),
        };
        let set_list = |attribute, list: &Option<Vec<u8>>| match &held {
            Some(held) => sysapi::fs::set_xattr_of(held, attribute, list.as_deref()),
            None => folder.set_xattr_at(name, attribute, list.as_deref()),
        };
        // The middle bits of a mode are what everyone in a list can have at
        // most, and without one what the group has: nobody is to have more
        // than either says, however short.
        if lists.access.is_some() {
            set_list(ACCESS, &lists.access)?;
            set_mode()?;
        } else {
            set_mode()?;
            set_list(ACCESS, &None)?;
        }
        set_list(DEFAULT, &lists.inherited)
    }

    fn unpack(&self, file: &File, name: &str, how: Unpack) -> io::Result<Unpacking> {
        Unpacking::start(file, name, how)
    }

    fn now(&self) -> Moment {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        // A clock from before 1970 gives every file the first moment.
        let now = now.unwrap_or_default();
        Moment(i64::try_from(now.as_secs()).unwrap_or(i64::MAX), now.subsec_nanos())
    }

    fn wall_clock(&self) -> String {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let seconds = now.map_or(0, |now| i64::try_from(now.as_secs()).unwrap_or(0));
        sysapi::time::format(seconds, "%Y-%m-%dT%H:%M:%S", false).unwrap_or_default()
    }

    fn worked(&self) -> Duration {
        Duration::from_nanos(sysapi::time::thread_cpu_ns())
    }

    fn random(&self) -> u32 {
        // Without random numbers the time does: a name that is taken is
        // found out when the file is made.
        sysapi::random::bytes().map_or_else(
            |_| sysapi::time::monotonic_ns() as u32,
            |bytes: [u8; 4]| u32::from_ne_bytes(bytes),
        )
    }
}

fn fd(held: Held<'_, System>) -> BorrowedFd<'_> {
    match held {
        Held::File(file) => file.as_fd(),
        Held::Folder(folder) => folder.as_fd(),
    }
}

fn errno(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(libc::EIO)
}

/// The value of an attribute, where the file has it and its drive keeps any.
fn if_any(value: io::Result<Vec<u8>>) -> io::Result<Option<Vec<u8>>> {
    match value {
        Ok(value) => Ok(Some(value)),
        Err(e) if matches!(errno(&e), libc::ENODATA | libc::EOPNOTSUPP) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The error of an attribute that a drive did not take: one that is too large
/// for it is refused. ext4 and Btrfs say then that they are full, and what
/// is written next says so if they are.
fn as_too_large(e: io::Error) -> io::Result<()> {
    match errno(&e) {
        libc::ENOSPC | libc::E2BIG | libc::ERANGE => Err(error(libc::EOPNOTSUPP)),
        _ => Err(e),
    }
}

/// Takes a `done` that the drive or the person's rights do not allow as
/// `what` not being kept; any other error is one.
fn kept(done: io::Result<()>, what: NotKept, not_kept: &mut Vec<NotKept>) -> io::Result<()> {
    let Err(e) = done else { return Ok(()) };
    let refused = matches!(
        e.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput
    );
    if !refused {
        return Err(e);
    }
    if !not_kept.contains(&what) {
        not_kept.push(what);
    }
    Ok(())
}

fn time(moment: Moment) -> Time {
    // The kernel keeps no time before 1970.
    if moment.0 < 0 {
        return Time::At { seconds: 0, nanoseconds: 0 };
    }
    Time::At { seconds: moment.0, nanoseconds: moment.1 }
}

fn kind(mode: libc::mode_t) -> Kind {
    match mode & libc::S_IFMT {
        libc::S_IFREG => Kind::File,
        libc::S_IFDIR => Kind::Folder,
        libc::S_IFLNK => Kind::Link,
        _ => Kind::Special,
    }
}

fn facts(st: &libc::stat) -> Facts {
    let moment = |seconds, nanoseconds| Moment(seconds, u32::try_from(nanoseconds).unwrap_or(0));
    let kind = kind(st.st_mode);
    Facts {
        seen: Seen {
            dev: st.st_dev,
            ino: st.st_ino,
            folder: kind == Kind::Folder,
            size: u64::try_from(st.st_size).unwrap_or(0),
            modified: moment(st.st_mtime, st.st_mtime_nsec),
            changed: moment(st.st_ctime, st.st_ctime_nsec),
        },
        kind,
        links: st.st_nlink,
        held: u64::try_from(st.st_blocks).unwrap_or(0) * 512,
        mode: st.st_mode & 0o7777,
        owner: (st.st_uid, st.st_gid),
        accessed: moment(st.st_atime, st.st_atime_nsec),
    }
}

/// What the kernel says of the block device `disk`.
fn block(disk: &str, what: &str) -> Option<String> {
    let text = std::fs::read_to_string(format!("/kernel/block/{disk}/{what}")).ok()?;
    Some(text.trim_end().to_owned())
}

/// The mount that `path` is on. The last of those on one folder is the one
/// that shows.
fn mount_of<'a>(mounts: &'a [Mount], path: &str) -> Option<&'a Mount> {
    let here = |mount: &&Mount| mount.path.to_str().is_some_and(|at| file_work::is_in(path, at));
    mounts.iter().filter(here).max_by_key(|mount| mount.path.len())
}

/// The disk that `source` is on, by what `block` says of it.
fn disk_of<'a>(source: &'a str, block: &dyn Fn(&str, &str) -> Option<String>) -> &'a str {
    let part = source.strip_suffix("-unlocked").unwrap_or(source);
    if block(part, "partition").is_some() { sysapi::mounts::disk_of(part) } else { part }
}

/// The drive that `path` is on, by the `mounts` and what `block` says of a
/// disk.
fn drive_of(mounts: &[Mount], path: &str, block: &dyn Fn(&str, &str) -> Option<String>) -> Drive {
    let Some(mount) = mount_of(mounts, path) else { return Drive::default() };
    let kind = mount.kind.as_str();
    let disk = disk_of(&mount.source, block);
    let says = |what, value: &str| block(disk, what).as_deref() == Some(value);
    Drive {
        source: mount.source.clone(),
        top: mount.path.to_string_lossy().into_owned(),
        clones: kind == "btrfs",
        removable: says("transport", "usb") || says("removable", "1"),
        remote: kind == "fuse",
        spins: says("queue/rotational", "1"),
        names: if matches!(kind, "fat" | "exfat" | "ntfs") { Names::Windows } else { Names::Any },
        file_max: (kind == "fat").then_some(FAT_FILE_MAX),
        number: None,
    }
}

/// The own number of the drive that is attached at `top`, by the text of
/// volumed's `list`.
fn number_at(list: &str, top: &str) -> Option<String> {
    let list = file_work::drives::List::read(list).ok()?;
    list.drives.into_iter().find(|drive| drive.place.as_deref() == Some(top))?.number
}

#[cfg(test)]
mod tests;
