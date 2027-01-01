// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trial of a change of the screens (windowd.json(5), SCREENS): a
//! screen that is set to another mode, another turn or out of use while
//! the desktop runs goes back after [`TRIAL_NS`] unless the person says
//! that they see it. windowd counts, not Settings, so a screen that went
//! black comes back whether or not the program that changed it still
//! shows. Ctrl+Alt+Shift+R puts the screens back as they were before the
//! last change at any time, for a screen that shows nothing, and with no
//! change to undo has each screen that is there as it is built.
//!
//! Only a change of a watched file is tried: what the files hold at the
//! start is what the person kept. The card ([`crate::cards`]) shows on
//! every screen. What goes back is `screens` and `layouts`, in windowd's
//! own memory and in the person's file. While the trial runs a [`note`]
//! says what that is, so that the next window server puts it back where
//! this one ends before the trial does.
//!
//! The system's file is not windowd's to write, and the person's cannot
//! always be written, as on a full disk. Such a file still has the screens
//! that went back: they are refused for as long as the files say them, and
//! asked about once.

mod note;

use std::path::PathBuf;

use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use sysapi::time::monotonic_ns;
use window_frame::consent::Icon;

use self::note::Note;
use super::Desktop;
use crate::cards::{Button, Id, Part, Sheet, Told, Words};
use crate::link::Link;
use crate::screens::Failed;
use crate::settings::screens::{ScreenSet, ScreensSet};
use crate::settings::{OwnScreens, Settings};

/// How long a change of a screen waits to be kept, in nanoseconds, for a
/// person who did not ask for more time.
pub const TRIAL_NS: u64 = 15_000_000_000;

const SECOND_NS: u64 = 1_000_000_000;

/// How long a monitor may take to show a mode it is given: a further press
/// of the keys that put the screens back means no more until then.
const SHOWS_WITHIN_NS: u64 = 5 * SECOND_NS;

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
    /// When the screens last went back without a press on the card.
    went_back_ns: Option<u64>,
    /// What the person's file is to hold again, until it is taken.
    put_back: Option<OwnScreens>,
    /// The name and the monitor of each screen that the person's file is to
    /// set nothing of any more, until they are taken.
    as_built: Option<Vec<(String, String)>>,
    /// What it was to hold again and does not, as it could not be written. A
    /// further change that goes back goes back to this, and not to the one
    /// before, which nobody kept.
    owed: Option<OwnScreens>,
    /// Where `before` is kept while a trial runs, if the person's home
    /// folder is known.
    note: Option<Note>,
    /// The screens the files have though they went back.
    refused: Option<ScreensSet>,
}

impl Trial {
    /// Whether a trial runs, which Escape ends.
    pub(super) fn runs(&self) -> bool {
        self.running.is_some()
    }

