// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where each window lies in the room, and which lies over which.
//!
//! The first window is in the middle of the room, the next each a step
//! down and to the right of the one before, and a dialog in the middle of
//! its window. A modal dialog is fastened under its window's title bar,
//! and a popup goes where its placement says, on the room as its screen:
//! all as windowd has them.

use dukui_platform::{Area, Event, Placement, Role, Size, WindowId};
use window_frame::{Bar, Layout, Margins, Rect, Shape};

use super::{Server, pair, size_of};
use crate::desk::Placed;

/// How far each window is from the one before it, in points.
const STEP: i32 = 32;

/// How much of a window's title bar stays in the room, in points.
const KEPT: i32 = 64;

/// `rect` as the platform writes a rectangle that may begin anywhere.
pub(super) fn area(rect: Rect) -> Area {
    let side = |length: i32| length.max(0).unsigned_abs();
    Area { x: rect.x, y: rect.y, width: side(rect.w), height: side(rect.h) }
}

impl Server {
    /// The room in points.
    pub(super) fn room_rect(&self) -> Rect {
        let (width, height) = pair(self.room);
        Rect::new(0, 0, width, height)
    }

    /// The size of a window that asks for `size` and is not the first: its
    /// frame is no larger than the room, which nothing makes larger for it.
    pub(super) fn inside(&self, shape: Shape, size: Size) -> Size {
        let frame = Margins::of(&self.dressing.theme, shape, Bar::Full).around((0, 0));
        let (room, size) = (pair(self.room), pair(size));
        size_of((size.0.min(room.0 - frame.0), size.1.min(room.1 - frame.1)))
    }

    /// Puts a window of its own where it opens: all of it in the room, if it
    /// fits.
    pub(super) fn put(&mut self, id: WindowId) {
        let theme = &self.dressing.theme;
        let Some(window) = self.windows.get(&id) else { return };
        if window.shape != Shape::Normal {
            return;
        }
        let around = |shape, size| Margins::of(theme, shape, Bar::Full).around(pair(size));
        let (width, height) = around(Shape::Normal, window.size);
        let middle =
            |over: Rect| (over.x + (over.w - width) / 2, over.y + (over.h - height).max(0) / 2);
        let last = self.order.iter().rev().filter(|other| **other != id).find_map(|other| {
            self.windows.get(other).filter(|window| window.shape == Shape::Normal)
        });
        let at = match (window.role, last) {
            (Role::Dialog { parent, .. }, _) if self.windows.contains_key(&parent) => {
                let parent = &self.windows[&parent];
                let (width, height) = around(parent.shape, parent.size);
                middle(Rect::new(parent.at.0, parent.at.1, width, height))
            }
            (Role::Toplevel, Some(last)) if self.main != Some(id) => {
                (last.at.0 + STEP, last.at.1 + STEP)
            }
            _ => middle(self.room_rect()),
        };
        let room = pair(self.room);
        let within = |at: i32, side: i32, room: i32| match room - side {
            spare if spare >= 0 => at.clamp(0, spare),
            _ => at,
        };
        let at = (within(at.0, width, room.0), within(at.1, height, room.1));
        let at = self.kept(at, width);
        self.windows.entry(id).and_modify(|window| window.at = at);
    }

    /// The nearest place to `at` for a frame `width` wide where a part of
    /// its title bar stays in the room.
    pub(super) fn kept(&self, (x, y): (i32, i32), width: i32) -> (i32, i32) {
        let (room_width, room_height) = pair(self.room);
        let bar = self.dressing.theme.bar;
        let x = x.min(room_width - KEPT).max(KEPT - width);
        (x, y.min(room_height - bar).max(0))
    }

    /// Places the popup as `placement` says and tells the app where it
    /// went, and its size when that is another.
    pub(super) fn place_popup(&mut self, id: WindowId, placement: &Placement) {
        let Some(parent) = self.windows.get(&id).and_then(super::Window::parent) else { return };
        let surface = self.surface(parent);
        let points = |pixels: i32| (f64::from(pixels) / self.zoom.number()).round() as i32;
        let screen = Area {
            x: -points(surface.x),
            y: -points(surface.y),
            width: self.room.width,
            height: self.room.height,
        };
        let rect = placement.place(screen);
        let size = size_of((
            i32::try_from(rect.width).unwrap_or(i32::MAX),
            i32::try_from(rect.height).unwrap_or(i32::MAX),
        ));
        let Some(window) = self.windows.get_mut(&id) else { return };
        let sized = !window.configured || window.size != size;
        (window.at, window.size) = ((rect.x, rect.y), size);
        self.events.push(Event::Placed { window: id, rect });
        if sized {
            self.configure(id);
        }
    }

