// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the memory a space holds is, for `/processes/<n>/memory`
//! (radix-proc(5), ADR 1050).
//!
//! `resident_memory` counts every page a space maps, and so counts a page
//! that twenty programs share twenty times. What a program costs is the
//! pages that only it holds, which its end would free. Which those are
//! changes with what other spaces do: a fork shares every page, and the
//! end of either of the two gives them back to the other. So nothing
//! counts them as they change; the page tables are walked when the file is
//! read, a run of pages at a time, so that a space's faults never wait for
//! more than one run.

use super::*;
use radix_hal::Holding;

/// How many pages a step of the walk looks at with the regions locked.
const RUN: usize = 64;

/// The pages a space holds, by who else holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Pages no other space holds: anonymous memory and copies of files'
    /// pages, which the space's end would free.
    pub private: u64,
    /// Pages of programs' files kept for every space that maps the file
    /// (ADR 0563), however many do now.
    pub program: u64,
    /// Every other page: those shared with a fork's other side until one
    /// writes them, and those of shared mappings, of files as of memory
    /// files, frames and rings.
    pub shared: u64,
    /// Pages swapped out, which hold no memory.
    pub swapped: u64,
}

impl SpaceObject {
    /// What the pages it holds are now. Other threads may change them while
    /// it looks: each page is counted as it was when it was looked at.
    pub fn usage(&self) -> Usage {
        let mut usage = Usage::default();
        let mut at = 0;
        while let Some(next) = self.usage_of_run(at, &mut usage) {
            at = next;
        }
        usage
    }

    /// Adds the first [`RUN`] pages from address `at` that hold something
    /// to `usage`, or those of one region; returns where to go on, or
    /// `None` past the last region.
    fn usage_of_run(&self, at: u64, usage: &mut Usage) -> Option<u64> {
        let regions = self.regions.lock();
        let region = regions.get(first_after(&regions, at))?;
        let (at, end) = (at.max(region.start), region.end());
        let anon = match &region.backing {
            Backing::Anon(anon) => Some(anon),
            Backing::File(_) => None,
            // Mapped whole from the start, and kept by its object.
            Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => {
                usage.shared += (end - at) / PAGE_SIZE;
                return Some(end);
            }
        };
        let mut found = [(0, 0); RUN];
        let (mut seen, mut frames, mut next) = (0, 0, end);
        Arch::holdings(&self.arch, at, end, &mut |virt, holding| {
            match holding {
                Holding::Frame { phys, .. } => {
                    found[frames] = (virt, phys);
                    frames += 1;
                }
                Holding::Swapped { .. } => usage.swapped += 1,
            }
            seen += 1;
            if seen == RUN {
                next = virt + PAGE_SIZE;
            }
            seen < RUN
        });
        if anon.is_none_or(|anon| anon.shared.is_some()) {
            usage.shared += frames as u64;
            return Some(next);
        }
        let kept = region.kept();
        for &(virt, phys) in &found[..frames] {
            let page = (virt - region.start) / PAGE_SIZE;
            if kept.is_some_and(|(pages, first, _)| pages.holds(first + page, phys)) {
                usage.program += 1;
            } else if FRAMES.info(phys).is_some_and(|info| info.share_count() > 1) {
                usage.shared += 1;
            } else {
                usage.private += 1;
            }
        }
        Some(next)
    }
}
