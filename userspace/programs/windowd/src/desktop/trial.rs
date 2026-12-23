// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trial of a change of the screens (windowd.json(5), SCREENS): a
//! screen that is set to another mode, another turn or out of use while
//! the desktop runs goes back after [`TRIAL_NS`] unless the person says
//! that they see it. windowd counts, not Settings, so a screen that went
//! black comes back whether or not the program that changed it still
//! shows. Ctrl+Alt+Shift+R puts the screens back as they were before the
//! last change at any time, for a screen that shows nothing.
//!
//! Only a change of a watched file is tried: what the files hold at the
//! start is what the person kept. The card ([`crate::cards`]) shows on
//! every screen. What goes back is `screens` and `layouts`, in windowd's
//! own memory and in the person's file.

use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use sysapi::time::monotonic_ns;
use window_frame::consent::Icon;

use super::Desktop;
use crate::cards::{Button, Id, Part, Sheet, Told, Words};
use crate::link::Link;
use crate::screens::Failed;
use crate::settings::screens::{ScreenSet, ScreensSet};
use crate::settings::{OwnScreens, Settings};

/// How long a change of a screen waits to be kept, in nanoseconds.
pub const TRIAL_NS: u64 = 15_000_000_000;

const SECOND_NS: u64 = 1_000_000_000;

/// The seconds left at which the reader says the card once more.
const SAID_AGAIN: u64 = 5;

/// The places of the card's buttons.
const KEEP: usize = 0;
const PUT_BACK: usize = 1;

/// The screens before a change: as they were set, and as the person's file
/// had them.
#[derive(Clone, Debug)]
struct Before {
    set: ScreensSet,
    own: OwnScreens,
}

/// A trial that runs.
#[derive(Clone, Copy, Debug)]
struct Running {
    card: Id,
    until: u64,
    /// The seconds that the card says are left.
    says: u64,
}

/// The changes of the screens that can still be undone.
#[derive(Debug, Default)]
pub(super) struct Trial {
    running: Option<Running>,
    /// The screens before the last change: before the first of its run
    /// while a trial runs.
    before: Option<Before>,
    /// What the person's file is to hold again, until it is taken.
    put_back: Option<OwnScreens>,
}

impl Trial {
    /// Whether a trial runs, which Escape ends.
    pub(super) fn runs(&self) -> bool {
        self.running.is_some()
    }
}

/// What of a screen's entry is tried: what can leave it showing nothing a
/// person can read.
fn tried(set: ScreenSet) -> impl PartialEq {
    (set.mode, set.used, set.turn)
}

/// The card with `seconds` left.
fn sheet(seconds: u64) -> Sheet {
    let unit = if seconds == 1 { "second" } else { "seconds" };
    let left = format!("They go back in {seconds} {unit}.");
    Sheet {
        about: "Screens",
        locked: false,
        icon: Icon::Note,
        parts: vec![
            Part::Sentence(Words::new().say("Keep these screens?")),
            Part::Text(Words::new().say(left)),
        ],
        buttons: vec![Button::yes("Keep them"), Button::no("Put them back")],
        default: PUT_BACK,
        takes_key: false,
    }
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Has the desktop be as `settings` say, which a watched file came to
    /// say while the desktop runs. `own` is what the person's file had of
    /// the screens before that.
    ///
    /// # Errors
    ///
    /// As [`Desktop::set`].
    pub fn set_changed(
        &mut self,
        settings: &Settings,
        own: OwnScreens,
        now_ns: u64,
    ) -> Result<(), Failed> {
        if settings.screens != self.screens_set {
            self.screens_change(&settings.screens, own, now_ns);
        }
        self.set(settings)
    }

    /// Whether a screen that is there is tried for going from `before` to
    /// `after`.
    fn tries(&self, before: &ScreensSet, after: &ScreensSet) -> bool {
        self.screens.connected().any(|(name, monitor)| {
            tried(before.of(name, monitor)) != tried(after.of(name, monitor))
        })
    }

    /// The screens are to be `after`.
    fn screens_change(&mut self, after: &ScreensSet, own: OwnScreens, now_ns: u64) {
        let until = now_ns.saturating_add(TRIAL_NS);
        let now = Before { set: self.screens_set.clone(), own };
        let Some(running) = self.trial.running else {
            if self.tries(&now.set, after) {
                let says = TRIAL_NS / SECOND_NS;
                let card = self.shell.cards.ask_at_once(monotonic_ns(), sheet(says));
                self.trial.running = Some(Running { card, until, says });
                self.shell.changed.windows = true;
            }
            self.trial.before = Some(now);
            return;
        };
        // The person is back at what the run of changes began with.
        if self.trial.before.as_ref().is_some_and(|first| first.set == *after) {
            self.end_trial(running);
            self.trial.before = Some(now);
            return;
        }
        self.trial.running = Some(Running { until, ..running });
        self.count_trial(now_ns);
    }

    /// Takes the trial's card away.
    fn end_trial(&mut self, running: Running) {
        self.trial.running = None;
        self.shell.cards.end_of(monotonic_ns(), running.card);
        self.shell.changed.windows = true;
    }

    /// Puts the screens back as they were before the last change, if there
    /// is one to undo.
    pub(super) fn put_screens_back(&mut self) {
        if let Some(running) = self.trial.running {
            self.end_trial(running);
        }
        let Some(before) = self.trial.before.take() else { return };
        self.screens_set = before.set;
        self.trial.put_back = Some(before.own);
        // They are arranged where the next frames are drawn.
        self.rescaled = true;
        self.screens.stale();
        self.shell.changed.windows = true;
    }

    /// The card of the trial that runs.
    pub(super) fn trial_card(&self) -> Option<Id> {
        self.trial.running.map(|running| running.card)
    }

    /// What the person's file is to hold of the screens again, once.
    pub fn screens_put_back(&mut self) -> Option<OwnScreens> {
        self.trial.put_back.take()
    }

    /// Takes what became of the card `id`, if it is the trial's.
    pub(super) fn trial_told(&mut self, id: Id, told: Told) -> bool {
        let Some(running) = self.trial.running.filter(|running| running.card == id) else {
            return false;
        };
        match told {
            Told::Answered(answer) if answer.button == KEEP => self.end_trial(running),
            Told::Answered(_) => self.put_screens_back(),
            // The time of the trial is what undoes it.
            Told::Shown | Told::Unanswered | Told::Waited | Told::Away => {}
        }
        true
    }

    /// Counts the trial on to `now_ns`: the card says the seconds left, and
    /// when none is, the screens go back.
    pub(super) fn count_trial(&mut self, now_ns: u64) -> bool {
        let Some(running) = self.trial.running else { return false };
        if now_ns >= running.until {
            self.put_screens_back();
            return true;
        }
        let says = (running.until - now_ns).div_ceil(SECOND_NS);
        if says == running.says {
            return false;
        }
        let dress = self.shell.windows.dress().clone();
        // A second change starts the time again, which is said as a card
        // that appears is.
        let again = says == SAID_AGAIN || says > running.says;
        self.shell.cards.count(&dress, running.card, sheet(says), again);
        self.trial.running = Some(Running { says, ..running });
        self.shell.changed.windows = true;
        true
    }

    /// When the card is to say another number, if a trial runs.
    pub(super) fn trial_due(&self) -> Option<u64> {
        let running = self.trial.running?;
        Some(running.until - (running.says - 1) * SECOND_NS)
    }
}
