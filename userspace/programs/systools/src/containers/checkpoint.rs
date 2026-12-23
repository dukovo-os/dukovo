// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checkpoint files (ADR 1156): the checkpoints folder a container's state
//! is saved to and restored from, the work folder a file passes through on
//! the way, and the checks a file meets before Podman restores from it.
//!
//! A checkpoint file holds the container's memory, with any password or
//! key in it, and a restore makes whatever container its `config.dump`
//! and `spec.dump` describe. So Podman is only given paths in the caller's
//! own folder, mode 0700, reached from `/` with no link at any part, which
//! no other account can change. A file Podman writes gets its name with
//! `linkat`, which never replaces one. A file to restore is written anew
//! into the work folder from what was read of it ([`archive`]), so that
//! what is checked ([`dumps`]) is what Podman reads.

use std::collections::BTreeMap;
use std::fs::{File, Permissions};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use sysapi::dir::Dir;
use sysapi::fs::{Lock, lock};

use super::change::Checkpoint;
use super::dumps::Allowed;
use super::podman::Podman;
use super::record::Inspected;
use super::rules::{self, Caller};
use super::{archive, dumps, output, resources, stop};
use crate::hull::assemble::layout::ROOT_CHECKPOINTS;
use crate::util::{self, Fail, fail};

/// A person's checkpoints folder, in their home folder.
const OWN: &str = "checkpoints";

/// The work folder, in the checkpoints folder: on its file system, so that
/// a file made there gets its name in the checkpoints folder by a link,
/// and as private as it is. Whoever uses it holds a lock on it, by which a
/// file of a command that was killed is told from one in use: a lock goes
/// with its process, where a process's number is given out again.
const WORK: &str = ".work";

/// The time in a checkpoint file's name, in UTC.
const STAMP: &str = "%Y%m%d-%H%M%S";

/// How many names a second apart a checkpoint tries when one is taken.
const NAME_TRIES: u32 = 3;

/// A CTR-111 failure.
fn refused(why: impl std::fmt::Display) -> Fail {
    fail(format!("{why} (CTR-111)"))
}

/// What a failed step on `path` says.
fn trouble(path: &str, error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(libc::ELOOP) => format!("{path} is a symbolic link"),
        Some(libc::ENOTDIR) => format!("{path} is not a folder"),
        Some(libc::ENOENT) => format!("{path} is not there"),
        _ => format!("{path}: {}", util::strip_os_error(error)),
    }
}

/// The caller's checkpoints folder and its work folder, open.
struct Folder {
    /// Its clean path.
    path: String,
    dir: Dir,
    /// Held with a lock for as long as it is open ([`WORK`]).
    work: Dir,
}

impl Folder {
    /// The path of the caller's checkpoints folder: `~/checkpoints`, or
    /// `/shared/checkpoints` for root.
    fn path_for(caller: &Caller) -> Result<String, Fail> {
        match (caller.is_root(), caller.home.as_deref()) {
            (true, _) => Ok(ROOT_CHECKPOINTS.to_string()),
            (false, Some(home)) => Ok(format!("{}/{OWN}", home.trim_end_matches('/'))),
            (false, None) => Err(refused("your account has no home folder")),
        }
    }

    /// The caller's checkpoints folder, made when missing.
    fn of(caller: &Caller) -> Result<Folder, Fail> {
        Folder::open(&Folder::path_for(caller)?, caller.uid)
    }

    /// The folder at `path` and its work folder, each made when missing,
    /// each `owner`'s with mode 0700, reached from `/` with no link at any
    /// part. What commands that were killed left in the work folder goes.
    fn open(path: &str, owner: u32) -> Result<Folder, Fail> {
        let (clean, parent) = above(path)?;
        let dir = own_folder(&parent, name_of(&clean), owner, &clean)?;
        let work_path = format!("{clean}/{WORK}");
        let work = own_folder(&dir, WORK, owner, &work_path)?;
        hold_work(&work).map_err(|error| refused(trouble(&work_path, &error)))?;
        Ok(Folder { path: clean, dir, work })
    }

    /// The path of `name` in the work folder.
    fn work_path(&self, name: &str) -> String {
        format!("{}/{WORK}/{name}", self.path)
    }
}

