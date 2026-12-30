// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a document is written, and where to (section 21.4 of the design).
//! [`Saving`] knows which of the document's revisions its file and its draft
//! have, and what keeps the file from being written. It reads no clock and
//! no disk: the model tells it what happened and asks what is due, and one
//! write runs at a time.
//!
//! A change waits two seconds for the next one, and no longer than thirty.
//! Then the file is written, or, where it may not be, the draft: of a
//! document with no name, of one the person saves by hand, and of one that a
//! [`Hold`] keeps from its file. So whatever happens, no more than what was
//! typed last is lost.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::DateTime;

/// How long a change waits for the next.
const PAUSE: Duration = Duration::from_secs(2);

/// How long changes that go on wait.
const LONGEST: Duration = Duration::from_secs(30);

/// How long after a write that failed it is tried again.
const AGAIN: Duration = Duration::from_secs(30);

/// How long a pause is after which going on is another time of working on
/// the document, before which a version is kept.
const REST: Duration = Duration::from_mins(10);

/// What of a document's writing the person and its app chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rules {
    /// Whether it is written by itself.
    pub(super) in_place: bool,
    /// Whether a draft may be kept of it.
    pub(super) drafts: bool,
    /// Whether one saved by hand is also written as the person leaves its
    /// window.
    pub(super) on_leaving: bool,
}

/// What keeps a file from being written by itself. Several may at a time,
/// and the first of them here is the first to be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Hold {
    /// Another program changed the file too.
    Conflict,
    /// The file is gone.
    Gone,
    /// The person may not change the file.
    ReadOnly,
    /// The disk would not take it. It is tried again.
    Failed,
    /// The file's kind cannot hold the document.
    Unfit,
    /// The document cannot be written as the kind for now.
    Refused,
    /// Not all of the file could be read.
    Lossy,
}

impl Hold {
    /// Whether it lies with the file, of which one thing is true at a time,
    /// and not with what the document holds.
    fn is_of_file(self) -> bool {
        self <= Hold::Failed
    }
}

/// A write to begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum To {
    /// The document's file.
    File {
        /// Whether the person asked for it.
        by_person: bool,
        /// Whether it begins another time of working on the document.
        after_rest: bool,
    },
    Draft,
    /// Another file, with which the document goes on from then: Save As.
    As,
}

/// What Save does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Save {
    /// It writes the file.
    Write(To),
    /// It waits for the write under way.
    Waits,
    /// It asks where to: the document has no file it may be written to.
    Asks,
    /// It does nothing before the person says whose changes to keep.
    Held,
}

struct UnderWay {
    to: To,
    revision: u64,
    /// When the first change it writes was made.
    since: Option<DateTime>,
    /// What held the file as it began: what does since then goes on to.
    holds: BTreeSet<Hold>,
    /// For Save As, whether the person said that the file may lose what its
    /// kind cannot hold.
    flattens: bool,
    /// Whether how it goes is still of interest. A draft of what the
    /// document has let go of since is not.
    counts: bool,
}

pub(super) struct Saving {
    rules: Rules,
    /// Whether the document has a file.
    has_file: bool,
    /// Counts the changes.
    revision: u64,
    /// The revision that need not be written: what the file holds, or a new
    /// document as it came.
    clean: Option<u64>,
    /// The revision the draft holds, if there is a draft.
    in_draft: Option<u64>,
    holds: BTreeSet<Hold>,
    under_way: Option<UnderWay>,
    /// When the first change was made that no write has taken.
    since: Option<DateTime>,
    /// When the last change was made.
    last: Option<DateTime>,
    /// When a write that failed is tried again.
    again: Option<DateTime>,
    /// Whether the last write took the document nowhere.
    is_nowhere: bool,
    /// Whether the person asked to save while a write was under way.
    wanted: bool,
    /// Whether the person said that the file may lose what its kind cannot
    /// hold, which it does only as they press Save.
    flattens: bool,
    /// Whether the next write begins another time of working on it.
    rested: bool,
}

