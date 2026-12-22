// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The children a list keeps after its rows (`parts`): which the window
//! host builds with the rows, and the list's layout places.
//!
//! They give the reader a menu of the marks and a list of links to the
//! sections, and draw the strip's names and the thumb's label. They hold
//! no rows, so every use of the rows' children counts only the first
//! `shown.len()`.

use std::rc::Rc;

use crate::Text;
use crate::access::Role;
use crate::controls::text;
use crate::element::{Element, IntoElement, Node};
use crate::i18n::Translations;
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::widget::{Constraints, LayoutCx, PaintCx};
use crate::window_tree::env::Direction;

use super::super::index::{first_of, short};
use super::super::widget::ListWidget;
use super::Aids;
use super::mark::MarkKind;
use super::parts::{Arrangement, Jump, Part, Pick, group, label, pick};

/// The gap between the thumb's label and the bar, in logical pixels.
const LABEL_GAP: f64 = 6.0;

/// What a kind of mark is called when counted, and where it ranks.
const COUNTED: [(u8, &str); 4] = [
    (4, "dukui-list-marks-errors"),
    (3, "dukui-list-marks-warnings"),
    (2, "dukui-list-marks-changes"),
    (1, "dukui-list-marks-matches"),
];

impl ListWidget {
    /// Takes the marks and the sections' names the host read with the
    /// items.
    pub(crate) fn take_aids(&mut self, aids: &Aids) {
        self.marks.given.clone_from(&aids.marks);
        self.find_marked(false);
        self.index.strip.names.clone_from(&aids.names);
    }

    /// Whether the list has marks or an index to give parts. The parts
    /// the host builds for a list not yet shown hold the cell of a widget
    /// that is dropped, so the shown widget has them built again.
    pub(crate) fn has_aids(&self) -> bool {
        !self.marks.given.is_empty() || !self.index.strip.names.is_empty()
    }

    /// The parts that follow the rows now, in the order the list lays
    /// them out: the marks' menu, the index's links, the thumb's label.
    pub(crate) fn accessories(&self, translations: &Translations) -> Vec<Rc<Node>> {
        if self.index.zoom.out {
            return Vec::new();
        }
        let parts = [self.marks_menu(), self.index_links(translations), self.thumb_label()];
        parts.into_iter().flatten().collect()
    }

    /// The reader's menu of the scroll bar: how many marks of each kind,
    /// each a place to go to, and each named place.
    fn marks_menu(&self) -> Option<Rc<Node>> {
        let mut placed = self.placed_marks();
        placed.sort_by(|(_, one), (_, other)| one.total_cmp(other));
        let given = &self.marks.given;
        let jumps = &self.marks.jumps;
        let mut items = Vec::new();
        let mut add = |name: Text, at: usize| {
            let item = Pick {
                role: Role::MenuItem,
                name,
                jump: Jump::Mark(at),
                jumps: Rc::clone(jumps),
                act: given[at].act.clone(),
            };
            items.push(pick(item, items.len(), None));
        };
        for (rank, message) in COUNTED {
            let of_kind = || placed.iter().filter(|(at, _)| given[*at].kind.rank() == rank);
            if let Some((first, _)) = of_kind().next() {
                add(Text::message(message).arg("count", of_kind().count()), *first);
            }
        }
        for (at, _) in &placed {
            if let MarkKind::Label(name) = &given[*at].kind {
                add(name.clone(), *at);
            }
        }
        if items.is_empty() {
            return None;
        }
        let name = Text::message("dukui-list-marks-menu");
        Some(group(Part::Menu, Role::Menu, name, Arrangement::Stacked, items))
    }

