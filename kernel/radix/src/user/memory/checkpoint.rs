// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An address space's part of a checkpoint and a restore (ADR 0955,
//! radix-address-space(2) since version 6).
//!
//! A checkpoint reads the space of each process of a frozen, settled
//! domain: a record of each region ([`SpaceObject::region_records`]), then
//! the pages of each region that are the space's own, written to a file
//! with a run for each stretch of them ([`SpaceObject::save_pages`]). The
//! walk takes only the pages there: it never makes one, and a page
//! swapped out is read back first. A page another space of the domain
//! maps too, as a fork leaves them, is written once: the first space to
//! save it notes it ([`forget`] starts afresh), and the others name that
//! space's process and address instead. A page of a program's file that
//! every space shares (ADR 0563) is the file's, and is left out, as are
//! pages of zeros of anonymous memory, which a restore makes anyway.
//!
//! While a space notes the pages written ([`SpaceObject::track_writes`]),
//! a save with written_only writes only those, and names the rest as
//! unchanged since the save before: a pre-dump, taken while the programs
//! run, leaves the last checkpoint less to write.
//!
//! A restore makes a new space, whose process has never run, from the
//! records: it maps the regions again, fills private pages from the file
//! ([`SpaceObject::load_pages`]), shares the pages a fork shared
//! ([`SpaceObject::share_pages`]), and maps shared memory again where
//! another restored space maps it ([`SpaceObject::map_shared_like`]).

use alloc::sync::Weak;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::checkpoint::{PageRun, RegionFlags, RegionKind, RegionRecord};
use radix_abi::errors::{File, Kernel};
use radix_checkpoint::memory::{Noted, NotedFrames, Page, Runs, write_region, write_run};
use radix_hal::{Holding, PageEdit, UserAccess, UserMode};
use radix_ipc::range::user_pages;
use radix_mm::{FRAMES, Kmalloc, Owner};
use radix_sync::Mutex;
use radix_vfs::{In, NodeRef, SliceMut};

use super::anon::{FrameOut, Lack, SharedPages, SharedRef, private_access, unpin, unshare};
use super::{
    Anon, Backing, Fault, Placement, Region, SpaceObject, below_vdso, first_after, kmalloc,
    rights_of,
};
use crate::Arch;
use crate::domains::{Domain, DomainRef};
use crate::user::{Result, error};

/// The most bytes of region records [`SpaceObject::region_records`]
/// writes in one call.
pub const RECORDS_MAX: usize = 64 * 1024;

/// How many pages a save or a share looks at with the regions locked at
/// once.
const BATCH: usize = 64;

/// How many pages a load reads from its file at once.
const LOAD_BATCH: usize = 8;

/// A page of a space's private memory that a save found: where it is,
/// its frame, and whether it is marked written.
#[derive(Clone, Copy)]
struct Found {
    virt: u64,
    phys: u64,
    written: bool,
}

/// The frames saved of the spaces of one frozen domain since it settled.
struct Saves {
    domain: Weak<Domain, Kmalloc>,
    frames: NotedFrames<Kmalloc>,
}

impl Saves {
    /// Whether these are the frames saved of `root`'s spaces.
    fn of(&self, root: &DomainRef) -> bool {
        core::ptr::eq(self.domain.as_ptr(), alloc::sync::Arc::as_ptr(root))
    }
}

/// The frames saved, for each frozen domain whose spaces are being saved.
/// Nothing holds the frames: a domain stays frozen while its spaces are
/// saved, so no page of theirs is let go of, and a thaw forgets them.
static SAVED: Mutex<Option<Vec<Saves, Kmalloc>>> = Mutex::new(None);

/// Forgets the frames saved of the spaces of `domain` and the domains
/// below it, and of domains that are gone: radix-resource-domain(2)'s
/// `settle` starts afresh with them, and a thaw ends them.
pub fn forget(domain: &Domain) {
    if let Some(all) = SAVED.lock().as_mut() {
        all.retain(|saves| saves.domain.upgrade().is_some_and(|of| !of.is_within(domain)));
    }
}

/// The highest domain, `domain` or one above it, that was asked to
/// freeze: the domain whose spaces a checkpoint saves together.
fn frozen_root(domain: &DomainRef) -> Option<&DomainRef> {
    core::iter::successors(Some(domain), |domain| domain.parent())
        .filter(|domain| domain.frozen().0)
        .last()
}

/// The process and address `phys` was saved at, if a save of one of the
/// spaces of `root`'s domains wrote it.
fn noted(all: &[Saves], root: &DomainRef, phys: u64) -> Option<(u64, u64)> {
    all.iter().find(|saves| saves.of(root))?.frames.get(phys)
}