impl Saving {
    /// A document that need not be written, of a file if `has_file`.
    pub(super) fn new(rules: Rules, has_file: bool) -> Saving {
        Saving {
            rules,
            has_file,
            revision: 0,
            clean: Some(0),
            in_draft: None,
            holds: BTreeSet::new(),
            under_way: None,
            since: None,
            last: None,
            again: None,
            is_nowhere: false,
            wanted: false,
            flattens: false,
            rested: false,
        }
    }

    pub(super) fn rules(&self) -> Rules {
        self.rules
    }

    pub(super) fn set_rules(&mut self, rules: Rules) {
        self.rules = rules;
    }

    pub(super) fn has_file(&self) -> bool {
        self.has_file
    }

    /// What keeps the file from being written by itself, the first to be
    /// said if it is more than one thing.
    pub(super) fn hold(&self) -> Option<Hold> {
        self.holds.first().copied()
    }

    /// Whether `hold` does, alone or not.
    pub(super) fn is_held_by(&self, hold: Hold) -> bool {
        self.holds.contains(&hold)
    }

    /// The document changed at `now`.
    pub(super) fn changed(&mut self, now: DateTime) {
        self.revision += 1;
        self.rested |= self.last.is_some_and(|last| now.since(last) >= REST);
        self.last = Some(now);
        self.since.get_or_insert(now);
        if !self.rules.in_place {
            // What is tried again is what the person saved, and no more.
            self.again = None;
        }
    }

    /// The document is what the file holds, and nothing holds it.
    pub(super) fn is_as_in_file(&mut self) {
        self.has_file = true;
        self.is_dropped();
        self.holds.clear();
        self.flattens = false;
    }

    /// The document came from its draft, and nothing else has it.
    pub(super) fn is_as_in_draft(&mut self) {
        self.clean = None;
        self.in_draft = Some(self.revision);
    }

    /// The document is a new one with something in it.
    pub(super) fn is_new(&mut self, now: DateTime) {
        (self.has_file, self.clean, self.in_draft) = (false, None, None);
        (self.last, self.since) = (Some(now), Some(now));
    }

    /// `hold` keeps the file from being written by itself.
    pub(super) fn held(&mut self, hold: Hold) {
        if hold.is_of_file() {
            self.holds.retain(|hold| !hold.is_of_file());
        }
        self.holds.insert(hold);
    }

    /// Whether the file's kind can hold the document, as of `now`.
    pub(super) fn fits(&mut self, fits: bool, now: DateTime) {
        if !fits && !self.flattens {
            self.holds.insert(Hold::Unfit);
        } else if self.holds.remove(&Hold::Unfit) {
            self.goes_on(now);
        }
    }

    /// Whether the document holds all that was in its file.
    pub(super) fn is_whole(&mut self, is_whole: bool) {
        if is_whole {
            self.holds.remove(&Hold::Lossy);
        } else {
            self.holds.insert(Hold::Lossy);
        }
    }

    /// The person said that the file may lose what its kind cannot hold.
    pub(super) fn flattens(&mut self) {
        self.flattens = true;
        self.holds.remove(&Hold::Unfit);
    }

    /// Whether the person said so.
    pub(super) fn flattens_file(&self) -> bool {
        self.flattens
    }

    /// Nothing of the file's own holds it any more: what the person did not
    /// see in it is written at `now`.
    pub(super) fn is_free(&mut self, now: DateTime) {
        self.holds.retain(|hold| !hold.is_of_file());
        self.again = None;
        self.goes_on(now);
    }

    /// What waited may be written at `now`.
    fn goes_on(&mut self, now: DateTime) {
        if self.is_edited() {
            self.since.get_or_insert(now);
        }
    }

    /// Whether the file is behind the document.
    pub(super) fn is_edited(&self) -> bool {
        self.clean != Some(self.revision)
    }

    /// Whether how the write under way goes is of interest: the document may
    /// have let go of what is written.
    pub(super) fn counts(&self) -> bool {
        self.under_way.as_ref().is_some_and(|begun| begun.counts)
    }

    /// Counts the changes there were.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether anything is being written.
    pub(super) fn is_writing(&self) -> bool {
        self.under_way.is_some()
    }

    /// Whether the last write ended with the document neither in its file nor
    /// in its draft.
    pub(super) fn is_nowhere(&self) -> bool {
        self.is_nowhere
    }

