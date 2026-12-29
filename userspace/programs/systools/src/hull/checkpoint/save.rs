// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A checkpoint: the keeper's walk of its container, which writes the
//! image ([`super::image`]).
//!
//! The domain is frozen, unless `pause` froze it already, and settled, so
//! that every thread waits on its way back to user mode with no call half
//! done; the network space is quieted, so that no frame comes or goes
//! while the sockets are read. Then each process's record, its threads'
//! and its mappings are read, linuxd's state ([`super::linuxd`]) and the
//! System V objects', with every refusal the kernel or Hull makes, before
//! anything large is written; then the open files ([`files`]), the memory
//! ([`memory`]), the System V objects, linuxd's state, the network
//! settings and the clocks, and `hull.json` last, so that an image without
//! it is one that was not finished.
//!
//! The processes are written parents first, in the order a restore makes
//! them: the kernel names, for pages a fork left shared, the space that
//! wrote them first, which is then one a restore has made already.
//!
//! With `--pre-dump` only the memory is written, and each space starts
//! noting the pages written from then on (radix-address-space(2)'s
//! `track_writes`), so that the next checkpoint, naming this image as its
//! parent, writes those alone and leaves the rest to it. A process that
//! was not in the parent image, or whose number another process has taken
//! since, is written whole; so is every one when the pages written are not
//! noted since the parent image, as a save of those written alone notes
//! them anew: after another checkpoint with a parent, or a failed one.
//!
//! Afterwards the container is stopped, as runc destroys a checkpointed
//! container, unless `--leave-running` or `--pre-dump` asked that it go
//! on: then it is let speak and thawed again, or left frozen if `pause`
//! had frozen it. The image is on its disk before the container stops, as
//! nothing else has its state then; a checkpoint that fails leaves none of
//! its files.

mod files;
mod memory;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::time::{Duration, Instant};

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::checkpoint::{RegionFlags, RegionKind};
use radix_checkpoint::check::RIP;
use radix_checkpoint::ipc::{IpcKind, IpcRecord};
use radix_checkpoint::process::ProcessRecord;
use radix_checkpoint::thread::ThreadRecord;

use super::image::{
    self, Clocks, Cpu, FILES_DATA, FORMAT, Folder, HEADER, Header, Image, IpcObject, Mapping,
    Options, ProcessEntry, Region, SETTINGS, Setting, Vdso, record_error,
};
use super::linuxd;
use super::log::{self, Log};
use super::stats::{self, Dump};
use super::{Area, Calls, SETTLE_TIME, Saved, micros};
use crate::hull::keeper::FREEZE_TIME;
use crate::hull::plan::{Membership, Namespaces};
use crate::util::strip_os_error;

/// The most threads a process may have, as the image reads them.
const THREADS_MAX: u32 = 1 << 16;

/// What the keeper is asked to checkpoint.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    /// The container's ID.
    pub id: &'a str,
    pub options: Options,
    /// `--parent-path`, as given, and the image it names, read.
    pub parent: Option<(&'a str, &'a Image)>,
    /// The clocks of the pre-dump since which the container's spaces note
    /// the pages written: [`Done::noted_since`] of the last checkpoint,
    /// none after one that failed.
    pub noted_since: Option<Clocks>,
    /// The keeper's slot of process 1, and its machine number: the
    /// keeper made it, and `process_of` gives no capability to a process
    /// its caller made.
    pub first: (u32, u64),
    /// The machine numbers of the processes `hull exec` started, which
    /// the keeper made too.
    pub exec: &'a [u64],
    /// Whether the container has a network space of its own, which is
    /// quieted and whose settings go in the image.
    pub own_space: bool,
    /// Whether it is in a network space, its own or another process's,
    /// which a restore makes its network sockets in: a container on the
    /// person's own network is in none.
    pub in_space: bool,
    /// Its namespaces, as `config.json` names them: the System V objects
    /// of an IPC namespace of its own go in the image.
    pub namespaces: Namespaces,
    /// The keeper's slot of its end of linuxd's control socket.
    pub linuxd: u32,
}

impl Request<'_> {
    /// Whether the container is stopped once its image is written.
    fn stops(&self) -> bool {
        !self.options.leave_running && !self.options.pre_dump
    }
}

