// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.reveal` of a row (section 13.1): the list scrolls to the row at its
//! next layout, and unfolds the row's section first when it is folded. A
//! row not described yet is placed by the estimate, so the list scrolls to
//! it once more at the layout that measures it and the rows around it. The
//! row the keyboard goes to is brought into sight in the same way, and
//! `cx.scroll_to_row` has the row at the top of the list.
//!
//! A list that keeps its own folds unfolds at once. One whose folds the app
//! keeps (`.collapsed`) asks the app by the command its fold sends, and
//! scrolls once the app's answer arrives with the next view; an app that
//! leaves the section folded gets no scroll, and the log says so.

use crate::key::ElementKey;
use crate::log;

use super::entries::Entry;
use super::source::Folds;
use super::widget::{EntryKey, ListWidget};

/// A row that `cx.reveal`, `cx.scroll_to_row` or the keyboard named, whether
/// it is to be at the top, whether its section was asked to unfold, and
/// whether the list scrolled to it before it was measured.
pub(super) struct Revealing {
    key: EntryKey,
    to_top: bool,
    asked_to_unfold: bool,
    estimated: bool,
}

impl Revealing {
    fn of(key: EntryKey, to_top: bool) -> Revealing {
        Revealing { key, to_top, asked_to_unfold: false, estimated: false }
    }
}

impl ListWidget {
    /// Has the next layout scroll the row of `key` into sight, as
    /// `cx.reveal` asks, or `to_top` as `cx.scroll_to_row` does.
    pub(crate) fn reveal_key(&mut self, key: ElementKey, to_top: bool) {
        self.revealing = Some(Revealing::of(EntryKey::Item(key), to_top));
    }

    /// Scrolls so that `entry`, which the keyboard goes to, shows, and once
    /// more when it is measured, if it was not yet.
    pub(super) fn bring_into_sight(&mut self, entry: Entry) {
        self.reveal(entry);
        if self.child_of(entry).is_none()
            && let Some(key) = self.entry_key(entry)
        {
            self.revealing = Some(Revealing::of(key, false));
        }
    }

    /// Scrolls to the row `cx.reveal` named, if one did, once its section
    /// shows its items, and again at the next layout when the row was not
    /// measured yet.
    pub(super) fn reveal_asked(&mut self) {
        let Some(mut asked) = self.revealing.take() else { return };
        let Some(entry) = self.find_key(&asked.key) else {
            log::debug(format_args!("{:?} is to show, which the list lacks", asked.key));
            return;
        };
        if let Some(section) = self.folded_section_of(entry) {
            if asked.asked_to_unfold {
                log::debug(format_args!(
                    "cx.reveal names {:?}, whose section the app keeps folded",
                    asked.key
                ));
                return;
            }
            if !self.unfold(section) {
                asked.asked_to_unfold = true;
                self.revealing = Some(asked);
                return;
            }
        }
        if asked.to_top {
            self.put_at_top(entry);
        } else {
            self.reveal(entry);
        }
        if !asked.estimated && self.child_of(entry).is_none() {
            asked.estimated = true;
            self.revealing = Some(asked);
        }
    }

    /// Whether a section's fold hides the item `index`.
    #[cfg(feature = "testing")]
    pub(crate) fn folded_away(&self, index: usize) -> bool {
        self.folded_section_of(Entry::Item(index)).is_some()
    }

    /// The section of `entry` when it is an item the section's fold hides.
    fn folded_section_of(&self, entry: Entry) -> Option<usize> {
        let Entry::Item(item) = entry else { return None };
        self.entries.section_of(item).filter(|section| self.entries.folded(*section))
    }

    /// Unfolds `section`. Returns whether it shows its items now: when the
    /// app keeps the folds, the command that changes them is sent instead,
    /// and the section unfolds with the view that command changes.
    fn unfold(&mut self, section: usize) -> bool {
        let Some(snapshot) = &self.snapshot else { return false };
        // The header tells the reader whether its section is folded.
        self.restate = true;
        match self.source.folds() {
            Folds::Never => false,
            Folds::Widget(_) => {
                let Some(key) = self.source.section_key(snapshot, section) else { return false };
                self.folded.retain(|folded| *folded != key);
                self.entries.fold(section, false);
                true
            }
            Folds::App(_) => {
                let folded: Vec<usize> = (0..self.entries.sections())
                    .filter(|at| *at != section && self.entries.folded(*at))
                    .collect();
                self.outbox.extend(self.source.folded(snapshot, &folded));
                false
            }
        }
    }
}
