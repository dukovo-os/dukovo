// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a list draws (sections 13.1, 19.3 and 35.4).
//!
//! In a window whose lists have layers, a list draws its rows, a screen
//! around the view, into a scroll layer of its own in the content's
//! pixels; each section header among them and its scroll bar's thumb get
//! layers that follow the scroll, and only the bar's track is drawn in the
//! window's scene. The render thread then moves the scroll, the headers
//! and the thumb at each frame: the header of the section at the top holds
//! the top until the next header pushes it away, and that one holds it
//! after, so a coast across sections goes on while the UI thread is busy.
//! Elsewhere, as under an overlay, the list draws everything into the
//! window's scene at the scroll the UI thread knows.

use std::sync::Arc;

use dukui_render::geometry::Transform;
use dukui_render::scene::Scene;
use dukui_tokens::Token;

use crate::controls::look::LookState;
use crate::layout::{Point, Rect, Size, Vector, paint_bar, pixels, record, rows, thumb_layer};
use crate::render::{Follower, Follows, Painter, ScrollLayer, StrokeStyle};
use crate::widget::PaintCx;
use crate::window_tree::paint::Scrolls;

use super::entries::Entry;
use super::selecting::Selecting;
use super::widget::ListWidget;

/// What the number of the ring's layer differs by from that of the list's
/// node, which the frame's layer has.
const RING_LAYER: u64 = 1 << 62;

/// How thick the line under a row is.
const RULE: f64 = 1.0;

/// How far past its place a row may draw, as the ring around a button in it
/// that has the focus does.
const REACH: f64 = 8.0;

impl ListWidget {
    /// Draws everything into the window's scene.
    pub(super) fn paint_flat(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        self.paint_rows(cx, painter, false);
        if let Some(child) = self.pinned
            && let Some(place) = cx.child_place(child)
        {
            paint_header(cx, painter, child, place);
            self.paint_ring(cx, painter, child);
        }
        if let Some(bar) = self.bar() {
            paint_bar(cx, painter, cx.bounds(), &bar, true);
        }
        self.paint_across_bar(cx, painter);
        self.paint_ticks(cx, painter);
        self.paint_highlight(cx, painter);
        self.paint_parts(cx, painter);
        self.paint_own_ring(cx, painter);
        self.paint_frame(cx, painter);
    }

    /// Draws the rows into the list's scroll layer, each header and the
    /// thumb into theirs, and the bar's track into the window's scene.
    pub(super) fn paint_layered(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        layers: &Scrolls,
    ) {
        let bounds = cx.bounds();
        let scale = cx.scale();
        let (top, bottom) = self.recorded(scale);
        let content = record(scale, bounds, self.offset, (top, bottom - top), |layer| {
            self.paint_rows(cx, layer, true);
        });
        let headers = (0..self.row_children(cx))
            .filter(|child| matches!(self.shown[*child], Entry::Header(_)))
            .filter_map(|child| self.header_layer(cx, child))
            .collect();
        let thumb = self.bar().map(|bar| {
            paint_bar(cx, painter, bounds, &bar, false);
            thumb_layer(cx, &bar)
        });
        self.paint_parts(cx, painter);
        let height = bounds.height() - self.wide.track;
        layers.push(ScrollLayer {
            serial: cx.serial(),
            at: (bounds.left() * scale, bounds.top() * scale),
            size: (pixels(bounds.width() * scale), pixels(height * scale)),
            content: Arc::new(content),
            length: rows(self.entries.total() * scale),
            recorded: rows(top * scale)..rows(bottom * scale),
            going: self.coasting.going(scale),
            scroll: self.coasting.change(self.offset, scale),
            offset: self.offset * scale,
            headers,
            thumb,
            marks: self.tick_layers(cx),
            index: self.index_layer(cx),
        });
        self.paint_across_bar(cx, painter);
        self.paint_own_ring(cx, painter);
        self.paint_frame(cx, painter);
    }