    /// Whether the file is being written.
    pub(super) fn writes_file(&self) -> bool {
        matches!(self.under_way, Some(UnderWay { to: To::File { .. } | To::As, .. }))
    }

    /// Whether the draft has the document as it is.
    pub(super) fn is_in_draft(&self) -> bool {
        self.in_draft == Some(self.revision)
    }

    /// Whether a draft was written that nothing took away.
    pub(super) fn has_draft(&self) -> bool {
        self.in_draft.is_some()
    }

    /// Whether nothing is being written, nor would be if the window closed.
    pub(super) fn is_settled(&self) -> bool {
        self.under_way.is_none() && self.to_keep().is_none()
    }

    /// Whether the file is written by itself now.
    fn writes_by_itself(&self) -> bool {
        self.has_file && self.rules.in_place && self.may_be_written()
    }

    /// Whether the file may be written without the person's word.
    fn may_be_written(&self) -> bool {
        self.holds.is_empty() && !self.flattens
    }

    /// When the document is written next, unless something happens before.
    pub(super) fn next(&self) -> Option<DateTime> {
        if self.under_way.is_some() || !self.is_edited() {
            return None;
        }
        let paused = match (self.last, self.since) {
            (Some(last), Some(since)) => Some((last + PAUSE).min(since + LONGEST)),
            _ => None,
        };
        let written = self.writes_by_itself() || (self.rules.drafts && !self.is_in_draft());
        paused.filter(|_| written).into_iter().chain(self.again).min()
    }

    /// Begins what is to be written at `now`, if anything is.
    pub(super) fn due(&mut self, now: DateTime) -> Option<To> {
        if self.last.is_some_and(|last| now < last) {
            // The clock was set back, and what waits does so from now on.
            self.last = Some(now);
            self.since = self.since.map(|since| since.min(now));
            self.again = self.again.map(|again| again.min(now + AGAIN));
        }
        if self.next().is_none_or(|next| next > now) {
            return None;
        }
        let is_again = self.again.take_if(|at| *at <= now).is_some();
        let tries = is_again && self.holds.iter().eq([&Hold::Failed]) && !self.flattens;
        let to = if tries || self.writes_by_itself() {
            self.to_file(false)
        } else if self.rules.drafts && !self.is_in_draft() {
            To::Draft
        } else {
            return None;
        };
        Some(self.begins(to))
    }

    /// What would be written if the window closed now.
    fn to_keep(&self) -> Option<To> {
        if !self.is_edited() {
            None
        } else if self.writes_by_itself() {
            Some(self.to_file(false))
        } else {
            (self.rules.drafts && !self.is_in_draft()).then_some(To::Draft)
        }
    }

    /// Begins what is to be written before the window closes, if anything is
    /// and no write is under way.
    pub(super) fn keep(&mut self) -> Option<To> {
        let to = self.to_keep().filter(|_| self.under_way.is_none())?;
        Some(self.begins(to))
    }

    /// The person left the window.
    pub(super) fn left(&mut self) -> Option<To> {
        let by_hand = !self.rules.in_place && self.rules.on_leaving;
        let free = self.has_file && self.may_be_written() && self.under_way.is_none();
        (by_hand && free && self.is_edited()).then(|| self.begins(self.to_file(false)))
    }

    /// Whether Save asks where to: there is no file, or not one that the
    /// document may be written to.
    pub(super) fn asks_where(&self) -> bool {
        !self.has_file || [Hold::Unfit, Hold::ReadOnly].iter().any(|&hold| self.is_held_by(hold))
    }

    /// Whether what the file does not hold would be written to it if the
    /// window closed.
    pub(super) fn keeps_in_file(&self) -> bool {
        self.is_edited() && self.writes_by_itself()
    }

    /// The person pressed Save.
    pub(super) fn save(&mut self) -> Save {
        if self.is_held_by(Hold::Conflict) {
            return Save::Held;
        }
        if self.asks_where() {
            return Save::Asks;
        }
        if self.under_way.is_some() {
            self.wanted = true;
            return Save::Waits;
        }
        Save::Write(self.begins(self.to_file(true)))
    }

