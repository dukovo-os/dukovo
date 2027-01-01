// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The CPU pool's rules and the blocking pool's (section 38.3, ADR 1028).

use super::engine::Rules;
use crate::Priority;

/// The CPU pool: at most as many jobs of `UserInitiated` and above as the
/// app may use CPUs, and apart from them at most as many again of
/// `Utility` and below, so an urgent job never waits for a lesser one to
/// end, and the scheduler's weights take the CPU from the lesser one.
#[derive(Clone, Debug)]
pub(crate) struct CpuRules {
    allowed: usize,
    urgent: usize,
    lesser: usize,
}

impl CpuRules {
    pub(crate) fn new(allowed: usize) -> CpuRules {
        CpuRules { allowed: allowed.max(1), urgent: 0, lesser: 0 }
    }

    /// The CPUs the app may use.
    pub(crate) fn allowed(&self) -> usize {
        self.allowed
    }

    /// Sets the CPUs the app may use; returns whether that changed them.
    pub(crate) fn set_allowed(&mut self, allowed: usize) -> bool {
        let allowed = allowed.max(1);
        let changed = allowed != self.allowed;
        self.allowed = allowed;
        changed
    }

    fn count(&mut self, priority: Priority) -> &mut usize {
        if is_urgent(priority) { &mut self.urgent } else { &mut self.lesser }
    }
}

/// Whether work at `priority` counts against the CPU pool's urgent cap.
fn is_urgent(priority: Priority) -> bool {
    priority <= Priority::UserInitiated
}

impl Rules for CpuRules {
    type Kind = ();

    fn admits(&self, (): &(), priority: Priority) -> bool {
        self.open(priority)
    }

    fn open(&self, priority: Priority) -> bool {
        let running = if is_urgent(priority) { self.urgent } else { self.lesser };
        running < self.allowed
    }

    fn started(&mut self, (): &(), priority: Priority) {
        *self.count(priority) += 1;
    }

    fn ended(&mut self, (): &(), priority: Priority) {
        *self.count(priority) -= 1;
    }

    fn threads(&self) -> usize {
        self.allowed
    }

    fn share_a_cap(more: Priority, less: Priority) -> bool {
        is_urgent(more) == is_urgent(less)
    }
}

/// The app's own blocking work, and the kinds DukUI's reserve runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockingKind {
    /// The app's own closure or service call.
    App,
    /// A stored model written to its file.
    StoredWrite,
    /// A `.latest` task given to `spawn_blocking`.
    LatestWrite,
    /// A picture read from the volume numbered `volume`.
    PictureRead { volume: u64 },
    /// A read the app's start waits on, from the volume numbered `volume`.
    StartRead { volume: u64 },
    /// A picture fetched from the web, which waits for a server that may be
    /// anybody's.
    Fetch,
}

/// The app's threads for its own blocking work.
pub(crate) const APP_THREADS: usize = 64;
/// DukUI's reserve beside them, for its own kinds alone.
pub(crate) const RESERVE_THREADS: usize = 8;
/// Of the reserve, the most that reads may hold, so writes always find a
/// thread...
const READS: usize = 6;
/// ...and the most for reads from one volume, so a volume that stopped
/// answering holds up no other.
const READS_PER_VOLUME: usize = 2;
/// The threads for pictures from the web, beside both: servers that answer
/// slowly on purpose keep neither the app's work nor DukUI's from a thread,
/// and a page of pictures opens no more connections at once.
const FETCHES: usize = 6;

/// The blocking pool's counts: of the app's 64 threads, of DukUI's reserve
/// of 8 that the app's work never takes, with the limits on reads within it,
/// and of the fetches. `Copy`, with room for the most volumes that reads can
/// be on at once, so the engine's trial counts on a copy allocate nothing.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BlockingRules {
    app: usize,
    reserve: usize,
    reads: usize,
    fetches: usize,
    /// The reads running on each volume: `(volume, reads)`, a free place
    /// holding no reads.
    volumes: [(u64, usize); READS],
}

impl BlockingRules {
    fn count(&mut self, kind: BlockingKind, step: isize) {
        let add = |count: &mut usize| *count = count.saturating_add_signed(step);
        match kind {
            BlockingKind::App => add(&mut self.app),
            BlockingKind::Fetch => add(&mut self.fetches),
            BlockingKind::StoredWrite | BlockingKind::LatestWrite => add(&mut self.reserve),
            BlockingKind::PictureRead { volume } | BlockingKind::StartRead { volume } => {
                add(&mut self.reserve);
                add(&mut self.reads);
                let at = self
                    .volumes
                    .iter()
                    .position(|&(on, reads)| on == volume && reads > 0)
                    .or_else(|| self.volumes.iter().position(|&(_, reads)| reads == 0))
                    .unwrap_or_else(|| unreachable!("at most READS reads run, on READS volumes"));
                self.volumes[at].0 = volume;
                add(&mut self.volumes[at].1);
            }
        }
    }