    /// Draws the selection's ground, the rows, and the keyboard's row's
    /// ring: but the pinned header, and in a scroll layer (`layered`) every
    /// header, which have layers or are drawn over the rows.
    fn paint_rows(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, layered: bool) {
        self.paint_rules(cx, painter);
        let grounds = self.source.selecting().grounds();
        let selected = |child: usize| match (&self.snapshot, self.shown.get(child)) {
            (Some(snapshot), Some(Entry::Item(index))) => {
                grounds && self.source.selected(snapshot, *index)
            }
            _ => false,
        };
        for child in 0..self.shown.len().min(cx.len()) {
            let Some(place) = self.ground_of(cx, child) else { continue };
            let hovered = self.hovered.filter(|(entry, _)| self.shown.get(child) == Some(entry));
            let state = LookState {
                selected: selected(child),
                hovered: hovered.is_some(),
                ..LookState::default()
            };
            let place = match hovered {
                Some((Entry::Item(row), cell)) => self.cell_place(place, row, cell),
                _ => place,
            };
            cx.item(painter, state, place);
        }
        let apart = |child: usize| {
            Some(child) == self.pinned
                || (layered && matches!(self.shown.get(child), Some(Entry::Header(_))))
        };
        // The layer has the rows that scroll into view, and the window's
        // scene those in view.
        let view = cx.bounds().outset(REACH);
        let cells = self.source.grid().is_some();
        let rows: Vec<(usize, Rect)> = (0..self.row_children(cx))
            .filter(|child| !apart(*child))
            .filter_map(|child| Some((child, cx.child_place(child)?)))
            .filter(|(_, place)| layered || place.intersect(&view).is_some())
            .collect();
        if cells {
            rows.iter().for_each(|(child, _)| cx.cast_shadows_in(*child, painter));
        }
        let across = self.rows_across(cx);
        self.in_rows(cx, painter, |painter| {
            for (child, place) in rows {
                if cells {
                    // Each cell of a grid's row repeats what it holds by itself.
                    cx.paint_child_of_item(child, selected(child), painter);
                } else if self.look.wide {
                    // Of a row wider than the view only what shows is drawn.
                    let seen = Rect::new(
                        Point::new(across.left(), place.top()),
                        Size::new(across.width(), place.height()),
                    );
                    cx.repeat_part_of_item(child, selected(child), seen, painter);
                } else {
                    cx.repeat_child_of_item(child, selected(child), painter);
                }
                self.paint_checks(cx, painter, child, place);
            }
        });
        if let Some(entry) = self.keyboard_entry()
            && let Some(child) = self.child_of(entry)
            && !apart(child)
        {
            self.paint_ring(cx, painter, child);
        }
    }

    /// Draws the line under each row that `.ruled` asks for, beneath the
    /// ground of a row that is selected.
    fn paint_rules(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        if !self.look.ruled || self.sideways.on {
            return;
        }
        let color = cx.color(Token::Border);
        let rows = self.shown.iter().take(cx.len()).enumerate();
        for (child, _) in rows.filter(|(_, entry)| matches!(entry, Entry::Item(_))) {
            let Some(place) = self.ground_of(cx, child) else { continue };
            let bottom = place.bottom() - self.whole.gap;
            let line =
                Rect::new(Point::new(place.left(), bottom - RULE), Size::new(place.width(), RULE));
            painter.fill(&line, color);
        }
    }

    /// Draws the ring of a collection that has the keyboard while none of
    /// its rows does, inside its edges, where rows and the edges of a
    /// window are close to it. Else the window draws it around the list.
    fn paint_own_ring(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let Selecting { frame, marked, .. } = self.source.selecting();
        if !frame || marked || !cx.ringed() || self.keyboard_entry().is_some() {
            return;
        }
        let bounds = cx.bounds();
        let color = cx.color_named("focus");
        let area = (cx.serial() ^ RING_LAYER, bounds);
        cx.paint_over(painter, area, |painter| {
            painter.stroke(&bounds.inset(1.0), color, &StrokeStyle::new(2.0));
        });
    }