/// What a checkpoint did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    /// Whether the domain was stopped, and the container is to be deleted.
    pub stopped: bool,
    /// The next checkpoint's [`Request::noted_since`].
    pub noted_since: Option<Clocks>,
    /// The times and counts written to `stats-dump`.
    pub stats: Dump,
}

/// Checkpoints the container to the image folder `image`, with `dump.log`
/// and `stats-dump` in `work`.
///
/// # Errors
///
/// Why it could not, the container then going on as it was.
pub fn checkpoint(
    calls: &mut dyn Calls,
    request: &Request<'_>,
    image: &Folder,
    work: &Folder,
) -> Result<Done, String> {
    if let Some((path, parent)) = request.parent {
        image::check_parent(request.id, &parent.header)
            .map_err(|why| format!("--parent-path {path}: {why}"))?;
    }
    check_namespaces(request.namespaces)?;
    let mut log = Log::to(work.create(log::DUMP)?);
    if let Some((path, parent)) = request.parent
        && request.noted_since != Some(parent.header.clocks)
    {
        log.line(format_args!(
            "the pages written since {path} are not known: every page is written"
        ));
    }
    let began = Instant::now();
    let paused = calls.frozen()?;
    if paused {
        log.line("the container is paused already");
    } else if !calls.freeze()? {
        // A thaw that fails leaves nothing more to say than the freeze did.
        let _ = calls.thaw();
        let why = format!(
            "could not freeze the container's processes within {} s",
            FREEZE_TIME.as_secs()
        );
        log.line(&why);
        return Err(why);
    }
    let mut stats = Dump { freezing_time: micros(began.elapsed()), ..Dump::default() };
    log.line(format_args!("frozen in {} us", stats.freezing_time));
    let frozen_at = Instant::now();
    // Quieted only once settled: a container that does not settle goes
    // on as it was.
    let mut quiet = false;
    let written = settle(calls, &mut log)
        .and_then(|()| {
            if request.own_space && !request.options.pre_dump {
                calls.set_quiet(true)?;
                quiet = true;
            }
            Ok(())
        })
        .and_then(|()| {
            let mut walk = Walk {
                calls,
                request,
                image,
                log: &mut log,
                stats: &mut stats,
                writing: Duration::ZERO,
                taken: Vec::new(),
            };
            walk.write()
        });
    let stopped = written.is_ok() && request.stops();
    let ended = if let Err(why) = &written {
        log.line(format_args!("failed: {why}"));
        go_on(calls, quiet, paused)
    } else if stopped {
        // With the space still quiet: no FIN or RST tells a peer.
        calls.stop();
        log.line("stopped the container");
        Ok(())
    } else {
        go_on(calls, quiet, paused)
    };
    stats.frozen_time = micros(frozen_at.elapsed());
    if written.is_err()
        && let Err(why) = image.remove_made()
    {
        log.line(format_args!("a file of the image stays: {why}"));
    }
    let clocks = written?;
    ended?;
    // The image is whole without them, and the container may be gone.
    if let Err(why) = work.write(stats::DUMP, &stats.bytes()) {
        log.line(format_args!("the times and counts are not written: {why}"));
    }
    log.line(format_args!("done in {} us", micros(began.elapsed())));
    let noted_since = match request.parent {
        _ if request.options.pre_dump => Some(clocks),
        // Its save noted the pages written anew.
        Some(_) => None,
        None => request.noted_since,
    };
    Ok(Done { stopped, noted_since, stats })
}

/// Refuses, before anything is frozen, a container in namespaces no image
/// carries: its maker's IPC namespace, whose System V objects are the
/// machine's `/devices/shm`'s, which every other program changes and
/// whose semaphores the end of the container's processes undoes; another
/// process's IPC namespace, whose objects are that process's and change
/// with it; and another process's number space, which a restore cannot
/// number its processes in, as only the container's own is the keeper's
/// to number.
fn check_namespaces(namespaces: Namespaces) -> Result<(), String> {
    if namespaces.ipc == Membership::Maker {
        return Err("the container is in its maker's IPC namespace, whose System V objects are \
                    the machine's /devices/shm and go in no image: give it an IPC namespace of \
                    its own"
            .into());
    }
    if let Membership::Of(pid) = namespaces.ipc {
        return Err(format!(
            "the container is in the IPC namespace of process {pid}, whose System V objects \
             are that process's and go in no image: give it an IPC namespace of its own"
        ));
    }
    if let Membership::Of(pid) = namespaces.pid {
        return Err(format!(
            "the container shares the process numbers of process {pid}, and a restore numbers \
             processes only in a number space of the container's own"
        ));
    }
    Ok(())
}