/// Takes a lock on the work folder `work`, one of any number, once the files
/// in it are removed if nobody else has one. A command makes its files only
/// after it has its lock, so none in use is ever removed.
fn hold_work(work: &Dir) -> io::Result<()> {
    match lock(work, Lock::Exclusive, false) {
        Ok(()) => {
            for name in work.names()? {
                // One that stays, as a folder somebody made there does,
                // only takes room.
                let _ = work.unlink(&name);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
        Err(error) => return Err(error),
    }
    lock(work, Lock::Shared, true)
}

/// The clean form of `path`, and the folder above it, reached from `/` with
/// no link at any part.
fn above(path: &str) -> Result<(String, Dir), Fail> {
    let clean = rules::clean_path(path)
        .ok_or_else(|| refused(format!("{path} is not a clean full path")))?;
    let mut parent = Dir::open("/").map_err(|error| refused(trouble("/", &error)))?;
    let mut at = String::new();
    let parts = clean.rsplit_once('/').map_or("", |(above, _)| above);
    for part in parts.split('/').filter(|part| !part.is_empty()) {
        at = format!("{at}/{part}");
        parent = rules::folder_at(&parent, part).map_err(|error| refused(trouble(&at, &error)))?;
    }
    Ok((clean, parent))
}

/// The last part of the clean path `path`.
fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The folder `name` in `parent`, at `path`, made mode 0700 when it is
/// missing: refused unless it is `owner`'s, mode 0700.
fn own_folder(parent: &Dir, name: &str, owner: u32, path: &str) -> Result<Dir, Fail> {
    match parent.make(name, 0o700) {
        Ok(()) => {}
        Err(error) if error.raw_os_error() == Some(libc::EEXIST) => {}
        Err(error) => return Err(refused(format!("cannot make {}", trouble(path, &error)))),
    }
    let dir = rules::folder_at(parent, name).map_err(|error| refused(trouble(path, &error)))?;
    is_own(&dir, owner, path)?;
    Ok(dir)
}

/// Refuses the folder `dir`, at `path`, unless it is `owner`'s, mode 0700.
fn is_own(dir: &Dir, owner: u32, path: &str) -> Result<(), Fail> {
    let status = dir.stat().map_err(|error| refused(trouble(path, &error)))?;
    if status.st_uid != owner {
        let theirs = util::user_name(status.st_uid);
        return Err(refused(format!("{path} belongs to {theirs}, not to the caller")));
    }
    let mode = status.st_mode & 0o7777;
    if mode != 0o700 {
        return Err(refused(format!("{path} has mode {mode:04o}: run chmod 700 {path}")));
    }
    Ok(())
}

/// A file in the work folder, removed when it goes.
struct WorkFile<'a> {
    folder: &'a Folder,
    name: String,
}

impl<'a> WorkFile<'a> {
    /// The work file `name`, with nothing left at it by a killed command
    /// that had this process's number, while others use the folder.
    fn new(folder: &'a Folder, name: String) -> Result<WorkFile<'a>, Fail> {
        match folder.work.unlink(&name) {
            Ok(()) => {}
            Err(error) if error.raw_os_error() == Some(libc::ENOENT) => {}
            Err(error) => return Err(refused(trouble(&folder.work_path(&name), &error))),
        }
        Ok(WorkFile { folder, name })
    }

    fn path(&self) -> String {
        self.folder.work_path(&self.name)
    }
}

impl Drop for WorkFile<'_> {
    fn drop(&mut self) {
        let _ = self.folder.work.unlink(&self.name);
    }
}

/// The file at `path`, opened without following a link: refused unless it
/// is a regular file of `owner`'s.
fn own_file(file: io::Result<OwnedFd>, owner: u32, path: &str) -> Result<File, Fail> {
    let file = File::from(file.map_err(|error| refused(trouble(path, &error)))?);
    let status = sysapi::dir::stat(&file).map_err(|error| refused(trouble(path, &error)))?;
    if status.st_mode & libc::S_IFMT != libc::S_IFREG {
        return Err(refused(format!("{path} is not a regular file")));
    }
    if status.st_uid != owner {
        let theirs = util::user_name(status.st_uid);
        return Err(refused(format!("{path} belongs to {theirs}, not to the caller")));
    }
    Ok(file)
}

/// Seconds since 1970, now.
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

/// Checkpoints the caller's `container` to a file in their checkpoints
/// folder, `NAME-YYYYMMDD-HHMMSS.tar.gz` with mode 0600, and gives its path.
/// The folder is checked first, so a refused one leaves the container as
/// it was. Once Podman has written the file it gets its name whatever
/// signal came meanwhile, as the container may have ended with its state
/// nowhere else.
///
/// # Errors
///
/// CTR-111 for the folder or file, else Podman's failure.
pub fn save(
    podman: &Podman,
    caller: &Caller,
    inspected: &Inspected,
    options: Checkpoint,
) -> Result<String, Fail> {
    let container = inspected.name.trim_start_matches('/');
    rules::check_name("container", container)?;
    stop::hold()?;
    let folder = Folder::of(caller)?;
    let work = WorkFile::new(&folder, format!("{container}-{}.tar.gz", std::process::id()))?;
    let path = work.path();
    let mut args = vec!["container", "checkpoint", "--export", &path, "--compress", "gzip"];
    if options.leave_running {
        args.push("--leave-running");
    }
    if options.tcp_established {
        args.push("--tcp-established");
    }
    args.push(&inspected.id);
    podman.output(&args)?;
    // Podman made it as the caller, mode 0600; the descriptor, open for
    // writing as a change of mode needs (ADR 0213), makes sure.
    let file = own_file(folder.work.open_writable(&work.name), caller.uid, &path)?;
    file.set_permissions(Permissions::from_mode(0o600))
        .map_err(|error| refused(trouble(&path, &error)))?;
    for tries_left in (0..NAME_TRIES).rev() {
        let name = format!("{container}-{}.tar.gz", util::time_text(now(), STAMP, true));
        match folder.work.link_to(&work.name, &folder.dir, &name) {
            Ok(()) => return Ok(format!("{}/{name}", folder.path)),
            Err(error) if error.raw_os_error() == Some(libc::EEXIST) && tries_left > 0 => {
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(error) => {
                return Err(refused(format!(
                    "cannot name the checkpoint: {}",
                    trouble(&name, &error)
                )));
            }
        }
    }
    unreachable!("the last try returns")
}

/// A checkpoint file, as `checkpoints` lists it.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Listed {
    /// Its name.
    file: String,
    path: String,
    /// Bytes.
    size: u64,
    /// When it was last written.
    made: String,
}

/// `containers checkpoints`: the files in the caller's checkpoints folder,
/// newest first. A folder that is missing has none, and is not made.
///
/// # Errors
///
/// CTR-111 for the folder.
pub fn list(caller: &Caller, json: bool) -> Result<(), Fail> {
    let files = files_in(&Folder::path_for(caller)?, caller.uid)?;
    output::answer(json, &files, || {
        let rows: Vec<Vec<String>> = files
            .iter()
            .map(|file| vec![file.file.clone(), util::human(file.size, false), file.made.clone()])
            .collect();
        output::table(&["FILE", "SIZE", "MADE"], &rows)
    })
}

/// The regular files of `owner`'s in the folder at `path`, newest first.
fn files_in(path: &str, owner: u32) -> Result<Vec<Listed>, Fail> {
    let (path, parent) = above(path)?;
    let dir = match rules::folder_at(&parent, name_of(&path)) {
        Ok(dir) => dir,
        Err(error) if error.raw_os_error() == Some(libc::ENOENT) => return Ok(Vec::new()),
        Err(error) => return Err(refused(trouble(&path, &error))),
    };
    is_own(&dir, owner, &path)?;
    let failed = |error: io::Error| refused(trouble(&path, &error));
    let mut files = Vec::new();
    for file in dir.names().map_err(failed)? {
        // One that went meanwhile is no longer in the folder.
        let Some(status) = dir.stat_at(&file).map_err(failed)? else { continue };
        if status.st_mode & libc::S_IFMT == libc::S_IFREG && status.st_uid == owner {
            files.push((status.st_mtime, file, status.st_size));
        }
    }
    files.sort_by(|a, b| (b.0, &a.1).cmp(&(a.0, &b.1)));
    let listed = |(written, file, size): (i64, String, i64)| Listed {
        path: format!("{path}/{file}"),
        file,
        size: u64::try_from(size).unwrap_or_default(),
        made: util::time_text(written, "%Y-%m-%dT%H:%M:%SZ", true),
    };
    Ok(files.into_iter().map(listed).collect())
}

/// The name in the checkpoints folder at `folder` of `file`: a name alone,
/// or a path directly in that folder.
fn name_in<'a>(folder: &str, file: &'a str) -> Result<&'a str, Fail> {
    let not_in = || refused(format!("{file} is not a file directly in {folder}"));
    let name = match file.rsplit_once('/') {
        None => file,
        Some((above, name)) if rules::clean_path(above).as_deref() == Some(folder) => name,
        Some(_) => return Err(not_in()),
    };
    match name {
        "" | "." | ".." | WORK => Err(not_in()),
        name => Ok(name),
    }
}

