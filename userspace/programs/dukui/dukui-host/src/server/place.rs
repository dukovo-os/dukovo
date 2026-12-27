// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where each window lies in the room, and which lies over which.
//!
//! The first window is in the middle of the room, the next each a step
//! down and to the right of the one before, and a dialog in the middle of
//! its window. A modal dialog is fastened under its window's title bar,
//! and a popup goes where its placement says, on the room as its screen:
//! all as windowd has them.
//!
//! A room is hardly larger than the app's first window, where a screen has
//! place for several. So where whoever shows the picture makes the room for
//! all of them ([`Input::Most`](crate::Input::Most)), the windows stand side
//! by side, as a person has an app and its inspector.

use dukui_platform::{Area, Around, Event, Placement, Role, Size, WindowId};
use window_frame::{Bar, Layout, Margins, Rect, Shape};

use super::{Server, Window, pair, size_of};
use crate::desk::{News, Placed};

/// How far each window is from the one before it, in points.
const STEP: i32 = 32;

/// How far windows are from each other that stand side by side, in points.
const BETWEEN: i32 = 24;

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

    /// The size of the frame of a window of `size`.
    fn framed(&self, shape: Shape, size: Size) -> (i32, i32) {
        Margins::of(&self.dressing.theme, shape, Bar::Full).around(pair(size))
    }

    /// The size the window has that asks for `asked`: its frame is no larger
    /// than the room. The app's first window makes the room, where nobody
    /// makes it for all of them, and is as large as it asks.
    pub(super) fn within_room(&self, id: WindowId, asked: Size) -> Size {
        let window = &self.windows[&id];
        if self.most.is_none() && self.main == Some(id) {
            return asked;
        }
        let (room, asked) = (pair(self.room), pair(asked));
        let frame = self.framed(window.shape, Size::default());
        let side = |asked: i32, room: i32, frame: i32| asked.min(room - frame);
        window.limits.fit(size_of((side(asked.0, room.0, frame.0), side(asked.1, room.1, frame.1))))
    }

    /// Has the window be as large as the app asks and the room lets it, and
    /// where such a window opens.
    pub(super) fn fit_in(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id) else { return };
        if !window.bare && window.before.is_none() {
            self.have(id, self.within_room(id, window.asked));
            self.put(id);
        }
    }

    /// Has the window be `size` large, and tells the app if that is another.
    fn have(&mut self, id: WindowId, size: Size) {
        let Some(window) = self.windows.get_mut(&id) else { return };
        let another = std::mem::replace(&mut window.size, size) != size;
        if another && window.configured {
            self.configure(id);
        }
    }

    /// Puts a window of its own where it opens: all of it in the room, if it
    /// fits.
    pub(super) fn put(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id) else { return };
        if window.shape != Shape::Normal {
            return;
        }
        if self.most.is_some() && window.role == Role::Toplevel {
            return self.stand();
        }
        let (width, height) = self.framed(Shape::Normal, window.size);
        let middle =
            |over: Rect| (over.x + (over.w - width) / 2, over.y + (over.h - height).max(0) / 2);
        let last = self.order.iter().rev().filter(|other| **other != id).find_map(|other| {
            self.windows.get(other).filter(|window| window.shape == Shape::Normal)
        });
        let at = match (window.role, last) {
            (Role::Dialog { .. }, _) if let Some(parent) = self.holder(id) => {
                let parent = &self.windows[&parent];
                let (width, height) = self.framed(parent.shape, parent.size);
                middle(Rect::new(parent.at.0, parent.at.1, width, height))
            }
            (Role::Toplevel, Some(last)) if self.main != Some(id) => {
                (last.at.0 + STEP, last.at.1 + STEP)
            }
            _ => middle(self.room_rect()),
        };
        let at = self.whole(at, (width, height));
        self.windows.entry(id).and_modify(|window| window.at = at);
    }

    /// The nearest place to `at` where all of a frame of this size is in the
    /// room. Of a larger one the right end of the title bar is, which has the
    /// buttons.
    fn whole(&self, at: (i32, i32), (width, height): (i32, i32)) -> (i32, i32) {
        let room = pair(self.room);
        (at.0.max(0).min(room.0 - width), at.1.min(room.1 - height).max(0))
    }

    /// The windows that stand side by side, in the order they opened.
    fn row(&self) -> impl Iterator<Item = (WindowId, &Window)> {
        let stands = |window: &Window| window.role == Role::Toplevel && !window.bare;
        self.windows.iter().filter(move |(_, window)| stands(window)).map(|(id, it)| (*id, it))
    }

    /// The size of a room with place for each of the app's windows as large
    /// as it asks to be, side by side, and for its dialogs over them.
    pub(super) fn wanted(&self) -> Size {
        let frames = self.row().map(|(_, window)| self.framed(Shape::Normal, window.asked));
        let row = frames.reduce(|row, frame| (row.0 + BETWEEN + frame.0, row.1.max(frame.1)));
        let dialogs = self.windows.values().filter(|it| matches!(it.role, Role::Dialog { .. }));
        let dialogs = dialogs.map(|window| self.framed(window.shape, window.asked));
        size_of(dialogs.fold(row.unwrap_or_default(), |all, dialog| {
            (all.0.max(dialog.0), all.1.max(dialog.1))
        }))
    }

    /// Stands the app's windows side by side, from the left, in the middle of
    /// a room that is made for them. In one too small for that they are
    /// spread over it, each a step lower than the one before, so that some of
    /// every title bar shows. A window that the person moved or sized stays
    /// as it is.
    pub(super) fn stand(&mut self) {
        if self.most.is_none() {
            return;
        }
        let sized = |(id, window): (WindowId, &Window)| {
            let size = self.within_room(id, window.asked);
            (id, size, self.framed(Shape::Normal, size))
        };
        let row: Vec<(WindowId, Size, (i32, i32))> = self.row().map(sized).collect();
        let Some((.., last)) = row.last() else { return };
        let (width, height) = pair(self.room);
        // Where the last begins, from where the first does: as they are
        // wanted, and as the room has it.
        let wanted: i32 = row.iter().rev().skip(1).map(|(.., frame)| frame.0 + BETWEEN).sum();
        let spare = (width - last.0).max(0);
        let edge = if wanted <= spare { (spare - wanted) / 2 } else { BETWEEN.min(spare / 2) };
        let (least, step) = if wanted <= spare { (wanted, 0) } else { (spare - 2 * edge, STEP) };
        let highest = row.iter().map(|(.., frame)| frame.1).max().unwrap_or_default();
        let (mut passed, mut top) = (0, (height - highest).max(0) / 2);
        for (id, size, frame) in row {
            let across = i64::from(passed) * i64::from(least) / i64::from(wanted.max(1));
            let at = self.whole((edge + across as i32, top), frame);
            (passed, top) = (passed + frame.0 + BETWEEN, top + step);
            let window = &self.windows[&id];
            if !window.moved && window.shape == Shape::Normal {
                self.windows.entry(id).and_modify(|window| window.at = at);
                self.have(id, size);
            }
        }
    }

    /// Has a part of the title bar of a window that the person moved stay in
    /// the room.
    pub(super) fn keep(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id) else { return };
        let at = self.kept(window.at, self.framed(Shape::Normal, window.size).0);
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
        let Some(parent) = self.holder(id) else { return };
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

    /// The side of the icon in the window's frame, in the picture's pixels: 0
    /// for a window whose frame has none.
    pub fn icon_side(&self, id: WindowId) -> i32 {
        self.layout(id).icon.w
    }

    /// Where the window's corner is in the picture, in pixels, or that of the
    /// shadow around a popup.
    pub fn corner(&self, id: WindowId) -> (i32, i32) {
        let window = &self.windows[&id];
        let at = (self.zoom.pixels(window.at.0), self.zoom.pixels(window.at.1));
        match self.holder(id) {
            // A window's parent opened before it, so this ends.
            Some(parent) if window.popup() => {
                let (surface, [left, top, ..]) = (self.surface(parent), self.room_around(id));
                (surface.x + at.0 - left, surface.y + at.1 - top)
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

    /// Where what the app draws of the window is in the picture, in pixels,
    /// less the room around a popup that its shadow falls in.
    pub fn surface(&self, id: WindowId) -> Rect {
        let (x, y) = self.corner(id);
        let drawn = self.layout(id).surface.moved(x, y);
        let [left, top, right, bottom] = self.room_around(id);
        Rect::new(drawn.x + left, drawn.y + top, drawn.w - left - right, drawn.h - top - bottom)
    }

    /// The room around a popup that its shadow falls in, in pixels: on the
    /// left, the top, the right and the bottom. A window has none.
    fn room_around(&self, id: WindowId) -> [i32; 4] {
        let Role::Popup { placement, .. } = &self.windows[&id].role else { return [0; 4] };
        let Around { left, top, right, bottom } = placement.around;
        [left, top, right, bottom]
            .map(|points| self.zoom.pixels(i32::try_from(points).unwrap_or(i32::MAX)))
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
        while let Some(parent) = self.holder(holder) {
            holder = parent;
        }
        // Minimized is the window a dialog is of, never the dialog.
        let minimized = self.windows.get_mut(&holder).map(|window| &mut window.minimized);
        if minimized.is_some_and(std::mem::take) {
            self.say(News::Minimized(false));
        }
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
        for id in self.order.iter().filter(|id| self.holder(**id).is_none()) {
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
                parent: self.holder(id),
                title: if window.popup() { String::new() } else { window.title.clone() },
                area: area(self.surface(id)),
                keyboard: self.keys == Some(id),
            }
        };
        self.stack().into_iter().map(placed).collect()
    }
}
