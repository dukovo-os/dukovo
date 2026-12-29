// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memory of a checkpoint: each process's mappings, as `regions` gave
//! them, with where their pages are. A private mapping's pages go in the
//! process's `pages-N.img`, but for those a fork left shared, named where
//! they are; shared memory's in `shared-T.img`, for its first mapping
//! alone, which the others map again; a memory file's in the file's
//! content, when a process holds the file; a System V segment's in
//! `files.img`, whole, beside its record; those of a shared mapping of a
//! file nowhere, as they are the file's; and the vDSO's nowhere, as a
//! restore maps it anew.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Instant;

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::checkpoint::{PageRun, PageRunKind};

use super::{Data, Found, Ipc, Walk};
use crate::hull::checkpoint::image::{
    self, Extent, FILES_DATA, Mapping, Memory, Region, Run, Source, copy_range,
};
use crate::util::strip_os_error;

/// The first mapping of shared pages in the order of the walk, whose pages
/// are written, and which the others map again at a restore.
#[derive(Debug, Clone, Copy)]
struct First {
    start: u64,
    end: u64,
    offset: u64,
}

/// Where the System V segments' bytes go.
#[derive(Debug)]
pub struct Segments<'a> {
    pub data: &'a mut Data,
    pub ipc: &'a mut Ipc,
}

/// The memory of the container's processes being written.
#[derive(Debug)]
pub struct Pages<'a> {
    /// The container's processes, by machine number.
    machines: BTreeMap<u64, &'a Found>,
    /// The shared pages written so far, by token.
    shared: BTreeMap<u64, First>,
    /// The tokens of the pages of the memory files the processes hold,
    /// which the files carry.
    memory_files: &'a BTreeSet<u64>,
    /// Where segments' bytes go: nowhere for a pre-dump, which leaves them
    /// to the checkpoint after it.
    segments: Option<Segments<'a>>,
}

/// The private pages of a process being written.
#[derive(Debug)]
struct Own<'a> {
    pid: u32,
    /// The keeper's slot of its address space.
    space: u32,
    /// Its pages file, and how many pages are in it.
    file: File,
    written: u64,
    /// Its mappings in the parent image, if only what was written since
    /// goes in this one.
    parent: Option<&'a [Region]>,
}

