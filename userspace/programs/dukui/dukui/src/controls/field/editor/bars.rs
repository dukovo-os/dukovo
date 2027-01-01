// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scroll bars of a code editor, with the places of the diagnostics and
//! the finds along the one down, and what the app is told of where the text
//! is: its first line in view (`.on_scroll`), what is selected
//! (`.on_select`), and whether it follows its end (`.follow_end`).
//!
//! A place along the bar is a few pixels, so the bar is asked for each such
//! place whether a mark is in the lines behind it: it costs the same with
//! ten marks as with a million. When a mark is in the wrong place on the
//! bar, look at `EditorWidget::find_ticks`.

use std::ops::Range;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size, Vector};

use super::Severity;
use super::widget::EditorWidget;
use crate::element::Act;
use crate::layout::{Bar, MOVING_EVERY, TRACK, paint_thumb};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::{EventCx, PaintCx, PointerButton, PointerEvent, PointerPhase};
use crate::window_tree::env::Direction;

/// How tall the mark of a place on the bar is, and how far apart two places
/// are, in logical pixels.
const TICK: f64 = 3.0;

/// What a place along the bar has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tick {
    Problem(Severity),
    Find,
}

/// What the editor keeps of its scroll bars.
#[derive(Default)]
pub(super) struct Bars {
    /// The bar the pointer holds, whether it is the one down, and how far
    /// along the thumb.
    held: Option<(bool, f64)>,
    /// The places along the bar down that have a mark, from its top.
    ticks: Vec<(f64, Tick)>,
}

/// What the app was last told of where the text is.
#[derive(Default)]
pub(super) struct Told {
    line: Option<usize>,
    at: Option<Duration>,
    /// What is selected.
    selected: Option<Range<usize>>,
    /// Whether the text follows its end, as the app was last told or said.
    pub(super) follows: bool,
    /// How far down the text was scrolled when it last followed.
    followed: f64,
}

impl EditorWidget {
    /// The room of the bar down, beside the text.
    pub(super) fn bar_room(&self) -> f64 {
        if self.kind.code.is_some() { TRACK } else { 0.0 }
    }

    /// The room the bar across takes under the text, when it shows.
    pub(super) fn bar_across(&self) -> f64 {
        if self.bar(false).is_some() { TRACK + self.edge() } else { 0.0 }
    }

    /// The box of the bar down, or of the one across, where the text is
    /// longer than its box that way.
    fn bar(&self, down: bool) -> Option<(Bar, Rect)> {
        self.kind.code.as_ref()?;
        let (view, content) = (self.input.view(), self.input.size());
        let edge = self.edge();
        let top = self.text_top().max(edge);
        let (length, content, offset, limit) = if down {
            let limit = content.height - view.height();
            (self.size.height - top - edge, content.height, self.input.scroll().y, limit)
        } else {
            let limit = content.width - view.width();
            (view.width(), content.width, self.input.scroll().x, limit)
        };
        if limit <= 0.5 || (!down && self.wraps()) {
            return None;
        }
        let bar = Bar { length, content, offset, limit, touchpad: false, down, across_track: 0.0 };
        let bounds = if down {
            Rect::new(Point::new(0.0, top), Size::new(self.size.width - edge, length))
        } else {
            let at = Point::new(view.left(), top);
            Rect::new(at, Size::new(length, self.size.height - top - edge))
        };
        Some((bar, bounds))
    }

    /// Finds which places along the bar down have a mark.
    pub(super) fn find_ticks(&mut self) {
        self.bars.ticks.clear();
        if self.marks.problems.all().is_empty() && self.finds().is_empty() {
            return;
        }
        let Some((bar, _)) = self.bar(true) else { return };
        let places = (bar.length / TICK).floor() as usize;
        let tall = bar.content / places.max(1) as f64;
        let starts = self.input.starts_at(&self.work, (0..places).map(|at| at as f64 * tall));
        let (problems, finds) = (self.marks.problems.all(), self.finds());
        let mut ends = starts.iter().copied().skip(1).chain([self.work.len() + 1]);
        let mut ticks = Vec::new();
        for (at, start) in starts.iter().enumerate() {
            let end = ends.next().unwrap_or(*start);
            // Several places may be of one line, which only the first has.
            let in_place = |ranges: usize, of: &dyn Fn(usize) -> usize| {
                let mut found = Range { start: 0, end: ranges };
                while found.start < found.end {
                    let middle = usize::midpoint(found.start, found.end);
                    if of(middle) < *start { found.start = middle + 1 } else { found.end = middle }
                }
                found.start
            };
            let first = in_place(problems.len(), &|at| problems[at].range.start);
            // A few of a place's problems say how bad it is.
            let worst = problems[first..].iter().take(8).take_while(|mark| mark.range.start < end);
            if let Some(severity) = worst.map(|mark| mark.what.severity).max() {
                ticks.push((at as f64 * TICK, Tick::Problem(severity)));
                continue;
            }
            let first = in_place(finds.len(), &|at| finds[at].start);
            if finds.get(first).is_some_and(|find| find.start < end) {
                ticks.push((at as f64 * TICK, Tick::Find));
            }
        }
        self.bars.ticks = ticks;
    }