/// Notes `frames`, written by a save of a space of `root`'s.
fn note(root: &DomainRef, frames: &[Noted]) -> Result<()> {
    if frames.is_empty() {
        return Ok(());
    }
    let no_memory = |_| error(Kernel::NoMemory);
    let mut all = SAVED.lock();
    let all = all.get_or_insert_with(|| Vec::new_in(kmalloc()));
    let at = match all.iter().position(|saves| saves.of(root)) {
        Some(at) => at,
        None => {
            all.try_reserve(1).map_err(no_memory)?;
            let saves = Saves {
                domain: alloc::sync::Arc::downgrade(root),
                frames: NotedFrames::new_in(kmalloc()),
            };
            // Room was reserved above.
            let _ = all.push_within_capacity(saves);
            all.len() - 1
        }
    };
    // SAVED is a mutex, not a spin lock: the table may grow under it.
    all[at].frames.note(frames).map_err(no_memory)
}

/// The token of `pages` in a region record, which file records give the
/// same pages too (`crate::user::checkpoint::token`).
fn token(pages: &SharedPages) -> u64 {
    crate::user::checkpoint::token::pages(pages)
}

/// The region that holds every page from `start` to `end`: not_mapped if
/// none does.
fn region_of(regions: &[Region], start: u64, end: u64) -> Result<&Region> {
    regions
        .get(first_after(regions, start))
        .filter(|region| region.start <= start && end <= region.end())
        .ok_or(error(Kernel::NotMapped))
}

/// What the space's private region `region` is to a save: its kept pages
/// and the number of the file's page its first page is, if any, and
/// whether its pages are filled from a file.
fn private_of(region: &Region) -> (Option<(&super::ProgramRef, u64)>, bool) {
    let kept = region.kept().map(|(pages, first, _)| (pages, first));
    let from_file = matches!(&region.backing, Backing::Anon(Anon { file: Some(_), .. }));
    (kept, from_file)
}

/// Whether the page of RAM at `phys` holds only zeros.
fn is_zero(phys: u64) -> bool {
    let mut chunk = [0u8; 256];
    (0..PAGE_SIZE).step_by(chunk.len()).all(|at| {
        Arch::read_frames(phys + at, &mut chunk);
        chunk.iter().all(|&byte| byte == 0)
    })
}

/// Pages of RAM in order, as bytes to write to a file.
struct FramesIn<'a> {
    frames: &'a [u64],
}

impl In for FramesIn<'_> {
    fn len(&self) -> usize {
        self.frames.len() * PAGE_SIZE as usize
    }

    fn get(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<()> {
        if at.checked_add(out.len()).is_none_or(|end| end > self.len()) {
            return Err(radix_vfs::Error::BadAddress);
        }
        let page = PAGE_SIZE as usize;
        let mut done = 0;
        while done < out.len() {
            let (frame, within) = ((at + done) / page, (at + done) % page);
            let n = (page - within).min(out.len() - done);
            Arch::read_frames(self.frames[frame] + within as u64, &mut out[done..done + n]);
            done += n;
        }
        Ok(())
    }
}

/// The runs a save writes, into the caller's buffer of them.
struct RunsOut<'a> {
    buf: &'a mut [u8],
    runs: Runs,
    /// How many closed runs `buf` holds.
    closed: usize,
}

impl RunsOut<'_> {
    /// Adds the page at `virt`, which `page` says what becomes of:
    /// `false`, adding nothing, if the run it would start has no room.
    fn add(&mut self, virt: u64, page: Page) -> bool {
        let joins = self.runs.joins(virt, page);
        let room = self.buf.len() / PageRun::SIZE;
        if !joins && self.closed + usize::from(self.runs.is_open()) >= room {
            return false;
        }
        if let Some(run) = self.runs.add(virt, page) {
            self.push(&run);
        }
        true
    }

    fn push(&mut self, run: &PageRun) {
        // There is room, as `add` looked.
        write_run(&mut self.buf[self.closed * PageRun::SIZE..], run);
        self.closed += 1;
    }

    /// Closes the open run: how many bytes of runs `buf` holds.
    fn finish(&mut self) -> usize {
        if let Some(run) = self.runs.finish() {
            self.push(&run);
        }
        self.closed * PageRun::SIZE
    }
}

/// What [`SpaceObject::save_pages`] did: how many pages it wrote, how many
/// bytes of runs it put in the buffer, and the address it stopped at.
pub struct Saved {
    pub pages: u64,
    pub runs_len: usize,
    pub next: u64,
}

/// Reads page `from` of `node`, a whole page, into RAM at `phys`.
fn read_page(node: &NodeRef, from: u64, phys: u64) -> Result<()> {
    let read = node.read(from, &mut FrameOut { phys }).map_err(crate::fs::status)?;
    if read as u64 == PAGE_SIZE { Ok(()) } else { Err(File::Io.status(1)) }
}

