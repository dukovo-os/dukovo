// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A restore: the keeper makes a container's processes, memory and files
//! again from an image ([`super::image`]), in the domain `hull restore` has
//! just built as `create` builds one.
//!
//! The domain is frozen while it is empty, and its network space quieted,
//! so that nothing runs and no frame goes before the last piece is in
//! place. The number space's clocks are moved so that the container's
//! CLOCK_MONOTONIC and CLOCK_BOOTTIME go on from where the image left them,
//! and the network settings and the memory files, which processes map, are
//! made. Then each process, parents first: made in the domain with the
//! objects every process of the container has and the bounds its record
//! must lie within (`assemble::restore_base`), given its record
//! (radix-process(2)'s `restore`), and given its own capability, which
//! its Linux calls go through and the next checkpoint reaches it by, as
//! a fork leaves a process its own. Once every process is made, the new
//! linuxd adopts the netlink sockets ([`super::linuxd`]): it finds the
//! machine's number of the process that made each then, and no file is
//! open on one yet. The System V objects come next, as a set's undo
//! entries name living processes, by the machine numbers they have now
//! ([`ipc`]); then each process's own capability to its space, its
//! mappings and pages, a segment attached again, and its threads, the one
//! numbered as the process first.
//! The other files come after, as a terminal needs its session and a
//! process file its process; then each is given to every descriptor that
//! held it, and the event queues' watches are added last, once every file
//! they watch is there ([`files`]).
//!
//! Without `--frozen` the network sockets are made, the space is let
//! speak and the domain thawed. With it, the container stays frozen and
//! quiet, and the network sockets wait ([`Deferred`]) for `resume`, as
//! Podman makes the container's network after the runtime has made the
//! container.
//!
//! Any failure stops the domain, which ends what was made, and says which
//! record failed, in `restore.log` too.

mod files;
mod ipc;

use std::collections::BTreeMap;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Instant;

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::capability::Rights;
use radix_abi::checkpoint::RegionFlags;
use radix_abi::startup;
use radix_checkpoint::socket::SocketRecord;
use sysapi::dir::Dir;

use super::image::{self, Image, Mapping, Process, Region, Run, Source};
use super::linuxd;
use super::log::Log;
use super::stats::Restore;
use super::{Calls, Make, Map, micros};
use crate::hull::assemble::{self, Joined, Made};
use crate::hull::plan::{IdMaps, Membership, Namespaces, ProcessPlan, Setting};
use crate::util::strip_os_error;
pub use files::Deferred;

/// What the keeper is asked to restore.
#[derive(Debug)]
pub struct Request<'a> {
    /// The image, read and checked.
    pub image: &'a Image,
    /// The image's folder, then each parent's, nearest first.
    pub folders: &'a [Dir],
    /// The parents' images, nearest first: memory alone.
    pub parents: &'a [Image],
    /// What each process is put in.
    pub joined: &'a Joined,
    /// The container's process, as `config.json` gives it: the
    /// credentials and limits each process's record must lie within.
    pub process: &'a ProcessPlan,
    /// The container's user and group maps, which hold every owner and
    /// group a socket's name is given.
    pub id_maps: &'a IdMaps,
    /// The container's seccomp filter, the first of every chain.
    pub base_filter: &'a [u8],
    /// The network settings the bundle's `linux.sysctl` names.
    pub sysctl: &'a [Setting],
    /// The keeper's own process, process 1's parent.
    pub keeper: u32,
    /// The keeper's slots of the new runtime's standard descriptors.
    pub stdio: [u32; 3],
    /// `--frozen`: the container stays frozen and quiet, its network
    /// sockets made at `resume`.
    pub frozen: bool,
    /// Whether the container has a network space of its own.
    pub own_space: bool,
    /// Its namespaces, as `config.json` names them: an IPC namespace of
    /// its own is where the image's System V objects are made.
    pub namespaces: Namespaces,
    /// `--tcp-established`: the image's established TCP connections are
    /// taken, as CRIU takes them only when asked.
    pub tcp_established: bool,
    /// `--file-locks`: the image's locks are taken.
    pub file_locks: bool,
    /// The keeper's slot of its end of the new linuxd's control socket.
    pub linuxd: u32,
    /// The keeper's slot of linuxd's filesystem's root, beneath which a
    /// netlink socket's file is opened.
    pub linuxd_root: u32,
}

