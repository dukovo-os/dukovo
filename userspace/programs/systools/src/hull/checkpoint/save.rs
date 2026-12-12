// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A checkpoint: the keeper's walk of its container, which writes the
//! image ([`super::image`]).
//!
//! The domain is frozen, unless `pause` froze it already, and settled, so
//! that every thread waits on its way back to user mode with no call half
//! done; the network space is quieted, so that no frame comes or goes
//! while the sockets are read. Then each process's record and its
//! threads' are read, with every refusal the kernel or Hull makes, before
//! anything large is written; then the open files, the memory, the System
//! V objects, the network settings and the clocks, and `hull.json` last,
//! so that an image without it is one that was not finished.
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
//! since, is written whole.
//!
//! Afterwards the container is stopped, as runc destroys a checkpointed
//! container, unless `--leave-running` or `--pre-dump` asked that it go
//! on: then it is let speak and thawed again, or left frozen if `pause`
//! had frozen it.

mod files;

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::checkpoint::{PageRun, PageRunKind, RegionKind};
use radix_checkpoint::process::ProcessRecord;
use radix_checkpoint::thread::ThreadRecord;

use super::image::{
    self, Clocks, Cpu, FORMAT, Folder, HEADER, Header, Image, Mapping, Memory, Options,
    ProcessEntry, Region, Run, SETTINGS, Setting, Source, Vdso, record_error,
};
use super::log::{self, Log};
use super::stats::{self, Dump};
use super::{Area, Calls, SETTLE_TIME, Saved, micros};
use crate::hull::keeper::FREEZE_TIME;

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
    /// The keeper's slot of process 1, and its machine number: the
    /// keeper made it, and `process_of` gives no capability to a process
    /// its caller made.
    pub first: (u32, u64),
    /// Whether the container has a network space of its own, which is
    /// quieted and whose settings go in the image.
    pub own_space: bool,
    /// Whether it has an IPC namespace of its own, whose System V objects
    /// go in the image.
    pub own_ipc: bool,
}

/// What a checkpoint did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    /// Whether the domain was stopped, and the container is to be deleted.
    pub stopped: bool,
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
    let mut log = Log::to(work.create(log::DUMP)?);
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
            };
            walk.write()
        });
    let stopped = written.is_ok() && !request.options.leave_running && !request.options.pre_dump;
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
    written?;
    ended?;
    work.write(stats::DUMP, &stats.bytes())?;
    log.line(format_args!("done in {} us", micros(began.elapsed())));
    Ok(Done { stopped, stats })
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

/// A process of the container, its records read.
#[derive(Debug)]
struct Found {
    pid: u32,
    machine: u64,
    /// The keeper's slot of it.
    slot: u32,
    parent: u32,
    record: Vec<u8>,
    /// Its threads' numbers and records, none for a pre-dump.
    threads: Vec<(u32, Vec<u8>)>,
    /// Whether it has ended and waits for its parent: it has no memory,
    /// files or threads.
    ended: bool,
}

/// The first mapping of shared pages in the order of the walk, whose pages
/// are written, and which the others map again at a restore.
#[derive(Debug, Clone, Copy)]
struct First {
    start: u64,
    end: u64,
    offset: u64,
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
}

impl Walk<'_, '_> {
    /// Writes the image.
    fn write(&mut self) -> Result<(), String> {
        let pre_dump = self.request.options.pre_dump;
        let found = self.processes()?;
        let mut vdso = None;
        let mut xsave = 0;
        for process in &found {
            for (_, record) in &process.threads {
                if let Ok(Some((mask, _))) = ThreadRecord::read(record).map(|read| read.extended) {
                    xsave |= mask;
                }
            }
        }
        let mut walked = files::Walked::default();
        if !pre_dump {
            for process in &found {
                self.write_records(process)?;
            }
            walked = files::walk(self.calls, self.request, self.image, &found, self.log)?;
        }
        let began = Instant::now();
        let mut shared = BTreeMap::new();
        let mut mapped = BTreeSet::new();
        let machines: BTreeMap<u64, u32> = found.iter().map(|p| (p.machine, p.pid)).collect();
        for process in &found {
            let memory = if process.ended {
                Memory::default()
            } else {
                let mut memory = Pages {
                    walk: self,
                    process,
                    machines: &machines,
                    shared: &mut shared,
                    memory_files: &walked.memory_files,
                    pages: 0,
                };
                memory.save()?
            };
            for region in &memory.regions {
                match region.kind {
                    Mapping::Vdso => vdso = Some(Vdso { build_id: String::new(), entries: 0 }),
                    Mapping::PrivateFile => mapped.extend(region.path.clone()),
                    _ => {}
                }
            }
            self.image.json(&image::memory_name(process.pid), &memory)?;
        }
        self.stats.memdump_time = micros(began.elapsed());
        self.stats.memwrite_time = micros(self.writing);
        if !pre_dump {
            walked.write(self.image)?;
            self.write_ipc()?;
            let mut digests = BTreeMap::new();
            for path in mapped {
                let digest = self.calls.digest(path.as_bytes())?;
                digests.insert(path, digest);
            }
            self.image.json(image::MAPPED, &image::Mapped { files: digests })?;
        }
        let header = self.header(&found, vdso, xsave)?;
        self.image.json(HEADER, &header)?;
        self.log.line(format_args!(
            "wrote {} processes, {} pages",
            found.len(),
            self.stats.pages_written
        ));
        Ok(())
    }

