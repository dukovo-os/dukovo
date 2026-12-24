// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the controller is asked again what it has: its report, and which
//! volumes and passed-through disks there are.
//!
//! Events say that something changed; a burst of them is followed once,
//! when it has settled. The report is gathered every while without one, as
//! a task's progress moves in silence, and the volumes and disks are looked
//! for then too while no task runs, in case an event was missed. A look the
//! controller did not answer, as while it waits on a dying disk, is
//! repeated soon, whatever runs, then less and less often: what it would
//! have found is not told of again.

/// How long after an event the controller is asked, so that a burst of
/// them is followed once.
pub const SETTLE_NS: u64 = 500_000_000;
/// How often its report is gathered while a task runs.
pub const TASK_NS: u64 = 30_000_000_000;
/// How often it is gathered otherwise.
pub const IDLE_NS: u64 = 300_000_000_000;
/// How soon a look for its volumes and disks that failed is repeated the
/// first time: each time after that waits twice as long, up to the time
/// between rounds.
pub const AGAIN_NS: u64 = 5_000_000_000;

/// What the time of the next round and what it asks go by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Follow {
    /// When the events since the last round have settled, if any came.
    pub settle: Option<u64>,
    /// One of them may have changed which volumes and disks there are.
    pub changed: bool,
    /// How many looks for the volumes and disks failed since one did not.
    pub failed: u32,
    /// A task runs, by the last report.
    pub task: bool,
}

impl Follow {
    /// Notes an event that came at `now`, which may have changed which
    /// volumes and disks there are if `disks`.
    pub fn event(&mut self, now: u64, disks: bool) {
        self.changed |= disks;
        self.settle.get_or_insert(now.saturating_add(SETTLE_NS));
    }

    /// When the next round is, with the last one at `last`.
    pub fn next(&self, last: u64) -> u64 {
        let every = if self.task { TASK_NS } else { IDLE_NS };
        let every = match self.failed {
            0 => every,
            failed => (AGAIN_NS << (failed - 1).min(6)).min(every),
        };
        let due = last.saturating_add(every);
        self.settle.map_or(due, |settle| settle.min(due))
    }

    /// Whether the round asks which volumes and disks there are, and not
    /// for the report alone.
    pub fn looks(&self) -> bool {
        self.changed || self.failed > 0 || (self.settle.is_none() && !self.task)
    }
}