    /// Draws the keyboard's ring around `child`, while the list shows it.
    fn paint_ring(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, child: usize) {
        if cx.ringed()
            && self.keyboard_entry().is_some_and(|entry| self.child_of(entry) == Some(child))
            && let Some(place) = self.ground_of(cx, child)
        {
            let ring = match (self.keyboard_entry(), self.focused_cell()) {
                (Some(Entry::Item(row)), Some(cell)) => self.cell_place(place, row, cell),
                _ => place,
            };
            let ring = ring.inset(1.0);
            painter.stroke(&ring, cx.color_named("focus"), &StrokeStyle::new(2.0));
        }
    }

    /// How many of the list's children are rows or headers, or what shows
    /// in place of them: the rest are the parts after them.
    fn row_children(&self, cx: &PaintCx<'_>) -> usize {
        if self.entries.len() == 0 { cx.len() } else { self.shown.len().min(cx.len()) }
    }

    /// The content's logical rows the scroll layer holds, on whole device
    /// pixels: the run of described entries, one after another, around the
    /// view's top, or the longest run while the view's top is not
    /// described yet. An entry described apart from them, as the cursor's
    /// row or a far section's header, is left out, so that the render
    /// thread never takes the rows between for drawn ones.
    fn recorded(&self, scale: f64) -> (f64, f64) {
        let mut described: Vec<usize> =
            self.shown.iter().filter_map(|entry| self.entries.index_of(*entry)).collect();
        described.sort_unstable();
        let top = self.entries.at(self.offset.max(0.0));
        let runs = || described.chunk_by(|one, next| *next == one + 1);
        let band = runs()
            .find(|run| run.first() <= Some(&top) && run.last() >= Some(&top))
            .or_else(|| runs().max_by_key(|run| run.len()));
        let (top, bottom) = match band {
            Some([first, .., last] | [first @ last]) => {
                let bottom = self.entries.top(*last) + self.entries.height(*last);
                // The room before the first entry and behind the last is
                // drawn with them: a view of it would wait for its rows
                // else.
                let top = if *first == 0 { 0.0 } else { self.entries.top(*first) };
                let is_last = *last + 1 == self.entries.len();
                (top, if is_last { self.entries.total() } else { bottom })
            }
            _ => (self.offset, self.offset),
        };
        ((top * scale).floor() / scale, (bottom * scale).ceil() / scale)
    }

    /// The layer of the header `child`, which the render thread keeps at
    /// the top while its section holds the view's top, and else where the
    /// header is among the rows.
    fn header_layer(&self, cx: &PaintCx<'_>, child: usize) -> Option<Follower> {
        let place = cx.child_place(child)?;
        let at = self.entries.index_of(*self.shown.get(child)?)?;
        let scale = cx.scale();
        let mut scene = Scene::new(scale);
        {
            let mut layer = Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), place.size));
            let shift = Vector::new(-place.left(), -place.top());
            layer.transform(Transform::translate(shift), |layer| {
                paint_header(cx, layer, child, place);
                self.paint_ring(cx, layer, child);
            });
        }
        let start = self.entries.top(at) * scale;
        let end = self.entries.next_header_top(at).unwrap_or(self.entries.bottom()) * scale;
        Some(Follower {
            scene: Arc::new(scene),
            size: (pixels(place.width() * scale), pixels(place.height() * scale)),
            x: (place.left() - cx.bounds().left()) * scale,
            follows: Follows::Pinned { start, end },
        })
    }
}

/// Draws a header over an opaque ground, so the rows scroll under it
/// where it is pinned.
fn paint_header(cx: &PaintCx<'_>, painter: &mut Painter<'_>, child: usize, place: Rect) {
    painter.fill(&place, cx.color(Token::Background));
    cx.paint_child(child, painter);
}