/// Restores a container from the checkpoint file `file` in the caller's
/// checkpoints folder, under the name `name` if one is given, once its
/// dumps pass [`dumps::check`]. Podman takes away the container and the
/// volumes that a failed restore made (`ports/podman/patches`).
///
/// # Errors
///
/// CTR-111 for the folder or file, CTR-106 for a volume that is there
/// already, else Podman's failure.
pub fn restore(
    podman: &Podman,
    caller: &Caller,
    file: &str,
    name: Option<&str>,
    tcp_established: bool,
) -> Result<(), Fail> {
    if let Some(name) = name {
        rules::check_name("container", name)?;
    }
    stop::hold()?;
    let folder = Folder::of(caller)?;
    let entry = name_in(&folder.path, file)?;
    let source = own_file(folder.dir.open_at(entry, false), caller.uid, file)?;
    let work = WorkFile::new(&folder, format!("restore-{}.tar", std::process::id()))?;
    let path = work.path();
    let copy = folder.work.create_new(&work.name, 0o600);
    let copy = File::from(copy.map_err(|error| refused(trouble(&path, &error)))?);
    let not_restored = |why: String| refused(format!("{file} is not restored: {why}"));
    let own = (caller.uid, sysapi::process::gid());
    let read = archive::copy(stop::Until::new(source, stop::asked), copy, own);
    stop::check()?;
    let read = read.map_err(not_restored)?;
    let config = &read.config;
    let secrets = match &config["secret_env"] {
        Value::Null => BTreeMap::new(),
        _ => resources::secret_ids(podman)?,
    };
    let allowed = Allowed {
        own: (!caller.is_root()).then_some(own),
        source: &|path| rules::source_rule(caller, path),
        secrets: &secrets,
    };
    dumps::check(&read, &allowed).map_err(not_restored)?;
    volumes_are_new(podman, &config["namedVolumes"])?;
    stop::check()?;
    let mut args = vec!["container", "restore", "--import", &path];
    if let Some(name) = name {
        args.extend(["--name", name]);
    }
    if tcp_established {
        args.push("--tcp-established");
    }
    podman.output(&args).map(drop)
}