/// Fills `out` from `node` at `offset`, all of it.
fn read_whole(node: &NodeRef, offset: u64, out: &mut [u8]) -> Result<()> {
    let mut done = 0;
    while done < out.len() {
        let read = node
            .read(offset + done as u64, &mut SliceMut(&mut out[done..]))
            .map_err(crate::fs::status)?;
        if read == 0 {
            return Err(File::Io.status(1));
        }
        done += read;
    }
    Ok(())
}

/// Fills the first `count` pages of `pages`, which nothing maps yet, from
/// `node` at `offset`, whole pages: a System V segment made again by a
/// restore (radix-directory(2)'s `ipc_restore`).
pub fn fill_shared(pages: &SharedPages, node: &NodeRef, offset: u64, count: u64) -> Result<()> {
    for page in 0..count {
        let from = page
            .checked_mul(PAGE_SIZE)
            .and_then(|at| offset.checked_add(at))
            .ok_or(Kernel::InvalidArgument.status(3))?;
        let phys = pages.make(page).map_err(|_| error(Kernel::NoMemory))?;
        let read = read_page(node, from, phys);
        crate::user::memory::unshare_page(phys);
        read?;
    }
    Ok(())
}

/// The error a fault that could not read a swapped-out page back is.
fn fault_error(fault: Fault) -> radix_abi::Status {
    match fault {
        Fault::Io | Fault::Poisoned => File::Io.status(0),
        _ => error(Kernel::NoMemory),
    }
}

impl SpaceObject {
    /// Fails with invalid_argument unless the space may be read for a
    /// checkpoint: its domain is frozen and settled (`hold::settle`), and
    /// `caller`, the space of the program asking, is not it.
    pub fn check_frozen(&self, caller: &SpaceObject) -> Result<()> {
        let held = self
            .domain
            .as_ref()
            .is_some_and(|domain| domain.frozen().1 && crate::user::hold::settled(domain));
        if !held || core::ptr::eq(self, caller) {
            return Err(Kernel::InvalidArgument.status(0));
        }
        Ok(())
    }

    /// Whether a thread was ever made to run in it: a restore fills only a
    /// space that is still new (busy otherwise).
    fn check_new(&self) -> Result<()> {
        if self.running.load(Ordering::Acquire) { Err(error(Kernel::Busy)) } else { Ok(()) }
    }

    /// The process whose space this is, if any.
    pub fn owner(&self) -> Option<crate::user::process::ProcessRef> {
        crate::user::objects::processes()?.into_iter().find(|process| {
            process
                .space()
                .is_some_and(|space| core::ptr::eq(alloc::sync::Arc::as_ptr(&space), self))
        })
    }

    /// The machine number of the process whose space this is, 0 if none.
    pub fn process_number(&self) -> u64 {
        self.owner().map_or(0, |process| process.number())
    }

    /// Writes a region record ([`radix_checkpoint::memory`]) for each of
    /// its regions from the one that holds or follows `from`, as many as
    /// fit in `out`, as radix-address-space(2)'s `regions` does: where the
    /// next region starts (0 after the last), how many it wrote, and how
    /// many bytes they took. The vDSO's record names its build ID and the
    /// entries of its table ([`crate::user::vdso::named`]), so that a
    /// restore knows whether a thread inside it may go on. A region whose
    /// record does not fit even alone is invalid_argument.
    pub fn region_records(&self, from: u64, out: &mut [u8]) -> Result<(u64, u32, usize)> {
        let vdso = self.vdso.load(Ordering::Relaxed);
        let (build_id, entries) = crate::user::vdso::named(self);
        let regions = self.regions.lock();
        let (mut used, mut count) = (0, 0u32);
        for region in &regions[first_after(&regions, from)..] {
            let (mut record, path) = self.record_of(region, vdso);
            let mut name: &[u8] = &[];
            if record.kind == RegionKind::Vdso.raw() {
                record.offset = u64::from(entries);
                name = build_id;
            }
            let Some(size) = write_region(&mut out[used..], &record, path, name) else {
                if count == 0 {
                    return Err(Kernel::InvalidArgument.status(1));
                }
                return Ok((region.start, count, used));
            };
            used += size;
            count += 1;
        }
        Ok((0, count, used))
    }

