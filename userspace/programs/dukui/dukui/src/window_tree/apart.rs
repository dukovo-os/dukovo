// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A view drawn apart from any window: a picture of it, or the pages it is
//! printed on (section 20.9 of the design).
//!
//! It is laid out and painted by the window's own passes, so it looks as it
//! does in a window. Two things are a page's own. While a view is painted
//! for paper, each element says what it is to who has the page read aloud
//! ([`told`]), as the accessibility tree says it of a window. And
//! [`Apart::cut`] finds where a view longer than a page may be parted:
//! between its elements, never through a line of text, and through a row of
//! elements side by side only where it is higher than a page.

use std::ops::Range;
use std::rc::Rc;

use dukui_render::geometry::{Point, Size};
use dukui_render::paper::Tag;

use super::env::Env;
use super::{WindowTree, pass};
use crate::access::{self, Role};
use crate::element::Node;
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{AccessCx, Constraints, Length};

/// How much of what follows a heading stays on its page, in logical pixels:
/// two lines of text.
const AFTER_HEADING: f64 = 48.0;

/// A text of so many lines or fewer is not parted, and a longer one keeps
/// as many less one on each side of where it is.
const KEPT_LINES: usize = 3;

/// A view laid out apart from any window.
pub(crate) struct Apart {
    tree: WindowTree,
    size: Size,
}

impl Apart {
    /// `view` laid out by `env` at the size it takes within `limits`.
    pub(crate) fn new(env: Env, view: &Rc<Node>, limits: Constraints) -> Apart {
        let mut tree = WindowTree::new(env);
        tree.show(view);
        let size = tree.natural_size(limits);
        tree.layout(size);
        Apart { tree, size }
    }

    /// The first of its pictures that was missing as it was painted, by its
    /// name, where its pictures are read at once.
    pub(crate) fn missing(&self) -> Option<String> {
        self.tree.env.pictures.missing()
    }

    /// The size it is laid out in.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// How wide it would have to be for everything in it to have the room it
    /// wants across.
    pub(crate) fn wanted_width(&self) -> f64 {
        fn widest(node: &Retained) -> f64 {
            let least = node.modifiers.min_width.unwrap_or(0.0);
            let asked = match node.modifiers.width {
                Length::Fixed(width) => width.max(least),
                _ => least,
            };
            // A length of its own is held to the room there is, so what it
            // wants of its room says nothing of it.
            let wanted = pass::overflow(node).map_or(asked, |wanted| wanted.width.max(asked));
            let over = wanted - node.place.width();
            let children = node.children.iter().filter(|child| child.laid.placed).map(widest);
            children.fold(over, f64::max)
        }
        self.size.width + self.tree.root.as_ref().map_or(0.0, widest).max(0.0)
    }

    /// Draws it with its corner at `at`.
    pub(crate) fn paint(&self, at: Point, painter: &mut Painter<'_>) {
        self.tree.paint_at(at, painter);
    }

    /// Where each page of `height` begins, from the top.
    pub(crate) fn cut(&self, height: f64) -> Vec<f64> {
        let mut whole = Vec::new();
        if let Some(root) = &self.tree.root {
            gather(&self.tree.env, root, height, &mut whole);
        }
        cut(self.size.height, height, &whole)
    }
}

/// Where the pages of `height` of something `long` high begin, so that none
/// of `whole` is parted that a page has room for.
fn cut(long: f64, height: f64, whole: &[Range<f64>]) -> Vec<f64> {
    let mut starts = vec![0.0];
    let mut start = 0.0;
    // A hair more than a page is a rounding of its size.
    while long - start > height + 0.01 {
        let mut end = start + height;
        // Each move up may bring the edge into another that reaches it.
        while let Some(parted) = whole
            .iter()
            .filter(|range| range.start < end - 0.01 && end < range.end - 0.01)
            .map(|range| range.start)
            .min_by(f64::total_cmp)
        {
            end = parted;
        }
        if end <= start + 0.01 {
            // What begins the page is higher than it, so it is parted.
            end = start + height;
        }
        starts.push(end);
        start = end;
    }
    starts
}

/// Adds the stretches of `node` that stay whole on pages of `height`.
fn gather(env: &Env, node: &Retained, height: f64, whole: &mut Vec<Range<f64>>) {
    let place = node.place.top()..node.place.bottom();
    let fits = node.place.height() <= height;
    if fits && (node.modifiers.keep_together || node.modifiers.border.is_some()) {
        whole.push(place);
        return;
    }
    let written = written(env, node);
    if written.heading_level().is_some() {
        whole.push(place.start..(place.end + AFTER_HEADING).min(place.start + height));
        return;
    }
    let lines = written.text_runs();
    if !lines.is_empty() {
        gather_lines(lines, whole);
        return;
    }
    let placed: Vec<&Retained> = node.children.iter().filter(|child| child.laid.placed).collect();
    // A text to read is blocks one under the other, and a chart, whose parts
    // are its values, stays whole where it can.
    let is_text = written.role() == Some(Role::Document);
    if is_text || (!fits && placed.is_empty()) {
        gather_parts(written.part_nodes(), height, whole);
    } else if fits && (placed.is_empty() || side_by_side(&placed)) {
        whole.push(place);
        return;
    }
    for child in placed {
        gather(env, child, height, whole);
    }
}

