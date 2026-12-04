// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What follows a start that returned (design 3.6.6).
//!
//! GRUB stops at its error and waits for a key, so a machine nobody is at
//! stays there. The boot manager never waits on a failure without a
//! countdown: a try of changes bisect is followed by the usual start, a
//! slot's start by the other slot when it holds a whole release, and a
//! failure after that by the menu with Rescue chosen.

use alloc::boxed::Box;
use alloc::string::String;

use slots::state::Slot;

use super::{Action, Item, Plan, SlotRun, Word, Write, countdown};

/// How long the could-not-start screen waits before the next start.
pub const SECONDS: u32 = 10;

/// What was started when it returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    /// A try of changes bisect.
    Trial,
    /// A slot's system started by an entry, the slot being the one that
    /// was started: the other slot follows.
    Slot(Slot),
    /// The other slot, started because the first failed.
    Fallback,
    /// Anything else: Rescue, Windows, the memory test, the firmware's
    /// settings, the stick's entries.
    Other {
        /// Whether it was Rescue, which the menu then does not choose.
        rescue: bool,
    },
}

/// What the program does after showing why the start failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Show the could-not-start screen, with `start` after `seconds` unless
    /// a key chooses the menu.
    Start {
        /// The system that starts, named as its menu entry is.
        title: String,
        /// Whether it is the previous version.
        previous: bool,
        /// What it writes and starts.
        start: Box<super::Start>,
        /// The countdown.
        seconds: u32,
    },
    /// Show the menu, with `default` chosen and started after `seconds`.
    Menu {
        /// An index of the plan's entries.
        default: usize,
        /// The usual countdown, or none when nothing on the menu starts a
        /// system and the menu waits for a person.
        seconds: Option<u32>,
    },
}

impl Plan {
    /// What follows the start `failed`. The program calls [`Plan::wrote`] for
    /// each slot write it made before the start, so that the next start's
    /// write goes over the right copy.
    #[must_use]
    pub fn after_failure(&self, failed: Attempt) -> Next {
        match failed {
            Attempt::Trial => self.usual_after_trial(),
            Attempt::Slot(slot) => self.other_slot(slot),
            Attempt::Fallback | Attempt::Other { rescue: false } => self.menu(false),
            Attempt::Other { rescue: true } => self.menu(true),
        }
    }

    fn usual_after_trial(&self) -> Next {
        let usual = self.entries.iter().find_map(|entry| match &entry.item {
            Item::Start(Action::Dukovo { run, .. }) => Some(*run),
            _ => None,
        });
        let Some(run) = usual else { return self.menu(false) };
        Next::Start {
            title: self.context.slots[usize::from(run.slot == Slot::B)].name(),
            previous: self
                .context
                .basis
                .state
                .is_some_and(|state| state.previous == Some(run.slot)),
            start: Box::new(self.start(&Action::Dukovo { run, trial: None })),
            seconds: SECONDS,
        }
    }

    /// The other slot, started as a choice made by hand, as picking the
    /// previous version is, when it holds a whole release.
    fn other_slot(&self, failed: Slot) -> Next {
        let other = failed.other();
        let files = &self.context.slots[usize::from(other == Slot::B)];
        if files.whole().is_none() {
            return self.menu(false);
        }
        let run = SlotRun {
            slot: other,
            word: Word::Usual,
            quiet: true,
            firmware_from: None,
            write: Write::Chose,
        };
        Next::Start {
            title: files.name(),
            previous: self.context.basis.state.is_some_and(|state| state.previous == Some(other)),
            start: Box::new(self.start(&Action::Slot(run))),
            seconds: SECONDS,
        }
    }

    /// The menu with Rescue chosen, or, after Rescue itself failed, the first
    /// entry that starts a system, so that Rescue does not start again every
    /// few seconds. With no such entry the menu waits for a person: counting
    /// down to the memory test or the firmware's settings would leave a
    /// machine nobody is at there.
    fn menu(&self, rescue_failed: bool) -> Next {
        let default = if rescue_failed {
            self.entries.iter().position(|entry| {
                matches!(
                    &entry.item,
                    Item::Start(
                        Action::Dukovo { .. }
                            | Action::Slot(_)
                            | Action::Windows
                            | Action::Live { .. }
                            | Action::Tests { .. }
                    )
                )
            })
        } else {
            Some(self.find("rescue").unwrap_or(self.default))
        };
        match default {
            Some(default) => Next::Menu { default, seconds: Some(countdown(self.context.timeout)) },
            None => Next::Menu { default: self.default, seconds: None },
        }
    }
}