impl<'a> Pages<'a> {
    pub fn new(
        found: &'a [Found],
        memory_files: &'a BTreeSet<u64>,
        segments: Option<Segments<'a>>,
    ) -> Pages<'a> {
        let machines = found.iter().map(|process| (process.machine, process)).collect();
        Pages { machines, shared: BTreeMap::new(), memory_files, segments }
    }

    /// Writes `process`'s pages, and `memory-N.json`.
    ///
    /// # Errors
    ///
    /// What the kernel or the image folder refused, or shared memory a
    /// restore could not make again.
    pub fn write(&mut self, walk: &mut Walk<'_, '_>, process: &Found) -> Result<(), String> {
        let pid = process.pid;
        // Every process has its pages file, which the image's reader
        // counts the pages of: a zombie's is empty.
        let file = walk.image.create(&image::pages_name(pid))?;
        let Some(space) = process.space else {
            return walk.image.json(&image::memory_name(pid), &Memory::default());
        };
        let mut own = Own { pid, space, file, written: 0, parent: in_parent(walk, process) };
        let mut regions = Vec::with_capacity(process.regions.len());
        for region in &process.regions {
            let mut region = region.clone();
            walk.stats.pages_scanned += region.size() / PAGE_SIZE;
            region.runs = match region.kind {
                Mapping::PrivateAnonymous | Mapping::PrivateFile => {
                    self.private(walk, &region, &mut own)?
                }
                Mapping::SharedAnonymous | Mapping::MemoryFile => {
                    self.shared(walk, process, space, &region)?
                }
                Mapping::Segment => {
                    self.segment(walk, space, &region)?;
                    Vec::new()
                }
                // Its pages are the file's.
                Mapping::SharedFile | Mapping::Vdso | Mapping::Clock => Vec::new(),
            };
            regions.push(region);
        }
        if walk.request.options.pre_dump {
            walk.calls.track_writes(space)?;
        }
        walk.image.json(&image::memory_name(pid), &Memory { regions })
    }

    /// The pages of a private mapping: those written since the parent
    /// image, if it has the process, and whatever a restore would not find
    /// there: pages the kernel knows as not written where that image has
    /// no mapping of the kind.
    fn private(
        &self,
        walk: &mut Walk<'_, '_>,
        region: &Region,
        own: &mut Own<'_>,
    ) -> Result<Vec<Run>, String> {
        let range = (region.start, region.end);
        if own.parent.is_some() {
            if let Some(runs) = self.save(walk, own, range, true)? {
                return self.held_to_parent(walk, region, own, runs);
            }
            // An exec since gave it a space that notes no writes.
            own.parent = None;
        }
        self.save(walk, own, range, false)?.ok_or_else(|| NOT_SAVED.into())
    }

    /// `runs` of `region` with each that is in the parent image in one
    /// mapping of the region's kind there, as a restore looks it up, and
    /// written where the parent image has none.
    fn held_to_parent(
        &self,
        walk: &mut Walk<'_, '_>,
        region: &Region,
        own: &mut Own<'_>,
        runs: Vec<Run>,
    ) -> Result<Vec<Run>, String> {
        let there = own.parent.unwrap_or_default();
        let mut out = Vec::with_capacity(runs.len());
        for run in runs {
            if run.from != Source::Parent {
                out.push(run);
                continue;
            }
            let end = run.address + run.pages * PAGE_SIZE;
            for (start, end, mapping) in image::stretches(there, run.address, end) {
                if mapping.is_some_and(|mapping| mapping.kind == region.kind) {
                    let pages = (end - start) / PAGE_SIZE;
                    walk.stats.pages_skipped_parent += pages;
                    out.push(Run { address: start, pages, from: Source::Parent });
                } else {
                    out.extend(self.save(walk, own, (start, end), false)?.ok_or(NOT_SAVED)?);
                }
            }
        }
        Ok(out)
    }

    /// Writes the pages from `start` to `end` of `own`'s space, in one
    /// private mapping, to its pages file, after those there, and gives
    /// their runs: none, with `written_only`, for a space that does not
    /// note the pages written.
    fn save(
        &self,
        walk: &mut Walk<'_, '_>,
        own: &mut Own<'_>,
        range: (u64, u64),
        written_only: bool,
    ) -> Result<Option<Vec<Run>>, String> {
        let to = (own.file.as_fd(), own.written * PAGE_SIZE);
        let Some(runs) = save_pages(walk, own.space, range, to, written_only)? else {
            return Ok(None);
        };
        let (runs, pages) = self.runs(walk, own.pid, &runs, own.written)?;
        own.written += pages;
        Ok(Some(runs))
    }

    /// The pages of a shared mapping: written for the first mapping of its
    /// pages, which the others map again; none for a memory file a
    /// process holds, whose content the file carries.
    fn shared(
        &mut self,
        walk: &mut Walk<'_, '_>,
        process: &Found,
        space: u32,
        region: &Region,
    ) -> Result<Vec<Run>, String> {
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
                    process.pid, region.start
                ));
            }
            return Ok(Vec::new());
        }
        let file = walk.image.create(&image::shared_name(token))?;
        let range = (region.start, region.end);
        let runs = save_pages(walk, space, range, (file.as_fd(), 0), false)?.ok_or(NOT_SAVED)?;
        self.shared
            .insert(token, First { start: region.start, end: region.end, offset: region.offset });
        Ok(self.runs(walk, process.pid, &runs, 0)?.0)
    }

    /// Writes the bytes of the System V segment `region` maps whole into
    /// `files.img`, at its first mapping: every page, one never written
    /// as zeros, as `ipc_restore` reads them.
    fn segment(
        &mut self,
        walk: &mut Walk<'_, '_>,
        space: u32,
        region: &Region,
    ) -> Result<(), String> {
        let Some(Segments { data, ipc }) = &mut self.segments else { return Ok(()) };
        // The walk read every segment a process maps before writing.
        let &super::Segment { id, size, object } =
            ipc.segments.get(&region.token).ok_or("a System V segment the walk did not read")?;
        if ipc.objects[object].data.is_some() {
            return Ok(());
        }
        let at = data.len.next_multiple_of(PAGE_SIZE);
        // The kernel writes the pages there are one after another: past
        // the segment's place, from where each goes to its own.
        let packed = at + size;
        let range = (region.start, region.end);
        let to = (data.file.as_fd(), packed);
        let runs = save_pages(walk, space, range, to, false)?.ok_or(NOT_SAVED)?;
        let said = |error: std::io::Error| format!("{FILES_DATA}: {}", strip_os_error(&error));
        let mut from = packed;
        for run in &runs {
            if PageRunKind::from_raw(run.kind) != Some(PageRunKind::Written) {
                return Err(format!("System V segment {id}: the kernel did not write its pages"));
            }
            let len = run.pages * PAGE_SIZE;
            let to = at + (run.address - region.start);
            copy_range(&data.file, from, &data.file, to, len).map_err(said)?;
            from += len;
            walk.stats.pages_written += run.pages;
        }
        data.file.set_len(packed).map_err(said)?;
        data.len = packed;
        ipc.objects[object].data = Some(Extent { offset: at, size });
        Ok(())
    }

    /// The image's runs of the kernel's, and how many pages were written:
    /// those written counted on from page `base` of the pages file, the
    /// others named where they are, those of another process in one of its
    /// mappings each, as a restore shares them.
    fn runs(
        &self,
        walk: &mut Walk<'_, '_>,
        pid: u32,
        runs: &[PageRun],
        base: u64,
    ) -> Result<(Vec<Run>, u64), String> {
        let mut written = 0;
        let mut out = Vec::with_capacity(runs.len());
        for run in runs {
            let PageRun { address, pages, .. } = *run;
            match PageRunKind::from_raw(run.kind) {
                Some(PageRunKind::Written) => {
                    let from = Source::Image { at: base + written };
                    written += pages;
                    out.push(Run { address, pages, from });
                }
                Some(PageRunKind::Shared) => {
                    let process = self.machines.get(&run.from_process).ok_or_else(|| {
                        format!(
                            "process {pid}'s pages at {address:#x} are shared with process {}, \
                             outside the container",
                            run.from_process
                        )
                    })?;
                    let first = run.from_address;
                    let end = first + pages * PAGE_SIZE;
                    for (start, end, _) in image::stretches(&process.regions, first, end) {
                        out.push(Run {
                            address: address + (start - first),
                            pages: (end - start) / PAGE_SIZE,
                            from: Source::Process { process: process.pid, address: start },
                        });
                    }
                }
                Some(PageRunKind::Unchanged) => {
                    out.push(Run { address, pages, from: Source::Parent });
                }
                None => return Err(format!("process {pid}'s pages: a run of kind {}", run.kind)),
            }
        }
        walk.stats.pages_written += written;
        Ok((out, written))
    }
}