/// A restored container.
#[derive(Debug)]
pub struct Restored {
    /// Process 1, which the keeper holds.
    pub first: Made,
    /// The keeper's slots of the other processes, by number, which it
    /// lets go once nothing waits to be given to them.
    pub others: BTreeMap<u32, u32>,
    /// The network sockets `resume` makes, with `--frozen`.
    pub deferred: Deferred,
    pub stats: Restore,
}

/// What a `--frozen` restore leaves for `resume` to do before the
/// container is thawed.
#[derive(Debug)]
pub struct Thawing {
    /// The network sockets to make, and give to the processes.
    pub deferred: Deferred,
    /// The keeper's slots of the processes but process 1, which the
    /// sockets are given to.
    pub others: BTreeMap<u32, u32>,
    /// Whether the network space is quiet, to be let speak.
    pub quiet: bool,
}

impl Thawing {
    /// Makes the network sockets and gives them to their processes, lets
    /// the space speak, and lets go of the keeper's slots of the
    /// processes: what is left before the domain is thawed.
    ///
    /// # Errors
    ///
    /// The socket that could not be made, or the space that could not be
    /// let speak: what was made of the container cannot go on then.
    pub fn finish(self, calls: &mut dyn Calls) -> Result<(), String> {
        let made = self.deferred.make(calls);
        let spoke = if self.quiet { calls.set_quiet(false) } else { Ok(()) };
        for &slot in self.others.values() {
            calls.system().close(slot);
        }
        made.and(spoke)
    }
}

/// Restores `request`'s image, logging to `log`.
///
/// # Errors
///
/// The first step that failed; the domain is stopped then.
pub fn restore(
    calls: &mut dyn Calls,
    request: &Request<'_>,
    log: &mut Log,
) -> Result<Restored, String> {
    let began = Instant::now();
    let mut restoring = Restoring {
        calls,
        request,
        log,
        stats: Restore::default(),
        processes: BTreeMap::new(),
        machines: BTreeMap::new(),
        spaces: BTreeMap::new(),
        segments: BTreeMap::new(),
        shared: BTreeMap::new(),
        mapped: BTreeMap::new(),
        shared_files: BTreeMap::new(),
        pages_files: BTreeMap::new(),
        pieces_max: pieces_max(request.parents),
    };
    let restored = restoring.run();
    restoring.let_go();
    let Restoring { calls, log, mut stats, processes, .. } = restoring;
    match restored {
        Ok((first, deferred)) => {
            stats.restore_time = micros(began.elapsed());
            log.line(format_args!("restored in {} us", stats.restore_time));
            let mut others = processes;
            others.remove(&1);
            Ok(Restored { first, others, deferred, stats })
        }
        Err(why) => {
            log.line(format_args!("failed: {why}"));
            calls.stop();
            Err(why)
        }
    }
}

/// A restore under way.
struct Restoring<'a, 'b> {
    calls: &'a mut dyn Calls,
    request: &'a Request<'b>,
    log: &'a mut Log,
    stats: Restore,
    /// The keeper's slot of each process made, by number.
    processes: BTreeMap<u32, u32>,
    /// The machine number each process made has, by the one it had.
    machines: BTreeMap<u64, u64>,
    /// The keeper's slot of each process's space.
    spaces: BTreeMap<u32, u32>,
    /// The number of each System V segment made, by the token of its
    /// pages, which its mappings name.
    segments: BTreeMap<u64, u32>,
    /// The first mapping of each shared memory's pages, by token, which
    /// the others map again.
    shared: BTreeMap<u64, FirstShared>,
    /// The files private mappings map, opened, by path.
    mapped: BTreeMap<String, u32>,
    /// The files shared mappings show, opened, by path and whether to write
    /// too.
    shared_files: BTreeMap<(String, bool), u32>,
    /// The pages files of the image and its parents, opened, by folder
    /// and name.
    pages_files: BTreeMap<(usize, String), OwnedFd>,
    /// The most pieces ([`pieces`]) one run may come to.
    pieces_max: usize,
}

