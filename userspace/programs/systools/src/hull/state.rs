// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container's state folder, `<root>/<id>` (ADR 0635): `state.json`,
//! the `lock` file, and what `hull state` and `hull list` print of them.
//! The keeper's socket and log, the copy of `config.json`, the program
//! `start` runs and the mount list linuxd reads are there too
//! (`commands.rs`).
//!
//! `state.json` holds what runc's `state` shows (the OCI state with
//! runc's `created`, `rootfs` and `owner`) and Hull's own: the keeper's
//! machine number, the container's resource domain, what tells the
//! container's processes and domain from others that later have or already
//! had their numbers and names, and the digest of the `config.json` it was
//! made from. It is written to a temporary file and
//! renamed over the old one, so a reader sees a whole file or the one
//! before. Every command that changes a container takes its `lock` file
//! first (flock(2), as runc does), which a command that only reads
//! leaves alone.
//!
//! The texts of the failures Podman matches (`container does not exist`,
//! `container not running`) are constants here, since libpod's
//! `oci_conmon_common.go` reads them from runc's standard error.
//!
//! When `hull list` shows nothing for a container that exists, look in
//! its folder: a `create` that failed before `state.json` was written
//! leaves the folder, and `hull delete ID` removes it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ring::digest;
use serde::{Deserialize, Serialize};
use sysapi::fs::{self as sysfs, Lock as LockKind};

use super::network::Place;
use crate::util::{Fail, fail};

/// What a command that finds no container says, as runc's standard error
/// does and as Podman matches it.
pub const NOT_EXIST: &str = "container does not exist";
/// What a command that needs a running container says of one that is not.
pub const NOT_RUNNING: &str = "container not running";
/// What `resume` says of a container that is not paused, as runc's does.
pub const NOT_PAUSED: &str = "container not paused";
/// What `exec` says of a container that is paused.
pub const PAUSED: &str = "the container is paused";

/// Where `--root` defaults to for root: Hull's state on the system's
/// disk, which root alone may write in.
const SYSTEM_ROOT: &str = "/system/state/hull";

/// Where it defaults to for a person: a folder of their own `/tmp`, the
/// one every session of theirs is given and no one else's is, which goes
/// when the machine stops, as its containers do; runc's rootless default,
/// `$XDG_RUNTIME_DIR/runc`, is the like.
const PERSON_ROOT: &str = "/tmp/hull";

/// The folder below `--root` that holds the networks' files
/// (`network.rs`), which no container's ID may be.
pub const NETWORKS: &str = "networks";

/// The state file's name.
const STATE_FILE: &str = "state.json";
/// Where `state.json` is written before it replaces the old one.
const STATE_TEMP: &str = "state.json.tmp";

/// A container's status, as runc names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// `create` is still working.
    Creating,
    /// `create` is done and process 1 waits, made and not run, for
    /// `start`.
    Created,
    /// `start` has run the container's program.
    Running,
    /// Process 1 has ended.
    Stopped,
    /// The container's processes are frozen (`hull pause`). Only `state`
    /// and `list` say it, from the domain's freezer; `state.json` never
    /// holds it.
    Paused,
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Status::Creating => "creating",
            Status::Created => "created",
            Status::Running => "running",
            Status::Stopped => "stopped",
            Status::Paused => "paused",
        })
    }
}

/// `state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// The `ociVersion` of the runtime-spec the state follows.
    pub oci_version: String,
    /// The container's ID.
    pub id: String,
    /// Process 1's machine number, as the person's other programs see it.
    pub pid: u32,
    /// When process 1 was made, in nanoseconds since boot. A machine number
    /// is a process's alone until the machine stops, and a state folder in
    /// `/system` outlasts that: with this one it is told from another
    /// boot's.
    ///
    /// 0, as `keeper_started`, and empty, as `domain_id`, in a state an
    /// older Hull wrote. Hull is the system's own and changes only with a
    /// restart of the machine, so such a container has ended, and what has
    /// its numbers or its domain's name is another's.
    #[serde(default)]
    pub pid_started: u64,
    /// The status when the file was written; [`State::shown`] corrects it
    /// for a process that ended since.
    pub status: Status,
    /// The bundle folder, absolute.
    pub bundle: String,
    /// The root filesystem's path, absolute.
    pub rootfs: String,
    /// When `create` ran, as RFC 3339 with nanoseconds (see [`stamp`]).
    pub created: String,
    /// The `annotations` of `config.json`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub annotations: BTreeMap<String, String>,
    /// The name of the person who made the container.
    pub owner: String,
    /// The keeper's machine number.
    pub keeper: u32,
    /// When the keeper was made, as `pid_started`.
    #[serde(default)]
    pub keeper_started: u64,
    /// The container's resource domain, `people/<user>/<name>`, for
    /// people: two containers' may be the same
    /// (`assemble::domain_name`).
    pub domain: String,
    /// What the kernel tells that domain by
    /// ([`Process::domain_id`](crate::proc::Process::domain_id)).
    #[serde(default)]
    pub domain_id: String,
    /// The digest of the `config.json` the container was made from, as
    /// `sha256:` and 64 hexadecimal digits.
    pub config_digest: String,
}