    /// The record of `region`, without its lengths, and the path of the
    /// file it maps (empty if none, or if the path was cut short).
    fn record_of<'a>(&self, region: &'a Region, vdso: u64) -> (RegionRecord, &'a [u8]) {
        let mut record = RegionRecord {
            start: region.start,
            end: region.end(),
            offset: region.offset.saturating_mul(PAGE_SIZE),
            ..RegionRecord::default()
        };
        let mut path: &[u8] = &[];
        let kind = match &region.backing {
            Backing::Anon(anon) => {
                record.rights = anon.access.map_or(0, |access| rights_of(access).bits());
                if let Some(pages) = &anon.shared {
                    record.token = token(pages);
                    if pages.never_change() {
                        record.flags = RegionFlags::SEALED.bits();
                    }
                }
                if let Some(file) = &anon.file {
                    record.offset = file.base.saturating_add(record.offset);
                    if let Some((whole, false)) = file.name.as_ref().and_then(|name| name.path()) {
                        path = whole;
                    }
                }
                match (&anon.shared, &anon.file) {
                    _ if anon.segment.is_some() => RegionKind::Segment,
                    (Some(pages), _) if pages.of_mapping() => RegionKind::SharedAnonymous,
                    (Some(_), _) => RegionKind::MemoryFile,
                    (None, Some(_)) => RegionKind::PrivateFile,
                    (None, None) => RegionKind::PrivateAnonymous,
                }
            }
            Backing::File(map) => {
                record.rights = map.access.map_or(0, |access| rights_of(access).bits());
                let file = map.file();
                record.token = file.number;
                if file.deleted() {
                    record.flags |= RegionFlags::DELETED.bits();
                }
                if map.may_write() {
                    record.flags |= RegionFlags::MAY_WRITE.bits();
                }
                if let Some((whole, false)) = file.name.as_ref().and_then(|name| name.path()) {
                    path = whole;
                }
                RegionKind::SharedFile
            }
            backing => {
                let access = Arch::query_page(&self.arch, region.start).map(|(_, access)| access);
                record.rights = access.map_or(0, |access| rights_of(access).bits());
                match backing {
                    Backing::Frame(_) if vdso != 0 && region.start == vdso => RegionKind::Vdso,
                    // The clock page, and the offsets page below it.
                    Backing::Frame(_) if below_vdso(region, vdso) => RegionKind::Clock,
                    _ => RegionKind::Other,
                }
            }
        };
        record.kind = kind.raw();
        (record, path)
    }

    /// Writes the pages from `start`, `pages` of them in one region of
    /// anonymous memory, that are the space's own to `node` from
    /// `offset`, and a run for each stretch of them to `runs`, as
    /// radix-address-space(2)'s `save_pages` does; `process` is the
    /// number of the space's process. Only written pages if
    /// `written_only`, on a space that notes them. The caller checked that
    /// the space may be read ([`SpaceObject::check_frozen`]) and that
    /// `node` is a plain file it may write.
    pub fn save_pages(
        &self,
        start: u64,
        pages: u64,
        (node, offset): (&NodeRef, u64),
        runs: &mut [u8],
        written_only: bool,
        process: u64,
    ) -> Result<Saved> {
        let end = user_pages(start, pages).ok_or(Kernel::InvalidArgument.status(0))?;
        if !offset.is_multiple_of(PAGE_SIZE) {
            return Err(Kernel::InvalidArgument.status(3));
        }
        if runs.len() < PageRun::SIZE {
            return Err(Kernel::InvalidArgument.status(4));
        }
        let shared = {
            let regions = self.regions.lock();
            let region = region_of(&regions, start, end)?;
            let Backing::Anon(anon) = &region.backing else { return Err(error(Kernel::WrongKind)) };
            if written_only && anon.shared.is_none() && !self.tracking.load(Ordering::Relaxed) {
                return Err(Kernel::InvalidArgument.status(5));
            }
            anon.shared.clone()
        };
        let root = self.domain.as_ref().and_then(frozen_root);
        let mut out = RunsOut { buf: runs, runs: Runs::new(), closed: 0 };
        let (mut found, mut frames, mut notes) =
            (Vec::new_in(kmalloc()), Vec::new_in(kmalloc()), Vec::new_in(kmalloc()));
        let no_memory = |_| error(Kernel::NoMemory);
        found.try_reserve_exact(BATCH).map_err(no_memory)?;
        frames.try_reserve_exact(BATCH).map_err(no_memory)?;
        notes.try_reserve_exact(BATCH).map_err(no_memory)?;
        let (mut at, mut written) = (start, 0);
        while at < end {
            frames.clear();
            notes.clear();
            let (next, full) = match &shared {
                Some(shared) => self.shared_batch(shared, (at, end), &mut out, &mut frames)?,
                None => {
                    let mut batch = Batch {
                        out: &mut out,
                        found: &mut found,
                        frames: &mut frames,
                        notes: &mut notes,
                    };
                    self.private_batch((at, end), &mut batch, written_only, (root, process))?
                }
            };
            if !frames.is_empty() {
                let data = FramesIn { frames: &frames };
                let wrote = node.write(offset + written * PAGE_SIZE, &data);
                // A shared mapping's pages are held by a share, a private
                // region's by a pin.
                for &phys in &frames {
                    if shared.is_some() { unshare(phys) } else { unpin(phys) }
                }
                if wrote.map_err(crate::fs::status)? != data.len() {
                    return Err(File::NoSpace.status(2));
                }
                // With no lock held: the writeback thread may need the
                // file's.
                crate::fs::writeback::throttle();
                written += frames.len() as u64;
            }
            if let Some(root) = root {
                note(root, &notes)?;
            }
            if written_only && shared.is_none() {
                // Saved: the next save with written_only writes them only
                // if they are written again.
                let _regions = self.regions.lock();
                Arch::clear_written(&self.arch, at, next);
            }
            at = next;
            if full {
                break;
            }
        }
        let runs_len = out.finish();
        Ok(Saved { pages: written, runs_len, next: at })
    }

    /// A save's batch of a shared mapping's pages from `at` to `end`: puts
    /// those made, not zeros, in `frames`, each held by a share, and their
    /// runs in `out`. Returns where the batch ends, and whether `out` is
    /// full.
    fn shared_batch(
        &self,
        shared: &SharedRef,
        (at, end): (u64, u64),
        out: &mut RunsOut<'_>,
        frames: &mut Vec<u64, Kmalloc>,
    ) -> Result<(u64, bool)> {
        let first = {
            let regions = self.regions.lock();
            let region = region_of(&regions, at, end)?;
            region.offset + (at - region.start) / PAGE_SIZE
        };
        let mut virt = at;
        while virt < end && frames.len() < BATCH {
            if let Some(phys) = shared.peek(first + (virt - at) / PAGE_SIZE) {
                if is_zero(phys) {
                    unshare(phys);
                } else if out.add(virt, Page::Written) {
                    // Room was reserved for a batch.
                    let _ = frames.push_within_capacity(phys);
                } else {
                    unshare(phys);
                    return Ok((virt, true));
                }
            }
            virt += PAGE_SIZE;
        }
        Ok((virt, false))
    }

    /// A save's batch of a private region's pages from `at` to `end`, with
    /// the regions locked: puts the frames of those to write, pinned, in
    /// `batch.frames`, and those of them other spaces map too in
    /// `batch.notes`, as the space of process `process` of frozen domain
    /// `root` wrote them, and their runs in `batch.out`. A page swapped
    /// out is read back first. Returns where the batch ends, and whether
    /// the runs are full.
    fn private_batch(
        &self,
        (at, end): (u64, u64),
        batch: &mut Batch<'_, '_>,
        written_only: bool,
        (root, process): (Option<&DomainRef>, u64),
    ) -> Result<(u64, bool)> {
        let regions = self.regions.lock();
        let region = region_of(&regions, at, end)?;
        let Backing::Anon(anon) = &region.backing else { return Err(error(Kernel::WrongKind)) };
        let found = &mut *batch.found;
        let next = loop {
            found.clear();
            let (mut next, mut swapped) = (end, None);
            Arch::holdings(&self.arch, at, end, &mut |virt, holding| match holding {
                Holding::Frame { phys, written } => {
                    // Room was reserved for a batch.
                    let _ = found.push_within_capacity(Found { virt, phys, written });
                    if found.len() == BATCH {
                        next = virt + PAGE_SIZE;
                    }
                    found.len() < BATCH
                }
                Holding::Swapped { slot, .. } => {
                    (swapped, next) = (Some((virt, slot)), virt);
                    false
                }
            });
            // A page swapped out is read back when the batch comes to it.
            match swapped {
                Some((virt, slot)) if found.is_empty() => {
                    let access = anon.access.map(|access| self.given(access));
                    match self.swap_in(virt, slot, access, true) {
                        Fault::Resolved => {}
                        fault => return Err(fault_error(fault)),
                    }
                }
                _ => break next,
            }
        };
        let (kept, from_file) = private_of(region);
        let saved = SAVED.lock();
        for page in found.iter() {
            let info = FRAMES.info(page.phys);
            // A page of a program's file that every space shares is the
            // file's (ADR 0563).
            if let Some((pages, first)) = kept
                && pages.holds(first + (page.virt - region.start) / PAGE_SIZE, page.phys)
            {
                continue;
            }
            let sharers = info.map_or(1, radix_mm::PageInfo::share_count);
            let other = (sharers > 1)
                .then(|| {
                    saved.as_deref().zip(root).and_then(|(all, root)| noted(all, root, page.phys))
                })
                .flatten();
            let what = match other {
                _ if written_only && !page.written => Page::Unchanged,
                Some((process, address)) => Page::Shared { process, address },
                // Anonymous memory not saved is zeros on restore; a
                // file's page not saved is the file's.
                None if !from_file && is_zero(page.phys) => continue,
                None => Page::Written,
            };
            let pinned = what != Page::Written || info.is_some_and(radix_mm::PageInfo::pin);
            if !pinned {
                drop(saved);
                for &phys in batch.frames.iter() {
                    unpin(phys);
                }
                batch.frames.clear();
                return Err(error(Kernel::Busy));
            }
            if !batch.out.add(page.virt, what) {
                if what == Page::Written {
                    unpin(page.phys);
                }
                return Ok((page.virt, true));
            }
            if what == Page::Written {
                // Room was reserved for a batch.
                let _ = batch.frames.push_within_capacity(page.phys);
                if sharers > 1 {
                    let noted = Noted { phys: page.phys, process, address: page.virt };
                    let _ = batch.notes.push_within_capacity(noted);
                }
            }
        }
        Ok((next, false))
    }

    /// Fills the `pages` pages from `start`, in one region of anonymous
    /// memory, from `node` from `offset`, as radix-address-space(2)'s
    /// `load_pages` does: a private page made as the program's first touch
    /// would make it, its own, then overwritten; a shared mapping's page
    /// made in it. Only on a space no thread was made to run in.
    ///
    /// Each batch is read into memory of the kernel's own first: the file
    /// takes as long as it likes, and what the space maps may change
    /// meanwhile, so [`fill`](Self::fill) looks at it again.
    pub fn load_pages(&self, start: u64, node: &NodeRef, offset: u64, pages: u64) -> Result<()> {
        let end = user_pages(start, pages).ok_or(Kernel::InvalidArgument.status(0))?;
        if !offset.is_multiple_of(PAGE_SIZE) || offset.checked_add(end - start).is_none() {
            return Err(Kernel::InvalidArgument.status(2));
        }
        self.check_new()?;
        loadable(region_of(&self.regions.lock(), start, end)?)?;
        let room = (end - start).min(LOAD_BATCH as u64 * PAGE_SIZE);
        let mut bytes = radix_mm::bytes::zeroed(room as usize, kmalloc())
            .map_err(|_| error(Kernel::NoMemory))?;
        let mut at = start;
        while at < end {
            let batch = &mut bytes[..(end - at).min(room) as usize];
            read_whole(node, offset + (at - start), batch)?;
            self.fill(at, batch)?;
            at += batch.len() as u64;
        }
        Ok(())
    }

    /// Writes `bytes`, whole pages, at `start` of this space, which must
    /// still be new, in one region of anonymous memory. The regions are
    /// locked from the look at them to the last write, so that no page is
    /// unmapped or moved to another frame under a write, and no seal
    /// against writing is added to a memory file before one.
    fn fill(&self, start: u64, bytes: &[u8]) -> Result<()> {
        let regions = self.regions.lock();
        self.check_new()?;
        let region = region_of(&regions, start, start + bytes.len() as u64)?;
        let anon = loadable(region)?;
        for (at, page) in
            (start..).step_by(PAGE_SIZE as usize).zip(bytes.chunks(PAGE_SIZE as usize))
        {
            let Some(shared) = &anon.shared else {
                Arch::write_frames(self.own_page(&regions, at)?, page);
                continue;
            };
            let index = region.offset + (at - region.start) / PAGE_SIZE;
            let phys = shared.make(index).map_err(|lack| match lack {
                Lack::Past => Kernel::InvalidArgument.status(0),
                Lack::NoRoom | Lack::NoMemory => error(Kernel::NoMemory),
            })?;
            Arch::write_frames(phys, page);
            unshare(phys);
        }
        Ok(())
    }

    /// Makes the `pages` pages from `at`, in one region of private
    /// anonymous memory, share the pages from `from_address` of `from`'s
    /// as a fork leaves them, as radix-address-space(2)'s `share_pages`
    /// does: each read-only in both until one writes it, a page swapped
    /// out sharing its slot. Every page at `at` must be empty, and the
    /// space new; both are of one domain.
    pub fn share_pages(
        &self,
        from: &SpaceObject,
        from_address: u64,
        at: u64,
        pages: u64,
    ) -> Result<()> {
        let end = user_pages(at, pages).ok_or(Kernel::InvalidArgument.status(2))?;
        let from_end = user_pages(from_address, pages).ok_or(Kernel::InvalidArgument.status(1))?;
        self.check_kin(from)?;
        self.check_new()?;
        // One region each for the whole of it. Neither lock is held from
        // one batch to the next, so each batch looks at its own part again.
        private_access_of(region_of(&self.regions.lock(), at, end)?)?;
        private_access_of(region_of(&from.regions.lock(), from_address, from_end)?)?;
        let mut taken = Vec::new_in(kmalloc());
        taken.try_reserve_exact(BATCH).map_err(|_| error(Kernel::NoMemory))?;
        // From a page's address in `from` to its address here.
        let shift = at.wrapping_sub(from_address);
        let mut first = from_address;
        while first < from_end {
            let last = from_end.min(first + BATCH as u64 * PAGE_SIZE);
            from.take_shares(first, last, &mut taken)?;
            let here = (first.wrapping_add(shift), last.wrapping_add(shift));
            let placed = self.place_shares(here, shift, &taken);
            // Those not placed go back.
            let kept = match placed {
                Ok(placed) | Err((placed, _)) => placed,
            };
            give_back(&taken[kept..]);
            placed.map_err(|(_, status)| status)?;
            first = last;
        }
        Ok(())
    }

    /// Fails with invalid_argument unless `other` is another space of this
    /// one's domain.
    fn check_kin(&self, other: &SpaceObject) -> Result<()> {
        let same = match (&self.domain, &other.domain) {
            (Some(mine), Some(theirs)) => alloc::sync::Arc::ptr_eq(mine, theirs),
            (None, None) => true,
            _ => false,
        };
        if !same || core::ptr::eq(self, other) {
            return Err(Kernel::InvalidArgument.status(0));
        }
        Ok(())
    }

    /// Takes a share of each page from `start` to `end`, in one region of
    /// private anonymous memory, that holds a frame or a swap slot, into
    /// `taken` (where, and what), and leaves each of its frames read-only,
    /// as a fork does: what [`share_pages`] gives another space. A frame
    /// that is not anonymous memory's, which no count of shares keeps, is
    /// wrong_kind.
    ///
    /// [`share_pages`]: SpaceObject::share_pages
    fn take_shares(
        &self,
        start: u64,
        end: u64,
        taken: &mut Vec<(u64, Holding), Kmalloc>,
    ) -> Result<()> {
        taken.clear();
        let regions = self.regions.lock();
        private_access_of(region_of(&regions, start, end)?)?;
        // What each page holds, then a share of it, with the page tables
        // let go of: a slot is counted under its swap area's lock.
        Arch::holdings(&self.arch, start, end, &mut |virt, holding| {
            // Room was reserved for a batch, which the range is.
            let _ = taken.push_within_capacity((virt, holding));
            true
        });
        for (at, &(_, holding)) in taken.iter().enumerate() {
            let shared = match holding {
                Holding::Frame { phys, .. } => FRAMES
                    .info(phys)
                    .filter(|info| info.owner() == Owner::Anon)
                    .map(radix_mm::PageInfo::share)
                    .ok_or(Kernel::WrongKind),
                Holding::Swapped { slot, .. } => {
                    crate::swap::share(slot).then_some(()).ok_or(Kernel::NoMemory)
                }
            };
            if let Err(why) = shared {
                give_back(&taken[..at]);
                taken.clear();
                return Err(error(why));
            }
        }
        // Shared now: a write on either side copies it first.
        Arch::edit_pages(
            &self.arch,
            start,
            end,
            &mut |_, _, access| match access {
                Some(now) if now.writes() => PageEdit::Set(Some(now.without_write())),
                _ => PageEdit::Keep,
            },
            &mut |_| {},
        );
        Ok(())
    }

    /// Gives this space, which must still be new, each page of `taken`,
    /// `shift` bytes on from where it was taken: from `start` to `end`,
    /// in one region of private anonymous memory, whose access they get.
    /// How many it placed, which are its own now, or the error that
    /// stopped it, with how many were placed before (the rest are the
    /// caller's still).
    fn place_shares(
        &self,
        (start, end): (u64, u64),
        shift: u64,
        taken: &[(u64, Holding)],
    ) -> core::result::Result<usize, (usize, radix_abi::Status)> {
        let regions = self.regions.lock();
        let access = self
            .check_new()
            .and_then(|()| private_access_of(region_of(&regions, start, end)?))
            .map_err(|status| (0, status))?;
        for (placed, &(virt, holding)) in taken.iter().enumerate() {
            let at = virt.wrapping_add(shift);
            let empty = Arch::query_entry(&self.arch, at).is_none()
                && Arch::swapped(&self.arch, at).is_none();
            if !empty {
                return Err((placed, Kernel::InvalidArgument.status(2)));
            }
            if self.charge(1).is_err() {
                return Err((placed, error(Kernel::NoMemory)));
            }
            let set = match holding {
                Holding::Frame { phys, .. } => {
                    let now = access.map(|access| private_access(access, 2));
                    Arch::set_entry(&self.arch, at, phys, now, false)
                }
                Holding::Swapped { slot, .. } => Arch::set_swapped(&self.arch, at, slot, false)
                    .inspect(|()| {
                        self.swapped.fetch_add(1, Ordering::Relaxed);
                    }),
            };
            if set.is_err() {
                self.uncharge(1);
                return Err((placed, error(Kernel::NoMemory)));
            }
        }
        Ok(taken.len())
    }

    /// Maps `pages` pages at `at` with `access` to the shared pages `from`
    /// maps from `from_address`, as radix-address-space(2)'s
    /// `map_shared_like` does: shared anonymous memory or a memory file's
    /// pages, which a restored space then shares with `from`. The space
    /// must be new, and of `from`'s domain.
    pub fn map_shared_like(
        &self,
        from: &SpaceObject,
        from_address: u64,
        at: u64,
        pages: u64,
        access: Option<UserAccess>,
    ) -> Result<()> {
        let from_end = user_pages(from_address, pages).ok_or(Kernel::InvalidArgument.status(1))?;
        if !at.is_multiple_of(PAGE_SIZE) {
            return Err(Kernel::InvalidArgument.status(2));
        }
        self.check_kin(from)?;
        self.check_new()?;
        let (anon, offset) = {
            let regions = from.regions.lock();
            let region = region_of(&regions, from_address, from_end)?;
            let Backing::Anon(anon) = &region.backing else { return Err(error(Kernel::WrongKind)) };
            // A segment is attached again as a segment.
            let (Some(shared), None) = (&anon.shared, &anon.segment) else {
                return Err(error(Kernel::WrongKind));
            };
            let anon = Anon {
                access,
                shared: Some(shared.clone()),
                read_only: anon.read_only,
                ..Anon::default()
            };
            (anon, region.offset + (from_address - region.start) / PAGE_SIZE)
        };
        if anon.read_only && access.is_some_and(UserAccess::writes) {
            return Err(error(Kernel::MissingRights));
        }
        self.map_anonymous_at(pages, anon, Placement::FixedNoReplace(at), offset).map(|_| ())
    }

    /// Starts noting which pages of its private memory are written, with
    /// `on`, from now on: every mark is cleared, and each such page loses
    /// write access until it is written again, which marks it. Or stops.
    /// The caller checked, for `on`, that no thread runs in the space
    /// ([`SpaceObject::check_frozen`]): a write through a CPU's entry for
    /// a page, cached before the clearing and shot down after it, would
    /// leave the page unmarked and its change out of the next save.
    pub fn track_writes(&self, on: bool) {
        let regions = self.regions.lock();
        self.tracking.store(on, Ordering::Relaxed);
        if !on {
            // Pages left read-only get write access back at their next
            // write, unmarked.
            return;
        }
        for region in regions.iter() {
            if matches!(&region.backing, Backing::Anon(anon) if anon.shared.is_none()) {
                Arch::clear_written(&self.arch, region.start, region.end());
            }
        }
    }
}