    /// The container's processes, parents first, with their records.
    fn processes(&mut self) -> Result<Vec<Found>, String> {
        let mut found = Vec::new();
        for (pid, machine) in self.calls.numbers()? {
            let (first, first_machine) = self.request.first;
            let slot =
                if machine == first_machine { first } else { self.calls.process_of(machine)? };
            found.push(self.read_process(pid, machine, slot)?);
        }
        tree_order(found)
    }

    /// Process `pid`'s record and its threads', each refusal named.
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
        let parent = read.numbers.parent;
        if parent == 0 && pid != 1 {
            return Err(format!(
                "process {pid} was started by `hull exec`, whose processes are the keeper's \
                 children: a checkpoint carries none"
            ));
        }
        let ended = read.ended.is_some();
        let mut threads = Vec::new();
        if !ended && !self.request.options.pre_dump {
            for index in 0..THREADS_MAX {
                let thread = match self.calls.save_thread(slot, index)? {
                    None => break,
                    Some(Saved::Record(thread)) => thread,
                    Some(Saved::Refused(why)) => {
                        return Err(format!("process {pid}'s thread {index}: {why}"));
                    }
                };
                let number = ThreadRecord::read(&thread)
                    .map_err(|why| format!("process {pid}'s thread {index}: {}", record_error(why)))?
                    .number;
                threads.push((number, thread));
            }
        }
        Ok(Found { pid, machine, slot, parent, record, threads, ended })
    }

    /// Writes a process's record and its threads'.
    fn write_records(&mut self, process: &Found) -> Result<(), String> {
        self.image.write(&image::process_name(process.pid), &process.record)?;
        for (tid, record) in &process.threads {
            self.image.write(&image::thread_name(process.pid, *tid), record)?;
        }
        Ok(())
    }

    /// Writes `ipc.json`: the System V objects of a container with an IPC
    /// namespace of its own. A segment's bytes are read through no call
    /// yet, so one refuses the checkpoint.
    fn write_ipc(&mut self) -> Result<(), String> {
        let mut objects = Vec::new();
        if self.request.own_ipc {
            for record in self.calls.ipc_records()? {
                let read = radix_checkpoint::ipc::IpcRecord::read(&record)
                    .map_err(|why| format!("a System V object's record: {}", record_error(why)))?;
                if read.head.kind == radix_checkpoint::ipc::IpcKind::Segment {
                    return Err(format!(
                        "System V segment {}: Hull cannot carry a segment's bytes yet",
                        read.head.id
                    ));
                }
                objects.push(image::IpcObject { record, data: None });
            }
        }
        self.image.json(image::IPC, &image::Ipc { objects })
    }

    /// `hull.json`.
    fn header(&mut self, found: &[Found], vdso: Option<Vdso>, xsave: u64) -> Result<Header, String> {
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
                threads: process.threads.iter().map(|(tid, _)| *tid).collect(),
                machine: process.machine,
            })
            .collect();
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

/// A process's memory being written.
struct Pages<'a, 'w, 'b> {
    walk: &'a mut Walk<'w, 'b>,
    process: &'a Found,
    /// The container's processes, by machine number.
    machines: &'a BTreeMap<u64, u32>,
    /// The shared pages written so far, by token.
    shared: &'a mut BTreeMap<u64, First>,
    /// The tokens of the pages of the memory files the processes hold,
    /// which the files carry.
    memory_files: &'a BTreeSet<u64>,
    /// How many pages `pages-N.img` holds so far.
    pages: u64,
}

