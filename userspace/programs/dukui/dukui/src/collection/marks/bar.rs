// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's marks on its scroll bar: where they sit, how they draw, and
//! what a press on the bar does (section 11.6).
//!
//! Marks too close to tell apart share a tick (`ticks`). In a layered
//! window each tick is a layer of its own that the render thread places
//! by [`Follows::Mark`], at the place of its content row along the track,
//! so the marks and the thumb agree frame by frame while the content's
//! length is still being found; without layers the ticks draw straight
//! into the window's scene.
//!
//! A press on a tick scrolls to its first mark and sends the mark's
//! command, a press on the thumb drags it, and a press on the bare track
//! moves a page toward the press. While the thumb is dragged, the label
//! of the place it is at shows beside it.

use std::collections::HashMap;

use dukui_render::layer::Track;
use dukui_tokens::Token;

use crate::Text;
use crate::key::ElementKey;
use crate::layout::{Bar, Point, Rect, RoundedRect, Size};
use crate::render::{Follower, Follows, Painter};
use crate::widget::{EventCx, Handled, PaintCx, PointerButton, PointerEvent, PointerPhase};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::widget::ListWidget;
use super::mark::{Mark, MarkKind, MarkPlace};
use super::parts::Jumps;
use super::scenes::{Look, Scenes};
use super::ticks::{Tick, ticks};
use crate::layout::pixels;

/// How tall a tick is, in logical pixels.
const TICK_HEIGHT: f64 = 3.0;

/// How much of the track a place of ticks takes: marks closer than this
/// share a tick.
const TICK_PLACE: f64 = 4.0;

/// What a list keeps of its marks.
#[derive(Default)]
pub(crate) struct Marks {
    /// The marks the app gave, in its order.
    pub(crate) given: Vec<Mark>,
    /// Where the item of each key the marks name is, none for one the
    /// items lack. Kept from one read of the items to the next, so that a
    /// change costs what it changed and not a look through every item.
    places: HashMap<ElementKey, Option<usize>>,
    /// Where the reader's menu leaves what it picks.
    pub(crate) jumps: Jumps,
    /// How far down the thumb the pointer is while the thumb is dragged.
    grab: Option<f64>,
    /// The label of the place the dragged thumb is at.
    pub(crate) label: Option<Text>,
    /// The scenes the ticks draw.
    scenes: Scenes,
}

impl Marks {
    /// Whether the person holds the thumb of the bar.
    pub(crate) fn is_held(&self) -> bool {
        self.grab.is_some()
    }
}

/// The token a mark of `kind` draws in.
fn token(kind: &MarkKind) -> Token {
    match kind {
        MarkKind::Error => Token::Bad,
        MarkKind::Warning => Token::Warn,
        MarkKind::Change => Token::Ok,
        MarkKind::Match => Token::Accent,
        MarkKind::Label(_) => Token::Muted,
    }
}

/// How far down the track, in its own pixels, a tick `height` tall for
/// the content's `row` of `total` starts: centered on the row's place,
/// and kept on the track.
fn tick_top(track: (f64, f64), row: f64, total: f64, height: f64) -> f64 {
    let (start, length) = track;
    let along = if total > 0.0 { (row / total).clamp(0.0, 1.0) } else { 0.0 };
    let last = start + (length - height).max(0.0);
    (start + length * along - height / 2.0).min(last).max(start)
}

impl ListWidget {
    /// Where the content row `place` names is, and how tall it is: an
    /// item's row, or for a fraction the point itself. An item of a folded
    /// section is where its section's header is.
    fn mark_span(&self, place: &MarkPlace) -> Option<(f64, f64)> {
        let snapshot = self.snapshot.as_ref()?;
        let item = match place {
            MarkPlace::Fraction(fraction) if fraction.is_finite() => {
                return Some((fraction.clamp(0.0, 1.0) * self.entries.total(), 0.0));
            }
            MarkPlace::Fraction(_) => return None,
            MarkPlace::Key(key) => (*self.marks.places.get(key)?)?,
            MarkPlace::Line(line) => (*line < snapshot.len).then_some(*line)?,
        };
        let shown = Entry::Item(item);
        let at = self.entries.index_of(shown).or_else(|| {
            let section = self.entries.section_of(item)?;
            self.entries.index_of(Entry::Header(section))
        })?;
        Some((self.entries.top(at), self.entries.height(at)))
    }

