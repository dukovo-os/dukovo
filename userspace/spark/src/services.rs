// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Service files (service.toml(5), ADR 0216): what Spark starts at boot
//! and keeps running.
//!
//! Each `NAME.toml` file in `/system/settings/spark/services` describes
//! one service, in TOML, read by the manifest crate as `service check`
//! reads it. The system's own come from
//! `/system/resources/default-settings/spark/services`, which Spark copies
//! in when they are missing, so an administrator turns one off with
//! `enabled = false` rather than by removing it.
//!
//! Spark reads a service's file again each time it starts the service.
//! A file that does not read never takes a service down: Spark says which
//! line is wrong and why, and runs the last copy that read, which it keeps
//! in `/system/state/spark/last-good`. An old file of Phases 9 to 12,
//! `NAME.service` with lines of `key = value` (ADR 0101), is converted to
//! `NAME.toml` with its comments, and kept as `NAME.service.old`.
//!
//! A service reaches the network only as its file says (ADR 0183):
//! `network.outbound = true` lets it connect out, and `network.listen`
//! names the ports it may listen on. `admin.network = true` lets it set
//! the interfaces up, their addresses and routers, as ip(8) does (ADR
//! 0190). `admin.hardware = true` gives it the platform capability, which
//! sets the fans, the LEDs and the ARGB header (ADR 0208),
//! `admin.hardware-read = true` the same capability to read only, and
//! `admin.time = true` the clock capability, which sets the time of day
//! and the real-time clock (ADR 0194), `admin.firewall = true` the
//! firewall capability, which gives the packet filter its rules (ADR
//! 0334), and `admin.tune = true` the kernel settings capability, which
//! changes the kernel's settings (ADR 0476). `memory.jit = true` gives it
//! the jit capability, with which it lets the programs it starts map
//! memory that is writable and executable (ADR 0624), and `people = true`,
//! authd's alone, the domain that people's sessions run below (ADR 0630).
//! The ports a service
//! listens on take what other machines start:
//! they are open while it runs (ADR 0334). A driver program's
//! `devices.pci` names the cards it drives, and Spark gives it each card
//! the kernel left for a program that one matches (ADR 0198). It reaches
//! the tree only through the view Spark builds of what its file declares
//! (`views`, ADR 0217).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use libradix::abi::capability::Rights;
use libradix::abi::errors::File as FileError;
use libradix::abi::resource_domain::OomClass;
use manifest::service::{
    self, DeviceAccess, Health, OVERRIDES, Oom, Override, PciId, Place, Ready, Reopen, Signal,
    Socket, Start,
};
use radix_rt::fs::{Dir, Error};
use radix_rt::println;
use spark_api::graph::Link;
use spark_api::show;

use crate::views;

pub use manifest::service::{Restart, check_name};

/// A second, in nanoseconds, as the supervisor's times are.
const SECOND: u64 = 1_000_000_000;

/// Where Spark keeps the last copy of each service file that read. The
/// releases up to 1.0.0-alpha.1 kept theirs in `good` beside it, which is
/// left to them: a system that goes back to one finds the files its own
/// Spark last read, whatever a newer release's files say (ADR 1362).
pub const GOOD: &str = "system/state/spark/last-good";

/// Where the releases up to 1.0.0-alpha.1 kept theirs.
const OLDER_GOOD: &str = "system/state/spark/good";