    /// The person chose another file to go on with, which may lose what its
    /// kind cannot hold if it `flattens`. No write is under way.
    pub(super) fn save_as(&mut self, flattens: bool) {
        self.begins(To::As);
        if let Some(begun) = &mut self.under_way {
            begun.flattens = flattens;
        }
    }

    fn to_file(&self, by_person: bool) -> To {
        To::File { by_person, after_rest: self.rested }
    }

    fn begins(&mut self, to: To) -> To {
        self.under_way = Some(UnderWay {
            to,
            revision: self.revision,
            since: self.since.take(),
            holds: self.holds.clone(),
            flattens: false,
            counts: true,
        });
        to
    }

    /// The write under way ended well, and the document is in its file if
    /// `in_file`: a draft is not written where undo took the document back to
    /// what the file holds. It gives what is to be written at once, if the
    /// person asked for it meanwhile.
    pub(super) fn wrote(&mut self, in_file: bool) -> Option<To> {
        let done = self.under_way.take()?;
        self.is_nowhere = false;
        if !done.counts {
            return self.wanted();
        }
        if in_file {
            (self.clean, self.in_draft, self.again) = (Some(done.revision), None, None);
            self.rested &= done.to == To::Draft;
            self.holds.retain(|hold| !done.holds.contains(hold));
        } else {
            self.in_draft = Some(done.revision);
        }
        if done.to == To::As {
            (self.has_file, self.flattens) = (true, done.flattens);
            self.holds.clear();
        }
        self.wanted()
    }

    /// The write under way did not end well, for what `hold` says, if that
    /// is known, or it was a draft's. The draft has the document instead if
    /// `in_draft`.
    pub(super) fn failed(&mut self, hold: Option<Hold>, in_draft: bool, now: DateTime) {
        let Some(tried) = self.under_way.take() else { return };
        self.wanted = false;
        if !tried.counts {
            return;
        }
        self.since = tried.since.or(self.since);
        self.is_nowhere = !in_draft;
        if in_draft {
            self.in_draft = Some(tried.revision);
        }
        if let Some(hold) = hold.filter(|_| matches!(tried.to, To::File { .. })) {
            self.held(hold);
        }
        if hold == Some(Hold::Failed) && tried.to != To::As {
            self.again = Some(now + AGAIN);
            if tried.to == To::Draft {
                // Not at once again: what fails now fails in a moment too.
                self.since = None;
            }
        }
    }

    /// What failed is not tried again but as the person saves.
    pub(super) fn gives_up(&mut self) {
        self.again = None;
    }

    /// The write under way ended before anything was written, since the
    /// person has something to say first, or said no.
    pub(super) fn stopped(&mut self) {
        let Some(tried) = self.under_way.take() else { return };
        self.wanted = false;
        if tried.counts {
            self.since = tried.since.or(self.since);
        }
    }

    fn wanted(&mut self) -> Option<To> {
        match std::mem::take(&mut self.wanted).then(|| self.save()) {
            Some(Save::Write(to)) => Some(to),
            _ => None,
        }
    }