    /// Finds where the items the marks name are. With `read_again` the
    /// items are those of a new snapshot, which each place found before
    /// follows; else only keys no mark named before are looked up.
    pub(crate) fn find_marked(&mut self, read_again: bool) {
        let Some(snapshot) = &self.snapshot else { return };
        let mut before = std::mem::take(&mut self.marks.places);
        for mark in &self.marks.given {
            let MarkPlace::Key(key) = &mark.place else { continue };
            if self.marks.places.contains_key(key) {
                continue;
            }
            let place = match before.remove(key) {
                Some(place) if !read_again => place,
                Some(Some(was)) => self.source.position_since(snapshot, key, was),
                Some(None) => self.source.position_if_arrived(snapshot, key),
                None => self.source.position(snapshot, key),
            };
            self.marks.places.insert(key.clone(), place);
        }
    }

    /// The marks that have a place in the list now, each with its content
    /// row, as an index into the marks given.
    pub(crate) fn placed_marks(&self) -> Vec<(usize, f64)> {
        let rows = self.marks.given.iter().enumerate();
        rows.filter_map(|(at, mark)| Some((at, self.mark_span(&mark.place)?.0))).collect()
    }

    /// The bar and its track, in `bounds`, when the pointer finds it: a
    /// mouse's bar has a track to press, a touchpad's slim thumb has not.
    fn mouse_bar(&self, bounds: Rect, direction: Direction) -> Option<(Bar, Rect)> {
        let bar = self.bar().filter(|bar| !bar.touchpad)?;
        Some((bar, bar.track(bounds, direction)))
    }

    /// The same when marks show on it: on a bar that runs down.
    fn marked_bar(&self, bounds: Rect, direction: Direction) -> Option<(Bar, Rect)> {
        self.mouse_bar(bounds, direction).filter(|(bar, _)| bar.down)
    }

    /// The ticks on a track `length` long.
    fn mark_ticks(&self, length: f64) -> Vec<Tick> {
        ticks(&self.placed_marks(), &self.marks.given, self.entries.total(), length / TICK_PLACE)
    }

    /// Draws the ticks into the window's scene, where it draws no layers.
    pub(crate) fn paint_ticks(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some((_, track)) = self.marked_bar(cx.bounds(), cx.direction()) else { return };
        let total = self.entries.total();
        for tick in self.mark_ticks(track.height()) {
            let top = tick_top((track.top(), track.height()), tick.row, total, TICK_HEIGHT);
            let rect = Rect::new(
                Point::new(track.left() + 1.0, top),
                Size::new(track.width() - 2.0, TICK_HEIGHT),
            );
            let color = cx.color(token(&self.marks.given[tick.strongest].kind));
            painter.fill(&RoundedRect::new(rect, TICK_HEIGHT / 2.0), color);
        }
    }

    /// The layers of the ticks, which the render thread places along the
    /// track.
    pub(crate) fn tick_layers(&self, cx: &PaintCx<'_>) -> Vec<Follower> {
        let Some((_, track)) = self.marked_bar(cx.bounds(), cx.direction()) else {
            return Vec::new();
        };
        let scale = cx.scale();
        let along = Track { start: track.top() * scale, length: track.height() * scale };
        let device = (pixels((track.width() - 2.0) * scale), pixels(TICK_HEIGHT * scale));
        self.mark_ticks(track.height())
            .into_iter()
            .map(|tick| {
                let color = cx.color(token(&self.marks.given[tick.strongest].kind));
                Follower {
                    scene: self.marks.scenes.pill(Look { color, size: device, scale }),
                    size: device,
                    x: (track.left() + 1.0) * scale,
                    follows: Follows::Mark { track: along, row: tick.row * scale },
                }
            })
            .collect()
    }

    /// Scrolls so the content's row `top`, `height` tall, is in the middle
    /// of the view.
    pub(crate) fn center_on(&mut self, top: f64, height: f64) {
        let wanted = top + height / 2.0 - self.viewport.height / 2.0;
        self.coasting.rested();
        self.offset = wanted.clamp(0.0, self.limit);
    }

    /// Scrolls to the mark `index` of the marks given, if it has a place.
    pub(crate) fn scroll_to_mark(&mut self, index: usize) -> bool {
        let span = self.marks.given.get(index).and_then(|mark| self.mark_span(&mark.place));
        let Some((top, height)) = span else { return false };
        self.center_on(top, height);
        true
    }

