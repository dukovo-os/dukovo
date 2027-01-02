// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page that scrolls with the editor of its source, each showing what the
//! other does.
//!
//! What both show is held together at one height of their views, which goes
//! from the top of the views to their foot as the person goes from the start
//! of the text to its end. So both stand at their start and at their end at
//! the same time, however much taller one of them is, and nothing jumps in
//! between.
//!
//! The window asks the two after each layout (`WindowTree::scroll_together`):
//! the one that the person moved leads.

use super::widget::RichWidget;
use crate::key::ElementKey;
use crate::rich::SourceMap;

/// The editor that a page scrolls with.
#[derive(Clone)]
pub(super) struct Together {
    /// What the editor is named.
    pub(super) editor: ElementKey,
    pub(super) lines: SourceMap,
}

/// How many times a page is scrolled to one place: what comes into view the
/// first time is measured, and the place is looked for again with that.
const TIMES: usize = 2;

impl RichWidget {
    /// The editor that the page scrolls with.
    pub(crate) fn scrolls_with(&self) -> Option<&ElementKey> {
        let together = self.kind.together.as_ref()?;
        (self.scrolls && !self.page.pieces.is_empty()).then_some(&together.editor)
    }

    /// Where the editor is to go, when the person moved the page since this was
    /// last asked: a line of the source, and in the fraction how far in it.
    /// `last` is the line behind the source's end.
    pub(crate) fn leads_to(&mut self, last: f64) -> Option<f64> {
        if !std::mem::take(&mut self.went) {
            return None;
        }
        let (tall, view) = (self.page.height(), self.view.height());
        let share = self.scrolled() / (tall - view).max(1.0);
        let y = self.scrolled() + share.clamp(0.0, 1.0) * view;
        let lines = &self.kind.together.as_ref()?.lines;
        let block = self.page.pieces[self.page.at(y)].block as usize;
        let (from, to, top, foot) = self.stretch(f64::from(lines.start_of(block)?), last)?;
        Some(from + (y - top) / (foot - top).max(1.0) * (to - from))
    }

    /// Whether the editor is at another line than when the page last went
    /// with it.
    pub(crate) fn is_behind(&self, line: f64) -> bool {
        self.beside != Some(line)
    }

    /// Notes that the page and the editor show the same, the editor being at
    /// `line`.
    pub(crate) fn is_beside(&mut self, line: f64) {
        self.beside = Some(line);
    }

    /// Scrolls to where the editor is, at `line` of `last`. Returns whether
    /// the page moves.
    pub(crate) fn go_beside(&mut self, line: f64, last: f64) -> bool {
        let before = self.scrolled();
        for _ in 0..TIMES {
            let (tall, view) = (self.page.height(), self.view.height());
            // Above the first block is the top of the page.
            let y = self.stretch(line, last).map_or(0.0, |(from, to, top, foot)| {
                top + ((line - from) / (to - from).max(1.0)).clamp(0.0, 1.0) * (foot - top)
            });
            self.scroll_to(y / tall.max(1.0) * (tall - view).max(0.0));
        }
        self.went = false;
        self.scrolled() != before
    }

    /// The lines from the start of the blocks that `line` is in to the next
    /// ones, and from where to where on the page those blocks go.
    fn stretch(&self, line: f64, last: f64) -> Option<(f64, f64, f64, f64)> {
        let around = self.kind.together.as_ref()?.lines.around(line)?;
        let top = |block: usize| self.page.first_of(block).map(|piece| self.page.top(piece));
        let from = f64::from(around.start);
        let (to, foot) = match around.next {
            Some((block, line)) => (f64::from(line), top(block)?),
            None => (last.max(from), self.page.height()),
        };
        Some((from, to, top(around.block)?, foot))
    }
}
