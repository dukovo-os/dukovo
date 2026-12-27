// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person copied: the last copy, which stays when the program that
//! made it ends, and the history of the ones before, once the person turned
//! that on (ADR 1206).
//!
//! All of it is in this process's memory alone. Nothing here writes a file
//! or a word to the log of what was copied, and it all goes with the
//! process when the person signs out. What a program marks as a secret, or
//! what an administrator's program copies, never gets here: the window
//! server says no more of it than that it was.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dukui::prelude::DateTime;
use dukui::shell::{CopyState, Pasted, ShellCaret, ShellCopy};

mod contents;

pub use contents::{COPY_MOST, Contents, Reading, Shown, Small, Taken, WRITTEN_WITHIN};

/// How many copies the history keeps: more than a person looks through.
pub const ENTRIES_MOST: usize = 50;

/// How many bytes the history keeps: two of the largest copies.
pub const BYTES_MOST: usize = 2 * COPY_MOST;

/// How many bytes a program can write to a pipe and end before they are
/// read. Of a longer copy, a part can be missing if its program ended as it
/// was read.
const PIPE: usize = 64 << 10;

/// How soon after a longer copy was read the end of its program says that a
/// part of it may be missing.
const CUT_SHORT: Duration = Duration::from_secs(1);

/// A moment by two clocks. A copy is over by whichever says so first: the
/// person, or timed(8), can set the wall clock back, and a password would
/// then stay longer than the history keeps one; the steady clock stands
/// while the machine sleeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    /// By the wall clock, which the panels show.
    pub wall: DateTime,
    /// By the clock that is never set.
    pub steady: Instant,
}

impl Now {
    /// Whether what came at this moment has stayed `stays` at `now`.
    fn is_over(self, stays: Duration, now: Now) -> bool {
        now.wall >= self.wall.plus(stays)
            || now.steady.saturating_duration_since(self.steady) >= stays
    }

    /// The wall clock's time, as it is set at `now`, when what came at this
    /// moment has stayed `stays`.
    fn over_at(self, stays: Duration, now: Now) -> DateTime {
        let left = stays.saturating_sub(now.steady.saturating_duration_since(self.steady));
        self.wall.plus(stays).min(now.wall.plus(left))
    }
}

/// A copy in the history.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// What the panels name it by.
    pub id: u64,
    /// What was copied.
    pub taken: Taken,
    /// The ID of the launcher of the app that it was copied in, or empty.
    pub app: String,
    /// When.
    pub at: Now,
    /// Whether it stays until the person signs out.
    pub pinned: bool,
}

/// The last copy, as far as it is kept.
#[derive(Debug, Default)]
enum Last {
    /// There is none, or none to keep.
    #[default]
    Nothing,
    /// The copy of this number is being read.
    Reads { number: u32, app: String },
    /// The program that made the copy of this number offers it, and it was
    /// read at a time.
    Kept { number: u32, contents: Arc<Contents>, at: Now },
    /// The desktop offers it.
    Held(Arc<Contents>),
}

impl Last {
    fn contents(&self) -> Option<&Arc<Contents>> {
        match self {
            Last::Kept { contents, .. } | Last::Held(contents) => Some(contents),
            Last::Nothing | Last::Reads { .. } => None,
        }
    }
}

/// What is to be done about the last copy.
#[derive(Debug)]
pub enum Next {
    /// The one of this number is to be read.
    Read(u32),
    /// The program of the one of this number ended, and this is to be
    /// offered in its place.
    Offer(u32, Arc<Contents>),
}

/// The last copy and the history.
#[derive(Debug, Default)]
pub struct Copies {
    last: Last,
    /// The number of the copy that is read, or 0, for the thread that does.
    wanted: Arc<AtomicU32>,
    /// The history, the latest copy first; none unless it is on.
    history: Option<Vec<Entry>>,
    /// The ID that the last entry was given.
    given: u64,
    /// When a copy was left out last because it was a secret.
    left_out: Option<Now>,
    /// What was pasted and is not answered.
    pasting: Option<Arc<Contents>>,
    /// How many pastes were answered, with how the last one was.
    pasted: (u64, Option<Pasted>),
    /// Where the person typed when they last asked for the copies.
    pub caret: Option<ShellCaret>,
}