/// Settles the frozen domain, within [`SETTLE_TIME`].
fn settle(calls: &mut dyn Calls, log: &mut Log) -> Result<(), String> {
    let began = Instant::now();
    let (settled, unsettled) = calls.settle(SETTLE_TIME)?;
    if !settled {
        return Err(format!(
            "{unsettled} of the container's threads did not settle within {} s",
            SETTLE_TIME.as_secs()
        ));
    }
    log.line(format_args!("settled in {} us", micros(began.elapsed())));
    Ok(())
}

/// Lets the container go on after a checkpoint that leaves it, or that
/// failed: lets its space speak and thaws it, unless `pause` froze it.
fn go_on(calls: &mut dyn Calls, quiet: bool, paused: bool) -> Result<(), String> {
    let spoke = if quiet { calls.set_quiet(false) } else { Ok(()) };
    let thawed = if paused { Ok(()) } else { calls.thaw() };
    spoke.and(thawed)
}

/// A thread of a process, its record read.
#[derive(Debug)]
struct Thread {
    number: u32,
    record: Vec<u8>,
    /// Where it goes on.
    rip: u64,
    /// Its signal frames pushed in the vDSO and not yet returned from.
    vdso_frames: u32,
    /// The state components its extended state holds.
    xsave: u64,
}

/// A process of the container, its records and mappings read.
#[derive(Debug)]
struct Found {
    pid: u32,
    machine: u64,
    /// The keeper's slot of it.
    slot: u32,
    parent: u32,
    record: Vec<u8>,
    /// Its threads, none for a pre-dump.
    threads: Vec<Thread>,
    /// The keeper's slot of its address space, none if it has ended and
    /// waits for its parent: it has no memory, files or threads then.
    space: Option<u32>,
    /// Its mappings, before their runs.
    regions: Vec<Region>,
    /// What the kernel names its vDSO by, if it maps one.
    vdso: Option<Vdso>,
}

/// A System V segment of the container.
#[derive(Debug, Clone, Copy)]
struct Segment {
    id: u32,
    /// Its size in whole pages, as every mapping of it maps it.
    size: u64,
    /// Its place among the objects.
    object: usize,
}

/// The container's System V objects, read before anything is written:
/// each a record, and a segment the bytes the memory walk writes of it.
#[derive(Debug, Default)]
struct Ipc {
    objects: Vec<IpcObject>,
    /// The segments, by the token of their pages.
    segments: BTreeMap<u64, Segment>,
}

/// `files.img` as the walk writes it: the bytes of the open files, then
/// of the System V segments, one after another.
#[derive(Debug)]
struct Data {
    file: File,
    /// How many bytes it holds: a describe asked again writes past them.
    len: u64,
}

impl Data {
    /// Makes `files.img` in `image`, open to read as well as write, as a
    /// segment's pages move within it.
    fn create(image: &Folder) -> Result<Data, String> {
        drop(image.create(FILES_DATA)?);
        let opened = image.dir().open_writable(FILES_DATA);
        let file = opened.map_err(|error| format!("{FILES_DATA}: {}", strip_os_error(&error)))?;
        Ok(Data { file: File::from(file), len: 0 })
    }

    /// Cuts what was written past its bytes.
    fn finish(&self) -> Result<(), String> {
        self.file
            .set_len(self.len)
            .map_err(|error| format!("{FILES_DATA}: {}", strip_os_error(&error)))
    }
}

/// A checkpoint under way.
struct Walk<'a, 'b> {
    calls: &'a mut dyn Calls,
    request: &'a Request<'b>,
    image: &'a Folder,
    log: &'a mut Log,
    stats: &'a mut Dump,
    /// The time the kernel took writing pages.
    writing: Duration,
    /// The keeper's slots of the processes and spaces the walk took,
    /// let go of as it ends.
    taken: Vec<u32>,
}