/// `process`'s mappings in the parent image, if that has its pages: the
/// process was there, and is the same one, and the pages it wrote are
/// noted since that image.
fn in_parent<'a>(walk: &Walk<'_, 'a>, process: &Found) -> Option<&'a [Region]> {
    let (_, parent) = walk.request.parent?;
    if walk.request.noted_since != Some(parent.header.clocks) {
        return None;
    }
    let there = parent.process(process.pid)?;
    (there.entry.machine == process.machine).then_some(&there.memory.regions)
}

/// Why pages were not written that need no notes of what was.
const NOT_SAVED: &str = "the kernel did not write its pages";

/// Writes the pages from `start` to `end` of `space`, in one mapping, to
/// `file` from `offset`, timed: [`Calls::save_pages`].
///
/// [`Calls::save_pages`]: crate::hull::checkpoint::Calls::save_pages
fn save_pages(
    walk: &mut Walk<'_, '_>,
    space: u32,
    (start, end): (u64, u64),
    (file, offset): (BorrowedFd<'_>, u64),
    written_only: bool,
) -> Result<Option<Vec<PageRun>>, String> {
    let began = Instant::now();
    let runs = walk.calls.save_pages(space, (start, end - start), file, offset, written_only);
    walk.writing += began.elapsed();
    runs
}