    /// Draws the bars in `outer`, the editor's box.
    pub(super) fn paint_bars(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, outer: Rect) {
        for down in [true, false] {
            let Some((bar, bounds)) = self.bar(down) else { continue };
            let origin = Point::new(outer.left() + bounds.left(), outer.top() + bounds.top());
            let bounds = Rect::new(origin, bounds.size);
            // Code reads left to right in every language, and its bar is at
            // the end of its lines.
            let track = bar.track(bounds, Direction::LeftToRight);
            painter.fill(&track, cx.color(Token::Sunken));
            paint_thumb(cx, painter, bar.thumb_rect(track, Direction::LeftToRight), down);
            for (at, tick) in self.bars.ticks.iter().filter(|_| down) {
                let color = match tick {
                    Tick::Problem(severity) => severity.color(),
                    Tick::Find => Token::Accent,
                };
                let place = Point::new(track.left() + 2.0, track.top() + at);
                let size = Size::new(track.width() - 4.0, TICK - 1.0);
                painter.fill(&Rect::new(place, size), cx.color(color));
            }
        }
    }

    /// What a press, a drag and a release do to the bars. Returns whether
    /// the pointer is theirs.
    pub(super) fn drag_bar(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> bool {
        let at = pointer.position();
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                let on = [true, false].into_iter().find_map(|down| {
                    let (bar, bounds) = self.bar(down)?;
                    let track = bar.track(bounds, Direction::LeftToRight);
                    track
                        .contains(at)
                        .then(|| (down, bar.thumb_rect(track, Direction::LeftToRight)))
                });
                let Some((down, thumb)) = on else { return false };
                let along = if down { at.y - thumb.top() } else { at.x - thumb.left() };
                let long = if down { thumb.height() } else { thumb.width() };
                // A press beside the thumb brings its middle there.
                let along = if (0.0..=long).contains(&along) { along } else { long / 2.0 };
                self.bars.held = Some((down, along));
                self.drag_to(cx, at);
                true
            }
            PointerPhase::Move if self.bars.held.is_some() => {
                self.drag_to(cx, at);
                true
            }
            PointerPhase::Up | PointerPhase::Cancel => self.bars.held.take().is_some(),
            _ => false,
        }
    }

    /// Scrolls so that the held thumb is under `at`.
    fn drag_to(&mut self, cx: &mut EventCx<'_>, at: Point) {
        let Some((down, along)) = self.bars.held else { return };
        let Some((bar, bounds)) = self.bar(down) else { return };
        let (thumb, _) = bar.thumb();
        let free = (bar.length - thumb).max(1.0);
        let from = if down { at.y - bounds.top() } else { at.x - bounds.left() };
        let to = ((from - along) / free).clamp(0.0, 1.0) * bar.limit;
        let scroll = self.input.scroll();
        let to = if down { Vector::new(scroll.x, to) } else { Vector::new(to, scroll.y) };
        if self.input.scroll_to(&self.work, to) {
            cx.repaint();
            cx.accessibility_changed();
            self.scrolled();
        }
    }

    /// The person moved the text: it follows its end from here on, or no
    /// longer does.
    pub(super) fn scrolled(&mut self) {
        let Some(follow) = self.kind.code.as_ref().and_then(|code| code.follow.as_ref()) else {
            return;
        };
        // Text that has come since the last layout is no way the person
        // went: only up is away from the end.
        let still = self.told.follows && self.input.scroll().y >= self.told.followed;
        let follows = still || self.input.at_end();
        if follows != self.told.follows {
            self.told.follows = follows;
            self.sends.push((follow.make)(follows));
        }
    }

    /// Whether the text follows its end and does not show it, as while the
    /// pointer held it.
    pub(super) fn is_behind(&self) -> bool {
        self.told.follows && !self.input.dragging() && !self.input.at_end()
    }

    /// Shows the text's end when it is to follow it. While the person selects
    /// with the pointer the text holds still under it.
    pub(super) fn follow_the_end(&mut self) {
        if self.is_behind() {
            let down = self.input.size().height;
            let across = self.input.scroll().x;
            self.input.scroll_to(&self.work, Vector::new(across, down));
        }
        if self.input.at_end() {
            self.told.followed = self.input.scroll().y;
        }
    }

    /// What `.on_scroll` sends at `now`: the first line in view, when it is
    /// another than it last told and a quarter second after.
    pub(super) fn tell_line(&mut self, now: Duration) -> Option<Act> {
        let make = self.kind.code.as_ref()?.on_scroll.clone()?;
        let line = self.input.lines_in_view().next()?.number;
        if self.told.line == Some(line) || self.next_telling().is_some_and(|due| now < due) {
            return None;
        }
        self.told.line = Some(line);
        self.told.at = Some(now);
        Some(make(line))
    }

    /// What `.on_select` sends, when something else is selected than it last
    /// told.
    pub(super) fn tell_selection(&mut self) -> Option<Act> {
        let make = self.kind.code.as_ref()?.on_select.clone()?;
        let selected = self.input.editing.selections()[0];
        let selected = selected.anchor.min(selected.head)..selected.anchor.max(selected.head);
        if self.told.selected.as_ref() == Some(&selected) {
            return None;
        }
        self.told.selected = Some(selected.clone());
        Some(make(selected))
    }

    /// When the app may next be told of the first line in view, while it is
    /// another than it was told of.
    pub(super) fn next_telling(&self) -> Option<Duration> {
        self.kind.code.as_ref()?.on_scroll.as_ref()?;
        let line = self.input.lines_in_view().next()?.number;
        let at = self.told.at?;
        (self.told.line != Some(line)).then_some(at + MOVING_EVERY)
    }
}