impl Drop for Walk<'_, '_> {
    fn drop(&mut self) {
        for slot in self.taken.drain(..) {
            self.calls.system().close(slot);
        }
    }
}

impl Walk<'_, '_> {
    /// Writes the image: the container's clocks in it. An image that was
    /// in the folder is none from the first file on.
    fn write(&mut self) -> Result<Clocks, String> {
        let found = self.processes()?;
        self.shared_files(&found)?;
        let pre_dump = self.request.options.pre_dump;
        let began;
        if pre_dump {
            self.image.remove(HEADER)?;
            began = Instant::now();
            let carried = BTreeSet::new();
            let mut pages = memory::Pages::new(&found, &carried, None);
            for process in &found {
                pages.write(self, process)?;
            }
        } else {
            // The container is settled: no program makes or closes a
            // socket while linuxd says what it holds.
            let linuxd = linuxd::describe(self.calls.system(), self.request.linuxd)
                .map_err(|why| format!("linuxd's state: {why}"))?;
            self.log.line(format_args!(
                "linuxd holds {} netlink sockets",
                linuxd.netlink.sockets.len()
            ));
            let mut ipc = self.ipc(&found)?;
            self.image.remove(HEADER)?;
            for process in &found {
                self.write_records(process)?;
            }
            let mut data = Data::create(self.image)?;
            let walked =
                files::walk(self.calls, self.request, &linuxd, &mut data, &found, self.log)?;
            began = Instant::now();
            let segments = memory::Segments { data: &mut data, ipc: &mut ipc };
            let mut pages = memory::Pages::new(&found, &walked.memory_files, Some(segments));
            for process in &found {
                pages.write(self, process)?;
            }
            data.finish()?;
            walked.write(self.image)?;
            self.image.json(image::IPC, &image::Ipc { objects: ipc.objects })?;
            self.image.json(image::LINUXD, &linuxd)?;
            self.write_mapped(&found)?;
        }
        self.stats.memdump_time = micros(began.elapsed());
        self.stats.memwrite_time = micros(self.writing);
        let header = self.header(&found)?;
        // Nothing but the image has the container's state once it stops.
        // On the disk too `hull.json` comes last.
        if self.request.stops() {
            self.calls.sync(self.image.dir())?;
        }
        self.image.json(HEADER, &header)?;
        if self.request.stops() {
            self.calls.sync(self.image.dir())?;
        }
        self.log.line(format_args!(
            "wrote {} processes, {} pages",
            found.len(),
            self.stats.pages_written
        ));
        Ok(header.clocks)
    }

    /// The container's processes, parents first, with their records.
    fn processes(&mut self) -> Result<Vec<Found>, String> {
        let (first, first_machine) = self.request.first;
        let mut found = Vec::new();
        for (pid, machine) in self.calls.numbers()? {
            let slot = if machine == first_machine {
                first
            } else if self.request.exec.contains(&machine) {
                return Err(started_by_exec(pid));
            } else {
                let slot = self.calls.process_of(machine)?;
                self.taken.push(slot);
                slot
            };
            found.push(self.read_process(pid, machine, slot)?);
        }
        tree_order(found)
    }

    /// Process `pid`'s record, its threads' and its mappings, each refusal
    /// named.
    fn read_process(&mut self, pid: u32, machine: u64, slot: u32) -> Result<Found, String> {
        let record = match self.calls.save(slot)? {
            Saved::Record(record) => record,
            Saved::Refused(why) => return Err(format!("process {pid}: {why}")),
        };
        let read = ProcessRecord::read(&record)
            .map_err(|why| format!("process {pid}'s record: {}", record_error(why)))?;
        if read.numbers.pid != pid {
            return Err(format!("process {pid}'s record is of process {}", read.numbers.pid));
        }
        let (parent, ended) = (read.numbers.parent, read.ended.is_some());
        // No image holds a second process whose parent is outside the
        // container: the reader refuses that tree.
        if parent == 0 && pid != 1 {
            return Err(started_by_exec(pid));
        }
        let mut process = Found {
            pid,
            machine,
            slot,
            parent,
            record,
            threads: Vec::new(),
            space: None,
            regions: Vec::new(),
            vdso: None,
        };
        if ended {
            return Ok(process);
        }
        let space = self.calls.space_of(slot)?;
        self.taken.push(space);
        process.space = Some(space);
        let areas = self.calls.regions(space)?;
        let vdso =
            areas.iter().find(|area| RegionKind::from_raw(area.kind) == Some(RegionKind::Vdso));
        process.vdso = vdso.map(vdso_of);
        process.regions =
            areas.iter().map(|area| region_of(pid, area)).collect::<Result<_, _>>()?;
        if !self.request.options.pre_dump {
            process.threads = self.read_threads(pid, slot)?;
            check_vdso(&process)?;
        }
        Ok(process)
    }