    /// Nothing of the document is to be written any more: the file has it, or
    /// the person let go of what no file has.
    pub(super) fn is_dropped(&mut self) {
        self.clean = Some(self.revision);
        (self.in_draft, self.since, self.again) = (None, None, None);
        if let Some(begun) = &mut self.under_way {
            begun.counts = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Hold, Rules, Save, Saving, To};
    use crate::DateTime;

    const BY_ITSELF: Rules = Rules { in_place: true, drafts: true, on_leaving: false };
    const BY_HAND: Rules = Rules { in_place: false, ..BY_ITSELF };
    const FILE: To = To::File { by_person: false, after_rest: false };
    const SAVED: To = To::File { by_person: true, after_rest: false };

    fn at(milliseconds: u64) -> DateTime {
        let start: DateTime = "2026-12-24T21:41:00Z".parse().unwrap();
        start + Duration::from_millis(milliseconds)
    }

    #[test]
    fn a_change_is_written_after_a_pause_of_two_seconds() {
        let mut saving = Saving::new(BY_ITSELF, true);
        assert_eq!(saving.next(), None, "there is nothing to write");
        saving.changed(at(0));
        assert!(saving.is_edited());
        saving.changed(at(1_500));
        assert_eq!(saving.next(), Some(at(3_500)));
        assert_eq!(saving.due(at(3_499)), None);
        assert_eq!(saving.due(at(3_500)), Some(FILE));
        assert!(saving.writes_file() && saving.is_edited());
        assert_eq!(saving.due(at(9_000)), None, "one write at a time");
        assert_eq!(saving.wrote(true), None);
        assert!(!saving.is_edited() && saving.is_settled());
    }

    #[test]
    fn changes_that_go_on_are_written_every_thirty_seconds() {
        let mut saving = Saving::new(BY_ITSELF, true);
        let mut written = Vec::new();
        for second in 0..75 {
            saving.changed(at(second * 1_000));
            if saving.due(at(second * 1_000)).is_some() {
                written.push(second);
                saving.wrote(true);
            }
        }
        assert_eq!(written, [30, 61]);
    }

    #[test]
    fn what_changes_during_a_write_is_written_by_the_next() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.due(at(2_000)).unwrap();
        saving.changed(at(2_100));
        saving.wrote(true);
        assert!(saving.is_edited());
        assert_eq!(saving.next(), Some(at(4_100)));
    }

    #[test]
    fn a_document_with_no_name_is_kept_as_a_draft_and_save_asks_where_to() {
        let mut saving = Saving::new(BY_ITSELF, false);
        assert!(!saving.is_edited(), "an empty one loses nothing");
        saving.changed(at(0));
        assert_eq!(saving.due(at(2_000)), Some(To::Draft));
        saving.wrote(false);
        assert!(saving.is_edited() && saving.is_in_draft() && saving.is_settled());
        assert_eq!(saving.next(), None);
        assert_eq!(saving.save(), Save::Asks);
    }

    #[test]
    fn a_document_saved_by_hand_has_a_draft_until_save_writes_it() {
        let mut saving = Saving::new(BY_HAND, true);
        saving.changed(at(0));
        assert_eq!(saving.due(at(2_000)), Some(To::Draft));
        assert_eq!(saving.save(), Save::Waits, "after the draft");
        assert_eq!(saving.wrote(false), Some(SAVED));
        assert_eq!(saving.wrote(true), None);
        assert!(!saving.is_edited() && !saving.has_draft());
        saving.changed(at(5_000));
        assert_eq!(saving.left(), None);
        saving.set_rules(Rules { on_leaving: true, ..BY_HAND });
        assert_eq!(saving.left(), Some(FILE));
    }

    #[test]
    fn undo_back_to_what_the_file_holds_leaves_nothing_to_save() {
        let mut saving = Saving::new(BY_HAND, true);
        saving.changed(at(0));
        saving.changed(at(1_000));
        assert_eq!(saving.due(at(3_000)), Some(To::Draft));
        saving.wrote(true);
        assert!(!saving.is_edited() && !saving.has_draft() && saving.is_settled());
    }

    #[test]
    fn save_as_goes_on_with_the_other_file_once_it_is_written() {
        let mut saving = Saving::new(BY_ITSELF, false);
        saving.changed(at(0));
        saving.save_as(false);
        saving.failed(Some(Hold::Failed), false, at(100));
        assert!(!saving.has_file() && saving.hold().is_none(), "the document has no file still");
        saving.save_as(false);
        saving.changed(at(200));
        saving.wrote(true);
        assert!(saving.has_file() && saving.is_edited());
        assert_eq!(saving.due(at(2_200)), Some(FILE));
    }

    #[test]
    fn closing_writes_what_no_write_has_taken_yet() {
        let mut saving = Saving::new(BY_ITSELF, true);
        assert_eq!(saving.keep(), None);
        saving.changed(at(0));
        assert!(!saving.is_settled());
        assert_eq!(saving.keep(), Some(FILE));
        assert_eq!(saving.keep(), None, "it is under way");
        saving.wrote(true);
        assert!(saving.is_settled());
        let mut vault = Saving::new(Rules { in_place: false, drafts: false, ..BY_ITSELF }, true);
        vault.changed(at(0));
        assert_eq!((vault.next(), vault.keep()), (None, None), "no copy is made of it");
        assert!(vault.is_settled() && vault.is_edited());
    }

