// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lock of a page that sets the whole computer (ADR 1272). The page opens
//! locked, with all of it to be read. One question of the system's unlocks it
//! for this window, and authd(8) then does each change that the page's list
//! in the system's image names. The list is in `userspace/leases`, by the
//! page's ID.
//!
//! What a page may be locked for is authd's alone to say. This has the page
//! show it: a change that this let through too early is asked about.

use dukui::prelude::*;
use dukui::{NotAdministered, UnlockedPage};

use crate::computer::Outcome;

/// The height of the bar of an unlocked page. The row of a locked one is as
/// high, so what is below stays in its place.
const BAR: f64 = 36.0;

/// What a page keeps of its lock.
#[derive(Debug, Default)]
pub(super) enum Lock {
    /// An administrator is to unlock it first.
    #[default]
    Locked,
    /// The system asks for one.
    Asks,
    /// Nothing that the person changes is asked about.
    Open(UnlockedPage),
    /// Each change is asked about, as the system unlocks nothing for a
    /// Settings that the desktop did not start.
    EachAsks,
}

impl Lock {
    /// Takes what the system said to [`Cx::unlock_page`], and gives why the
    /// page stays locked, if that is to be told.
    pub(super) fn heard(&mut self, said: Result<UnlockedPage, NotAdministered>) -> Option<Text> {
        *self = match said {
            Ok(page) => Lock::Open(page),
            Err(NotAdministered::NotAllowed) => Lock::EachAsks,
            Err(NotAdministered::Canceled) => Lock::Locked,
            Err(why) => {
                *self = Lock::Locked;
                return Some(why.reason());
            }
        };
        None
    }

    /// Locks the page again, by its button or as the person leaves it.
    pub(super) fn close(&mut self) {
        *self = Lock::Locked;
    }

    /// Takes that a page which was unlocked is locked, and says whether it is
    /// this one: not one that was unlocked before it.
    pub(super) fn ended(&mut self) -> bool {
        let ended = matches!(self, Lock::Open(page) if !page.is_unlocked());
        if ended {
            self.close();
        }
        ended
    }

    /// Why the page's changes cannot be made, neither at once nor for a
    /// question, if they cannot.
    pub(super) fn why_not(&self) -> Option<Text> {
        match self {
            Lock::Locked => Some(t!("page-is-locked")),
            Lock::Asks => Some(t!("asking")),
            Lock::Open(_) | Lock::EachAsks => None,
        }
    }

    /// The button that `unlocks` or `locks` the page, and what holds now.
    pub(super) fn row<C: Commands>(&self, unlocks: C, locks: C) -> Element<C> {
        let (press, says) = match self {
            Lock::Locked | Lock::Asks => (Some(unlocks), t!("page-locked")),
            Lock::EachAsks => (None, t!("page-asks-each")),
            Lock::Open(_) => {
                let bar = info_bar(InfoKind::Warning, t!("page-unlocked"));
                return bar.command(locks).into_element();
            }
        };
        let row = row![press.map(button), text(says).caption()];
        row.spacing(10.0).align(Align::Center).min_height(BAR)
    }
}

/// What came of a plan, as the pages show it.
pub(super) fn outcome(came: Result<(), NotAdministered>) -> Outcome {
    match came {
        Ok(()) => Outcome::Done,
        Err(NotAdministered::Canceled) => Outcome::Canceled,
        Err(why) => Outcome::Failed(why.reason()),
    }
}
