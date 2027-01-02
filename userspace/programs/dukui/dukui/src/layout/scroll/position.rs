// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a scroll is, and the options that say where it goes: its edges,
//! `.anchor`, `.snap` and `.on_scroll` (section 11.6).

use std::rc::Rc;
use std::time::Duration;

use crate::Text;
use crate::command::{Commands, Route};
use crate::element::Act;
use crate::layout::{Size, Vector};

/// Names an edge of a scroll, which `cx.scroll_to` moves it to and `.anchor` keeps it at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    /// The content's top.
    Top,
    /// The content's bottom.
    Bottom,
    /// The start of a line: the left in a language read left to right.
    Start,
    /// The end of a line.
    End,
}

/// Says how a coasting scroll comes to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Snap {
    /// With an item's start at the scroll's start.
    Items,
    /// One page of the scroll's own size at a time, however hard the
    /// flick.
    Pages,
}

/// Where a coast from `from` that would stop at `stop` comes to rest when it
/// snaps to pages `page` tall: one page on, or back, however hard the
/// flick.
pub(crate) fn next_page(from: f64, page: f64, stop: f64) -> f64 {
    let page = page.max(1.0);
    ((from / page).round() + (stop - from).signum()) * page
}

/// Which part of what scrolls a check of a preview looks at after another.
#[cfg(feature = "preview")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageTurn {
    /// The one at its start.
    First,
    /// The one after, but for one far from the start.
    Next,
    /// The one at its end.
    Last,
}

#[cfg(feature = "preview")]
impl PageTurn {
    /// How far from its start [`PageTurn::Next`] shows what scrolls, in
    /// logical pixels: what comes after is mostly more of the same.
    const FAR: f64 = 4000.0;

    /// Where it goes along one axis from `at`, when the content scrolls as
    /// far as `limit` and `view` of it shows. None when it stays.
    pub(crate) fn from(self, at: f64, limit: f64, view: f64) -> Option<f64> {
        // What an edge halved shows whole on the next page.
        let next = at + 0.9 * view;
        let to = match self {
            PageTurn::First => 0.0,
            PageTurn::Next if at + view < PageTurn::FAR => next.min(limit),
            PageTurn::Next => at,
            PageTurn::Last => limit,
        };
        ((to - at).abs() > super::SLACK).then_some(to)
    }
}

/// Says where the person has scrolled, as `.on_scroll` tells the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollPosition {
    offset: Vector,
    content: Size,
    viewport: Size,
    moving: bool,
}

impl ScrollPosition {
    pub(crate) fn new(offset: Vector, content: Size, viewport: Size, moving: bool) -> Self {
        ScrollPosition { offset, content, viewport, moving }
    }

    /// How far the content is scrolled from its start, in logical pixels.
    #[must_use]
    pub fn offset(&self) -> Vector {
        self.offset
    }

    /// How far along it is scrolled on each axis, from 0 at the start to
    /// 1 at the end; 0 on an axis it cannot scroll along.
    #[must_use]
    pub fn fraction(&self) -> Vector {
        let along = |offset: f64, content: f64, viewport: f64| {
            let limit = content - viewport;
            if limit > 0.0 { (offset / limit).clamp(0.0, 1.0) } else { 0.0 }
        };
        Vector::new(
            along(self.offset.x, self.content.width, self.viewport.width),
            along(self.offset.y, self.content.height, self.viewport.height),
        )
    }

    /// The content's size.
    #[must_use]
    pub fn content(&self) -> Size {
        self.content
    }

    /// Whether the scroll is still moving: the person's finger or a coast
    /// moves it, and another position follows once it rests.
    #[must_use]
    pub fn moving(&self) -> bool {
        self.moving
    }
}

/// How often a moving scroll tells the app where it is, at most: four
/// times a second (section 11.6).
pub(crate) const MOVING_EVERY: Duration = Duration::from_millis(250);

/// When a scroll tells the app where it is next: whenever it comes to
/// rest somewhere other than it last told, and while it moves at most
/// every [`MOVING_EVERY`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Told {
    /// The offset it last told, and whether it moved then.
    sent: Option<(Vector, bool)>,
    /// When it last told while moving, in nanoseconds.
    sent_at: Option<u64>,
}

impl Told {
    /// Whether a scroll at `offset`, `moving` or not, tells the app at
    /// `now`, in nanoseconds.
    pub(crate) fn due(&mut self, offset: Vector, moving: bool, now: u64) -> bool {
        if self.sent == Some((offset, moving)) {
            return false;
        }
        let every = u64::try_from(MOVING_EVERY.as_nanos()).unwrap_or(u64::MAX);
        if moving && self.sent_at.is_some_and(|at| now.saturating_sub(at) < every) {
            return false;
        }
        self.sent = Some((offset, moving));
        self.sent_at = moving.then_some(now);
        true
    }
}

/// A scroll's options, kept without the command type.
#[derive(Clone, Default)]
pub(crate) struct ScrollOptions {
    pub(crate) on_scroll: Option<Rc<dyn Fn(ScrollPosition) -> Act>>,
    pub(crate) anchor: Option<Edge>,
    /// What a list says of this many items that came at the end it follows.
    pub(crate) tells_new: Option<Rc<dyn Fn(usize) -> Text>>,
    pub(crate) snap: Option<Snap>,
    /// Whether content lower than the scroll is laid out as high as it.
    pub(crate) fills: bool,
}

impl ScrollOptions {
    /// Keeps `make` as the maker of `.on_scroll`'s commands, which go to
    /// the component whose view holds the scroll.
    pub(crate) fn on_scroll<C: Commands>(&mut self, make: impl Fn(ScrollPosition) -> C + 'static) {
        self.on_scroll =
            Some(Rc::new(move |position| Act::new(Rc::new(make(position)), Route::Own)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_moving_scroll_tells_where_it_is_four_times_a_second_and_once_more_at_rest() {
        let mut told = Told::default();
        let down = |y: f64| Vector::new(0.0, y);
        let sent = (0..60_u64).filter(|frame| told.due(down(*frame as f64), true, frame * 16 * MS));
        assert_eq!(sent.count(), 4, "in a second of frames");
        assert!(told.due(down(59.0), false, 961 * MS), "it came to rest");
        assert!(!told.due(down(59.0), false, 977 * MS), "nothing new");
        assert!(told.due(down(80.0), false, 990 * MS), "it rests elsewhere");
    }

    #[test]
    fn the_fraction_runs_from_start_to_end_and_is_zero_where_nothing_scrolls() {
        let content = Size::new(100.0, 1_000.0);
        let viewport = Size::new(100.0, 200.0);
        let at = |y: f64| ScrollPosition::new(Vector::new(0.0, y), content, viewport, false);
        assert_eq!(at(0.0).fraction(), Vector::new(0.0, 0.0));
        assert_eq!(at(400.0).fraction(), Vector::new(0.0, 0.5));
        assert_eq!(at(800.0).fraction(), Vector::new(0.0, 1.0));
        // A stretch past the end reads as the end.
        assert_eq!(at(900.0).fraction(), Vector::new(0.0, 1.0));
        assert_eq!(at(400.0).content(), content);
        assert!(!at(400.0).moving());
    }
}