    /// The parts of the window in the picture's pixels, from its corner:
    /// around what the app drew of it last, so that the frame and what is
    /// in it are always of one size.
    pub fn layout(&self, id: WindowId) -> Layout {
        let window = &self.windows[&id];
        let size = match &window.content {
            Some(content) => (content.all().w, content.all().h),
            None => self.zoom.size(pair(window.size)),
        };
        Layout::of(&self.dressing.themed, size, window.shape, Bar::Full, None)
    }

    /// Where the window's corner is in the picture, in pixels.
    pub fn corner(&self, id: WindowId) -> (i32, i32) {
        let window = &self.windows[&id];
        let at = (self.zoom.pixels(window.at.0), self.zoom.pixels(window.at.1));
        let parent = window.parent().filter(|parent| self.windows.contains_key(parent));
        match parent {
            // A window's parent opened before it, so this ends.
            Some(parent) if window.popup() => {
                let surface = self.surface(parent);
                (surface.x + at.0, surface.y + at.1)
            }
            Some(parent) if window.shape == Shape::Attached => {
                let (corner, content) = (self.corner(parent), self.layout(parent).content);
                let size = self.layout(id).frame;
                let (width, height) = self.room_pixels();
                let kept = |at: i32, room: i32, taken: i32| at.min(room - taken.min(room)).max(0);
                let x = corner.0 + content.x + (content.w - size.w) / 2;
                (kept(x, width, size.w), kept(corner.1 + content.y, height, size.h))
            }
            _ => at,
        }
    }

    /// Where what the app draws of the window is in the picture, in pixels.
    pub fn surface(&self, id: WindowId) -> Rect {
        let (x, y) = self.corner(id);
        self.layout(id).surface.moved(x, y)
    }

    /// The windows that show, from back to front: each window of its own,
    /// with the modal dialogs fastened to it after it, and then the popups.
    /// One the app has drawn nothing of does not show yet.
    pub fn stack(&self) -> Vec<WindowId> {
        let shows = |id: &WindowId| self.windows[id].content.is_some() && !self.hidden(*id);
        let popups = self.windows.iter().filter(|(_, window)| window.popup()).map(|(id, _)| id);
        self.order.iter().chain(popups).copied().filter(|id| shows(id)).collect()
    }

    /// Whether a modal dialog of the window shows, which keeps the person
    /// from it.
    pub fn veiled(&self, id: WindowId) -> bool {
        self.windows
            .values()
            .any(|window| window.modal() && window.parent() == Some(id) && window.content.is_some())
    }

    /// Brings the window forward, with the windows it belongs to and those
    /// that belong to it.
    pub(super) fn raise(&mut self, id: WindowId) {
        let mut holder = id;
        while let Some(parent) = self.windows.get(&holder).and_then(super::Window::parent) {
            holder = parent;
        }
        // Minimized is the window a dialog is of, never the dialog.
        self.windows.entry(holder).and_modify(|window| window.minimized = false);
        for raised in [holder, id] {
            self.order.retain(|window| *window != raised);
            self.order.push(raised);
        }
        self.front = Some(id);
        self.sort();
        self.refocus();
        self.moved();
    }

    /// Puts the windows in their order: those kept above the others last,
    /// and the dialogs of each right after it.
    pub(super) fn sort(&mut self) {
        let windows = &self.windows;
        self.order.sort_by_key(|id| windows[id].above);
        let mut sorted = Vec::with_capacity(self.order.len());
        let own = |id: &&WindowId| {
            windows[*id].parent().is_none_or(|parent| !windows.contains_key(&parent))
        };
        for id in self.order.iter().filter(own) {
            self.sort_into(*id, &mut sorted);
        }
        self.order = sorted;
    }

    /// Adds `id` to `sorted`, and its dialogs after it in their order.
    fn sort_into(&self, id: WindowId, sorted: &mut Vec<WindowId>) {
        sorted.push(id);
        for dialog in self.order.iter().filter(|other| self.windows[*other].parent() == Some(id)) {
            self.sort_into(*dialog, sorted);
        }
    }

    /// The windows that show, as the desk is told them.
    pub(super) fn placed(&self) -> Vec<Placed> {
        let placed = |id: WindowId| {
            let window = &self.windows[&id];
            Placed {
                window: id,
                parent: window.parent(),
                title: if window.popup() { String::new() } else { window.title.clone() },
                area: area(self.surface(id)),
                keyboard: self.keys == Some(id),
            }
        };
        self.stack().into_iter().map(placed).collect()
    }
}