    #[test]
    fn a_disk_that_takes_nothing_is_tried_again_while_a_draft_has_the_work() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.due(at(2_000)).unwrap();
        saving.failed(Some(Hold::Failed), false, at(2_050));
        assert_eq!(saving.hold(), Some(Hold::Failed));
        assert_eq!(saving.due(at(2_060)), Some(To::Draft));
        saving.wrote(false);
        assert!(saving.is_in_draft());
        // The draft's own success says nothing of the file.
        assert_eq!(saving.hold(), Some(Hold::Failed));
        assert_eq!(saving.next(), Some(at(32_050)));
        assert_eq!(saving.due(at(32_050)), Some(FILE));
        saving.failed(Some(Hold::Failed), false, at(32_100));
        assert_eq!(saving.next(), Some(at(62_100)), "the draft has it already");
    }

    #[test]
    fn a_file_that_failed_is_written_once_the_disk_takes_it() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.due(at(2_000)).unwrap();
        saving.failed(Some(Hold::Failed), false, at(2_000));
        saving.due(at(2_000)).unwrap();
        saving.wrote(false);
        saving.is_free(at(9_000));
        assert_eq!(saving.due(at(9_000)), Some(FILE), "the drive is back");
        saving.wrote(true);
        assert!(!saving.is_edited() && !saving.has_draft());
    }

    #[test]
    fn a_hold_keeps_the_file_and_the_draft_goes_on() {
        for hold in [Hold::Lossy, Hold::Unfit, Hold::Conflict, Hold::Gone, Hold::ReadOnly] {
            let mut saving = Saving::new(BY_ITSELF, true);
            saving.held(hold);
            saving.changed(at(0));
            assert_eq!(saving.due(at(2_000)), Some(To::Draft), "{hold:?}");
            saving.wrote(false);
            let save = match hold {
                Hold::Lossy | Hold::Gone => Save::Write(SAVED),
                Hold::Conflict => Save::Held,
                _ => Save::Asks,
            };
            assert_eq!(saving.save(), save, "{hold:?}");
        }
    }

    #[test]
    fn a_kind_that_loses_something_is_written_only_as_the_person_saves() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.held(Hold::Unfit);
        saving.flattens();
        assert_eq!(saving.due(at(2_000)), Some(To::Draft));
        saving.wrote(false);
        assert_eq!(saving.save(), Save::Write(SAVED));
    }

    #[test]
    fn what_holds_the_document_stays_when_the_file_is_free_again() {
        for hold in [Hold::Conflict, Hold::Gone, Hold::Failed] {
            let mut saving = Saving::new(BY_ITSELF, true);
            saving.changed(at(0));
            saving.held(Hold::Lossy);
            saving.fits(false, at(0));
            saving.held(hold);
            assert_eq!(saving.hold(), Some(hold), "it is said first");
            saving.is_free(at(100));
            assert_eq!(saving.hold(), Some(Hold::Unfit), "{hold:?}");
            assert_eq!(saving.save(), Save::Asks);
            saving.fits(true, at(200));
            assert_eq!(saving.hold(), Some(Hold::Lossy));
            assert_eq!(saving.due(at(9_000)), Some(To::Draft));
            saving.wrote(false);
            assert_eq!(saving.save(), Save::Write(SAVED));
            saving.wrote(true);
            assert_eq!(saving.hold(), None, "the person saved it");
        }
    }

    #[test]
    fn what_begins_to_hold_during_a_write_outlasts_it() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        assert_eq!(saving.due(at(2_000)), Some(FILE));
        saving.changed(at(2_100));
        saving.fits(false, at(2_100));
        saving.wrote(true);
        assert_eq!(saving.hold(), Some(Hold::Unfit));
        assert_eq!(saving.due(at(9_000)), Some(To::Draft), "the file loses nothing unasked");
    }

    #[test]
    fn a_disk_that_fails_does_not_have_a_file_written_that_would_lose_something() {
        for flattens in [false, true] {
            let mut saving = Saving::new(BY_ITSELF, true);
            saving.changed(at(0));
            saving.due(at(2_000)).unwrap();
            saving.fits(false, at(2_010));
            if flattens {
                saving.flattens();
            }
            saving.failed(Some(Hold::Failed), true, at(2_100));
            assert_eq!(saving.next(), Some(at(32_100)));
            assert_eq!(saving.due(at(32_100)), None);
            assert_eq!(saving.next(), None, "and is not asked again and again");
        }
    }

    #[test]
    fn what_is_tried_again_of_a_document_saved_by_hand_is_what_was_saved() {
        let mut saving = Saving::new(BY_HAND, true);
        saving.changed(at(0));
        assert_eq!(saving.save(), Save::Write(SAVED));
        saving.failed(Some(Hold::Failed), true, at(100));
        assert_eq!(saving.due(at(30_100)), Some(FILE));
        saving.failed(Some(Hold::Failed), true, at(30_200));
        saving.changed(at(40_000));
        assert_eq!(saving.due(at(42_000)), Some(To::Draft));
        saving.wrote(false);
        assert_eq!(saving.next(), None);
    }

    #[test]
    fn what_only_an_administrator_saves_is_not_tried_again_by_itself() {
        let mut saving = Saving::new(BY_HAND, true);
        saving.changed(at(0));
        assert_eq!(saving.save(), Save::Write(SAVED));
        saving.failed(Some(Hold::Failed), true, at(100));
        saving.gives_up();
        assert_eq!((saving.next(), saving.due(at(90_000))), (None, None));
        assert_eq!(saving.save(), Save::Write(SAVED), "only as the person says so");
    }

    #[test]
    fn a_draft_of_what_the_document_let_go_of_counts_for_nothing() {
        for lets_go in [Saving::is_as_in_file, Saving::is_dropped] {
            let mut saving = Saving::new(BY_HAND, true);
            saving.changed(at(0));
            assert_eq!(saving.due(at(2_000)), Some(To::Draft));
            lets_go(&mut saving);
            saving.wrote(false);
            assert!(!saving.has_draft() && !saving.is_edited());
        }
    }

    #[test]
    fn a_kind_the_person_chose_all_the_same_is_written_as_they_save_from_then_on() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.fits(false, at(0));
        saving.save_as(true);
        saving.wrote(true);
        saving.changed(at(1_000));
        saving.fits(false, at(1_000));
        assert_eq!(saving.hold(), None);
        assert_eq!(saving.due(at(3_000)), Some(To::Draft));
        saving.wrote(false);
        assert_eq!(saving.save(), Save::Write(SAVED));
    }

    #[test]
    fn a_file_that_moved_meanwhile_is_written_where_it_is_now() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.due(at(2_000)).unwrap();
        saving.failed(None, false, at(2_100));
        assert_eq!(saving.hold(), None);
        assert_eq!(saving.due(at(2_100)), Some(FILE));
    }

    #[test]
    fn a_write_that_reached_neither_the_file_nor_the_draft_is_known() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        assert_eq!(saving.keep(), Some(FILE));
        saving.failed(Some(Hold::Failed), false, at(100));
        assert!(saving.is_nowhere());
        assert_eq!(saving.keep(), Some(To::Draft));
        saving.wrote(false);
        assert!(!saving.is_nowhere() && saving.is_settled());
    }

    #[test]
    fn going_on_after_ten_minutes_begins_another_time_of_working_on_it() {
        let mut saving = Saving::new(BY_ITSELF, true);
        saving.changed(at(0));
        saving.due(at(2_000)).unwrap();
        saving.wrote(true);
        saving.changed(at(599_000));
        assert_eq!(saving.due(at(601_000)), Some(FILE));
        saving.wrote(true);
        saving.changed(at(1_300_000));
        let rested = To::File { by_person: false, after_rest: true };
        assert_eq!(saving.due(at(1_302_000)), Some(rested));
        saving.wrote(true);
        saving.changed(at(1_303_000));
        assert_eq!(saving.due(at(1_305_000)), Some(FILE));
    }
}