/// Adds the stretches of what a widget draws itself that stay whole on pages
/// of `height`, by the parts that it tells a screen reader of.
fn gather_parts(parts: &[access::PartNode], height: f64, whole: &mut Vec<Range<f64>>) {
    for part in parts {
        let place = part.rect.top()..part.rect.bottom();
        let (lines, inner) = (part.node.text_runs(), part.node.part_nodes());
        if part.node.heading_level().is_some() {
            whole.push(place.start..(place.end + AFTER_HEADING).min(place.start + height));
        } else if part.node.role() == Some(Role::Row) || (lines.is_empty() && inner.is_empty()) {
            whole.push(place);
        } else {
            gather_lines(lines, whole);
            gather_parts(inner, height, whole);
            // The name or the edge above its first line stays with that.
            let first = lines.first().map(|line| line.rect.bottom());
            let first = first.or_else(|| Some(inner.first()?.rect.bottom()));
            whole.extend(first.map(|bottom| place.start..bottom));
        }
    }
}

/// Adds the lines of a text, those together that stay so.
fn gather_lines(lines: &[access::TextRun], whole: &mut Vec<Range<f64>>) {
    let span = |lines: &[access::TextRun]| {
        let top = lines.iter().map(|line| line.rect.top()).fold(f64::INFINITY, f64::min);
        let bottom = lines.iter().map(|line| line.rect.bottom()).fold(top, f64::max);
        top..bottom
    };
    if lines.len() <= KEPT_LINES {
        whole.push(span(lines));
        return;
    }
    let ends = KEPT_LINES - 1;
    whole.push(span(&lines[..ends]));
    whole.push(span(&lines[lines.len() - ends..]));
    whole.extend(lines.iter().map(|line| span(std::slice::from_ref(line))));
}

/// Whether some of `nodes` stand beside each other, as those of a row do.
fn side_by_side(nodes: &[&Retained]) -> bool {
    nodes.windows(2).any(|pair| {
        let (first, second) = (pair[0].place, pair[1].place);
        first.intersect(&second).is_none()
            && first.top() < second.bottom() - 0.5
            && second.top() < first.bottom() - 0.5
    })
}

/// What `node` tells a screen reader of itself.
fn written(env: &Env, node: &Retained) -> access::Node {
    let mut written = access::Node::default();
    if let Some(widget) = &node.state {
        let cx = AccessCx { bounds: node.content, keymap: env.keymap.clone(), menu: false };
        widget.accessibility(&cx, &mut written);
    }
    if let Some(name) = &node.modifiers.accessible_name {
        written.set_name(name.clone());
    }
    if let Some(level) = node.modifiers.heading_level {
        written.set_heading_level(level);
    }
    written
}

/// Paints `node` with `paint`. On paper it says what it draws, and leaves
/// out what is not in view, so a page has nothing of the others.
pub(super) fn told(
    env: &Env,
    node: &Retained,
    painter: &mut Painter<'_>,
    paint: impl FnOnce(&mut Painter<'_>),
) {
    if !painter.for_paper() {
        return paint(painter);
    }
    // What has no size draws nothing of its own and is no part of what the page
    // says. But a picture that is missing may have none, and is to be known.
    let place = &node.place;
    let has_size = place.size.width > 0.0 && place.size.height > 0.0;
    let place = if has_size { *place } else { place.outset(0.01) };
    if node.transform.is_none() && place.intersect(&painter.visible()).is_none() {
        return;
    }
    match tag(env, node).filter(|_| has_size) {
        Some(tag) => painter.tagged(tag, Some(node.serial), paint),
        None => paint(painter),
    }
}

/// What `node` is on a page, if it is anything by itself.
fn tag(env: &Env, node: &Retained) -> Option<Tag> {
    let mut written = written(env, node);
    if let Some(level) = written.heading_level() {
        return Some(Tag::Heading(level));
    }
    // A text to read says of each of its blocks what it is.
    if written.role() == Some(Role::Document) {
        return None;
    }
    let parts = written.take_part_nodes();
    if !parts.is_empty() {
        let words = written.name().into_iter().cloned().collect::<Vec<Text>>();
        let of_parts = parts.iter().filter_map(|part| part.node.name()).cloned();
        let words: Vec<String> =
            words.into_iter().chain(of_parts).map(|words| env.text(&words)).collect();
        return Some(Tag::Figure(words.join("; ").into()));
    }
    let tag = match written.role()? {
        Role::Label | Role::Status => Tag::Paragraph,
        Role::List | Role::Tree => Tag::List,
        Role::ListItem | Role::TreeItem => Tag::Item,
        Role::Table | Role::Grid => Tag::Table,
        Role::Row => Tag::Row,
        Role::ColumnHeader => Tag::ColumnHeader,
        Role::RowHeader | Role::Cell | Role::GridCell => Tag::Cell,
        Role::Separator => Tag::Artifact,
        Role::Image | Role::Chart | Role::Canvas | Role::Meter | Role::ProgressBar => {
            let words = [written.name(), written.value_text(), written.description()];
            let words: Vec<String> =
                words.into_iter().flatten().map(|words| env.text(words)).collect();
            Tag::Figure(words.join(", ").into())
        }
        _ => return None,
    };
    Some(tag)
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn what_fits_a_page_is_not_parted_and_what_does_not_is() {
        let lines: Vec<_> = (0..10).map(|n| f64::from(n) * 30.0..f64::from(n + 1) * 30.0).collect();
        assert_eq!(cut(300.0, 100.0, &lines), [0.0, 90.0, 180.0, 270.0]);
        assert_eq!(cut(100.0, 100.0, &lines), [0.0]);
        let high = std::slice::from_ref(&(0.0..250.0));
        assert_eq!(cut(250.0, 100.0, high), [0.0, 100.0, 200.0]);
    }

    #[test]
    fn a_page_that_ends_in_two_things_ends_before_the_first() {
        let together = [50.0..95.0, 90.0..130.0];
        assert_eq!(cut(150.0, 100.0, &together), [0.0, 50.0]);
    }
}