impl Restoring<'_, '_> {
    fn run(&mut self) -> Result<(Made, Deferred), String> {
        let image = self.request.image;
        let header = &image.header;
        if header.options.pre_dump {
            return Err("the image is a pre-dump, which holds memory alone".into());
        }
        let lacking = header.cpu.lacking(&image::features());
        if !lacking.is_empty() {
            return Err(format!(
                "the image's programs may use {}, which this processor lacks",
                lacking.join(", ")
            ));
        }
        self.check_options()?;
        if !self.calls.freeze()? {
            return Err("the empty domain did not freeze".into());
        }
        if self.request.own_space {
            self.calls.set_quiet(true)?;
            self.set_settings()?;
        }
        self.move_clocks()?;
        let mut files = files::Files::new(self.request)?;
        files.make_memory_files(self.calls)?;
        let began = Instant::now();
        for process in &image.processes {
            self.make_process(process)?;
        }
        linuxd::adopt(self.calls.system(), self.request.linuxd, &image.linuxd)
            .map_err(|why| format!("{}: {why}", image::LINUXD))?;
        if self.request.namespaces.ipc == Membership::New {
            self.segments = files.make_ipc(self.calls, &self.machines)?;
        }
        for process in &image.processes {
            self.make_memory(process, &files)?;
            self.make_threads(process)?;
        }
        self.stats.forking_time = micros(began.elapsed());
        self.log.line(format_args!("made {} processes", image.processes.len()));
        let deferred = files.make_all(self.calls, &self.processes, self.log)?;
        let first = *self.processes.get(&1).ok_or("the image has no process 1")?;
        let machine = self.calls.system().number(first)?;
        if !self.request.frozen {
            if self.request.own_space {
                self.calls.set_quiet(false)?;
            }
            self.calls.thaw()?;
        }
        Ok((Made { slot: first, local: 1, machine }, deferred))
    }

    /// Refuses what the image holds that the restore was not asked to
    /// take, as CRIU does: an established TCP connection, one that waits
    /// for its listener's `accept` too, without `--tcp-established`, a
    /// lock without `--file-locks`; System V objects, for a container with
    /// no IPC namespace of its own to make them in; network sockets, for
    /// one on the person's own network; and any image, for one in another
    /// process's number space, which the keeper cannot number processes
    /// in.
    fn check_options(&self) -> Result<(), String> {
        let image = self.request.image;
        if let Membership::Of(pid) = self.request.namespaces.pid {
            return Err(format!(
                "the container shares the process numbers of process {pid}, and a restore \
                 numbers processes only in a number space of the container's own"
            ));
        }
        if self.request.namespaces.ipc != Membership::New && !image.ipc.is_empty() {
            return Err("the image holds System V objects, and the container has no IPC \
                        namespace of its own"
                .into());
        }
        if self.request.joined.network.is_none() && !image.sockets.is_empty() {
            return Err("the image holds network sockets, and the container is on the person's \
                        own network, where a restore makes none"
                .into());
        }
        if !self.request.tcp_established {
            for socket in &image.sockets {
                let record = SocketRecord::read(&socket.record)
                    .map_err(|why| format!("{}: {}", image::SOCKETS, image::record_error(why)))?;
                if record.holds_connections() {
                    return Err("the image holds an established TCP connection: restore with \
                                --tcp-established"
                        .into());
                }
            }
        }
        if !self.request.file_locks {
            for file in &image.files {
                if image::file_record(file)?.locks().next().is_some() {
                    return Err("the image holds a lock: restore with --file-locks".into());
                }
            }
        }
        Ok(())
    }

    /// Sets the network settings of the image, which the reader held to
    /// what `linux.sysctl` takes, but those the bundle's `linux.sysctl`
    /// names: its value, which the build set, stands, as it would for a
    /// container `create` made from the bundle.
    fn set_settings(&mut self) -> Result<(), String> {
        for setting in &self.request.image.header.settings {
            if self.request.sysctl.iter().any(|named| named.name == setting.name) {
                self.log
                    .line(format_args!("the network setting {} stays the bundle's", setting.name));
                continue;
            }
            self.calls.set_setting(&setting.name, &setting.value)?;
        }
        Ok(())
    }