    /// The reader's list of links to the sections, which draws the strip's
    /// names.
    fn index_links(&self, translations: &Translations) -> Option<Rc<Node>> {
        let (names, slots) = (&self.index.strip.names, self.strip_slots());
        if !self.has_index() || slots == 0 {
            return None;
        }
        self.index.strip.built.set(slots);
        let links = (0..slots).map(|slot| {
            let first = first_of(slot, names.len(), slots);
            let link = Pick {
                role: Role::Link,
                name: names[first].clone(),
                jump: Jump::Section(first),
                jumps: Rc::clone(&self.marks.jumps),
                act: None,
            };
            let shown = short(&translations.format(&names[first]));
            let drawn: Element<()> = text(Text::from(shown)).caption().into_element();
            pick(link, slot, Some(drawn.node))
        });
        let name = Text::message("dukui-list-index");
        Some(group(Part::Strip, Role::List, name, Arrangement::Slots, links.collect()))
    }

    /// The label of the place the dragged thumb is at.
    fn thumb_label(&self) -> Option<Rc<Node>> {
        let words = self.marks.label.clone()?;
        let shown: Element<()> = text(words).caption().into_element();
        Some(label(shown.node))
    }

    /// Places the parts after the rows, and has the host build them again
    /// when the strip's slots changed with the list's height. The pass
    /// mirrors the places of a right-to-left window, so the parts are
    /// placed as in a left-to-right one.
    pub(crate) fn place_parts(&mut self, cx: &mut LayoutCx<'_>) {
        let bounds = Rect::new(Point::new(0.0, 0.0), self.viewport);
        for child in self.shown.len()..cx.len() {
            let Some(part) = cx.data(child).and_then(|data| data.downcast_ref::<Part>()).copied()
            else {
                continue;
            };
            let room = match part {
                Part::Menu => self.menu_rect(bounds),
                Part::Strip => self.strip_rect(bounds, Direction::LeftToRight),
                Part::Label => Rect::new(Point::new(0.0, 0.0), bounds.size),
            };
            // The label is as big as its words, within the list.
            let limits = match part {
                Part::Label => Constraints::loose(room.size),
                Part::Menu | Part::Strip => Constraints::tight(room.size),
            };
            let size = cx.measure(child, limits);
            let origin = match part {
                Part::Label => self.label_origin(bounds, size),
                _ => room.origin,
            };
            cx.place(child, origin, size);
        }
        if self.has_index() && self.strip_slots() != self.index.strip.built.get() {
            self.restate = true;
        }
    }

    /// Where the reader's menu of the marks is, as in a left-to-right
    /// window: over the bar's track.
    fn menu_rect(&self, bounds: Rect) -> Rect {
        match self.bar() {
            Some(bar) => bar.track(bounds, Direction::LeftToRight),
            None => Rect::new(bounds.origin, Size::new(0.0, bounds.height())),
        }
    }

    /// Where the thumb's label of `size` is, as in a left-to-right window:
    /// beside the thumb, toward the rows, kept in the view.
    fn label_origin(&self, bounds: Rect, size: Size) -> Point {
        let Some(bar) = self.bar() else { return bounds.origin };
        let track = bar.track(bounds, Direction::LeftToRight);
        let thumb = bar.thumb_rect(track);
        let center = thumb.top() + thumb.height() / 2.0;
        let last = (bounds.height() - size.height).max(0.0);
        Point::new(
            track.left() - LABEL_GAP - size.width,
            (center - size.height / 2.0).clamp(0.0, last),
        )
    }

    /// Draws the parts that have something to show: the strip's names and
    /// the thumb's label.
    pub(crate) fn paint_parts(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        for child in self.shown.len().min(cx.len())..cx.len() {
            cx.paint_child(child, painter);
        }
    }

    /// Does what the reader's menu or list of links, or a press on the
    /// strip, left for the list: scrolls to the place it picked.
    pub(crate) fn take_jump(&mut self) {
        match self.marks.jumps.take() {
            Some(Jump::Mark(at)) => {
                self.scroll_to_mark(at);
            }
            Some(Jump::Section(section)) => self.scroll_to_section(section),
            None => {}
        }
    }
}