    /// What a press, a move or a release of the primary button does on the
    /// scroll bar, if it is for the bar.
    pub(crate) fn bar_pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Option<Handled> {
        let at = pointer.position();
        match pointer.phase() {
            PointerPhase::Move if self.marks.grab.is_some() => Some(self.drag_thumb(cx, at)),
            PointerPhase::Up | PointerPhase::Cancel if self.marks.grab.take().is_some() => {
                self.marks.label = None;
                self.restate = true;
                cx.relayout();
                Some(Handled::Yes)
            }
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                self.press_bar(cx, at)
            }
            _ => None,
        }
    }

    /// The bar's track and thumb in the list's own place.
    fn bar_places(&self, cx: &EventCx<'_>) -> Option<(Bar, Rect)> {
        let bounds = Rect::new(Point::new(0.0, 0.0), self.outer());
        self.mouse_bar(bounds, cx.direction())
    }

    /// How far along `track` the point `at` is, from the end of it where
    /// the thumb of content that is not scrolled is.
    fn along_track(&self, track: &Rect, at: Point) -> f64 {
        let start = self.area_from_start(*track).top();
        self.read_from_start(at).y - start
    }

    /// A press at `at`, which is on the bar or is not.
    fn press_bar(&mut self, cx: &mut EventCx<'_>, at: Point) -> Option<Handled> {
        let (bar, track) = self.bar_places(cx).filter(|(_, track)| track.contains(at))?;
        let (length, thumb) = bar.thumb();
        let along = self.along_track(&track, at);
        if (thumb..thumb + length).contains(&along) {
            self.marks.grab = Some(along - thumb);
            return Some(Handled::Yes);
        }
        if let Some(tick) = self.tick_at(&track, at.y).filter(|_| bar.down) {
            self.scroll_to_mark(tick.first);
            if let Some(act) = self.marks.given[tick.first].act.clone() {
                cx.send(act);
            }
        } else {
            let page = if along < thumb { -self.viewport.height } else { self.viewport.height };
            self.coasting.rested();
            self.offset = (self.offset + page).clamp(0.0, self.limit);
        }
        cx.relayout();
        Some(Handled::Yes)
    }

    /// The tick of `track` the height `y` is on or nearest, within a
    /// place of it.
    fn tick_at(&self, track: &Rect, y: f64) -> Option<Tick> {
        let total = self.entries.total();
        let center = |tick: &Tick| {
            tick_top((track.top(), track.height()), tick.row, total, TICK_HEIGHT)
                + TICK_HEIGHT / 2.0
        };
        let ticks = self.mark_ticks(track.height());
        let nearest = ticks
            .into_iter()
            .min_by(|one, other| (center(one) - y).abs().total_cmp(&(center(other) - y).abs()))?;
        ((center(&nearest) - y).abs() <= TICK_PLACE / 2.0 + 1.0).then_some(nearest)
    }

    /// Moves the dragged thumb to the pointer at `at`, and the content with
    /// it.
    fn drag_thumb(&mut self, cx: &mut EventCx<'_>, at: Point) -> Handled {
        let (Some(grab), Some((bar, track))) = (self.marks.grab, self.bar_places(cx)) else {
            return Handled::Yes;
        };
        let (length, _) = bar.thumb();
        let travel = (bar.length - length).max(0.0);
        let along = (self.along_track(&track, at) - grab).clamp(0.0, travel);
        self.coasting.rested();
        self.offset = if travel > 0.0 { along / travel * self.limit } else { 0.0 };
        let label = self.label_at(self.offset);
        if label != self.marks.label {
            self.marks.label = label;
            self.restate = true;
        }
        cx.relayout();
        Handled::Yes
    }

    /// The label of the place at the content row `offset`: that of the last
    /// label mark at or above it.
    fn label_at(&self, offset: f64) -> Option<Text> {
        let labels = self.placed_marks().into_iter().filter_map(|(at, row)| {
            match &self.marks.given[at].kind {
                MarkKind::Label(text) if row <= offset + 1.0 => Some((row, text)),
                _ => None,
            }
        });
        labels.max_by(|(one, _), (other, _)| one.total_cmp(other)).map(|(_, text)| text.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_is_centered_on_its_row_and_kept_on_the_track() {
        let track = (10.0, 500.0);
        assert_eq!(tick_top(track, 1_250.0, 2_500.0, 4.0), 258.0);
        assert_eq!(tick_top(track, 0.0, 2_500.0, 4.0), 10.0, "held to the track's start");
        assert_eq!(tick_top(track, 2_500.0, 2_500.0, 4.0), 506.0, "held to its end");
        assert_eq!(tick_top(track, 100.0, 0.0, 4.0), 10.0, "content with no length");
    }
}