    /// Moves the number space's clocks so that the container's go on from
    /// the image's: the offsets are what the image's clocks were less the
    /// machine's now.
    fn move_clocks(&mut self) -> Result<(), String> {
        let then = self.request.image.header.clocks;
        let now = self.calls.clocks()?;
        let offset = |then: u64, now: u64| {
            i64::try_from(i128::from(then) - i128::from(now))
                .map_err(|_| "the image's clocks are too far from this machine's".to_string())
        };
        let monotonic = offset(then.monotonic_ns, now.monotonic_ns)?;
        let boottime = offset(then.boottime_ns, now.boottime_ns)?;
        self.calls.set_clock_offsets(monotonic, boottime)?;
        let away = now.realtime_ns.saturating_sub(then.realtime_ns) / 1_000_000_000;
        self.log.line(format_args!("the container was away {away} s; its clocks go on"));
        Ok(())
    }

    /// Makes `process`, and gives it its record.
    fn make_process(&mut self, process: &Process) -> Result<(), String> {
        let pid = process.entry.pid;
        let joined = self.request.joined;
        let slot = self.calls.system().create_process_in(joined.domain)?;
        self.processes.insert(pid, slot);
        let named = |why: String| format!("process {pid}: {why}");
        assemble::restore_base(self.calls.system(), slot, joined, self.request.process)
            .map_err(named)?;
        let parent = match process.entry.parent {
            0 => self.request.keeper,
            parent => self.slot(parent)?,
        };
        self.calls
            .restore(slot, &process.record, parent, self.request.base_filter)
            .map_err(|why| format!("{}: {why}", image::process_name(pid)))?;
        // The kernel's Linux calls (exit, kill, exec) go through a
        // process's own capability, which a restore does not give it.
        // Process 1 holds itself as `start` leaves the process the keeper
        // made; every other process as a fork leaves it, with every right,
        // so that `process_of` reaches it at the next checkpoint. A process
        // that had ended is a zombie once its record is given, its
        // capability space gone with its end, as a zombie's is.
        if !process.ended {
            let own = if pid == 1 { Rights::READ.union(Rights::CONTROL) } else { Rights::ALL };
            self.calls.system().share(slot, slot, startup::SLOT_PROCESS, own).map_err(named)?;
        }
        let machine = self.calls.system().number(slot).map_err(named)?;
        self.machines.insert(process.entry.machine, machine);
        Ok(())
    }

    /// The keeper's slot of process `pid`, made already.
    fn slot(&self, pid: u32) -> Result<u32, String> {
        self.processes.get(&pid).copied().ok_or_else(|| format!("process {pid} is not made"))
    }

    /// Maps `process`'s memory, with its pages: none for a process that
    /// had ended.
    fn make_memory(&mut self, process: &Process, files: &files::Files<'_>) -> Result<(), String> {
        if process.memory.regions.is_empty() && process.threads.is_empty() {
            return Ok(());
        }
        let pid = process.entry.pid;
        let slot = self.slot(pid)?;
        let space = self.calls.space_of(slot)?;
        self.spaces.insert(pid, space);
        // Its memory calls go through its own capability to its space, as
        // a fork and an exec give it one.
        self.calls.system().share(slot, space, startup::SLOT_SPACE, Rights::ALL)?;
        for region in &process.memory.regions {
            self.map(pid, space, region, files).map_err(|why| {
                format!("{} at {:#x}: {why}", image::memory_name(pid), region.start)
            })?;
        }
        Ok(())
    }

    /// Makes `process`'s threads, the one numbered as the process first,
    /// as the kernel takes them.
    fn make_threads(&mut self, process: &Process) -> Result<(), String> {
        let pid = process.entry.pid;
        let slot = self.slot(pid)?;
        let mut threads: Vec<(u32, &[u8])> = process
            .entry
            .threads
            .iter()
            .copied()
            .zip(process.threads.iter().map(Vec::as_slice))
            .collect();
        threads.sort_by_key(|&(tid, _)| tid != pid);
        for (tid, record) in threads {
            self.calls
                .restore_thread(slot, record)
                .map_err(|why| format!("{}: {why}", image::thread_name(pid, tid)))?;
        }
        Ok(())
    }

