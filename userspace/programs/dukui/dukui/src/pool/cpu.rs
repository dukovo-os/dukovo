// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The CPU pool's rules and the blocking pool's (section 38.3, ADR 1028).

use std::collections::HashMap;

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

    pub(crate) fn set_allowed(&mut self, allowed: usize) {
        self.allowed = allowed.max(1);
    }

    fn count(&mut self, priority: Priority) -> &mut usize {
        if priority <= Priority::UserInitiated { &mut self.urgent } else { &mut self.lesser }
    }
}

impl Rules for CpuRules {
    type Kind = ();

    fn admits(&self, (): &(), priority: Priority) -> bool {
        self.open(priority)
    }

    fn open(&self, priority: Priority) -> bool {
        let running = if priority <= Priority::UserInitiated { self.urgent } else { self.lesser };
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

/// The blocking pool: the app's 64 threads, DukUI's reserve of 8 that
/// the app's work never takes, and the limits on reads within it.
#[derive(Clone, Debug, Default)]
pub(crate) struct BlockingRules {
    app: usize,
    reserve: usize,
    reads: usize,
    volumes: HashMap<u64, usize>,
}

impl BlockingRules {
    fn count(&mut self, kind: BlockingKind, step: isize) {
        let add = |count: &mut usize| *count = count.saturating_add_signed(step);
        match kind {
            BlockingKind::App => add(&mut self.app),
            BlockingKind::StoredWrite | BlockingKind::LatestWrite => add(&mut self.reserve),
            BlockingKind::PictureRead { volume } | BlockingKind::StartRead { volume } => {
                add(&mut self.reserve);
                add(&mut self.reads);
                let on_volume = self.volumes.entry(volume).or_default();
                add(on_volume);
                if *on_volume == 0 {
                    self.volumes.remove(&volume);
                }
            }
        }
    }
}

impl Rules for BlockingRules {
    type Kind = BlockingKind;

    fn admits(&self, kind: &BlockingKind, _: Priority) -> bool {
        match *kind {
            BlockingKind::App => self.app < APP_THREADS,
            BlockingKind::StoredWrite | BlockingKind::LatestWrite => self.reserve < RESERVE_THREADS,
            BlockingKind::PictureRead { volume } | BlockingKind::StartRead { volume } => {
                self.reserve < RESERVE_THREADS
                    && self.reads < READS
                    && self.volumes.get(&volume).copied().unwrap_or(0) < READS_PER_VOLUME
            }
        }
    }

    fn open(&self, _: Priority) -> bool {
        self.app < APP_THREADS || self.reserve < RESERVE_THREADS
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
