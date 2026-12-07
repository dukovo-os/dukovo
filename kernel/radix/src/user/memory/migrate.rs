// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Moving a resource domain's memory to its nodes (ADR 0942).
//!
//! When `set_cpus` changes a domain's memory nodes, new user pages come
//! from the nodes at once (`Frames::set_user_nodes`), and the pages its
//! processes have already are moved by the `migrate` thread, after the
//! call returns: through each address space charged to the domain or a
//! domain below it, a batch of up to 512 pages at a time with the space's
//! regions locked ([`radix_mm::migrate::batch`]), yielding the CPU between
//! batches. A page moves by [`UserMode::migrate_page`]: copied to a frame
//! on the nearest of the nodes while no CPU can reach it, then mapped in
//! its place; a thread that touches it meanwhile waits in its fault for
//! the regions. Pages shared with another space, in a shared mapping, or
//! pinned for a device stay, and each space counts those its last walk
//! left ([`unmoved_pages`]). The page cache is the machine's, not a
//! domain's: its pages stay where they are, and new ones a domain's
//! threads read come from the domain's nodes.
//!
//! Changes made while a walk runs start it again, over the nearest domain
//! above all of them, so the last change always gets a whole walk.

use alloc::sync::Weak;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_hal::{Scanned, UserMode};
use radix_klog::error;
use radix_mm::migrate::{self, Moves, Pages, Walk};
use radix_mm::{FRAMES, Kmalloc};
use radix_sync::SpinLock;

use super::{Backing, Region, SPACES, SpaceObject, SpaceRef, first_after, kmalloc};
use crate::Arch;
use crate::domains::{self, Domain, DomainRef};
use crate::sched::{self, Options, Policy, wait};

/// The domain whose spaces the next walk goes through: the nearest domain
/// above every one asked for since the last walk began.
static PENDING: SpinLock<Option<DomainRef>> = SpinLock::new(None);

/// How many walks were asked for: a walk that finds it changed starts
/// again. The thread waits on its address.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Whether the `migrate` thread was started.
static STARTED: AtomicBool = AtomicBool::new(false);

/// How long the thread waits before it tries again without memory for its
/// list of spaces.
const RETRY_NS: u64 = 100_000_000;

/// Has the pages of `domain`'s processes, and those of the domains below
/// it, moved to their memory nodes by the `migrate` thread, which this
/// starts the first time.
pub fn request(domain: &DomainRef) {
    ask(domain.clone());
    ASKED.fetch_add(1, Ordering::AcqRel);
    if !STARTED.swap(true, Ordering::AcqRel) {
        let options = Options::new().policy(Policy::Fair { nice: 5 });
        if let Err(err) = sched::spawn("migrate", migrate_main, 0, options) {
            STARTED.store(false, Ordering::Release);
            error!("Memory: could not start the thread that moves pages between nodes: {err}");
        }
    }
    wait::wake_all(key());
}

/// The pages the last walk of each address space of `domain` and the
/// domains below it found on other nodes than theirs and left there.
pub fn unmoved_pages(domain: &Domain) -> u64 {
    let spaces = SPACES.lock();
    spaces.iter().flatten().filter_map(Weak::upgrade).fold(0, |sum, space| {
        let within = space.domain.as_ref().is_some_and(|d| d.is_within(domain));
        sum + if within { space.unmoved.load(Ordering::Relaxed) } else { 0 }
    })
}

fn key() -> usize {
    core::ptr::from_ref(&ASKED) as usize
}

/// Adds `domain` to the next walk. The references let go of here are
/// dropped once the lock is.
fn ask(domain: DomainRef) {
    let mut pending = PENDING.lock_irq();
    let before = pending.take();
    *pending = Some(match &before {
        Some(other) => above_both(other, &domain),
        None => domain.clone(),
    });
    drop(pending);
    drop(before);
    drop(domain);
}

/// The nearest domain that both `a` and `b` are within.
fn above_both(a: &DomainRef, b: &Domain) -> DomainRef {
    let mut at = a;
    while !b.is_within(at) {
        match at.parent() {
            Some(parent) => at = parent,
            None => break,
        }
    }
    at.clone()
}

fn migrate_main(_: usize) {
    loop {
        wait::wait_until(key(), "idle", || PENDING.lock_irq().is_some());
        let asked = ASKED.load(Ordering::Acquire);
        let Some(domain) = PENDING.lock_irq().take() else { continue };
        if !walk(&domain, asked) {
            ask(domain);
        }
    }
}

/// Walks every address space charged to `domain` or a domain below it:
/// `false` if another walk was asked for meanwhile (`asked` changed), or
/// the list of spaces could not be had.
fn walk(domain: &Domain, asked: u64) -> bool {
    let Some(spaces) = spaces_within(domain) else {
        sched::sleep_ns(RETRY_NS);
        return false;
    };
    spaces.iter().all(|space| walk_space(space, asked))
}

/// The address spaces charged to `domain` or a domain below it, held so
/// that none goes while the walk is in it; `None` without memory for the
/// list.
fn spaces_within(domain: &Domain) -> Option<Vec<SpaceRef, Kmalloc>> {
    let spaces = SPACES.lock();
    let all = spaces.as_deref().unwrap_or_default();
    let mut within = Vec::new_in(kmalloc());
    within.try_reserve_exact(all.len()).ok()?;
    for space in all.iter().filter_map(Weak::upgrade) {
        if space.domain.as_ref().is_some_and(|d| d.is_within(domain)) {
            let _ = within.push_within_capacity(space);
        }
    }
    Some(within)
}

/// Moves the pages of `space` to its domain's nodes, a batch at a time,
/// and keeps what stayed: `false` if another walk was asked for first.
fn walk_space(space: &SpaceObject, asked: u64) -> bool {
    let Some(domain) = &space.domain else { return true };
    let nodes = domain.effective_nodes();
    let mut moves = Moves::default();
    if nodes != domains::present_nodes() {
        let mut walk = Walk::from(0);
        loop {
            if ASKED.load(Ordering::Acquire) != asked {
                return false;
            }
            let done = {
                let regions = space.regions.lock();
                let pages = Locked { space, regions: &regions };
                migrate::batch(&FRAMES, &pages, &mut walk, u64::MAX, nodes, &mut moves)
            };
            if done {
                break;
            }
            sched::yield_now();
        }
    }
    space.unmoved.store(moves.unmoved, Ordering::Relaxed);
    true
}

/// An address space whose regions are locked, as a batch needs it.
struct Locked<'a> {
    space: &'a SpaceObject,
    regions: &'a [Region],
}

impl Pages for Locked<'_> {
    fn scan(&self, start: u64, end: u64, each: &mut dyn FnMut(u64, u64, bool) -> bool) {
        for region in &self.regions[first_after(self.regions, start)..] {
            if region.start >= end {
                return;
            }
            let Backing::Anon(anon) = &region.backing else { continue };
            let private = anon.shared.is_none();
            let mut more = true;
            let (from, to) = (region.start.max(start), region.end().min(end));
            Arch::scan(&self.space.arch, from, to, false, &mut |virt, scanned| {
                if let Scanned::Frame { phys, .. } = scanned {
                    more = each(virt, phys, private);
                }
                more
            });
            if !more {
                return;
            }
        }
    }

    fn move_page(&self, virt: u64, from: u64, to: u64) -> bool {
        Arch::migrate_page(&self.space.arch, virt, from, to)
    }
}