    /// Lets go of the spaces and mapped files the restore took: the
    /// processes hold what they need of them.
    fn let_go(&mut self) {
        let mapped = self.mapped.values().chain(self.shared_files.values());
        let taken = self.spaces.values().chain(mapped);
        for slot in taken.copied().collect::<Vec<_>>() {
            self.calls.system().close(slot);
        }
        self.spaces.clear();
        self.mapped.clear();
        self.shared_files.clear();
    }

    /// Maps `region` in process `pid`'s `space`, with its pages.
    fn map(
        &mut self,
        pid: u32,
        space: u32,
        region: &Region,
        files: &files::Files<'_>,
    ) -> Result<(), String> {
        let (at, size, rights) = (region.start, region.size(), region.rights);
        match region.kind {
            Mapping::PrivateAnonymous => {
                self.calls.map(space, &Map::Anonymous { at, size, rights, shared: false })?;
            }
            Mapping::PrivateFile => {
                let path = region.path.as_deref().ok_or("a mapping of a file names none")?;
                let file = self.mapped_file(path)?;
                let map =
                    Map::File { at, size, rights, shared: false, file, offset: region.offset };
                self.calls.map(space, &map)?;
            }
            Mapping::SharedAnonymous => {
                if let Some(&first) = self.shared.get(&region.token) {
                    let from_address = within_first(first, region)?;
                    let from = first.space;
                    self.calls.map(space, &Map::Like { from, from_address, at, size, rights })?;
                    return Ok(());
                }
                self.calls.map(space, &Map::Anonymous { at, size, rights, shared: true })?;
                let first =
                    FirstShared { space, start: at, end: region.end, offset: region.offset };
                self.shared.insert(region.token, first);
            }
            Mapping::MemoryFile => {
                let file =
                    files.memory_file(region.token).ok_or("a memory file the image lacks")?;
                let map = Map::File { at, size, rights, shared: true, file, offset: region.offset };
                self.calls.map(space, &map)?;
                // Its pages were written into the file itself.
                return Ok(());
            }
            Mapping::SharedFile => {
                let path = region.path.as_deref().ok_or("a mapping of a file names none")?;
                let writes = region.flags & RegionFlags::MAY_WRITE.bits() != 0;
                let file = self.shared_file(path, writes)?;
                let map = Map::File { at, size, rights, shared: true, file, offset: region.offset };
                self.calls.map(space, &map)?;
                // Its pages are the file's.
                return Ok(());
            }
            Mapping::Vdso => {
                let vdso = self.request.image.header.vdso.as_ref().ok_or("no vDSO in hull.json")?;
                let same = self.calls.map_vdso(space, at, &vdso.build_id()?, vdso.entries)?;
                if !same {
                    self.log
                        .line(format_args!("process {pid}: this kernel's vDSO is another build"));
                }
                return Ok(());
            }
            // `map_vdso` maps them with the vDSO.
            Mapping::Clock => return Ok(()),
            Mapping::Segment => {
                let id = *self.segments.get(&region.token).ok_or("a segment ipc.json lacks")?;
                self.calls.map(space, &Map::Segment { id, at, rights })?;
                // `ipc_restore` filled it.
                return Ok(());
            }
        }
        let pages = if region.kind.shared() {
            (0, image::shared_name(region.token))
        } else {
            (0, image::pages_name(pid))
        };
        for run in &region.runs {
            self.load(pid, space, run, &pages)?;
        }
        Ok(())
    }

    /// The file at `path` that private mappings map, opened once and checked
    /// against the image's digest of it: a library that changed since the
    /// checkpoint is refused rather than run.
    fn mapped_file(&mut self, path: &str) -> Result<u32, String> {
        if let Some(&file) = self.mapped.get(path) {
            return Ok(file);
        }
        let expected = self.request.image.mapped.get(path).ok_or("mapped.json lacks it")?;
        let digest = self.calls.digest(path.as_bytes())?;
        if &digest != expected {
            return Err(format!("{path} has changed since the checkpoint"));
        }
        let read = Rights::READ.bits() | Rights::EXECUTE.bits();
        let open = Make::Open { path: path.as_bytes().to_vec(), rights: read, directory: false };
        let file = self.calls.make(&open)?;
        self.mapped.insert(path.into(), file);
        Ok(file)
    }