/// What `hull state` and `hull list` show of a container: runc's own
/// record, without Hull's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// The `ociVersion`.
    pub oci_version: String,
    /// The container's ID.
    pub id: String,
    /// Process 1's machine number, or 0 for a container that has stopped.
    pub pid: u32,
    /// The status now.
    pub status: Status,
    /// The bundle folder.
    pub bundle: String,
    /// The root filesystem.
    pub rootfs: String,
    /// When `create` ran.
    pub created: String,
    /// The `annotations` of `config.json`, left out when there are none.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub annotations: BTreeMap<String, String>,
    /// The person who made the container.
    pub owner: String,
    /// Where its network space is on its segment, which `state` asks the
    /// keeper for: left out of `list`, and for a container with no space
    /// of its own or that is on no segment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<Place>,
}

impl State {
    /// The record `state` and `list` print, for a container whose process
    /// 1 is `running` or not. A process that ended since the file was
    /// written makes a created or running container stopped; one that
    /// `create` has not finished stays creating.
    #[must_use]
    pub fn shown(&self, running: bool) -> Shown {
        let status = match self.status {
            Status::Created | Status::Running if !running => Status::Stopped,
            other => other,
        };
        Shown {
            oci_version: self.oci_version.clone(),
            id: self.id.clone(),
            pid: if status == Status::Stopped { 0 } else { self.pid },
            status,
            bundle: self.bundle.clone(),
            rootfs: self.rootfs.clone(),
            created: self.created.clone(),
            annotations: self.annotations.clone(),
            owner: self.owner.clone(),
            network: None,
        }
    }
}

/// Where `--root` points when it is not given, for user `uid`:
/// `/system/state/hull` for root, else `/tmp/hull` (0700, which `create`
/// makes).
#[must_use]
pub fn default_root(uid: u32) -> PathBuf {
    PathBuf::from(if uid == 0 { SYSTEM_ROOT } else { PERSON_ROOT })
}

/// `--root` as a path that no later `cd` changes, as runc revises it: made
/// absolute against `cwd`, and cleaned.
///
/// # Errors
///
/// If it is the filesystem's root, which would make every folder in it a
/// container's.
pub fn revise_root(root: &Path, cwd: &Path) -> Result<PathBuf, Fail> {
    let joined = if root.is_absolute() { root.to_path_buf() } else { cwd.join(root) };
    let cleaned = super::plan::clean(&joined.to_string_lossy());
    if cleaned == "/" {
        return Err(fail("Option --root argument should not be set to /".into()));
    }
    Ok(PathBuf::from(cleaned))
}

/// The time `create` ran, as runc's JSON gives it: RFC 3339 in UTC with
/// the nanoseconds that are not zero.
///
/// # Errors
///
/// If the time is outside the years the calendar covers.
pub fn stamp(time: SystemTime) -> Result<String, Fail> {
    let timestamp = jiff::Timestamp::try_from(time)
        .map_err(|error| fail(format!("the clock is outside the calendar: {error}")))?;
    Ok(timestamp.to_string())
}

/// The digest of a `config.json`'s bytes, for the state file.
#[must_use]
pub fn config_digest(text: &[u8]) -> String {
    let mut digest_text = String::from("sha256:");
    for byte in digest::digest(&digest::SHA256, text).as_ref() {
        let _ = write!(digest_text, "{byte:02x}");
    }
    digest_text
}