    /// Whether `set`, which the files have, went back and is not to be laid.
    pub(super) fn refuses(&self, set: &ScreensSet) -> bool {
        self.refused.as_ref() == Some(set)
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
        if !self.trial.refuses(&settings.screens) {
            self.trial.refused = None;
            if settings.screens != self.screens_set {
                self.screens_change(&settings.screens, own, now_ns);
            } else if self.trial.owed.is_some() {
                // The person put the file right by hand.
                self.trial_settled();
            }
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
        let trial_ns = self.shell.appearance.stays(TRIAL_NS);
        let until = now_ns.saturating_add(trial_ns);
        let Some(running) = self.trial.running else {
            let own = self.trial.owed.take().unwrap_or(own);
            let now = Before { set: self.screens_set.clone(), own };
            // One that is left over is of screens the person's file could
            // not be given back.
            self.trial_settled();
            if self.tries(&now.set, after) {
                self.note(&now.own);
                let says = trial_ns / SECOND_NS;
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
            // There is no change left to undo.
            self.trial.before = None;
            self.trial_settled();
            return;
        }
        self.trial.running = Some(Running { until, ..running });
        self.count_trial(now_ns);
    }

    /// Keeps what a trial that runs puts back in `file`, for the window
    /// server after this one.
    pub fn keep_trial(&mut self, file: PathBuf) {
        self.trial.note = Some(Note::at(file));
    }

    /// Notes `own` as what the person's file is to hold again.
    fn note(&mut self, own: &OwnScreens) {
        if let Some(Err(why)) = self.trial.note.as_ref().map(|note| note.write(own)) {
            self.said.push(format!("the screens to go back to are not noted: {why}"));
        }
    }

    /// What the person's file is to hold of the screens, where the window
    /// server before this one ended while a trial ran. Asked before the
    /// settings are laid.
    pub fn trial_left(&mut self) -> Option<OwnScreens> {
        let left = self.trial.note.as_ref()?.read();
        left.unwrap_or_else(|why| {
            self.said.push(format!("{why}; it said which screens to go back to"));
            self.trial_settled();
            None
        })
    }

    /// The person's file cannot be written, and does not hold `own` again.
    /// Until it does, the note stays for the next start.
    pub fn trial_owes(&mut self, own: OwnScreens) {
        self.trial.owed = Some(own);
    }

    /// Lays the screens `set`, which were before a trial that a window server
    /// before this one ended in, while the files have those that were tried:
    /// these are not laid until the files have others.
    pub fn lay_trial_left(&mut self, set: ScreensSet, tried: ScreensSet) {
        self.lay_back(set);
        self.files_have_screens(tried);
    }

    /// The person's file has the screens as they are to stay: the note is
    /// taken away.
    pub fn trial_settled(&mut self) {
        self.trial.owed = None;
        if let Some(Err(why)) = self.trial.note.as_ref().map(Note::remove) {
            self.said.push(format!("the note of the screens to go back to stays: {why}"));
        }
    }

    /// The files, which windowd wrote, have the screens as `set`. Returns
    /// whether those are other screens than show, which went back: they are
    /// then not laid until the files have others.
    pub fn files_have_screens(&mut self, set: ScreensSet) -> bool {
        self.trial.refused = Some(set).filter(|set| *set != self.screens_set);
        self.trial.refused.is_some()
    }

    /// Whether the files have screens that went back.
    pub fn refuses_screens(&self) -> bool {
        self.trial.refused.is_some()
    }

    /// The person's own file came to have other screens, which are laid and
    /// tried though the system's file has them too.
    pub fn screens_chosen(&mut self) {
        self.trial.refused = None;
    }

    /// Takes the trial's card away.
    fn end_trial(&mut self, running: Running) {
        self.trial.running = None;
        self.shell.cards.end_of(monotonic_ns(), running.card);
        self.shell.changed.windows = true;
    }

    /// Puts the screens back as they were before the last change. Returns
    /// whether there was one to undo.
    pub(super) fn put_screens_back(&mut self) -> bool {
        if let Some(running) = self.trial.running {
            self.end_trial(running);
        }
        let Some(before) = self.trial.before.take() else { return false };
        self.trial.put_back = Some(before.own);
        self.lay_back(before.set);
        true
    }

    /// As [`put_screens_back`](Self::put_screens_back), at `now_ns`.
    pub(super) fn put_screens_back_at(&mut self, now_ns: u64) -> bool {
        let went = self.put_screens_back();
        if went {
            self.trial.went_back_ns = Some(now_ns);
        }
        went
    }

    /// Puts the screens back for the person who pressed the keys for it at
    /// `now_ns`, who may see nothing on them: as they were before the last
    /// change, or, with none to undo, as they are built. A monitor takes a
    /// while to show that they went back, and one who presses again
    /// meanwhile, or as the time of the trial ends, loses nothing by it.
    pub(super) fn rescue_screens(&mut self, now_ns: u64) {
        let went = self.trial.went_back_ns.map(|at| now_ns.saturating_sub(at));
        if self.put_screens_back_at(now_ns) || went.is_some_and(|ago| ago < SHOWS_WITHIN_NS) {
            return;
        }
        let screens: Vec<_> = self.screens.connected().collect();
        let set = self.screens_set.without(&screens);
        if set != self.screens_set {
            let owned = |(name, monitor): (&str, &str)| (name.to_owned(), monitor.to_owned());
            self.trial.as_built = Some(screens.into_iter().map(owned).collect());
            self.lay_back(set);
        }
    }

    /// Has the screens be as `set` was.
    fn lay_back(&mut self, set: ScreensSet) {
        self.screens_set = set;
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

    /// The name and the monitor of each screen that the person's file is to
    /// set nothing of any more, once.
    pub fn screens_as_built(&mut self) -> Option<Vec<(String, String)>> {
        self.trial.as_built.take()
    }

    /// Takes what became of the card `id`, if it is the trial's.
    pub(super) fn trial_told(&mut self, id: Id, told: Told) -> bool {
        let Some(running) = self.trial.running.filter(|running| running.card == id) else {
            return false;
        };
        match told {
            Told::Answered(answer) if answer.button == KEEP => {
                self.end_trial(running);
                self.trial_settled();
            }
            Told::Answered(_) => {
                self.put_screens_back();
            }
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
            self.put_screens_back_at(now_ns);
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