/// Refuses a file whose `namedVolumes` are `named` if the store has one of
/// them, whose content the file's would have to replace. Podman looks again,
/// with a message that names a flag `containers` has not.
fn volumes_are_new(podman: &Podman, named: &Value) -> Result<(), Fail> {
    let volumes = named.as_array().into_iter().flatten();
    for name in volumes.filter_map(|volume| volume["volumeName"].as_str()) {
        if podman.has("volume", name)? {
            return Err(fail(format!(
                "the volume {name} exists already, and the file has a {name} of its own (CTR-106)"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;

    use super::*;

    fn scratch(name: &str) -> String {
        let path =
            std::env::temp_dir().join(format!("containers-ck-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path.to_str().unwrap().to_string()
    }

    fn own() -> u32 {
        sysapi::process::euid()
    }

    #[test]
    fn the_checkpoints_of_the_folder_are_listed_newest_first() {
        let home = scratch("listed");
        let path = format!("{home}/{OWN}");
        assert_eq!(files_in(&path, own()).unwrap().len(), 0, "no folder has no checkpoints");
        drop(Folder::open(&path, own()).unwrap());
        for (file, written) in [("web-1.tar.zst", 100), ("web-2.tar.zst", 300), ("db.tar.zst", 100)]
        {
            let made = File::create(format!("{path}/{file}")).unwrap();
            made.set_len(written).unwrap();
            made.set_modified(UNIX_EPOCH + Duration::from_secs(written)).unwrap();
        }
        std::os::unix::fs::symlink("/etc/passwd", format!("{path}/link")).unwrap();
        let listed = files_in(&path, own()).unwrap();
        let shown: Vec<(&str, u64)> =
            listed.iter().map(|one| (one.file.as_str(), one.size)).collect();
        assert_eq!(
            shown,
            [("web-2.tar.zst", 300), ("db.tar.zst", 100), ("web-1.tar.zst", 100)],
            "neither the work folder nor a link is a checkpoint"
        );
        assert_eq!(listed[0].path, format!("{path}/web-2.tar.zst"));
        assert_eq!(listed[0].made, "1970-01-01T00:05:00Z");
        let other = files_in(&path, own() + 1).err().unwrap().message;
        assert!(other.contains("not to the caller"), "{other}");
    }

    #[test]
    fn the_folder_is_made_private_and_must_stay_so() {
        let home = scratch("folder");
        let path = format!("{home}/{OWN}");
        let folder = Folder::open(&path, own()).unwrap();
        for made in [&path, &format!("{path}/{WORK}")] {
            assert_eq!(std::fs::metadata(made).unwrap().mode() & 0o7777, 0o700, "{made}");
        }
        assert_eq!(folder.work_path("x"), format!("{path}/{WORK}/x"));
        std::fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
        let open = Folder::open(&path, own()).err().unwrap().message;
        assert!(
            open.contains("has mode 0755: run chmod 700") && open.ends_with("(CTR-111)"),
            "{open}"
        );
        std::fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
        let other = Folder::open(&path, own() + 1).err().unwrap().message;
        assert!(other.contains("not to the caller") && other.ends_with("(CTR-111)"), "{other}");
        std::fs::remove_dir_all(&path).unwrap();
        std::os::unix::fs::symlink(&home, &path).unwrap();
        let linked = Folder::open(&path, own()).err().unwrap().message;
        assert!(linked.contains("is a symbolic link"), "{linked}");
        assert!(Folder::open(&format!("{home}/../x"), own()).is_err(), "not a clean path");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_file_to_restore_is_directly_in_the_folder() {
        let folder = "/users/alice/checkpoints";
        assert_eq!(name_in(folder, "web.tar.gz").unwrap(), "web.tar.gz");
        assert_eq!(name_in(folder, "/users/alice/checkpoints/web.tar.gz").unwrap(), "web.tar.gz");
        assert_eq!(name_in(folder, "/users/alice//checkpoints/web.tar.gz").unwrap(), "web.tar.gz");
        for bad in [
            "/users/alice/web.tar.gz",
            "/users/alice/checkpoints/inner/web.tar.gz",
            "/users/alice/checkpoints/../checkpoints/web.tar.gz",
            "checkpoints/web.tar.gz",
            "/users/alice/checkpoints/",
            "/users/alice/checkpoints/.work",
            "..",
        ] {
            let refused = name_in(folder, bad).err().unwrap().message;
            assert!(refused.ends_with("(CTR-111)"), "{bad}: {refused}");
        }
    }

    #[test]
    fn an_owned_regular_file_is_opened_and_nothing_else() {
        let path = scratch("file");
        let dir = Dir::open(&path).unwrap();
        File::from(dir.create_new("file", 0o600).unwrap()).write_all(b"x").unwrap();
        std::os::unix::fs::symlink("file", format!("{path}/link")).unwrap();
        dir.make("folder", 0o700).unwrap();
        assert!(own_file(dir.open_at("file", false), own(), "file").is_ok());
        for (name, why) in
            [("link", "symbolic link"), ("folder", "not a regular file"), ("none", "not there")]
        {
            let refused = own_file(dir.open_at(name, false), own(), name).err().unwrap().message;
            assert!(refused.contains(why), "{name}: {refused}");
        }
        let theirs = own_file(dir.open_at("file", false), own() + 1, "file").err().unwrap().message;
        assert!(theirs.contains("not to the caller"), "{theirs}");
        std::fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn what_a_killed_command_left_goes_when_nobody_uses_the_folder() {
        let home = scratch("left");
        let path = format!("{home}/{OWN}");
        let is_there = |folder: &Folder| folder.work.stat_at("restore-1.tar").unwrap().is_some();
        // Its process has the number 1, which is always some process's.
        let killed = Folder::open(&path, own()).unwrap();
        drop(killed.work.create_new("restore-1.tar", 0o600).unwrap());
        let second = Folder::open(&path, own()).unwrap();
        assert!(is_there(&second), "another command may use it");
        drop((killed, second));
        assert!(!is_there(&Folder::open(&path, own()).unwrap()), "nobody uses it");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn work_files_are_removed_when_they_go() {
        let home = scratch("work");
        let folder = Folder::open(&format!("{home}/{OWN}"), own()).unwrap();
        drop(folder.work.create_new("stale", 0o600).unwrap());
        let work = WorkFile::new(&folder, "stale".into()).unwrap();
        assert!(
            folder.work.stat_at("stale").unwrap().is_none(),
            "an earlier run's file goes first"
        );
        drop(folder.work.create_new("stale", 0o600).unwrap());
        drop(work);
        assert!(folder.work.stat_at("stale").unwrap().is_none());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