/// Checks a container ID as runc does: letters, digits and `_+,-.`, not
/// empty, and not `.` or `..`, so that it is one folder name below
/// `--root`.
///
/// # Errors
///
/// If the ID is not a safe folder name.
pub fn check_id(id: &str) -> Result<(), Fail> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "_+,-.".contains(c);
    if id.is_empty() || id == "." || id == ".." || id == NETWORKS || !id.chars().all(allowed) {
        return Err(fail("invalid container ID format".into()));
    }
    Ok(())
}

/// One container's folder below `--root`.
#[derive(Debug, Clone)]
pub struct Container {
    id: String,
    dir: PathBuf,
}

/// A container's `lock`, held until it is dropped.
#[derive(Debug)]
pub struct Lock {
    // The lock belongs to the open file, so it goes when the file closes.
    file: File,
}

impl Container {
    /// The container `id` below `root`.
    ///
    /// # Errors
    ///
    /// If `id` is not a safe folder name.
    pub fn new(root: &Path, id: &str) -> Result<Container, Fail> {
        check_id(id)?;
        Ok(Container { id: id.to_string(), dir: root.join(id) })
    }

    /// The container's ID.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The state folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Makes the state folder, and the folder `--root` names if it is not
    /// there (0700, for the person alone).
    ///
    /// # Errors
    ///
    /// `container with id exists: ID` if the folder is already there.
    pub fn create(&self) -> Result<(), Fail> {
        let root = self.dir.parent().unwrap_or(&self.dir);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)
            .map_err(|error| fail(format!("{}: {error}", root.display())))?;
        match DirBuilder::new().mode(0o700).create(&self.dir) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(fail(format!("container with id exists: {}", self.id)))
            }
            Err(error) => Err(fail(format!("{}: {error}", self.dir.display()))),
        }
    }

    /// Takes the container's lock, waiting while another command holds it.
    /// The lock file is made if it is not there.
    ///
    /// # Errors
    ///
    /// [`NOT_EXIST`] if the folder is missing or goes while this waits, as
    /// `delete` holds the lock of the folder it removes; or the lock cannot
    /// be taken.
    pub fn lock(&self) -> Result<Lock, Fail> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.dir.join("lock"))
            .map_err(|error| self.missing_or(&error))?;
        sysfs::lock(&file, LockKind::Exclusive, true)
            .map_err(|error| fail(format!("lock container {}: {error}", self.id)))?;
        let lock = Lock { file };
        self.check(&lock)?;
        Ok(lock)
    }

    /// Refuses a `lock` that is not the one in the state folder: the
    /// container went while this waited for it, and another of its ID may
    /// have been made since, with a lock of its own.
    fn check(&self, lock: &Lock) -> Result<(), Fail> {
        let held = lock.file.metadata().map_err(|error| self.missing_or(&error))?;
        let there = fs::metadata(self.dir.join("lock")).map_err(|error| self.missing_or(&error))?;
        if (held.dev(), held.ino()) == (there.dev(), there.ino()) {
            Ok(())
        } else {
            Err(fail(NOT_EXIST.into()))
        }
    }

    /// Reads `state.json`.
    ///
    /// # Errors
    ///
    /// [`NOT_EXIST`] if there is none, or the file is not a state.
    pub fn read(&self) -> Result<State, Fail> {
        let text = fs::read(self.dir.join(STATE_FILE)).map_err(|error| self.missing_or(&error))?;
        serde_json::from_slice(&text)
            .map_err(|error| fail(format!("{}: {error}", self.dir.join(STATE_FILE).display())))
    }

    /// Writes `state.json`, whole or not at all. The caller holds `lock`.
    ///
    /// # Errors
    ///
    /// If the temporary file or the rename fails.
    pub fn write(&self, _lock: &Lock, state: &State) -> Result<(), Fail> {
        let text = serde_json::to_vec(state)
            .map_err(|error| fail(format!("container {}: {error}", self.id)))?;
        let temp = self.dir.join(STATE_TEMP);
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|error| fail(format!("{}: {error}", temp.display())))?;
        file.write_all(&text)
            .and_then(|()| file.sync_all())
            .map_err(|error| fail(format!("{}: {error}", temp.display())))?;
        fs::rename(&temp, self.dir.join(STATE_FILE))
            .map_err(|error| fail(format!("{}: {error}", self.dir.display())))
    }

    /// Removes the state folder with everything in it. The caller holds
    /// `lock`, which goes with the folder.
    ///
    /// # Errors
    ///
    /// If the folder cannot be removed.
    pub fn remove(&self, _lock: Lock) -> Result<(), Fail> {
        fs::remove_dir_all(&self.dir)
            .map_err(|error| fail(format!("remove {}: {error}", self.dir.display())))
    }

    /// An open that failed for a missing folder says the container is not
    /// there; any other failure keeps its own words.
    fn missing_or(&self, error: &io::Error) -> Fail {
        if error.kind() == io::ErrorKind::NotFound {
            fail(NOT_EXIST.into())
        } else {
            fail(format!("{}: {error}", self.dir.display()))
        }
    }
}

