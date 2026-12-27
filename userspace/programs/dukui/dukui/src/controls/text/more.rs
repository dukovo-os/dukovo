// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text(..).max_lines(n).more()`: a text cut at its `n`th line that ends in
//! "Show more", which shows all of it and offers "Show less" (section 14.4).
//!
//! The shaper trims a text only at the end of its last line, so the last
//! line that shows is laid out on its own, in the room the link leaves it,
//! under the lines above it. A text that fits has no link, takes no focus
//! and looks as any text does.
//!
//! When the link sits wrongly, compare `Cut`'s places with the lines of the
//! whole layout.

use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::{Direction, Laid, Options, TextStyle};

use crate::Text;
use crate::widget::LayoutCx;

/// The room between the last words and the link.
const GAP: f64 = 5.0;

/// The least height of what a finger presses (section 16.3).
const TARGET: f64 = 24.0;

/// What a text that is too long for its lines shows, from its corner.
pub(super) struct Cut {
    /// The last line that shows while closed, laid out on its own, where it
    /// starts in the text, and where its box is.
    pub(super) tail: Option<(Arc<Laid>, usize, Point)>,
    /// The words of the link, and where they are.
    pub(super) link: Arc<Laid>,
    pub(super) link_at: Point,
    /// How high the text is with its link.
    pub(super) height: f64,
}

impl Cut {
    /// Where a press reaches the link: its words, made as high as a finger
    /// needs.
    pub(super) fn link_rect(&self) -> Rect {
        let words = self.link.size();
        let grown = (TARGET - words.height).max(0.0);
        let at = Point::new(self.link_at.x, self.link_at.y - grown / 2.0);
        Rect::new(at, Size::new(words.width, words.height + grown))
    }

    /// The label of the link of a text that is `open`, or not.
    pub(super) fn label(open: bool) -> Text {
        Text::message(if open { "dukui-text-less" } else { "dukui-text-more" })
    }

    /// How `string`, whose whole layout in `width` is `full`, shows within
    /// `lines` lines; none when it fits.
    pub(super) fn of(
        cx: &mut LayoutCx<'_>,
        string: &str,
        style: &TextStyle,
        options: &Options,
        full: &Laid,
        (lines, width): (u32, f64),
        open: bool,
    ) -> Option<Cut> {
        let last = usize::try_from(lines).ok()?.checked_sub(1)?;
        if full.lines().len() <= last + 1 {
            return None;
        }
        let words = cx.env().text(&Cut::label(open));
        let link = cx.line(&words, style, None);
        let size = link.size();
        let right_to_left = options.direction == Direction::RightToLeft;
        // The link goes after the words that end the line, the way the
        // text reads.
        let after = |words: Rect, at: Point| {
            let x = if right_to_left {
                at.x + words.left() - GAP - size.width
            } else {
                at.x + words.right() + GAP
            };
            Point::new(x, at.y + words.top())
        };
        let ends = |laid: &Laid, range| {
            laid.range_rects(range).into_iter().reduce(|one, other| one.union(&other))
        };
        if open {
            let bottom = full.size().height;
            let line = full.lines().last()?;
            let beside = ends(full, line.range.clone())
                .map(|words| after(words, Point::default()))
                .filter(|at| at.x >= 0.0 && at.x + size.width <= width);
            let below = Point::new(if right_to_left { width - size.width } else { 0.0 }, bottom);
            let link_at = beside.unwrap_or(below);
            let height = bottom.max(link_at.y + size.height);
            return Some(Cut { tail: None, link, link_at, height });
        }
        let line = &full.lines()[last];
        let start = line.range.start;
        let room = (width - GAP - size.width).max(0.0);
        let rest = &string[start..];
        let mut one = Options { max_lines: Some(1), ..options.clone() };
        one.weights = shifted(&options.weights, start);
        let slanted: Vec<_> = options.parts.slanted.iter().map(|it| (it.clone(), ())).collect();
        one.parts.slanted = shifted(&slanted, start).into_iter().map(|(range, ())| range).collect();
        let scale = cx.scale();
        let tail = cx.shaper().layout(rest, style, &one, Some(room), scale);
        let at = Point::new(if right_to_left { size.width + GAP } else { 0.0 }, line.top);
        // The ellipsis is no range of the text, so the line's own width
        // says where its words end.
        let words = tail.size().width;
        let link_x =
            if right_to_left { at.x + room - words - GAP - size.width } else { at.x + words + GAP };
        let link_at = Point::new(link_x, at.y);
        let height = line.top + tail.size().height;
        Some(Cut { tail: Some((tail, start, at)), link, link_at, height })
    }
}

/// The ranges of `marked` as they are in the text from byte `start` on,
/// without those that end before it.
pub(super) fn shifted<T: Clone>(
    marked: &[(std::ops::Range<usize>, T)],
    start: usize,
) -> Vec<(std::ops::Range<usize>, T)> {
    marked
        .iter()
        .filter(|(range, _)| range.end > start)
        .map(|(range, mark)| (range.start.saturating_sub(start)..range.end - start, mark.clone()))
        .collect()
}
