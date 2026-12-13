// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memory of a checkpoint: each process's mappings, as `regions` gave
//! them, with where their pages are. A private mapping's pages go in the
//! process's `pages-N.img`, but for those a fork left shared, named where
//! they are; shared memory's in `shared-T.img`, for its first mapping
//! alone, which the others map again; a memory file's in the file's
//! content, when a process holds the file; a System V segment's in
//! `files.img`, whole, beside its record; the vDSO's nowhere, as a restore
//! maps it anew.

use std::collections::{BTreeMap, BTreeSet};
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
    machines: BTreeMap<u64, u32>,
    /// The shared pages written so far, by token.
    shared: BTreeMap<u64, First>,
    /// The tokens of the pages of the memory files the processes hold,
    /// which the files carry.
    memory_files: &'a BTreeSet<u64>,
    /// Where segments' bytes go: nowhere for a pre-dump, which leaves them
    /// to the checkpoint after it.
    segments: Option<Segments<'a>>,
}

impl<'a> Pages<'a> {
    pub fn new(
        found: &[Found],
        memory_files: &'a BTreeSet<u64>,
        segments: Option<Segments<'a>>,
    ) -> Pages<'a> {
        let machines = found.iter().map(|process| (process.machine, process.pid)).collect();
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
        let own = walk.image.create(&image::pages_name(pid))?;
        let Some(space) = process.space else {
            return walk.image.json(&image::memory_name(pid), &Memory::default());
        };
        let written_only = has_parent(walk, process);
        let mut written = 0;
        let mut regions = Vec::with_capacity(process.regions.len());
        for region in &process.regions {
            let mut region = region.clone();
            walk.stats.pages_scanned += region.size() / PAGE_SIZE;
            region.runs = match region.kind {
                Mapping::PrivateAnonymous | Mapping::PrivateFile => {
                    let at = written * PAGE_SIZE;
                    let runs = save_pages(walk, space, &region, own.as_fd(), at, written_only)?;
                    let (runs, pages) = self.runs(walk, pid, &runs, written)?;
                    written += pages;
                    runs
                }
                Mapping::SharedAnonymous | Mapping::MemoryFile => {
                    self.shared(walk, process, space, &region)?
                }
                Mapping::Segment => {
                    self.segment(walk, space, &region)?;
                    Vec::new()
                }
                Mapping::Vdso | Mapping::Clock => Vec::new(),
            };
            regions.push(region);
        }
        if walk.request.options.pre_dump {
            walk.calls.track_writes(space)?;
        }
        walk.image.json(&image::memory_name(pid), &Memory { regions })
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
        let runs = save_pages(walk, space, region, file.as_fd(), 0, false)?;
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
        let runs = save_pages(walk, space, region, data.file.as_fd(), packed, false)?;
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
    /// others named where they are.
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
            let from = match PageRunKind::from_raw(run.kind) {
                Some(PageRunKind::Written) => {
                    let at = base + written;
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
                    walk.stats.pages_skipped_parent += run.pages;
                    Source::Parent
                }
                None => return Err(format!("process {pid}'s pages: a run of kind {}", run.kind)),
            };
            out.push(Run { address: run.address, pages: run.pages, from });
        }
        walk.stats.pages_written += written;
        Ok((out, written))
    }
}

/// Whether the parent image has `process`'s pages: the process was there,
/// and is the same one.
fn has_parent(walk: &Walk<'_, '_>, process: &Found) -> bool {
    walk.request.parent.is_some_and(|(_, parent)| {
        parent.process(process.pid).is_some_and(|there| there.entry.machine == process.machine)
    })
}

/// Writes `region`'s pages to `file` from `offset`, timed.
fn save_pages(
    walk: &mut Walk<'_, '_>,
    space: u32,
    region: &Region,
    file: BorrowedFd<'_>,
    offset: u64,
    written_only: bool,
) -> Result<Vec<PageRun>, String> {
    let began = Instant::now();
    let range = (region.start, region.size());
    let runs = walk.calls.save_pages(space, range, file, offset, written_only);
    walk.writing += began.elapsed();
    runs
}
