// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the parts of the view do. A press, a key and the reader each find
//! which of these is meant, and come to [`VersionsWidget::does`], so what
//! cannot run sends nothing and says why, whichever way it was asked for.

use std::ops::Range;

use super::PastEnd;
use super::page::OPENS;
use super::widget::VersionsWidget;
use crate::controls::look::Shown;
use crate::versions::{Side, VersionLines};
use crate::widget::EventCx;
use crate::{Text, TickState};

/// Which of the lines that a fold hides to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opening {
    /// Some of the first ones, which then stand above the fold.
    Above,
    /// Some of the last ones, which then stand below it.
    Below,
    All,
}

impl Opening {
    pub(super) fn words(self) -> Text {
        match self {
            Opening::Above => Text::message("dukui-diff-show-above").arg("lines", OPENS),
            Opening::Below => Text::message("dukui-diff-show-below").arg("lines", OPENS),
            Opening::All => Text::message("dukui-diff-show-all"),
        }
    }
}

/// Something that the person does to what the view shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Does {
    /// Ticks lines, or takes their ticks away.
    Tick(VersionLines, bool),
    /// Ticks every line of a part, or none when all are ticked.
    TickPart(usize),
    /// Sends the command of a part's heading.
    Command(usize),
    /// Shows lines of a gap that a fold or the heading below hides.
    Open(usize, Opening),
    /// Chooses lines of a side.
    Choose(Side, Range<usize>),
    /// Goes on past the last change, or back from the first.
    GoOn(PastEnd),
}

impl VersionsWidget {
    /// Does `does`, or says why it cannot be done.
    pub(super) fn does(&mut self, cx: &mut EventCx<'_>, does: &Does) {
        let (act, state) = match does {
            Does::Open(gap, way) => {
                self.open(*gap, *way, cx.now());
                cx.relayout();
                cx.accessibility_changed();
                return;
            }
            Does::Tick(lines, on) => {
                let Some(ticks) = &self.kind.ticks else { return };
                ((ticks.make)(lines.clone(), *on), &self.can_tick)
            }
            Does::TickPart(part) => {
                let (Some(ticks), Some(of)) = (&self.kind.ticks, self.part(*part)) else { return };
                let all = ticks.lines.of_part(&self.kind.versions, of) == TickState::On;
                let lines = self.kind.versions.changed_lines(of);
                ((ticks.make)(lines, !all), &self.can_tick)
            }
            Does::Command(_) => {
                // The heading is asked again in each layout: what shows is
                // what the person means.
                let shown = self.shown.iter().find_map(|shown| {
                    let control = shown.controls.iter().find(|control| control.does == *does)?;
                    Some((shown.heading.as_ref()?.act.clone()?, &control.state))
                });
                let Some(shown) = shown else { return };
                shown
            }
            Does::Choose(side, lines) => {
                let Some(make) = &self.kind.on_choose else { return };
                (make(*side, lines.clone()), &self.can_choose)
            }
            Does::GoOn(end) => {
                let Some(make) = &self.kind.past_end else {
                    cx.announce(Text::message(match end {
                        PastEnd::Next => "dukui-diff-last-change",
                        PastEnd::Previous => "dukui-diff-first-change",
                    }));
                    return;
                };
                (make(*end), &self.can_go_on[usize::from(*end == PastEnd::Next)])
            }
        };
        let Shown { available, reason } = state;
        if *available {
            // What was asked ahead names no lines, and of many parts nothing was
            // asked: the window asks about what was pressed.
            cx.send_unasked(act);
        } else if let Some(reason) = reason {
            cx.announce(reason.clone());
        }
    }

    /// The lines of rows `rows` that changed, those that have a box: of one
    /// side, or of both.
    pub(super) fn changed_in(&self, rows: Range<usize>, of: Option<Side>) -> VersionLines {
        let mut lines = VersionLines::new();
        for side in [Side::Old, Side::New] {
            if of.is_none_or(|of| of == side) {
                self.rows.changed(rows.clone(), side).for_each(|of_one| lines.add(side, of_one));
            }
        }
        lines
    }

    /// Whether every line of `lines` is ticked.
    pub(super) fn has_ticked(&self, lines: &VersionLines) -> bool {
        self.kind.ticks.as_ref().is_some_and(|ticks| {
            [Side::Old, Side::New].into_iter().all(|side| {
                let mut ranges = lines.ranges(side).iter().cloned().flatten();
                ranges.all(|line| ticks.lines.contains(side, line))
            })
        })
    }

    /// The lines of a side in rows `rows`, from the first to the last.
    pub(super) fn lines_in(&self, rows: Range<usize>, side: Side) -> Option<Range<usize>> {
        let lines = |at: usize| self.rows.row(at).has_text().then(|| self.rows.row(at).line(side));
        let first = rows.clone().find_map(|at| lines(at).flatten())?;
        let last = rows.rev().find_map(|at| lines(at).flatten())?;
        Some(first..last + 1)
    }
}