/// One service file, as Spark runs it.
#[derive(Clone, Debug)]
pub struct Spec {
    /// The file's name without `.toml`: the service's and its domain's.
    pub name: String,
    pub description: String,
    /// The program's absolute path.
    pub program: String,
    pub arguments: Vec<String>,
    /// Lower starts first; shutdown stops the highest first.
    pub order: u32,
    pub restart: Restart,
    /// The CPU weight of its domain.
    pub weight: u32,
    /// The memory limit of its domain, in pages.
    pub memory_pages: Option<u64>,
    /// Its domain's out-of-memory class: service or app.
    pub oom: OomClass,
    /// Its domain's disk I/O weight.
    pub io_weight: u32,
    /// The bytes it may read and write each second, and the read and
    /// write requests it may make, if its file limits them.
    pub io_read: Option<u64>,
    pub io_write: Option<u64>,
    pub io_read_ops: Option<u64>,
    pub io_write_ops: Option<u64>,
    /// The most threads its domain may have.
    pub threads: u32,
    /// The files each of its processes may have open, if its file says.
    pub open_files: Option<u32>,
    /// More of the environment, as `NAME=value`.
    pub environment: Vec<String>,
    pub enabled: bool,
    /// Whether it may connect out, to any address and port.
    pub outbound: bool,
    /// The ranges of ports it may listen on, as (first, count).
    pub listen: Vec<(u32, u32)>,
    /// Whether it may set the interfaces up: admin.network.
    pub configure: bool,
    /// Whether it gets the platform capability: admin.hardware.
    pub hardware: bool,
    /// Whether it gets the platform capability to read only:
    /// admin.hardware-read.
    pub hardware_read: bool,
    /// Whether it gets the clock capability: admin.time.
    pub time: bool,
    /// Whether it gets the firewall capability: admin.firewall.
    pub firewall: bool,
    /// Whether it gets the kernel settings capability: admin.tune.
    pub tune: bool,
    /// Whether it gets the jit capability: memory.jit.
    pub jit: bool,
    /// Whether it gets a capability to its own domain: domain.
    pub domain: bool,
    /// Whether it gets the capability to `people`, the domain people's
    /// sessions go below: people, authd's alone (ADR 0630).
    pub people: bool,
    /// The places its view holds beyond what every service's does: its
    /// file's, and a container service's Podman's (ADR 0646).
    pub places: Vec<Place>,
    /// The folders Spark makes for it before it builds its view, each its
    /// account's: a container service's state and live folders and those
    /// Podman keeps its files in.
    pub folders: Vec<String>,
    /// The container it runs, with Podman: its file's `[container]`.
    pub container: Option<show::Container>,
    /// The places among `places` that its container mounts, which are
    /// opened by [`Rule::Container`](manifest::way::Rule).
    pub mounted: Vec<String>,
    /// The person its container was asked for by, if its file names one:
    /// the only account beside root that the places in `mounted` may be.
    pub asker: Option<String>,
    /// The folder its view attaches at `/system/state/hull`, in place of
    /// the machine's, for a container service without an account.
    pub hull_state: Option<String>,
    /// The places it mounts filesystems beneath, which it gets as
    /// descriptors too.
    pub mounts: Vec<String>,
    /// Whether it runs with Spark's root, the whole tree, in place of a
    /// view.
    pub whole_tree: bool,
    /// Its `/devices` of one class, `files.disks` or `files.efi-system`,
    /// and how it holds them (ADR 0473).
    pub device_class: Option<(views::DeviceClass, DeviceAccess)>,
    /// The names at the top of the root its view holds (ADR 0473).
    pub root_subvolumes: Vec<String>,
    /// Whether it gets the names capability (ADR 0218).
    pub names: bool,
    /// The names of its secrets.
    pub secrets: Vec<String>,
    /// The names of the certificates Spark copies for it (ADR 0512).
    pub certificates: Vec<String>,
    /// The PCI cards it drives: devices.pci.
    pub devices: Vec<PciId>,
    /// The account it runs as, a bundle's service's own (ADR 0385); when
    /// none, it acts for root.
    pub account: Option<String>,
    /// The commands it runs before and after backups' snapshots, and how
    /// long each may run, in seconds (ADR 0463).
    pub hook_before: Vec<String>,
    pub hook_after: Vec<String>,
    pub hook_seconds: u64,
    /// The services it requires, wants and starts after (ADR 0470).
    pub requires: Vec<String>,
    pub wants: Vec<String>,
    pub after: Vec<String>,
    /// The failed starts in a row after which Spark stops trying; 0 for
    /// never.
    pub give_up_after: u32,
    /// When it is ready, and how long it has to get there.
    pub ready: Ready,
    /// Its health check, if it has one.
    pub health: Option<Health>,
    /// The sockets Spark makes and holds for it (ADR 0477).
    pub sockets: Vec<Socket>,
    /// Whether, once enabled, it starts at the first connection to one of
    /// its sockets rather than at boot.
    pub on_connection: bool,
    /// The signal that asks it to stop, and how long Spark waits for it
    /// to end before it ends its domain, in nanoseconds (ADR 0477): a
    /// container service's is longer than its file's, for Podman to
    /// remove the container after it stopped.
    pub stop_signal: Signal,
    pub stop_timeout: u64,
    /// More groups its processes are in, by name: the groups of sockets
    /// other bundles offer it (ADR 0477).
    pub groups: Vec<String>,
    /// Whether timerd starts it, at the times its file names (ADR 0478):
    /// boot leaves it off.
    pub timer: bool,
    /// What has it open its log files again after logturn(8) moved them,
    /// if its file names its own logs.
    pub reopen: Option<Reopen>,
}