    /// Process `pid`'s threads' records.
    fn read_threads(&mut self, pid: u32, slot: u32) -> Result<Vec<Thread>, String> {
        let mut threads = Vec::new();
        for index in 0..THREADS_MAX {
            let record = match self.calls.save_thread(slot, index)? {
                None => return Ok(threads),
                Some(Saved::Record(record)) => record,
                Some(Saved::Refused(why)) => {
                    return Err(format!("process {pid}'s thread {index}: {why}"));
                }
            };
            let read = ThreadRecord::read(&record)
                .map_err(|why| format!("process {pid}'s thread {index}: {}", record_error(why)))?;
            threads.push(Thread {
                number: read.number,
                rip: read.registers[RIP],
                vdso_frames: read.vdso_frames,
                xsave: read.extended.map_or(0, |(mask, _)| mask),
                record,
            });
        }
        Err(format!("process {pid} has more than {THREADS_MAX} threads"))
    }

    /// Checks that the path of each file that a process maps shared still
    /// leads to that file. A restore maps the file it finds there, and what
    /// the process then stores goes into it.
    ///
    /// # Errors
    ///
    /// A file that was removed, or renamed so that its path leads to
    /// another or to none.
    fn shared_files(&mut self, found: &[Found]) -> Result<(), String> {
        for process in found {
            let shared = process.regions.iter().filter(|r| r.kind == Mapping::SharedFile);
            for region in shared {
                let path = region.path.as_deref().unwrap_or_default();
                let maps = format!("process {} maps {path} at {:#x}", process.pid, region.start);
                if region.flags & RegionFlags::DELETED.bits() != 0 {
                    return Err(format!("{maps}, a file that was removed, which no restore finds"));
                }
                let there = self.calls.node_at(path.as_bytes());
                if there.map_err(|why| format!("{maps}: {why}"))? != Some(region.token) {
                    return Err(format!(
                        "{maps}, a file that is no longer at that path, where a restore would \
                         look for it"
                    ));
                }
            }
        }
        Ok(())
    }

    /// The container's System V objects, if it has an IPC namespace of its
    /// own, each segment checked: every mapping of one maps all of it, as
    /// a restore attaches it again, and every one is mapped, as its bytes
    /// are read through its first mapping.
    fn ipc(&mut self, found: &[Found]) -> Result<Ipc, String> {
        let mut ipc = Ipc::default();
        if self.request.namespaces.ipc == Membership::New {
            for record in self.calls.ipc_records()? {
                let read = IpcRecord::read(&record)
                    .map_err(|why| format!("a System V object's record: {}", record_error(why)))?;
                let id = read.head.id;
                if read.head.kind == IpcKind::Segment {
                    let token = read.pages.ok_or_else(|| {
                        format!("System V segment {id}: its record does not name its pages")
                    })?;
                    let size = read.head.size.div_ceil(PAGE_SIZE) * PAGE_SIZE;
                    ipc.segments.insert(token, Segment { id, size, object: ipc.objects.len() });
                }
                ipc.objects.push(IpcObject { record, data: None });
            }
        }
        let mut attached = BTreeSet::new();
        for process in found {
            for region in process.regions.iter().filter(|r| r.kind == Mapping::Segment) {
                let (pid, at) = (process.pid, region.start);
                let segment = ipc.segments.get(&region.token).ok_or_else(|| {
                    format!(
                        "process {pid} maps a System V segment at {at:#x} that is not of an IPC \
                         namespace of the container's own"
                    )
                })?;
                if region.offset != 0 || region.size() != segment.size {
                    return Err(format!(
                        "process {pid} maps part of System V segment {} at {at:#x}, which a \
                         restore attaches whole",
                        segment.id
                    ));
                }
                attached.insert(region.token);
            }
        }
        if let Some(segment) = ipc.segments.iter().find(|(token, _)| !attached.contains(*token)) {
            return Err(format!(
                "System V segment {} is attached by no process, and Hull reads a segment's bytes \
                 through a mapping of it",
                segment.1.id
            ));
        }
        Ok(ipc)
    }

