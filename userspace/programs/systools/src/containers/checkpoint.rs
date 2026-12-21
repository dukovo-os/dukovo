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
//! `linkat`, which never replaces one, and a file to restore is copied
//! through its descriptor into the work folder before it is checked, so
//! that what was checked is what Podman reads.

use std::fs::{File, Permissions};
use std::io::{self, BufReader, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use sysapi::dir::Dir;

use super::podman::Podman;
use super::rules::{self, Caller};
use crate::hull::image::compress;
use crate::hull::image::tar::{self, Archive};
use crate::hull::plan::DEFAULT_DEVICES;
use crate::util::{self, Fail, fail};

/// A person's checkpoints folder, in their home folder.
const OWN: &str = "checkpoints";

/// Root's checkpoints folder, for the machine's containers.
const ROOT: &str = "/shared/checkpoints";

/// The work folder, in the checkpoints folder: on its file system, so that
/// a file made there gets its name in the checkpoints folder by a link,
/// and as private as it is.
const WORK: &str = ".work";

/// The time in a checkpoint file's name, in UTC.
const STAMP: &str = "%Y%m%d-%H%M%S";

/// How many names a second apart a checkpoint tries when one is taken.
const NAME_TRIES: u32 = 3;

/// The most bytes of `config.dump` or `spec.dump` read: Podman writes a
/// few tens of thousands.
const DUMP_MAX: u64 = 16 << 20;

/// The ids beside their own that a person's containers have (ADR 0641):
/// 65536 from 100000, as the containers/storage patch for Radix gives.
const SUBORDINATE: (u64, u64) = (100_000, 65_536);

/// The fields of a container's configuration that name another container
/// whose namespace it shares.
const SHARED_SUFFIX: &str = "NsCtr";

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
    work: Dir,
}

impl Folder {
    /// The caller's checkpoints folder: `~/checkpoints`, or
    /// `/shared/checkpoints` for root.
    fn of(caller: &Caller) -> Result<Folder, Fail> {
        let path = match (caller.is_root(), caller.home.as_deref()) {
            (true, _) => ROOT.to_string(),
            (false, Some(home)) => format!("{}/{OWN}", home.trim_end_matches('/')),
            (false, None) => return Err(refused("your account has no home folder")),
        };
        Folder::open(&path, caller.uid)
    }

    /// The folder at `path` and its work folder, each made when missing,
    /// each `owner`'s with mode 0700, reached from `/` with no link at any
    /// part.
    fn open(path: &str, owner: u32) -> Result<Folder, Fail> {
        let clean = rules::clean_path(path)
            .ok_or_else(|| refused(format!("{path} is not a clean full path")))?;
        let (above, name) = clean.rsplit_once('/').unwrap_or_default();
        let mut parent = Dir::open("/").map_err(|error| refused(trouble("/", &error)))?;
        let mut at = String::new();
        for part in above.split('/').filter(|part| !part.is_empty()) {
            at = format!("{at}/{part}");
            parent =
                rules::folder_at(&parent, part).map_err(|error| refused(trouble(&at, &error)))?;
        }
        let dir = own_folder(&parent, name, owner, &clean)?;
        let work = own_folder(&dir, WORK, owner, &format!("{clean}/{WORK}"))?;
        Ok(Folder { path: clean, dir, work })
    }

    /// The path of `name` in the work folder.
    fn work_path(&self, name: &str) -> String {
        format!("{}/{WORK}/{name}", self.path)
    }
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
    let status = dir.stat().map_err(|error| refused(trouble(path, &error)))?;
    if status.st_uid != owner {
        let theirs = util::user_name(status.st_uid);
        return Err(refused(format!("{path} belongs to {theirs}, not to the caller")));
    }
    let mode = status.st_mode & 0o7777;
    if mode != 0o700 {
        return Err(refused(format!("{path} has mode {mode:04o}: run chmod 700 {path}")));
    }
    Ok(dir)
}

/// A file in the work folder, removed when it goes.
struct WorkFile<'a> {
    folder: &'a Folder,
    name: String,
}