/// The containers below `--root` as `hull list` shows them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The containers, by ID.
    pub containers: Vec<Shown>,
    /// A line for each folder whose state could not be read, as runc
    /// prints them to its standard error.
    pub problems: Vec<String>,
}

/// Reads every container below `root`.
///
/// `running` says whether a container's process 1 lives, and `paused`
/// whether a container that does has its processes frozen. A `root` that is
/// not there is no containers when it is the default (`root_given` is
/// false), and an error when the person named it.
///
/// # Errors
///
/// If `root` cannot be read.
pub fn list(
    root: &Path,
    root_given: bool,
    running: impl Fn(&State) -> bool,
    paused: impl Fn(&State) -> bool,
) -> Result<Listing, Fail> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound && !root_given => {
            return Ok(Listing::default());
        }
        Err(error) => return Err(fail(format!("{}: {error}", root.display()))),
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != NETWORKS)
        .collect();
    names.sort();
    let mut listing = Listing::default();
    for name in names {
        let state = Container::new(root, &name).and_then(|container| container.read());
        match state {
            Ok(state) => {
                let mut shown = state.shown(running(&state));
                if matches!(shown.status, Status::Created | Status::Running) && paused(&state) {
                    shown.status = Status::Paused;
                }
                listing.containers.push(shown);
            }
            Err(error) => {
                listing.problems.push(format!("load container {name}: {}", error.message));
            }
        }
    }
    Ok(listing)
}

/// `hull list`'s table, as Go's `text/tabwriter` lays it out for runc:
/// each column is as wide as its longest cell plus 3 spaces and at least
/// 12, and the last column is not padded.
#[must_use]
pub fn table(containers: &[Shown]) -> String {
    let mut rows = vec![["ID", "PID", "STATUS", "BUNDLE", "CREATED", "OWNER"].map(String::from)];
    for container in containers {
        rows.push([
            container.id.clone(),
            container.pid.to_string(),
            container.status.to_string(),
            container.bundle.clone(),
            container.created.clone(),
            container.owner.clone(),
        ]);
    }
    let mut widths = [0usize; 5];
    for (column, width) in widths.iter_mut().enumerate() {
        let longest = rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0);
        *width = (longest + 3).max(12);
    }
    let mut text = String::new();
    for row in &rows {
        for (column, width) in widths.iter().enumerate() {
            let cell = &row[column];
            text.push_str(cell);
            text.push_str(&" ".repeat(width - cell.chars().count()));
        }
        text.push_str(&row[5]);
        text.push('\n');
    }
    text
}

/// `hull list --format json`: one line, an array, or `null` for no
/// containers, as Go's encoder writes a nil slice.
///
/// # Errors
///
/// If a record cannot be written as JSON.
pub fn list_json(containers: &[Shown]) -> Result<String, Fail> {
    let json = if containers.is_empty() {
        "null".to_string()
    } else {
        serde_json::to_string(containers).map_err(|error| fail(error.to_string()))?
    };
    Ok(format!("{json}\n"))
}