    fn reads_on(&self, volume: u64) -> usize {
        self.volumes
            .iter()
            .find(|&&(on, reads)| on == volume && reads > 0)
            .map_or(0, |&(_, reads)| reads)
    }
}

impl Rules for BlockingRules {
    type Kind = BlockingKind;

    fn admits(&self, kind: &BlockingKind, _: Priority) -> bool {
        match *kind {
            BlockingKind::App => self.app < APP_THREADS,
            BlockingKind::Fetch => self.fetches < FETCHES,
            BlockingKind::StoredWrite | BlockingKind::LatestWrite => self.reserve < RESERVE_THREADS,
            BlockingKind::PictureRead { volume } | BlockingKind::StartRead { volume } => {
                self.reserve < RESERVE_THREADS
                    && self.reads < READS
                    && self.reads_on(volume) < READS_PER_VOLUME
            }
        }
    }

    fn open(&self, _: Priority) -> bool {
        self.app < APP_THREADS || self.reserve < RESERVE_THREADS || self.fetches < FETCHES
    }

    fn started(&mut self, kind: &BlockingKind, _: Priority) {
        self.count(*kind, 1);
    }

    fn ended(&mut self, kind: &BlockingKind, _: Priority) {
        self.count(*kind, -1);
    }

    fn threads(&self) -> usize {
        // Admission holds the blocking pool's threads to the caps, past
        // which only urgent jobs go.
        usize::MAX
    }

    fn share_a_cap(_: Priority, _: Priority) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockingKind, BlockingRules, CpuRules};
    use crate::Priority;
    use crate::pool::engine::Rules;

    #[test]
    fn the_cpu_pool_caps_urgent_and_lesser_jobs_apart() {
        let mut rules = CpuRules::new(2);
        for _ in 0..2 {
            assert!(rules.admits(&(), Priority::Background));
            rules.started(&(), Priority::Background);
        }
        assert!(!rules.admits(&(), Priority::Utility));
        assert!(rules.admits(&(), Priority::UserInitiated));
        rules.started(&(), Priority::Interactive);
        rules.started(&(), Priority::UserInitiated);
        assert!(!rules.admits(&(), Priority::Interactive));
        rules.ended(&(), Priority::Background);
        assert!(rules.admits(&(), Priority::Utility));
        assert!(!rules.admits(&(), Priority::UserInitiated));
    }

    #[test]
    fn reads_leave_two_reserve_threads_for_writes() {
        let mut rules = BlockingRules::default();
        for volume in 0..3 {
            for _ in 0..2 {
                let read = BlockingKind::PictureRead { volume };
                assert!(rules.admits(&read, Priority::Utility));
                rules.started(&read, Priority::Utility);
            }
        }
        assert!(!rules.admits(&BlockingKind::StartRead { volume: 9 }, Priority::Utility));
        for _ in 0..2 {
            assert!(rules.admits(&BlockingKind::LatestWrite, Priority::Utility));
            rules.started(&BlockingKind::LatestWrite, Priority::Utility);
        }
        assert!(!rules.admits(&BlockingKind::StoredWrite, Priority::Utility));
        assert!(rules.admits(&BlockingKind::App, Priority::Background));
    }

    #[test]
    fn servers_that_never_answer_hold_up_fetches_alone() {
        let mut rules = BlockingRules::default();
        for _ in 0..super::FETCHES {
            assert!(rules.admits(&BlockingKind::Fetch, Priority::UserInitiated));
            rules.started(&BlockingKind::Fetch, Priority::UserInitiated);
        }
        assert!(!rules.admits(&BlockingKind::Fetch, Priority::UserInitiated));
        assert!(rules.admits(&BlockingKind::App, Priority::Background));
        assert!(rules.admits(&BlockingKind::StoredWrite, Priority::Utility));
        rules.ended(&BlockingKind::Fetch, Priority::UserInitiated);
        assert!(rules.admits(&BlockingKind::Fetch, Priority::Utility));
    }

    #[test]
    fn one_volume_holds_at_most_two_reads() {
        let mut rules = BlockingRules::default();
        let read = BlockingKind::PictureRead { volume: 7 };
        rules.started(&read, Priority::Utility);
        rules.started(&read, Priority::Utility);
        assert!(!rules.admits(&read, Priority::Utility));
        assert!(rules.admits(&BlockingKind::PictureRead { volume: 8 }, Priority::Utility));
        rules.ended(&read, Priority::Utility);
        assert!(rules.admits(&read, Priority::Utility));
    }

    #[test]
    fn the_app_s_work_never_takes_the_reserve() {
        let mut rules = BlockingRules::default();
        for _ in 0..super::APP_THREADS {
            rules.started(&BlockingKind::App, Priority::UserInitiated);
        }
        assert!(!rules.admits(&BlockingKind::App, Priority::UserInitiated));
        assert!(rules.admits(&BlockingKind::StoredWrite, Priority::Utility));
        assert!(rules.open(Priority::Utility));
    }
}