impl Spec {
    /// How many network capabilities it gets: one to connect out, one
    /// for each range of ports it listens on, and one to set the
    /// interfaces up.
    pub fn network_grants(&self) -> usize {
        usize::from(self.outbound) + self.listen.len() + usize::from(self.configure)
    }

    /// The services its file names, each with how: what the service
    /// graph goes by.
    pub fn links(&self) -> Vec<(String, Link)> {
        let requires = self.requires.iter().map(|name| (name.clone(), Link::Requires));
        let wants = self.wants.iter().map(|name| (name.clone(), Link::Wants));
        let after = self.after.iter().map(|name| (name.clone(), Link::After));
        requires.chain(wants).chain(after).collect()
    }
}

/// Reads the service file `name`.toml with `text`.
pub fn parse(name: &str, text: &str, over: Option<&Override>) -> Result<Spec, String> {
    check_name(name)?;
    let file = service::from_toml_over(text, over).map_err(|err| err.to_string())?;
    file.check_links(name)?;
    file.check_certificates(name)?;
    file.check_people(name)?;
    file.check_container_places(name)?;
    let network = &file.permissions.network;
    // A container service runs Podman, with the arguments and the
    // environment that run its container, and holds what Podman needs.
    let account = file.account.as_deref();
    let podman = service::arguments(name, &file);
    let hull_state = service::hull_state(name, &file);
    let mut environment: Vec<String> =
        file.environment.iter().map(|(name, value)| format!("{name}={value}")).collect();
    environment.extend(service::container_environment(name, &file));
    let mut places = file.permissions.places();
    let mut folders = Vec::new();
    let mut mounted = Vec::new();
    if let Some(container) = &file.container {
        mounted = places.iter().map(|place| place.path.clone()).collect();
        mounted.retain(|path| container.mounts(path));
        places = service::join_places(places, service::container_places(name, account));
        folders = service::container_folders(name, account);
    }
    let stop_timeout = u64::from(service::stop_wait(&file)) * SECOND;
    // A service that names certificates starts after certd, which makes
    // this machine's and keeps the rest, when certd is starting too.
    let mut after = file.after;
    let linked = [&file.requires, &file.wants, &after]
        .iter()
        .any(|names| names.iter().any(|name| name == service::CERTD));
    if !file.certificates.is_empty() && !linked {
        after.push(service::CERTD.to_string());
    }
    // One that reads the machine's secrets starts after they are opened.
    // Backup reads its keys itself.
    let linked = [&file.requires, &file.wants, &after]
        .iter()
        .any(|names| names.iter().any(|name| name == service::SECRETS));
    if (!file.secrets.is_empty() || name == "backup") && !linked {
        after.push(service::SECRETS.to_string());
    }
    Ok(Spec {
        name: name.to_string(),
        description: file.description,
        program: file.program,
        arguments: podman.unwrap_or(file.arguments),
        order: file.order,
        restart: file.restart,
        weight: file.limits.cpu_weight,
        memory_pages: file.limits.memory.map(|bytes| bytes.div_ceil(4096)),
        oom: match file.limits.oom {
            Oom::Service => OomClass::Service,
            Oom::App => OomClass::App,
        },
        io_weight: file.limits.io_weight,
        io_read: file.limits.io_read,
        io_write: file.limits.io_write,
        io_read_ops: file.limits.io_read_ops,
        io_write_ops: file.limits.io_write_ops,
        threads: file.limits.threads,
        open_files: file.limits.open_files,
        environment,
        enabled: file.enabled,
        outbound: network.outbound,
        listen: network.listen.iter().map(|p| (u32::from(p.first), p.count())).collect(),
        configure: file.permissions.admin.network,
        hardware: file.permissions.admin.hardware,
        hardware_read: file.permissions.admin.hardware_read,
        time: file.permissions.admin.time,
        firewall: file.permissions.admin.firewall,
        tune: file.permissions.admin.tune,
        jit: file.permissions.memory.jit,
        domain: file.permissions.domain,
        people: file.permissions.people,
        places,
        folders,
        container: file.container.as_ref().map(|container| show::Container {
            image: container.image.clone(),
            ports: container.publish.iter().map(ToString::to_string).collect(),
        }),
        mounted,
        asker: file.container.and_then(|container| container.asker),
        hull_state,
        mounts: file.permissions.files.mount.clone(),
        whole_tree: file.permissions.runs_with_your_access,
        device_class: {
            let files = &file.permissions.files;
            let disks = files.disks.map(|access| (views::DeviceClass::Disks, access));
            disks.or(files.efi_system.map(|access| (views::DeviceClass::EfiSystem, access)))
        },
        root_subvolumes: file.permissions.files.root_subvolumes.clone(),
        names: file.permissions.names,
        secrets: file.secrets,
        certificates: file.certificates,
        devices: file.permissions.devices.pci,
        account: file.account,
        hook_before: file.backup.before,
        hook_after: file.backup.after,
        hook_seconds: u64::from(file.backup.time_limit),
        requires: file.requires,
        wants: file.wants,
        after,
        give_up_after: file.give_up_after,
        ready: file.ready,
        health: file.health,
        sockets: file.sockets,
        on_connection: file.start == Start::OnConnection,
        stop_signal: file.stop.signal,
        stop_timeout,
        groups: file.groups,
        timer: file.timer.is_some(),
        reopen: file.logs.map(|logs| logs.reopen),
    })
}