    /// Writes a process's record and its threads'.
    fn write_records(&mut self, process: &Found) -> Result<(), String> {
        self.image.write(&image::process_name(process.pid), &process.record)?;
        for thread in &process.threads {
            self.image.write(&image::thread_name(process.pid, thread.number), &thread.record)?;
        }
        Ok(())
    }

    /// Writes `mapped.json`: the digest of each file a private mapping maps.
    fn write_mapped(&mut self, found: &[Found]) -> Result<(), String> {
        let paths: BTreeSet<&String> = found
            .iter()
            .flat_map(|process| &process.regions)
            .filter(|region| region.kind == Mapping::PrivateFile)
            .filter_map(|region| region.path.as_ref())
            .collect();
        let mut files = BTreeMap::new();
        for path in paths {
            files.insert(path.clone(), self.calls.digest(path.as_bytes())?);
        }
        self.image.json(image::MAPPED, &image::Mapped { files })
    }

    /// `hull.json`.
    fn header(&mut self, found: &[Found]) -> Result<Header, String> {
        let mut settings = Vec::new();
        if self.request.own_space && !self.request.options.pre_dump {
            for name in SETTINGS {
                let value = self.calls.setting(name)?.trim_end().to_string();
                settings.push(Setting { name: name.into(), value });
            }
        }
        let machine = self.calls.clocks()?;
        let (monotonic, boottime) = self.calls.clock_offsets()?;
        let moved = |at: u64, by: i64| {
            at.checked_add_signed(by).ok_or("the container's clocks are past what a clock reads")
        };
        let clocks = Clocks {
            monotonic_ns: moved(machine.monotonic_ns, monotonic)?,
            boottime_ns: moved(machine.boottime_ns, boottime)?,
            realtime_ns: machine.realtime_ns,
        };
        let processes = found
            .iter()
            .map(|process| ProcessEntry {
                pid: process.pid,
                parent: process.parent,
                threads: process.threads.iter().map(|thread| thread.number).collect(),
                machine: process.machine,
            })
            .collect();
        let threads = found.iter().flat_map(|process| &process.threads);
        let xsave = threads.fold(0, |all, thread| all | thread.xsave);
        // Every process maps this kernel's vDSO, of one build. A restore
        // onto another build needs a table that holds the most entries any
        // of them calls through.
        let mut named = found.iter().filter_map(|process| process.vdso.as_ref());
        let vdso = named.next().map(|first| Vdso {
            build_id: first.build_id.clone(),
            entries: named.fold(first.entries, |most, vdso| most.max(vdso.entries)),
        });
        Ok(Header {
            format: FORMAT,
            hull: env!("CARGO_PKG_VERSION").into(),
            records: radix_abi::checkpoint::RECORD_VERSION,
            id: self.request.id.into(),
            options: self.request.options,
            parent: self.request.parent.map(|(path, _)| path.to_string()),
            clocks,
            cpu: Cpu { xsave, features: image::features() },
            page_size: PAGE_SIZE,
            vdso,
            processes,
            settings,
        })
    }
}

/// The refusal of process `pid`, which `hull exec` started: the keeper
/// made it, as its child, and a restore makes the keeper's child process 1
/// alone.
fn started_by_exec(pid: u32) -> String {
    format!(
        "process {pid} was started by `hull exec`, whose processes are the keeper's children: a \
         checkpoint carries none"
    )
}

