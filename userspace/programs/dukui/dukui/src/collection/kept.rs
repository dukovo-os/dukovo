// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a list is left for the window's next run (section 21.2 of the
//! design): the row at its top and how far into it the view starts, which
//! grid lists, trees and tables keep too, as their rows are a list's.
//!
//! Rows are measured only as they show, so a place in pixels from the
//! list's start would name another row. The place waits until the list is
//! laid out, is taken by the estimated heights first, which has the rows
//! around it described, and is exact once the row is measured.

use crate::keep::RowPlace;
use crate::layout::Edge;

use super::entries::Entry;
use super::widget::ListWidget;

impl ListWidget {
    /// What the list keeps: nothing while it has no rows to name, or while
    /// it follows its end, which a new list does by itself.
    pub(super) fn kept_row(&self) -> Option<RowPlace> {
        if self.returning.is_some() {
            return self.returning;
        }
        let follows_end =
            self.scrolling.anchor == Some(Edge::Bottom) && self.offset >= self.limit - 0.5;
        if follows_end || self.viewport.height <= 0.0 || self.entries.len() == 0 {
            return None;
        }
        // A header at the top is named by the item under it, which the view
        // then starts above.
        let top = self.entries.at(self.offset.max(0.0));
        let (at, item) = (top..self.entries.len()).find_map(|at| match self.entries.entry(at) {
            Entry::Item(item) => Some((at, item)),
            Entry::Header(_) => None,
        })?;
        let row = i64::try_from(item).ok()?;
        let into = self.offset.min(self.limit).max(0.0) - self.entries.top(at);
        Some(RowPlace { row, into })
    }

    /// Scrolls to the row the last run left at the top, `view` tall, once
    /// the rows described are measured. A row past the end is on the last
    /// page.
    pub(super) fn return_to_row(&mut self, view: f64) {
        let Some(place) = self.returning else { return };
        // What the app asked for since wins.
        if self.revealing.is_some() || self.moving_to.is_some() {
            self.returning = None;
            return;
        }
        let item = usize::try_from(place.row.max(0)).unwrap_or(usize::MAX);
        let items = self.snapshot.as_ref().map_or(0, |snapshot| snapshot.len);
        if item >= items {
            self.offset = self.limit;
            self.returning = None;
            return;
        }
        // An item of a folded section is at its section's header.
        let entry = Entry::Item(item);
        let found = self.entries.index_of(entry).map(|at| (entry, at)).or_else(|| {
            let header = Entry::Header(self.entries.section_of(item)?);
            Some((header, self.entries.index_of(header)?))
        });
        let Some((entry, at)) = found else {
            self.returning = None;
            return;
        };
        let into = if place.into.is_finite() { place.into } else { 0.0 };
        let into = into.clamp(-view, self.entries.height(at));
        self.offset = (self.entries.top(at) + into).clamp(0.0, self.limit);
        if self.shown.contains(&entry) {
            self.returning = None;
        }
    }
}