impl<'a> WorkFile<'a> {
    /// The work file `name`, with nothing left at it by an earlier run.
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

/// Opens `name` in `dir`, at `path`, to read: refused unless it is a
/// regular file of `owner`'s, reached without a link.
fn own_file(dir: &Dir, name: &str, owner: u32, path: &str) -> Result<File, Fail> {
    let file =
        File::from(dir.open_at(name, false).map_err(|error| refused(trouble(path, &error)))?);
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
/// it was.
///
/// # Errors
///
/// CTR-111 for the folder or file, else Podman's failure.
pub fn save(
    podman: &Podman,
    caller: &Caller,
    container: &str,
    leave_running: bool,
    tcp_established: bool,
) -> Result<String, Fail> {
    rules::check_name("container", container)?;
    let folder = Folder::of(caller)?;
    let work = WorkFile::new(&folder, format!("{container}-{}.tar.gz", std::process::id()))?;
    let path = work.path();
    let mut args = vec!["container", "checkpoint", "--export", &path, "--compress", "gzip"];
    if leave_running {
        args.push("--leave-running");
    }
    if tcp_established {
        args.push("--tcp-established");
    }
    args.push(container);
    podman.output(&args)?;
    // Podman made it as the caller, mode 0600; the descriptor makes sure.
    let file = own_file(&folder.work, &work.name, caller.uid, &path)?;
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
/// dumps pass [`refusal`].
///
/// # Errors
///
/// CTR-111 for the folder or file, else Podman's failure.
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
    let folder = Folder::of(caller)?;
    let entry = name_in(&folder.path, file)?;
    let mut source = own_file(&folder.dir, entry, caller.uid, file)?;
    let work = WorkFile::new(&folder, format!("restore-{}.tar.gz", std::process::id()))?;
    let path = work.path();
    let mut copy = File::from(
        folder
            .work
            .create_new(&work.name, 0o600)
            .map_err(|error| refused(trouble(&path, &error)))?,
    );
    io::copy(&mut source, &mut copy).map_err(|error| refused(trouble(&path, &error)))?;
    drop(copy);
    let copied = own_file(&folder.work, &work.name, caller.uid, &path)?;
    let not_restored = |why: String| refused(format!("{file} is not restored: {why}"));
    let (config, spec) = read_dumps(copied).map_err(not_restored)?;
    let store = store_folders(podman)?;
    let own = (!caller.is_root()).then(|| (caller.uid, sysapi::process::gid()));
    let source_rule = |path: &str| rules::source_rule(caller, path);
    if let Some(why) = refusal(&config, &spec, &store, own, &source_rule) {
        return Err(not_restored(why));
    }
    let mut args = vec!["container", "restore", "--import", &path];
    if let Some(name) = name {
        args.extend(["--name", name]);
    }
    if tcp_established {
        args.push("--tcp-established");
    }
    podman.output(&args)?;
    Ok(())
}

/// The folders of the caller's store that Podman binds into a container
/// itself: its graph root, run root and volumes, as `podman info` gives.
fn store_folders(podman: &Podman) -> Result<Vec<String>, Fail> {
    let info = podman.output(&["info", "--format", "json"])?;
    let info: Value = serde_json::from_slice(&info)
        .map_err(|error| fail(format!("Podman's info is not JSON: {error} (CTR-114)")))?;
    let store = &info["store"];
    Ok(["graphRoot", "runRoot", "volumePath"]
        .iter()
        .filter_map(|key| store[key].as_str().and_then(rules::clean_path))
        .collect())
}

/// An archive entry's name as Go's `filepath.Clean` makes it, which
/// Podman's unpacking goes by, but with no leading `/`.
fn clean_entry(name: &[u8]) -> String {
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in name.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." if parts.last().is_some_and(|last| *last != b"..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    String::from_utf8_lossy(&parts.join(&b'/')).into_owned()
}

/// The `config.dump` and `spec.dump` of a checkpoint archive read from
/// `input`, gzip, zstd or plain: each a regular file, named once.
///
/// # Errors
///
/// What makes the archive unfit, as words that follow "is not restored:".
fn read_dumps(input: impl Read) -> Result<(Value, Value), String> {
    let unreadable = |error: io::Error| format!("it cannot be read as a checkpoint: {error}");
    let mut input = BufReader::new(input);
    let how = compress::sniff(&mut input).map_err(unreadable)?;
    let mut archive = Archive::new(compress::reader(input, how).map_err(unreadable)?);
    let (mut config, mut spec) = (None, None);
    while let Some(header) = archive.next_header().map_err(unreadable)? {
        let name = clean_entry(header.name.as_bytes());
        let slot = match name.as_str() {
            "config.dump" => &mut config,
            "spec.dump" => &mut spec,
            _ => continue,
        };
        if slot.is_some() {
            return Err(format!("it holds {name} twice"));
        }
        if !matches!(header.kind, tar::TYPE_FILE | tar::TYPE_FILE_OLD) {
            return Err(format!("its {name} is not a regular file"));
        }
        if header.size > DUMP_MAX {
            return Err(format!("its {name} is larger than {DUMP_MAX} bytes"));
        }
        let mut bytes = Vec::new();
        archive.copy_body(&mut bytes).map_err(unreadable)?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("its {name} is not JSON: {error}"))?;
        *slot = Some(value);
    }
    match (config, spec) {
        (Some(config), Some(spec)) => Ok((config, spec)),
        _ => Err("it has no config.dump and spec.dump: it is no checkpoint file".into()),
    }
}

/// Whether `path` is one of `folders` or beneath one.
fn within(folders: &[String], path: &str) -> bool {
    folders.iter().any(|folder| {
        path == folder
            || path.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The rule a checkpoint's dumps break, as words that follow "is not
/// restored:", or `None` when a container restored from them is one
/// containers(1) could have made:
///
/// - not `--privileged`, in `config.dump`;
/// - sharing no other container's namespace, in `config.dump`, nor
///   joining another process's, in `spec.dump`;
/// - each bind mount in `spec.dump` from a folder of the caller's store
///   (`store`), which Podman makes, or one `source_rule` takes: the folder
///   rule of `run`;
/// - no device beyond [`DEFAULT_DEVICES`];
/// - for a person (`own`, their user and group), a user map onto their own
///   ids and the 65536 of their containers alone.
///
/// Podman makes a restored container's specification from `spec.dump`,
/// not from the copy in `config.dump`, so the mounts, devices and maps
/// are read there.
fn refusal(
    config: &Value,
    spec: &Value,
    store: &[String],
    own: Option<(u32, u32)>,
    source_rule: &dyn Fn(&str) -> Result<String, String>,
) -> Option<String> {
    if config["privileged"].as_bool() == Some(true) {
        return Some("it was made with --privileged".into());
    }
    if let Some(fields) = config.as_object() {
        for (field, value) in fields {
            if let Some(kind) = field.strip_suffix(SHARED_SUFFIX)
                && value.as_str().is_some_and(|other| !other.is_empty())
            {
                return Some(format!("it shares the {kind} namespace of another container"));
            }
        }
    }
    for mount in spec["mounts"].as_array().into_iter().flatten() {
        let options = mount["options"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let binds = options.into_iter().any(|option| option == "bind" || option == "rbind");
        if !binds && mount["type"].as_str() != Some("bind") {
            continue;
        }
        let at = mount["destination"].as_str().unwrap_or("?");
        let Some(source) = mount["source"].as_str() else {
            return Some(format!("its bind mount at {at} has no source"));
        };
        if rules::clean_path(source).as_deref() == Some(source) && within(store, source) {
            continue;
        }
        if let Err(why) = source_rule(source) {
            return Some(format!("its mount at {at}: {why}"));
        }
    }
    let linux = &spec["linux"];
    for device in linux["devices"].as_array().into_iter().flatten() {
        let path = device["path"].as_str().unwrap_or("?");
        let default =
            path.strip_prefix("/dev/").is_some_and(|name| DEFAULT_DEVICES.contains(&name));
        if !default {
            return Some(format!("it was made with the added device {path}"));
        }
    }
    for namespace in linux["namespaces"].as_array().into_iter().flatten() {
        if let Some(path) = namespace["path"].as_str().filter(|path| !path.is_empty()) {
            let kind = namespace["type"].as_str().unwrap_or("?");
            return Some(format!("it joins the {kind} namespace at {path}"));
        }
    }
    let (user, group) = own?;
    for (field, id) in [("uidMappings", user), ("gidMappings", group)] {
        for range in linux[field].as_array().into_iter().flatten() {
            let first = range["hostID"].as_u64().unwrap_or(u64::MAX);
            let size = range["size"].as_u64().unwrap_or(0);
            let last = first.saturating_add(size.max(1) - 1);
            let (start, count) = SUBORDINATE;
            let own_id = first == u64::from(id) && size == 1;
            let subordinate = first >= start && last < start + count;
            if !own_id && !subordinate {
                return Some(format!(
                    "its user map gives ids {first} to {last}, which are not the caller's"
                ));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;

    use serde_json::json;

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
        assert!(own_file(&dir, "file", own(), "file").is_ok());
        for (name, why) in
            [("link", "symbolic link"), ("folder", "not a regular file"), ("none", "not there")]
        {
            let refused = own_file(&dir, name, own(), name).err().unwrap().message;
            assert!(refused.contains(why), "{name}: {refused}");
        }
        let theirs = own_file(&dir, "file", own() + 1, "file").err().unwrap().message;
        assert!(theirs.contains("not to the caller"), "{theirs}");
        std::fs::remove_dir_all(&path).unwrap();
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

    /// A tar archive of `entries`, each a name, a type and bytes.
    fn archive(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, kind, bytes) in entries {
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..107].copy_from_slice(b"0000600");
            header[108..115].copy_from_slice(b"0000000");
            header[116..123].copy_from_slice(b"0000000");
            header[124..135].copy_from_slice(format!("{:011o}", bytes.len()).as_bytes());
            header[136..147].copy_from_slice(b"00000000000");
            header[156] = *kind;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            header[148..156].copy_from_slice(b"        ");
            let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
            header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            out.extend_from_slice(&header);
            out.extend_from_slice(bytes);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    #[test]
    fn the_dumps_are_read_once_each_as_regular_files() {
        let (config, spec) =
            (br#"{"privileged": false}"#.as_slice(), br#"{"mounts": []}"#.as_slice());
        let good = archive(&[
            ("./config.dump", b'0', config),
            ("checkpoint/pages-1.img", b'0', b"pages"),
            ("spec.dump", b'0', spec),
        ]);
        let (read_config, read_spec) = read_dumps(good.as_slice()).unwrap();
        assert_eq!(
            (read_config["privileged"].as_bool(), read_spec["mounts"].is_array()),
            (Some(false), true)
        );
        for (entries, why) in [
            (
                vec![
                    ("config.dump", b'0', config),
                    ("spec.dump", b'0', spec),
                    ("x/../spec.dump", b'0', spec),
                ],
                "holds spec.dump twice",
            ),
            (
                vec![("config.dump", b'0', config), ("spec.dump", b'2', b"".as_slice())],
                "not a regular file",
            ),
            (
                vec![("config.dump", b'0', config), ("/spec.dump", b'5', b"".as_slice())],
                "not a regular file",
            ),
            (vec![("config.dump", b'0', config)], "no checkpoint file"),
            (
                vec![("config.dump", b'0', b"{".as_slice()), ("spec.dump", b'0', spec)],
                "is not JSON",
            ),
        ] {
            let refused = read_dumps(archive(&entries).as_slice()).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        assert_eq!(clean_entry(b"../config.dump"), "../config.dump");
        assert_eq!(clean_entry(b"a/./b/../../spec.dump"), "spec.dump");
    }

    #[test]
    fn a_gzip_checkpoint_is_read_too() {
        let plain = archive(&[("config.dump", b'0', b"{}"), ("spec.dump", b'0', b"{}")]);
        let mut gzip = Vec::new();
        let mut encoder = miniz_oxide::deflate::compress_to_vec(&plain, 6);
        gzip.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]);
        gzip.append(&mut encoder);
        let crc = crc32(&plain);
        gzip.extend_from_slice(&crc.to_le_bytes());
        gzip.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        assert!(read_dumps(gzip.as_slice()).is_ok());
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    const STORE: &[&str] =
        &["/users/alice/.local/share/containers/storage", "/system/live/authd/run/1000/containers"];

    fn check(config: &Value, spec: &Value, own: Option<(u32, u32)>) -> Option<String> {
        let store: Vec<String> = STORE.iter().map(ToString::to_string).collect();
        let rule = |path: &str| match rules::clean_path(path) {
            Some(clean) if clean.starts_with("/users/alice/") => Ok(clean),
            _ => Err(format!("{path} is in /system, the system's own")),
        };
        refusal(config, spec, &store, own, &rule)
    }

    #[test]
    fn a_checkpoint_podman_made_for_a_person_is_restored() {
        let spec = json!({
            "mounts": [
                {"destination": "/proc", "type": "proc", "source": "proc"},
                {"destination": "/etc/hosts", "type": "bind", "source": format!("{}/overlay-containers/a/userdata/hosts", STORE[1]), "options": ["bind"]},
                {"destination": "/data", "type": "bind", "source": "/users/alice/data", "options": ["rbind"]},
                {"destination": "/v", "source": format!("{}/volumes/v/_data", STORE[0]), "options": ["rbind"]},
            ],
            "linux": {
                "devices": [{"path": "/dev/null"}, {"path": "/dev/ptmx"}],
                "namespaces": [{"type": "network"}, {"type": "mount", "path": ""}],
                "uidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}, {"containerID": 1, "hostID": 100000, "size": 65536}],
                "gidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}, {"containerID": 1, "hostID": 100000, "size": 65536}],
            },
        });
        let config = json!({"privileged": false, "netNsCtr": "", "userVolumes": ["/data"]});
        assert_eq!(check(&config, &spec, Some((1000, 1000))), None);
    }

    #[test]
    fn a_crafted_checkpoint_is_refused() {
        let plain = json!({"privileged": false});
        for (config, spec, why) in [
            (json!({"privileged": true}), json!({}), "--privileged"),
            (json!({"netNsCtr": "0123abc"}), json!({}), "shares the net namespace"),
            (
                plain.clone(),
                json!({"mounts": [{"destination": "/mnt/settings", "type": "bind", "source": "/system/settings", "options": ["rbind"]}]}),
                "its mount at /mnt/settings: /system/settings is in /system",
            ),
            (
                plain.clone(),
                json!({"mounts": [{"destination": "/x", "type": "none", "source": format!("{}/../../../system", STORE[0]), "options": ["bind"]}]}),
                "its mount at /x",
            ),
            (
                plain.clone(),
                json!({"mounts": [{"destination": "/x", "type": "bind"}]}),
                "has no source",
            ),
            (
                plain.clone(),
                json!({"linux": {"devices": [{"path": "/dev/fuse"}]}}),
                "added device /dev/fuse",
            ),
            (
                plain.clone(),
                json!({"linux": {"namespaces": [{"type": "network", "path": "/processes/1/ns/net"}]}}),
                "joins the network namespace at /processes/1/ns/net",
            ),
            (
                plain.clone(),
                json!({"linux": {"uidMappings": [{"containerID": 0, "hostID": 0, "size": 1}]}}),
                "ids 0 to 0",
            ),
            (
                plain.clone(),
                json!({"linux": {"gidMappings": [{"containerID": 1, "hostID": 100000, "size": 65537}]}}),
                "ids 100000 to 165536",
            ),
            (
                plain.clone(),
                json!({"linux": {"uidMappings": [{"containerID": 0, "hostID": 1000, "size": 2}]}}),
                "ids 1000 to 1001",
            ),
        ] {
            let refused = check(&config, &spec, Some((1000, 1000))).unwrap_or_default();
            assert!(refused.contains(why), "{why}: {refused}");
        }
    }

    #[test]
    fn roots_maps_are_its_own() {
        let spec = json!({"linux": {"uidMappings": [{"containerID": 0, "hostID": 0, "size": 4294967295u64}]}});
        assert_eq!(check(&json!({}), &spec, None), None);
    }
}