/// Refuses a thread that no restore could let go on: one inside the vDSO,
/// or with a signal handler's frame there, where the kernel names no build
/// of the vDSO, as a restore then maps it as another build. Named, the
/// thread goes on wherever it is after a restore onto the same build, and
/// onto another the kernel refuses it then if it is outside the entry
/// table (radix-process(2)'s `restore_thread`).
fn check_vdso(process: &Found) -> Result<(), String> {
    if process.vdso.as_ref().is_some_and(|vdso| !vdso.build_id.is_empty()) {
        return Ok(());
    }
    let vdso = process.regions.iter().find(|region| region.kind == Mapping::Vdso);
    for thread in &process.threads {
        if thread.vdso_frames != 0 || vdso.is_some_and(|vdso| vdso.holds(thread.rip)) {
            return Err(format!(
                "process {}'s thread {} is inside the vDSO, where a restore cannot let it go on: \
                 checkpoint again",
                process.pid, thread.number
            ));
        }
    }
    Ok(())
}

/// `found` in the order a restore makes them: process 1, then each
/// process after its parent, in order of number among those of one parent.
fn tree_order(mut found: Vec<Found>) -> Result<Vec<Found>, String> {
    let pids: BTreeSet<u32> = found.iter().map(|process| process.pid).collect();
    if let Some(orphan) = found.iter().find(|p| p.pid != 1 && !pids.contains(&p.parent)) {
        return Err(format!(
            "process {}'s parent {} is not in the container",
            orphan.pid, orphan.parent
        ));
    }
    let mut ordered = Vec::with_capacity(found.len());
    let mut placed = BTreeSet::from([0]);
    while !found.is_empty() {
        let before = found.len();
        let (ready, rest): (Vec<Found>, Vec<Found>) =
            found.into_iter().partition(|process| placed.contains(&process.parent));
        placed.extend(ready.iter().map(|process| process.pid));
        ordered.extend(ready);
        found = rest;
        if found.len() == before {
            // A parent that is its own descendant: no kernel makes one.
            return Err("the container's processes are not a tree".into());
        }
    }
    Ok(ordered)
}

/// What the vDSO's mapping `area` names it by: its record's name is the
/// build ID, and its offset how many entries of its table the process
/// calls through (radix-checkpoint(2)'s RegionRecord).
fn vdso_of(area: &Area) -> Vdso {
    let entries = u32::try_from(area.offset).unwrap_or(u32::MAX);
    Vdso { build_id: image::hex(&area.name), entries }
}

/// The image's region of a mapping `regions` gave, before its runs.
fn region_of(pid: u32, area: &Area) -> Result<Region, String> {
    let at = area.start;
    let kind = match RegionKind::from_raw(area.kind) {
        Some(RegionKind::PrivateAnonymous) => Mapping::PrivateAnonymous,
        Some(RegionKind::PrivateFile) => Mapping::PrivateFile,
        Some(RegionKind::SharedAnonymous) => Mapping::SharedAnonymous,
        Some(RegionKind::MemoryFile) => Mapping::MemoryFile,
        Some(RegionKind::Segment) => Mapping::Segment,
        Some(RegionKind::SharedFile) => Mapping::SharedFile,
        Some(RegionKind::Vdso) => Mapping::Vdso,
        Some(RegionKind::Clock) => Mapping::Clock,
        Some(RegionKind::Other) | None => {
            return Err(format!(
                "process {pid} maps frames, a ring or a device at {at:#x}, which no checkpoint \
                 carries"
            ));
        }
    };
    let text = |bytes: &[u8], what: &str| {
        String::from_utf8(bytes.to_vec())
            .map_err(|_| format!("process {pid}'s mapping at {at:#x} has a {what} that is no text"))
    };
    let path = if area.path.is_empty() { None } else { Some(text(&area.path, "path")?) };
    let of_file = matches!(kind, Mapping::PrivateFile | Mapping::SharedFile);
    if of_file && path.as_deref().is_none_or(|path| !path.starts_with('/')) {
        return Err(format!(
            "process {pid} maps a file at {at:#x} whose path the kernel did not keep whole"
        ));
    }
    // The vDSO's name and offset are its build's, which the image's header
    // keeps ([`vdso_of`]).
    let vdso = kind == Mapping::Vdso;
    let name = if area.name.is_empty() || vdso { None } else { Some(text(&area.name, "name")?) };
    Ok(Region {
        start: area.start,
        end: area.end,
        rights: area.rights,
        offset: if vdso { 0 } else { area.offset },
        token: area.token,
        kind,
        flags: area.flags,
        path,
        name,
        runs: Vec::new(),
    })
}