    /// The file at `path` that shared mappings show, opened once to read
    /// and once to write too. It is not checked against a digest: a program
    /// that shares a file sees what others write to it at any time.
    fn shared_file(&mut self, path: &str, writes: bool) -> Result<u32, String> {
        let key = (path.to_string(), writes);
        if let Some(&file) = self.shared_files.get(&key) {
            return Ok(file);
        }
        let mut rights = Rights::READ.bits() | Rights::EXECUTE.bits();
        if writes {
            rights |= Rights::WRITE.bits();
        }
        let open = Make::Open { path: path.as_bytes().to_vec(), rights, directory: false };
        let file = self.calls.make(&open)?;
        self.shared_files.insert(key, file);
        Ok(file)
    }

    /// Fills `run` of process `pid`'s space, from the pages file `pages`
    /// of the image's folder or one of its parents'.
    fn load(
        &mut self,
        pid: u32,
        space: u32,
        run: &Run,
        pages: &(usize, String),
    ) -> Result<(), String> {
        let folders = self.request.folders;
        match run.from {
            Source::Image { at } => {
                let file = pages_file(&mut self.pages_files, folders, pages)?;
                self.calls.load_pages(space, run.address, file, at * PAGE_SIZE, run.pages)?;
                self.stats.pages_restored += run.pages;
            }
            Source::Process { process, address } => {
                let from = *self.spaces.get(&process).ok_or("its pages' process is not made")?;
                self.calls.share_pages(space, (from, address), run.address, run.pages)?;
                self.stats.pages_skipped_cow += run.pages;
            }
            Source::Parent => {
                let asked = (pid, run.address, run.pages);
                for piece in pieces(self.request.parents, asked, self.pieces_max)? {
                    let name = (piece.folder, image::pages_name(piece.pid));
                    let file = pages_file(&mut self.pages_files, folders, &name)?;
                    let offset = piece.at * PAGE_SIZE;
                    self.calls.load_pages(space, piece.address, file, offset, piece.pages)?;
                    self.stats.pages_restored += piece.pages;
                }
            }
        }
        Ok(())
    }
}

/// The first mapping of shared memory's pages a restore made, which the
/// other mappings of those pages map again.
#[derive(Debug, Clone, Copy)]
struct FirstShared {
    /// The keeper's slot of its space.
    space: u32,
    start: u64,
    end: u64,
    /// The offset of its first page in the shared pages.
    offset: u64,
}

/// Where in `first`'s space the pages `region`, another mapping of the
/// same shared pages, maps start.
///
/// # Errors
///
/// A mapping of pages outside the first mapping's: a checkpoint writes
/// the pages of the first alone, and refuses such a mapping.
fn within_first(first: FirstShared, region: &Region) -> Result<u64, String> {
    region
        .offset
        .checked_sub(first.offset)
        .and_then(|into| first.start.checked_add(into))
        .filter(|&from| from.checked_add(region.size()).is_some_and(|end| end <= first.end))
        .ok_or_else(|| "it maps shared memory beyond the first mapping of it".into())
}

/// Why a run of a parent image is refused whose pages, or the pages a fork
/// shared with it, end past the last address.
const PAST_MEMORY: &str = "a run of the parent image names pages past the end of memory";

/// The pages file `name.1` of folder `name.0` of `folders`, opened once
/// and kept in `opened`.
fn pages_file<'a>(
    opened: &'a mut BTreeMap<(usize, String), OwnedFd>,
    folders: &[Dir],
    name: &(usize, String),
) -> Result<BorrowedFd<'a>, String> {
    if !opened.contains_key(name) {
        let folder = folders.get(name.0).ok_or("the image's parent is not open")?;
        let file = folder
            .open_at(&name.1, false)
            .map_err(|error| format!("{}: {}", name.1, strip_os_error(&error)))?;
        opened.insert(name.clone(), file);
    }
    Ok(opened[name].as_fd())
}