/// Lets go of the shares of pages [`SpaceObject::take_shares`] took.
fn give_back(taken: &[(u64, Holding)]) {
    for &(_, holding) in taken {
        match holding {
            Holding::Frame { phys, .. } => unshare(phys),
            Holding::Swapped { slot, .. } => crate::swap::free(slot),
        }
    }
}

/// The anonymous memory of `region`, which a load may write: wrong_kind
/// for any other region. A read-only mapping of shared memory, or one
/// sealed against writing, is filled through another that may write.
fn loadable(region: &Region) -> Result<&Anon> {
    let read_only =
        |anon: &Anon| anon.shared.as_ref().is_some_and(|s| anon.read_only || s.deny_writing());
    match &region.backing {
        Backing::Anon(anon) if !read_only(anon) => Ok(anon),
        _ => Err(error(Kernel::WrongKind)),
    }
}

/// The access of `region`, private anonymous memory, as a page of it
/// gets it: wrong_kind for any other region.
fn private_access_of(region: &Region) -> Result<Option<UserAccess>> {
    match &region.backing {
        Backing::Anon(anon) if anon.shared.is_none() && anon.segment.is_none() => Ok(anon.access),
        _ => Err(error(Kernel::WrongKind)),
    }
}

/// Where a save's batch of private pages goes: the runs, the pages the
/// walk found, the frames to write, and those of them other spaces map
/// too.
struct Batch<'a, 'b> {
    out: &'a mut RunsOut<'b>,
    found: &'a mut Vec<Found, Kmalloc>,
    frames: &'a mut Vec<u64, Kmalloc>,
    notes: &'a mut Vec<Noted, Kmalloc>,
}