/// `hull state`'s output: the record indented by 2 spaces, with no
/// newline at its end, as runc writes it.
///
/// # Errors
///
/// If the record cannot be written as JSON.
pub fn state_json(shown: &Shown) -> Result<String, Fail> {
    serde_json::to_string_pretty(shown).map_err(|error| fail(error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A folder of its own, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let path =
                std::env::temp_dir().join(format!("hull-state-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn state(id: &str, status: Status) -> State {
        State {
            oci_version: "1.3.0".into(),
            id: id.into(),
            pid: 4242,
            pid_started: 70,
            status,
            bundle: "/users/alice/bundle".into(),
            rootfs: "/users/alice/bundle/rootfs".into(),
            created: "2026-11-30T08:15:00.5Z".into(),
            annotations: BTreeMap::from([("io.example".to_string(), "yes".to_string())]),
            owner: "alice".into(),
            keeper: 4241,
            keeper_started: 60,
            domain: format!("people/alice/{id}"),
            domain_id: "9-50".into(),
            config_digest: config_digest(b"{}"),
        }
    }

    #[test]
    fn the_default_root_is_the_persons_own_tmp_and_roots_the_systems_state() {
        // Nobody but root may make a folder in /system/state.
        assert_eq!(default_root(1000), Path::new("/tmp/hull"));
        assert_eq!(default_root(0), Path::new("/system/state/hull"));
    }

    #[test]
    fn a_relative_root_is_made_absolute_and_the_filesystems_root_is_refused() {
        let cwd = Path::new("/users/alice");
        assert_eq!(
            revise_root(Path::new("run/../state"), cwd).unwrap(),
            Path::new("/users/alice/state")
        );
        assert_eq!(revise_root(Path::new("/x//y/"), cwd).unwrap(), Path::new("/x/y"));
        for (root, cwd) in [("/", "/users/alice"), ("../..", "/users/alice"), ("", "/"), (".", "/")]
        {
            let error = revise_root(Path::new(root), Path::new(cwd)).unwrap_err();
            assert_eq!(error.message, "Option --root argument should not be set to /", "{root}");
        }
    }

    #[test]
    fn ids_are_safe_folder_names() {
        for id in ["a", "web-1", "A_b.c+d,e", "0123"] {
            assert!(check_id(id).is_ok(), "{id}");
        }
        for id in ["", ".", "..", "a/b", "a b", "é", "-x/..", "a\n"] {
            assert_eq!(check_id(id).unwrap_err().message, "invalid container ID format", "{id:?}");
        }
    }

    #[test]
    fn the_created_time_is_rfc_3339_with_the_nanoseconds_that_are_not_zero() {
        let whole = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        assert_eq!(stamp(whole).unwrap(), "2023-11-14T22:13:20Z");
        let part = whole + std::time::Duration::from_millis(120);
        assert_eq!(stamp(part).unwrap(), "2023-11-14T22:13:20.12Z");
    }

    #[test]
    fn the_config_digest_is_sha256_in_hexadecimal() {
        assert_eq!(
            config_digest(b"abc"),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn state_json_has_runcs_fields_and_hulls_own() {
        let json = serde_json::to_value(state("web", Status::Running)).unwrap();
        let fields: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        let mut expected = [
            "annotations",
            "bundle",
            "configDigest",
            "created",
            "domain",
            "domainId",
            "id",
            "keeper",
            "keeperStarted",
            "ociVersion",
            "owner",
            "pid",
            "pidStarted",
            "rootfs",
            "status",
        ];
        expected.sort_unstable();
        let mut fields = fields;
        fields.sort_unstable();
        assert_eq!(fields, expected);
        assert_eq!(json["status"], "running");
        assert_eq!(json["pid"], 4242);
        assert_eq!(json["owner"], "alice");
    }

    #[test]
    fn a_state_file_from_the_fixture_is_read() {
        let text = r#"{"ociVersion": "1.3.0", "id": "web", "pid": 7, "status": "created",
            "bundle": "/b", "rootfs": "/b/rootfs", "created": "2026-01-02T03:04:05Z",
            "owner": "alice", "keeper": 6, "domain": "people/alice/web",
            "configDigest": "sha256:00"}"#;
        let state: State = serde_json::from_str(text).unwrap();
        assert_eq!(state.status, Status::Created);
        assert!(state.annotations.is_empty());
        assert_eq!(state.keeper, 6);
        assert_eq!((state.keeper_started, state.pid_started, state.domain_id.as_str()), (0, 0, ""));
    }

    #[test]
    fn the_shown_record_is_runcs_state_and_leaves_hulls_fields_out() {
        let shown = state("web", Status::Running).shown(true);
        assert_eq!(
            state_json(&shown).unwrap(),
            r#"{
  "ociVersion": "1.3.0",
  "id": "web",
  "pid": 4242,
  "status": "running",
  "bundle": "/users/alice/bundle",
  "rootfs": "/users/alice/bundle/rootfs",
  "created": "2026-11-30T08:15:00.5Z",
  "annotations": {
    "io.example": "yes"
  },
  "owner": "alice"
}"#
        );
    }

    #[test]
    fn a_process_that_ended_makes_the_container_stopped_with_pid_zero() {
        for status in [Status::Created, Status::Running] {
            let shown = state("web", status).shown(false);
            assert_eq!((shown.status, shown.pid), (Status::Stopped, 0));
        }
        let creating = state("web", Status::Creating).shown(false);
        assert_eq!((creating.status, creating.pid), (Status::Creating, 4242));
        let stopped = state("web", Status::Stopped).shown(true);
        assert_eq!((stopped.status, stopped.pid), (Status::Stopped, 0));
    }

    #[test]
    fn a_container_is_created_written_read_and_removed() {
        let scratch = Scratch::new("cycle");
        let root = scratch.0.join("root");
        let container = Container::new(&root, "web").unwrap();
        assert_eq!(container.read().unwrap_err().message, NOT_EXIST);
        assert_eq!(container.lock().unwrap_err().message, NOT_EXIST);
        container.create().unwrap();
        assert_eq!(container.create().unwrap_err().message, "container with id exists: web");
        let lock = container.lock().unwrap();
        let written = state("web", Status::Created);
        container.write(&lock, &written).unwrap();
        assert_eq!(container.read().unwrap(), written);
        assert!(!container.dir().join(STATE_TEMP).exists(), "the temporary file is renamed away");
        container.write(&lock, &state("web", Status::Running)).unwrap();
        assert_eq!(container.read().unwrap().status, Status::Running);
        container.remove(lock).unwrap();
        assert!(!container.dir().exists());
        assert_eq!(container.read().unwrap_err().message, NOT_EXIST);
    }

    #[test]
    fn the_root_and_the_state_folder_are_for_the_person_alone() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("modes");
        let root = scratch.0.join("root");
        let container = Container::new(&root, "web").unwrap();
        container.create().unwrap();
        let lock = container.lock().unwrap();
        container.write(&lock, &state("web", Status::Created)).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(container.dir()), 0o700);
        assert_eq!(mode(&container.dir().join(STATE_FILE)), 0o600);
        assert_eq!(mode(&container.dir().join("lock")), 0o600);
    }

    #[test]
    fn a_second_command_cannot_take_the_lock_until_the_first_lets_go() {
        let scratch = Scratch::new("lock");
        let container = Container::new(&scratch.0, "web").unwrap();
        container.create().unwrap();
        let held = container.lock().unwrap();
        let other = File::open(container.dir().join("lock")).unwrap();
        let busy = sysfs::lock(&other, LockKind::Exclusive, false).unwrap_err();
        assert_eq!(busy.kind(), io::ErrorKind::WouldBlock);
        drop(held);
        sysfs::lock(&other, LockKind::Exclusive, false).unwrap();
    }

    #[test]
    fn a_lock_waited_for_past_the_containers_removal_is_no_lock_of_a_new_one() {
        let root = Scratch::new("stale-lock");
        let container = Container::new(&root.0, "web").unwrap();
        container.create().unwrap();
        // What a command holds that opened the file before the removal.
        let waited = container.lock().unwrap();
        fs::remove_dir_all(container.dir()).unwrap();
        assert_eq!(container.check(&waited).unwrap_err().message, NOT_EXIST);
        container.create().unwrap();
        let lock = container.lock().unwrap();
        assert_eq!(container.check(&waited).unwrap_err().message, NOT_EXIST);
        assert!(container.check(&lock).is_ok());
    }

    #[test]
    fn a_failed_create_leaves_no_container_for_list() {
        let scratch = Scratch::new("aborted");
        Container::new(&scratch.0, "half").unwrap().create().unwrap();
        let listing = list(&scratch.0, true, |_| true, |_| false).unwrap();
        assert!(listing.containers.is_empty());
        assert_eq!(listing.problems, ["load container half: container does not exist"]);
    }

    #[test]
    fn list_reads_each_container_by_id_and_checks_whether_it_lives() {
        let scratch = Scratch::new("list");
        for (id, status) in [("b", Status::Running), ("a", Status::Created)] {
            let container = Container::new(&scratch.0, id).unwrap();
            container.create().unwrap();
            let lock = container.lock().unwrap();
            container.write(&lock, &state(id, status)).unwrap();
        }
        fs::write(scratch.0.join("stray-file"), "").unwrap();
        let listing = list(&scratch.0, true, |state| state.id == "b", |_| false).unwrap();
        let seen: Vec<(&str, Status, u32)> =
            listing.containers.iter().map(|c| (c.id.as_str(), c.status, c.pid)).collect();
        assert_eq!(seen, [("a", Status::Stopped, 0), ("b", Status::Running, 4242)]);
        assert!(listing.problems.is_empty());
    }

    #[test]
    fn a_running_container_that_is_frozen_is_paused_and_one_that_ended_is_stopped() {
        let scratch = Scratch::new("paused");
        for (id, status) in [("a", Status::Running), ("b", Status::Running), ("c", Status::Created)]
        {
            let container = Container::new(&scratch.0, id).unwrap();
            container.create().unwrap();
            let lock = container.lock().unwrap();
            container.write(&lock, &state(id, status)).unwrap();
        }
        let listing =
            list(&scratch.0, true, |state| state.id != "b", |state| state.id != "a").unwrap();
        let seen: Vec<(&str, Status)> =
            listing.containers.iter().map(|c| (c.id.as_str(), c.status)).collect();
        assert_eq!(seen, [("a", Status::Running), ("b", Status::Stopped), ("c", Status::Paused)]);
        assert_eq!(Status::Paused.to_string(), "paused");
    }

    #[test]
    fn a_missing_default_root_is_no_containers_and_a_missing_named_root_is_an_error() {
        let scratch = Scratch::new("missing");
        let root = scratch.0.join("nothing");
        assert_eq!(list(&root, false, |_| true, |_| false).unwrap(), Listing::default());
        let error = list(&root, true, |_| true, |_| false).unwrap_err();
        assert!(error.message.contains("No such file or directory"), "{}", error.message);
    }

    #[test]
    fn the_table_is_laid_out_as_runcs_tabwriter_does() {
        let shown = |id: &str, pid, status, bundle: &str| Shown {
            oci_version: "1.3.0".into(),
            id: id.into(),
            pid,
            status,
            bundle: bundle.into(),
            rootfs: String::new(),
            created: "2026-11-30T08:15:00Z".into(),
            annotations: BTreeMap::new(),
            owner: "alice".into(),
            network: None,
        };
        let table = table(&[
            shown("web", 4242, Status::Running, "/b"),
            shown("a-much-longer-container-id", 0, Status::Stopped, "/users/alice/bundles/web"),
        ]);
        let expected = "\
ID                           PID         STATUS      BUNDLE                     CREATED                OWNER
web                          4242        running     /b                         2026-11-30T08:15:00Z   alice
a-much-longer-container-id   0           stopped     /users/alice/bundles/web   2026-11-30T08:15:00Z   alice
";
        assert_eq!(table, expected);
    }

    #[test]
    fn an_empty_table_is_the_header_and_the_json_is_null() {
        assert_eq!(
            table(&[]),
            "ID          PID         STATUS      BUNDLE      CREATED     OWNER\n"
        );
        assert_eq!(list_json(&[]).unwrap(), "null\n");
    }

    #[test]
    fn the_json_list_is_one_line_in_runcs_field_order() {
        let shown = state("web", Status::Stopped).shown(false);
        assert_eq!(
            list_json(&[shown]).unwrap(),
            "[{\"ociVersion\":\"1.3.0\",\"id\":\"web\",\"pid\":0,\"status\":\"stopped\",\
             \"bundle\":\"/users/alice/bundle\",\"rootfs\":\"/users/alice/bundle/rootfs\",\
             \"created\":\"2026-11-30T08:15:00.5Z\",\"annotations\":{\"io.example\":\"yes\"},\
             \"owner\":\"alice\"}]\n"
        );
    }
}