impl Copies {
    /// The history is on or off, as `on` says, and a copy stays in it for
    /// `hours`: takes out what is over at `now`, and all of it when it is
    /// off. Whether that changed anything.
    pub fn follow(&mut self, on: bool, hours: Duration, now: Now) -> bool {
        let shape =
            |copies: &Copies| (copies.on(), copies.entries().len(), copies.left_out.is_some());
        let before = shape(self);
        if on {
            let stays = |at: Now| !at.is_over(hours, now);
            let history = self.history.get_or_insert_default();
            history.retain(|entry| entry.pinned || stays(entry.at));
            self.left_out = self.left_out.filter(|at| stays(*at));
        } else {
            (self.history, self.left_out) = (None, None);
        }
        shape(self) != before
    }

    /// When the next copy is over that stays for `hours`, by the wall clock
    /// as it is set at `now`.
    #[must_use]
    pub fn due(&self, hours: Duration, now: Now) -> Option<DateTime> {
        let entries = self.entries().iter().filter(|entry| !entry.pinned).map(|entry| entry.at);
        entries.chain(self.left_out).map(|at| at.over_at(hours, now)).min()
    }

    /// Whether the history is on.
    #[must_use]
    pub fn on(&self) -> bool {
        self.history.is_some()
    }

    /// The history, the latest copy first.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        self.history.as_deref().unwrap_or_default()
    }

    /// The copy `id` of the history.
    #[must_use]
    pub fn entry(&self, id: u64) -> Option<&Entry> {
        self.entries().iter().find(|entry| entry.id == id)
    }

    /// Whether something was left out since the history was last cleared.
    #[must_use]
    pub fn left_out(&self) -> bool {
        self.left_out.is_some()
    }

    /// The window server told how the last copy is, at `now`.
    pub fn told(&mut self, copy: &ShellCopy, now: Now) -> Option<Next> {
        // What came before is no longer the last copy, whatever this is.
        let before = std::mem::take(&mut self.last);
        self.wanted.store(0, Ordering::Relaxed);
        match copy.state {
            CopyState::Held if copy.kinds != 0 => {
                self.last = Last::Reads { number: copy.number, app: copy.app.clone() };
                self.wanted.store(copy.number, Ordering::Relaxed);
                Some(Next::Read(copy.number))
            }
            CopyState::ProgramEnded => {
                let contents = self.outlives(before, copy.number, now)?;
                Some(Next::Offer(copy.number, contents))
            }
            CopyState::Hidden => {
                self.left_out = self.on().then_some(now);
                None
            }
            CopyState::Held | CopyState::Cleared => None,
        }
    }

    /// The number of the copy that is wanted, for a [`Reading`].
    #[must_use]
    pub fn wanted(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.wanted)
    }

    /// The copy `number` was read, as `taken`, at `now`. One that is not the
    /// last any more is let go.
    pub fn read(&mut self, number: u32, taken: Option<Taken>, now: Now) {
        let Last::Reads { number: reads, app } = &mut self.last else { return };
        if *reads != number {
            return;
        }
        let app = std::mem::take(app);
        let Some(taken) = taken else {
            self.last = Last::Nothing;
            return;
        };
        self.last = Last::Kept { number, contents: Arc::clone(&taken.contents), at: now };
        self.add(taken, app, now);
    }

    /// Puts a copy on top of the history, if that is on. What is in it
    /// already moves there.
    fn add(&mut self, taken: Taken, app: String, at: Now) {
        let Some(history) = &mut self.history else { return };
        let same = history.iter().position(|entry| entry.taken.contents == taken.contents);
        let entry = match same.map(|same| history.remove(same)) {
            // The bytes that the last copy has are the ones that stay.
            Some(entry) => Entry { taken, app, at, ..entry },
            None => {
                self.given += 1;
                Entry { id: self.given, taken, app, at, pinned: false }
            }
        };
        history.insert(0, entry);
        while over(history) {
            let Some(oldest) = history.iter().rposition(|entry| !entry.pinned) else { return };
            history.remove(oldest);
        }
    }

    /// The program that made the copy `number` ended at `now`, and `last` was
    /// the last copy: what is offered in its place, if all of it was read.
    fn outlives(&mut self, last: Last, number: u32, now: Now) -> Option<Arc<Contents>> {
        let Last::Kept { number: kept, contents, at } = last else { return None };
        if kept != number {
            return None;
        }
        if contents.len() > PIPE && now.steady.saturating_duration_since(at.steady) < CUT_SHORT {
            if let Some(history) = &mut self.history {
                history.retain(|entry| !Arc::ptr_eq(&entry.taken.contents, &contents));
            }
            return None;
        }
        self.last = Last::Held(Arc::clone(&contents));
        Some(contents)
    }

    /// The desktop offers `contents` from now on, as the person asked.
    pub fn holds(&mut self, contents: Arc<Contents>) {
        self.wanted.store(0, Ordering::Relaxed);
        self.last = Last::Held(contents);
    }

    /// The window server is asked to paste `contents`.
    pub fn pastes(&mut self, contents: Arc<Contents>) {
        self.pasting = Some(contents);
    }

    /// It answered `how`.
    pub fn answered(&mut self, how: Pasted) {
        if let Some(contents) = self.pasting.take().filter(|_| how != Pasted::Refused) {
            self.holds(contents);
        }
        self.pasted = (self.pasted.0 + 1, Some(how));
    }

    /// How many pastes were answered, and how the last one was.
    #[must_use]
    pub fn pasted(&self) -> (u64, Option<Pasted>) {
        self.pasted
    }

    /// Whether the pin of the copy `id` can be changed: one more is refused
    /// where the pinned ones would leave no place for what is copied next.
    #[must_use]
    pub fn may_pin(&self, id: u64) -> bool {
        let pinned = self.history.iter().flatten().filter(|entry| entry.pinned).count();
        self.entry(id).is_some_and(|entry| entry.pinned) || pinned + 1 < ENTRIES_MOST
    }

    /// Pins the copy `id`, or lets it go with the others again.
    pub fn pin(&mut self, id: u64) {
        if !self.may_pin(id) {
            return;
        }
        let entries = self.history.iter_mut().flatten();
        entries.filter(|entry| entry.id == id).for_each(|entry| entry.pinned = !entry.pinned);
    }

    /// Takes the copy `id` out of the history, or all that are not pinned.
    /// If the last copy is among them it is not kept either. Returns whether
    /// the desktop offers that, and is to let go of it.
    #[must_use]
    pub fn remove(&mut self, id: Option<u64>) -> bool {
        let Some(history) = &mut self.history else { return false };
        let goes = |entry: &Entry| id.map_or(!entry.pinned, |id| entry.id == id);
        let last = self.last.contents();
        let of_last = |entry: &Entry| last == Some(&entry.taken.contents);
        let lets_go = history.iter().any(|entry| goes(entry) && of_last(entry));
        history.retain(|entry| !goes(entry));
        if id.is_none() {
            self.left_out = None;
        }
        lets_go && matches!(std::mem::take(&mut self.last), Last::Held(_))
    }
}

/// Whether `history` is more than is kept.
fn over(history: &[Entry]) -> bool {
    let bytes: usize = history.iter().map(|entry| entry.taken.contents.len()).sum();
    history.len() > ENTRIES_MOST || bytes > BYTES_MOST
}

#[cfg(test)]
mod tests;