impl Pages<'_, '_, '_> {
    /// Writes the process's pages, and its mappings.
    fn save(&mut self) -> Result<Memory, String> {
        let pid = self.process.pid;
        let space = self.walk.calls.space_of(self.process.slot)?;
        let own = self.walk.image.create(&image::pages_name(pid))?;
        let written_only = self.has_parent();
        let mut regions = Vec::new();
        for area in self.walk.calls.regions(space)? {
            let mut region = region_of(pid, &area)?;
            self.walk.stats.pages_scanned += region.size() / PAGE_SIZE;
            region.runs = match region.kind {
                Mapping::PrivateAnonymous | Mapping::PrivateFile => {
                    let at = self.pages * PAGE_SIZE;
                    let runs = self.save_pages(space, &region, own.as_fd(), at, written_only)?;
                    self.runs(&runs, false)?
                }
                Mapping::SharedAnonymous | Mapping::MemoryFile => self.shared(space, &region)?,
                Mapping::Segment => {
                    return Err(format!(
                        "process {pid} maps a System V segment at {:#x}, which Hull cannot map \
                         again yet",
                        region.start
                    ));
                }
                Mapping::Vdso | Mapping::Clock => Vec::new(),
            };
            regions.push(region);
        }
        if self.walk.request.options.pre_dump {
            self.walk.calls.track_writes(space)?;
        }
        self.walk.system_close(space);
        Ok(Memory { regions })
    }

    /// Whether the parent image has this process's pages: the process was
    /// there, and is the same one.
    fn has_parent(&self) -> bool {
        self.walk.request.parent.is_some_and(|(_, parent)| {
            parent
                .process(self.process.pid)
                .is_some_and(|there| there.entry.machine == self.process.machine)
        })
    }

    /// The pages of a shared mapping: written for the first mapping of its
    /// pages, which the others map again; none for a memory file a
    /// process holds, whose content the file carries.
    fn shared(&mut self, space: u32, region: &Region) -> Result<Vec<Run>, String> {
        let token = region.token;
        if region.kind == Mapping::MemoryFile && self.memory_files.contains(&token) {
            return Ok(Vec::new());
        }
        if let Some(first) = self.shared.get(&token) {
            let within = region.offset >= first.offset
                && region.offset - first.offset + region.size() <= first.end - first.start;
            if !within {
                return Err(format!(
                    "process {} maps shared memory at {:#x} beyond its first mapping, which a \
                     restore makes it from",
                    self.process.pid, region.start
                ));
            }
            return Ok(Vec::new());
        }
        let file = self.walk.image.create(&image::shared_name(token))?;
        let runs = self.save_pages(space, region, file.as_fd(), 0, false)?;
        self.shared.insert(token, First { start: region.start, end: region.end, offset: region.offset });
        self.runs(&runs, true)
    }

    /// Writes `region`'s pages to `file` from `offset`, timed.
    fn save_pages(
        &mut self,
        space: u32,
        region: &Region,
        file: BorrowedFd<'_>,
        offset: u64,
        written_only: bool,
    ) -> Result<Vec<PageRun>, String> {
        let began = Instant::now();
        let range = (region.start, region.size());
        let runs = self.walk.calls.save_pages(space, range, file, offset, written_only);
        self.walk.writing += began.elapsed();
        runs
    }

    /// The image's runs of the kernel's: the pages written, counted on in
    /// the pages file, and the others named where they are.
    fn runs(&mut self, runs: &[PageRun], shared: bool) -> Result<Vec<Run>, String> {
        let pid = self.process.pid;
        let mut written = 0;
        let mut out = Vec::with_capacity(runs.len());
        for run in runs {
            let from = match PageRunKind::from_raw(run.kind) {
                Some(PageRunKind::Written) => {
                    let at = if shared { written } else { self.pages + written };
                    written += run.pages;
                    Source::Image { at }
                }
                Some(PageRunKind::Shared) => {
                    let process = *self.machines.get(&run.from_process).ok_or_else(|| {
                        format!(
                            "process {pid}'s pages at {:#x} are shared with process {}, outside \
                             the container",
                            run.address, run.from_process
                        )
                    })?;
                    Source::Process { process, address: run.from_address }
                }
                Some(PageRunKind::Unchanged) => {
                    self.walk.stats.pages_skipped_parent += run.pages;
                    Source::Parent
                }
                None => return Err(format!("process {pid}'s pages: a run of kind {}", run.kind)),
            };
            out.push(Run { address: run.address, pages: run.pages, from });
        }
        self.walk.stats.pages_written += written;
        if !shared {
            self.pages += written;
        }
        Ok(out)
    }
}

impl Walk<'_, '_> {
    /// Lets go of a capability the walk took.
    fn system_close(&mut self, slot: u32) {
        self.calls.system().close(slot);
    }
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
    if kind == Mapping::PrivateFile && path.as_deref().is_none_or(|path| !path.starts_with('/')) {
        return Err(format!(
            "process {pid} maps a file at {at:#x} whose path the kernel did not keep whole"
        ));
    }
    let name = if area.name.is_empty() { None } else { Some(text(&area.name, "name")?) };
    Ok(Region {
        start: area.start,
        end: area.end,
        rights: area.rights,
        offset: area.offset,
        token: area.token,
        kind,
        flags: area.flags,
        path,
        name,
        runs: Vec::new(),
    })
}