/// The read and write rights.
const READ_WRITE: Rights = Rights::READ.union(Rights::WRITE);

/// Converts each old `NAME.service` in `dir` that has no `NAME.toml` to
/// one, keeping the old file as `NAME.service.old`; returns how many.
pub fn convert_old(root: &Dir, dir: &str) -> usize {
    let Ok(at) = root.open_dir(dir, READ_WRITE) else { return 0 };
    let Ok(entries) = at.entries() else { return 0 };
    let mut converted = 0;
    for entry in entries {
        let Some(name) = entry.name.strip_suffix(".service") else { continue };
        if at.stat(&format!("{name}.toml")).is_ok() {
            continue;
        }
        match convert(&at, name) {
            Ok(()) => {
                println!(
                    "spark: converted /{dir}/{name}.service to {name}.toml; the old file is \
                     {name}.service.old"
                );
                converted += 1;
            }
            Err(err) => println!("spark: cannot convert /{dir}/{name}.service: {err}"),
        }
    }
    converted
}

/// Converts `name`.service in `dir` to `name`.toml.
fn convert(dir: &Dir, name: &str) -> Result<(), String> {
    let old = format!("{name}.service");
    let text = dir.read_file(&old).map_err(|err| format!("{err}"))?;
    let text = String::from_utf8(text).map_err(|_| String::from("it is not UTF-8 text"))?;
    let converted = manifest::legacy::convert(&text).map_err(|err| err.to_string())?;
    write_new(dir, &format!("{name}.toml"), &converted)?;
    dir.rename(&old, dir, &format!("{old}.old")).map_err(|err| format!("{err}"))?;
    // Sync so the conversion survives a power loss as a whole: the new
    // .toml is already synced by write_new, and this lands the rename.
    dir.sync().map_err(|err| format!("{err}"))
}

/// Writes `text` to `path` in `dir` whole or not at all: to a new file
/// first, synced to the disk, then renamed over it, and the rename
/// synced too. Without the syncs an unclean power loss can leave the
/// file renamed but empty, because the rename reaches the disk while
/// the new file's data is still in the cache behind it; a boot then
/// reads the file as present but blank. (A power cut just after boot
/// used to wipe the service files this way, so no service started.)
pub(crate) fn write_new(dir: &Dir, path: &str, text: &str) -> Result<(), String> {
    write_bytes(dir, path, text.as_bytes())
}

/// Writes `bytes` to `path` in `dir` whole or not at all, as
/// [`write_new`] writes text.
pub(crate) fn write_bytes(dir: &Dir, path: &str, bytes: &[u8]) -> Result<(), String> {
    write_bytes_like(dir, path, bytes, path)
}