/// Pages a parent image holds: `pages` pages of the pages file of process
/// `pid` in folder `folder`, from its page `at`, for the pages from
/// `address`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    folder: usize,
    pid: u32,
    at: u64,
    address: u64,
    pages: u64,
}

/// The most pieces the pages of one run may come to in `parents`: they are
/// each a page of its own in every process they are looked up in, so that a
/// run there parts them at one place at most.
fn pieces_max(parents: &[Image]) -> usize {
    let regions = parents.iter().flat_map(|image| &image.processes).flat_map(|p| &p.memory.regions);
    1 + regions.map(|region| region.runs.len()).sum::<usize>()
}

/// Where the pages asked for, those of process `asked.0` from address
/// `asked.1` for `asked.2` pages, were when the parent image `parents[0]`
/// was written, which no write has changed since: in its pages files, or in
/// its parent's. Pages a fork shared with another process then are that
/// process's pages then, read as its own, as the other process may have
/// written its since. Pages no run names were never written: they stay
/// empty. There are at most `most` ([`pieces_max`]).
///
/// # Errors
///
/// A parent without the process or its mapping there, a chain longer than
/// the images given, or runs no checkpoint writes: that name the same
/// pages again and again, or pages of another process that are not in its
/// own pages file.
fn pieces(parents: &[Image], asked: (u32, u64, u64), most: usize) -> Result<Vec<Piece>, String> {
    let mut lookup = Lookup { parents, most, found: Vec::new() };
    lookup.look(asked, asked.1, (1, false))?;
    Ok(lookup.found)
}

/// A lookup of pages in the parent images.
struct Lookup<'a> {
    parents: &'a [Image],
    /// The most pieces the pages may come to.
    most: usize,
    found: Vec<Piece>,
}

impl Lookup<'_> {
    /// Finds the pages process `pid` had from `address`, for `pages`
    /// pages, in the image `parents[depth - 1]`, `shared` if another
    /// process there has them from it: those of the restored process from
    /// `to`.
    fn look(
        &mut self,
        (pid, address, pages): (u32, u64, u64),
        to: u64,
        (depth, shared): (usize, bool),
    ) -> Result<(), String> {
        let parent =
            self.parents.get(depth - 1).ok_or("a run is in a parent image that is not there")?;
        let process = parent.process(pid).ok_or("the parent image lacks the process")?;
        let end = pages
            .checked_mul(PAGE_SIZE)
            .and_then(|size| address.checked_add(size))
            .ok_or(PAST_MEMORY)?;
        // `Image::read` has checked that they are in order and apart.
        let regions = &process.memory.regions;
        let region = regions
            .get(regions.partition_point(|region| region.end <= address))
            .filter(|region| region.holds(address) && end <= region.end)
            .ok_or("the parent image lacks the mapping")?;
        let run_end = |run: &Run| run.address + run.pages * PAGE_SIZE;
        let first = region.runs.partition_point(|run| run_end(run) <= address);
        let runs = region.runs[first..].iter().take_while(|run| run.address < end);
        for run in runs {
            let from = run.address.max(address);
            let (skip, count) = (from - run.address, (run_end(run).min(end) - from) / PAGE_SIZE);
            let to = to + (from - address);
            match run.from {
                Source::Image { .. } if self.found.len() == self.most => {
                    return Err("the parent image's runs name the same pages again and again, as \
                                no checkpoint writes them"
                        .into());
                }
                Source::Image { at } => {
                    let at = at + skip / PAGE_SIZE;
                    self.found.push(Piece { folder: depth, pid, at, address: to, pages: count });
                }
                // The process that wrote them first has them in its pages
                // file.
                Source::Process { .. } | Source::Parent if shared => {
                    return Err("a run of the parent image shares pages of a process that has \
                                them from elsewhere"
                        .into());
                }
                Source::Process { process, address: theirs } => {
                    let theirs = theirs.checked_add(skip).ok_or(PAST_MEMORY)?;
                    self.look((process, theirs, count), to, (depth, true))?;
                }
                Source::Parent => self.look((pid, from, count), to, (depth + 1, false))?,
            }
        }
        Ok(())
    }
}
