// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip of the sections' short names at the list's end edge (section
//! 13.1): its place, its highlight, and what a press or a drag along it
//! does.
//!
//! The strip's names are the texts of its links, which are children of the
//! list placed along the strip (`marks::parts`); the highlight is a layer
//! the render thread moves to the slot of the section in view, so it
//! follows a coast. A press or a drag along the strip scrolls the list so
//! the header of the section under the pointer is at its top.

use std::sync::Arc;

use dukui_render::layer::Section;
use dukui_tokens::Token;

use crate::layout::{Point, Rect, RoundedRect, Size};
use crate::render::{Follower, Follows, Painter};
use crate::widget::{EventCx, Handled, PaintCx, PointerButton, PointerEvent, PointerPhase};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::marks::{Look, Scenes};
use super::super::widget::ListWidget;
use super::slots::{first_of, slot_at, slot_count, slot_of};
use crate::layout::pixels;

/// How wide the strip is, in logical pixels.
pub(crate) const INDEX_WIDTH: f64 = 24.0;

/// How much of the accent color the highlight takes.
const HIGHLIGHT_ALPHA: f32 = 0.25;

/// What a list keeps of its index.
#[derive(Default)]
pub(crate) struct Strip {
    /// The sections' names, first to last, as the headers' first texts.
    pub(crate) names: Vec<crate::Text>,
    /// How many slots the links built last were for.
    pub(crate) built: std::cell::Cell<usize>,
    /// Whether the primary button is down on the strip.
    pressing: bool,
    /// The scenes of the highlight.
    scenes: Scenes,
}

impl ListWidget {
    /// Whether the list shows an index of its sections now.
    pub(crate) fn has_index(&self) -> bool {
        self.source.section_index() && !self.index.strip.names.is_empty() && !self.index.zoom.out
    }

    /// The room the strip takes beside the rows.
    pub(crate) fn index_room(&self) -> f64 {
        if self.has_index() { INDEX_WIDTH } else { 0.0 }
    }

    /// How many slots the strip has at the list's height.
    pub(crate) fn strip_slots(&self) -> usize {
        slot_count(self.index.strip.names.len(), self.viewport.height)
    }

    /// Where the strip is in `bounds`, the list's: beside the scroll bar,
    /// at the end edge.
    pub(crate) fn strip_rect(&self, bounds: Rect, direction: Direction) -> Rect {
        let left = match direction {
            Direction::LeftToRight => bounds.right() - self.track - INDEX_WIDTH,
            Direction::RightToLeft => bounds.left() + self.track,
        };
        Rect::new(Point::new(left, bounds.top()), Size::new(INDEX_WIDTH, bounds.height()))
    }

    /// The section the view's top is in.
    fn section_in_view(&self) -> Option<usize> {
        if self.entries.len() == 0 {
            return None;
        }
        match self.entries.entry(self.entries.at(self.offset.max(0.0))) {
            Entry::Header(section) => Some(section),
            Entry::Item(item) => self.entries.section_of(item),
        }
    }

    /// Scrolls so the header of `section` is at the view's top.
    pub(crate) fn scroll_to_section(&mut self, section: usize) {
        let Some(at) = self.entries.index_of(Entry::Header(section)) else { return };
        self.coasting.rested();
        self.offset = self.entries.top(at).clamp(0.0, self.limit);
    }

    /// What the pointer does on the strip, if it is for the strip: a press
    /// scrolls to the section under it, and the pointer then drags along
    /// the strip until it lets go.
    pub(crate) fn index_pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Option<Handled> {
        if !self.has_index() {
            return None;
        }
        let strip = self.strip_rect(Rect::new(Point::new(0.0, 0.0), self.viewport), cx.direction());
        let at = pointer.position();
        match pointer.phase() {
            PointerPhase::Down
                if pointer.button() == Some(PointerButton::Primary) && strip.contains(at) =>
            {
                self.index.strip.pressing = true;
                Some(self.pick_slot(cx, &strip, at.y))
            }
            PointerPhase::Move if self.index.strip.pressing => {
                Some(self.pick_slot(cx, &strip, at.y))
            }
            PointerPhase::Up | PointerPhase::Cancel
                if std::mem::take(&mut self.index.strip.pressing) =>
            {
                Some(Handled::Yes)
            }
            _ => None,
        }
    }

    /// Scrolls to the first section of the slot of `strip` that the height
    /// `y` is in.
    fn pick_slot(&mut self, cx: &mut EventCx<'_>, strip: &Rect, y: f64) -> Handled {
        let sections = self.index.strip.names.len();
        let slots = self.strip_slots();
        if slots > 0 {
            let slot = slot_at(y - strip.top(), strip.height(), slots);
            self.scroll_to_section(first_of(slot, sections, slots));
            cx.relayout();
        }
        Handled::Yes
    }

    /// The highlight as a layer, whose place the render thread sets from
    /// the section the scroll has in view.
    pub(crate) fn index_layer(&self, cx: &PaintCx<'_>) -> Option<Follower> {
        let slots = self.strip_slots();
        if !self.has_index() || slots == 0 {
            return None;
        }
        let strip = self.strip_rect(cx.bounds(), cx.direction());
        let scale = cx.scale();
        let slot_height = strip.height() / slots as f64;
        let sections = self.index.strip.names.len();
        let entered = (0..slots).map(|slot| {
            let first = Entry::Header(first_of(slot, sections, slots));
            let start = self.entries.index_of(first).map_or(0.0, |at| self.entries.top(at));
            Section { start: start * scale, at: (strip.top() + slot as f64 * slot_height) * scale }
        });
        let size = (pixels(strip.width() * scale), pixels(slot_height * scale));
        let color = cx.color(Token::Accent).with_alpha(HIGHLIGHT_ALPHA);
        Some(Follower {
            scene: self.index.strip.scenes.pill(Look { color, size, scale }),
            size,
            x: strip.left() * scale,
            follows: Follows::Index(Arc::from(entered.collect::<Vec<_>>())),
        })
    }

    /// Draws the highlight into the window's scene, where it draws no
    /// layers.
    pub(crate) fn paint_highlight(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let slots = self.strip_slots();
        let (Some(section), true) = (self.section_in_view(), self.has_index() && slots > 0) else {
            return;
        };
        let strip = self.strip_rect(cx.bounds(), cx.direction());
        let slot = slot_of(section, self.index.strip.names.len(), slots);
        let height = strip.height() / slots as f64;
        let rect = Rect::new(
            Point::new(strip.left(), strip.top() + slot as f64 * height),
            Size::new(strip.width(), height),
        );
        let color = cx.color(Token::Accent).with_alpha(HIGHLIGHT_ALPHA);
        painter.fill(&RoundedRect::new(rect, rect.width().min(rect.height()) / 2.0), color);
    }
}