/// Gives the file at `path` in `dir` the owner, group and mode of the one
/// at `like`, if that is there.
pub(crate) fn give_access(dir: &Dir, path: &str, like: &str) -> Result<(), Error> {
    match dir.stat(like) {
        Ok(like) => {
            dir.set_access(path, Some(like.owner), Some(like.group), None)?;
            // On its own: a change of owner takes the set-user-ID bit away.
            dir.set_access(path, None, None, Some(like.mode))
        }
        Err(err) if err.is(FileError::NotFound) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Writes `bytes` to `path` in `dir` as [`write_bytes`] does, with the
/// owner, group and mode of the file at `like`, if that is there.
pub(crate) fn write_bytes_like(
    dir: &Dir,
    path: &str,
    bytes: &[u8],
    like: &str,
) -> Result<(), String> {
    let new = format!("{path}.new");
    dir.create(&new)
        .and_then(|file| {
            file.write_all_at(0, bytes)?;
            give_access(dir, &new, like)?;
            // The new file's data must be on the disk before the rename,
            // and the rename on the disk after it.
            file.sync()?;
            dir.rename(&new, dir, path)?;
            dir.sync()
        })
        .map_err(|err| {
            let _ = dir.remove(&new);
            format!("cannot write {path}: {err}")
        })
}

/// The texts a service is read from: its file, and the file in
/// [`OVERRIDES`] that sets keys over it, if there is one (ADR 0386).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Texts {
    pub file: String,
    pub over: Option<String>,
}

/// Reads the text at `path` beneath `root`; None if nothing is there.
fn read_text(root: &Dir, path: &str) -> Result<Option<String>, String> {
    match root.read_file(path) {
        Ok(bytes) => {
            String::from_utf8(bytes).map(Some).map_err(|_| format!("/{path}: it is not UTF-8 text"))
        }
        Err(err) if err.is(FileError::NotFound) => Ok(None),
        Err(err) => Err(format!("/{path}: {err}")),
    }
}

/// Reads service `name`'s file in `dir`, with its override in
/// `dir/settings.d` set over it: what they say and their texts.
pub fn read(root: &Dir, dir: &str, name: &str) -> Result<(Spec, Texts), String> {
    // A name is never a path.
    check_name(name)?;
    let path = format!("{dir}/{name}.toml");
    let file = read_text(root, &path)?.ok_or_else(|| format!("/{path}: no such file"))?;
    let over_path = format!("{dir}/{OVERRIDES}/{name}.toml");
    let over = read_text(root, &over_path)?;
    let read = match &over {
        Some(text) => {
            Some(Override::from_toml(text).map_err(|err| format!("/{over_path}: {err}"))?)
        }
        None => None,
    };
    let spec = parse(name, &file, read.as_ref()).map_err(|err| match &over {
        Some(_) => format!("/{path}, with /{over_path} over it: {err}"),
        None => format!("/{path}: {err}"),
    })?;
    Ok((spec, Texts { file, over }))
}

/// The last copy of service `name`'s file and override that read, if
/// Spark kept one: this release's Spark, or else an older one's, since a
/// release's first start has none of its own.
pub fn good(root: &Dir, name: &str) -> Option<(Spec, Texts)> {
    read(root, GOOD, name).or_else(|_| read(root, OLDER_GOOD, name)).ok()
}

/// Keeps `texts` as the last good copy of service `name`'s file and its
/// override.
pub fn keep_good(root: &Dir, name: &str, texts: &Texts) {
    let file = format!("{name}.toml");
    let overrides = format!("{GOOD}/{OVERRIDES}");
    let kept = make_dirs(root, GOOD)
        .and_then(|()| root.open_dir(GOOD, READ_WRITE).map_err(|err| format!("{err}")))
        .and_then(|dir| write_new(&dir, &file, &texts.file))
        .and_then(|()| match &texts.over {
            Some(text) => make_dirs(root, &overrides)
                .and_then(|()| {
                    root.open_dir(&overrides, READ_WRITE).map_err(|err| format!("{err}"))
                })
                .and_then(|dir| write_new(&dir, &file, text)),
            None => match root.remove(&format!("{overrides}/{file}")) {
                Err(err) if !err.is(FileError::NotFound) => Err(format!("{err}")),
                _ => Ok(()),
            },
        });
    if let Err(err) = kept {
        println!("spark: cannot keep a good copy of {name}'s file in /{GOOD}: {err}");
    }
}

/// Makes `path` beneath `root` and each directory on the way.
pub fn make_dirs(root: &Dir, path: &str) -> Result<(), String> {
    let mut at = String::new();
    for part in path.split('/') {
        if !at.is_empty() {
            at.push('/');
        }
        at.push_str(part);
        // One that is there may be on a read-only filesystem, as
        // /system is, where making it fails as read-only.
        if root.stat(&at).is_ok() {
            continue;
        }
        match root.make_dir(&at) {
            Err(err) if !err.is(FileError::Exists) => return Err(format!("/{at}: {err}")),
            _ => {}
        }
    }
    Ok(())
}
