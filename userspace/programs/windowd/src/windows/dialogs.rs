// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows that are dialogs of others: a program names another of
//! its windows a window's parent (xdg-shell's `set_parent`), and may
//! say that the window is a modal dialog (xdg-dialog-v1).
//!
//! A dialog stays in front of its parent, and moves, minimizes, shows
//! again and goes with it. When its parent goes first, it is a dialog
//! of the window its parent was a dialog of, as xdg-shell has it.
//!
//! A modal dialog that has a parent is attached ([`Shape::Attached`]):
//! it has no frame of windowd's, and lies under its parent's title bar
//! in the middle of the parent's width, on the parent's screen. While
//! it shows, the parent's content is veiled and hears neither the
//! pointer nor the keys: a click on the parent gives the keyboard to
//! the dialog, which the parent has again when the dialog goes. The
//! parent's frame works as before. Nothing else is held up: windowd's
//! own keys, and every other window, the parent's program's too.

use smithay::backend::renderer::element::Id;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use window_frame::theme::Scheme;
use window_frame::veil::hatch;
use window_frame::{Layout, Rect, Shape};

use super::{Framed, Windows, stuck};
use crate::picture::Picture;

/// The fewest rows that the keyboard on the screen leaves a dialog or a popup
/// to lie in: a title and a line, or three rows of a menu.
pub(super) const CLEAR_LEAST: i32 = 96;

/// What lies over a window's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Veil {
    /// Nothing.
    None,
    /// A modal dialog of the window shows.
    Dim,
    /// One shows, in high contrast.
    Hatch,
    /// The window's program does not answer.
    Stuck,
}

/// Whether the program of `window` asked for it to be a modal dialog. It
/// is one only while it has a parent.
pub fn modal(window: &Window) -> bool {
    let Some(surface) = window.wl_surface() else { return false };
    with_states(&surface, |states| {
        let role = states.data_map.get::<XdgToplevelSurfaceData>();
        role.and_then(|role| Some(role.lock().ok()?.modal)).unwrap_or(false)
    })
}

impl Framed {
    /// Whether the window is a modal dialog fastened to its parent.
    pub fn attached(&self) -> bool {
        self.layout.shape == Shape::Attached
    }

    /// The veil over the window's content: what the renderer knows it by,
    /// with its picture, or with none for a modal dialog's dim.
    pub fn veil(&self) -> Option<(&Id, Option<&Picture>)> {
        (self.veiled != Veil::None).then_some((&self.veil, self.veil_picture.as_ref()))
    }

    /// Has `veil` lie over the window's content, drawn for the frame's zoom
    /// and layout if it is a picture. Returns whether that changed what
    /// shows.
    pub(super) fn veil_with(&mut self, veil: Veil) -> bool {
        let changed = core::mem::replace(&mut self.veiled, veil) != veil;
        let (zoom, layout) = (self.zoom, self.drawn);
        let rect = match veil {
            Veil::None | Veil::Dim => {
                self.veil_picture = None;
                return changed;
            }
            Veil::Hatch => layout.content,
            Veil::Stuck => around(&layout),
        };
        if !changed && self.veil_picture.as_ref().is_some_and(|shown| shown.is_of(zoom, rect)) {
            return false;
        }
        self.veil_picture.get_or_insert_default().draw(zoom, rect, |canvas| match veil {
            Veil::Hatch => hatch(canvas, rect, zoom),
            _ => stuck::dim(canvas, &layout),
        });
        true
    }
}

/// The rectangle around what a window's program draws of it.
fn around(layout: &Layout) -> Rect {
    let content = layout.content;
    let Some(region) = layout.region else { return content };
    let (x, y) = (content.x.min(region.x), content.y.min(region.y));
    let (right, bottom) =
        (content.right().max(region.right()), content.bottom().max(region.bottom()));
    Rect::new(x, y, right - x, bottom - y)
}

/// Where the corner of a dialog `size` wide and high goes that is
/// attached to a window whose frame's corner is `parent` and whose
/// content is `content` from there: under the title bar, in the middle
/// of the content's width, and all of it on `screen` if it fits.
fn attached_corner(
    parent: Point<i32, Logical>,
    content: Rect,
    size: Size<i32, Logical>,
    screen: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let x = parent.x.saturating_add(content.x).saturating_add(content.w.saturating_sub(size.w) / 2);
    let y = parent.y.saturating_add(content.y);
    kept_on(screen, (x, y).into(), size)
}

/// The place nearest to `at` for the corner of something `size` wide and high
/// that keeps all of it on `screen`, or its corner at the screen's where it is
/// larger. Nothing a program names as a size overflows.
fn kept_on(
    screen: Rectangle<i32, Logical>,
    at: Point<i32, Logical>,
    size: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let kept = |at: i32, from: i32, room: i32, taken: i32| {
        at.min(from.saturating_add(room - taken.clamp(0, room.max(0)))).max(from)
    };
    Point::from((
        kept(at.x, screen.loc.x, screen.size.w, size.w),
        kept(at.y, screen.loc.y, screen.size.h, size.h),
    ))
}

/// Where the corner of a frame `size` wide and high goes to be in the
/// middle of `over`.
fn centered(over: Rectangle<i32, Logical>, size: (i32, i32)) -> Point<i32, Logical> {
    Point::from((
        over.loc.x.saturating_add(over.size.w.saturating_sub(size.0) / 2),
        over.loc.y.saturating_add(over.size.h.saturating_sub(size.1) / 2),
    ))
}

impl Windows {
    /// The window `window` is a dialog of, if it is one.
    pub fn parent(&self, window: &Window) -> Option<&Window> {
        self.framed(window)?.parent.as_ref()
    }

    /// The shape of `window` as its program has drawn it, with a parent
    /// for `has_parent`: a modal dialog with a parent is attached.
    pub fn shape_of(window: &Window, has_parent: bool) -> Shape {
        if has_parent && modal(window) { Shape::Attached } else { Framed::drawn_shape(window) }
    }

    /// Makes `window` a dialog of `parent`, or of no window: its
    /// program named that parent, or none. A parent that is `window`
    /// itself or one of its dialogs is none. The window is attached or
    /// framed again as it is now a modal dialog with a parent or not.
    pub fn set_parent(&mut self, window: &Window, parent: Option<Window>) {
        let parent = parent.filter(|parent| !self.family_of(window).contains(parent));
        let Some(framed) = self.framed_mut(window) else { return };
        // The program of a window that lies in another's place does not
        // say what it goes with.
        if framed.parent == parent || framed.in_pane() {
            return;
        }
        framed.parent = parent;
        self.committed(window);
    }

    /// The window `window` is fastened to, and the one that is fastened
    /// to, and so on, or the tab in front of the frame that is in: the
    /// window that comes forward, moves and minimizes for it. A window that
    /// is not fastened and alone in its frame is its own.
    pub fn holder(&self, window: &Window) -> Window {
        let mut holder = window.clone();
        while let Some(framed) = self.framed(&holder).filter(|framed| framed.fastened()) {
            let Some(parent) = framed.parent.clone() else { break };
            holder = parent;
        }
        self.front_tab(&holder).clone()
    }

    /// The first of the windows that `window` is a dialog of, and is a
    /// dialog of, and so on.
    pub fn root(&self, window: &Window) -> Window {
        let mut root = window.clone();
        while let Some(parent) = self.parent(&root) {
            root = parent.clone();
        }
        root
    }

    /// `window`, and the dialogs of it and of those: each dialog after
    /// the window it is of, and the dialogs of a window in the order
    /// they were last used.
    pub(super) fn family_of(&self, window: &Window) -> Vec<Window> {
        let mut family = vec![window.clone()];
        let mut next = 0;
        while next < family.len() {
            let mut dialogs: Vec<&Framed> = self
                .framed
                .iter()
                .filter(|framed| framed.parent.as_ref() == Some(&family[next]))
                .collect();
            dialogs.sort_by_key(|framed| framed.used);
            let at = next + 1;
            for (place, dialog) in dialogs.into_iter().enumerate() {
                family.insert(at + place, dialog.window.clone());
            }
            next += 1;
        }
        family
    }

    /// The indices of the windows attached to `window`.
    pub(super) fn attached_to(&self, window: &Window) -> Vec<usize> {
        let of = |framed: &Framed| framed.attached() && framed.parent.as_ref() == Some(window);
        (0..self.framed.len()).filter(|index| of(&self.framed[*index])).collect()
    }

    /// The indices of the windows fastened to `window`.
    pub(super) fn fastened_to(&self, window: &Window) -> Vec<usize> {
        let of = |framed: &Framed| framed.fastened() && framed.parent.as_ref() == Some(window);
        (0..self.framed.len()).filter(|index| of(&self.framed[*index])).collect()
    }

    /// Where the corner of the window at `index` goes, which is fastened to
    /// its parent.
    pub(super) fn fastened_at(&self, index: usize) -> Point<i32, Logical> {
        self.pane_at(index).unwrap_or_else(|| self.attached_at(index))
    }

    /// Whether a modal dialog attached to `window` shows: the window's
    /// content then hears neither the pointer nor the keys, and is
    /// veiled.
    pub fn blocked(&self, window: &Window) -> bool {
        self.attached_to(window).into_iter().any(|index| {
            let framed = &self.framed[index];
            !framed.minimized && self.on_shown_desk(framed)
        })
    }

    /// The window that has the keyboard for `window`: the modal dialog
    /// attached to it last used, or to that dialog, and so on, or the
    /// window itself. A dialog on another desktop than the window it is
    /// attached to is not one that has it.
    pub fn keys_for(&self, window: &Window) -> Window {
        let mut keys = window.clone();
        loop {
            let Some(held) = self.framed(&keys) else { return keys };
            let dialogs = self.attached_to(&keys).into_iter().map(|index| &self.framed[index]);
            let with =
                |framed: &&Framed| (&framed.screen, framed.desk) == (&held.screen, held.desk);
            let Some(dialog) = dialogs.filter(with).max_by_key(|framed| framed.used) else {
                return keys;
            };
            keys = dialog.window.clone();
        }
    }

    /// Where the corner of the attached dialog at `index` goes: under
    /// its parent's title bar, in the middle of the parent's width, and
    /// all of it in the work area of the screen most of the parent is on
    /// that it fits.
    pub(super) fn attached_at(&self, index: usize) -> Point<i32, Logical> {
        let dialog = &self.framed[index];
        let Some(parent) = dialog.parent.as_ref().and_then(|parent| self.framed(parent)) else {
            return dialog.at;
        };
        let screen = self.clear_of_keyboard(self.work_under(parent.frame()));
        attached_corner(parent.at, parent.layout.content, dialog.frame().size, screen)
    }

    /// The keyboard on the screen lies over `cover` of the desktop, or does
    /// not show: the attached dialogs go above it, and back once it left.
    pub fn set_keyboard(&mut self, cover: Option<Rectangle<i32, Logical>>) {
        if std::mem::replace(&mut self.keyboard, cover) == cover {
            return;
        }
        for index in 0..self.framed.len() {
            let at = self.attached_at(index);
            if self.framed[index].layout.shape == Shape::Attached && at != self.framed[index].at {
                self.framed[index].at = at;
                self.put(index);
            }
        }
    }

    /// The rows of `area` that the keyboard on the screen leaves free, above
    /// it or below it, whichever are more; all of `area` where those are too
    /// few to show anything in.
    pub fn clear_of_keyboard(&self, area: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let over = self.keyboard.and_then(|cover| area.intersection(cover));
        let Some(over) = over.filter(|over| !over.is_empty()) else { return area };
        let above = over.loc.y - area.loc.y;
        let under = over.loc.y + over.size.h;
        let below = area.loc.y + area.size.h - under;
        let (top, rows) = if above >= below { (area.loc.y, above) } else { (under, below) };
        if rows < CLEAR_LEAST {
            return area;
        }
        Rectangle::new((area.loc.x, top).into(), (area.size.w, rows).into())
    }

    /// Where the corner of a frame `size` wide and high goes over the
    /// window `parent`: in the middle of it, and all of it on the screen
    /// that most of `parent` is on, clear of the taskbar, if it fits.
    pub(super) fn over_parent(
        &self,
        parent: &Window,
        size: (i32, i32),
    ) -> Option<Point<i32, Logical>> {
        let frame = self.framed(parent)?.frame();
        let work = self.clear_of_keyboard(self.work_under(frame));
        Some(kept_on(work, centered(frame, size), size.into()))
    }

    /// `window` went: its dialogs are dialogs of the window it was a
    /// dialog of, and what lay in a place of it lies in no window.
    /// Returns them.
    pub(super) fn orphaned(&mut self, window: &Window, parent: Option<&Window>) -> Vec<Window> {
        let mut orphans = Vec::new();
        for framed in &mut self.framed {
            if framed.parent.as_ref() == Some(window) {
                if framed.in_pane() {
                    framed.leaves_pane();
                } else {
                    framed.parent = parent.cloned();
                }
                orphans.push(framed.window.clone());
            }
        }
        orphans
    }

    /// Takes `window` off the screens, and the dialogs of it: for an
    /// attached dialog, the window it is fastened to and that window's
    /// dialogs.
    pub(super) fn minimize_family(&mut self, window: &Window) {
        for window in self.family_of(&self.holder(window)) {
            if let Some(framed) = self.framed_mut(&window) {
                framed.minimized = true;
            }
            self.space.unmap_elem(&window);
        }
    }

    /// Shows `window` again, or the tab in front of its frame, with the
    /// windows it is a dialog of and
    /// their dialogs, each that is minimized where it was, the dialogs
    /// in front of their windows.
    pub(super) fn unminimize_family(&mut self, window: &Window) {
        let root = self.root(window);
        for window in self.family_of(self.front_tab(&root)) {
            let Some(index) = self.framed.iter().position(|framed| framed.window == window) else {
                continue;
            };
            if core::mem::take(&mut self.framed[index].minimized) {
                self.put(index);
            }
        }
    }

    /// Whether `window`, or one that comes to the front with it, has the place
    /// `at` once it shows.
    pub fn family_covers(&self, window: &Window, at: Point<f64, Logical>) -> bool {
        let covers = |framed: &Framed| framed.frame().to_f64().contains(at);
        let family = self.family_of(&self.holder(window));
        family.iter().filter_map(|window| self.framed(window)).any(covers)
    }

    /// Brings to the front the window `window` is fastened to, and its
    /// dialogs in front of it.
    pub fn raise_family(&mut self, window: &Window) {
        for window in self.family_of(&self.holder(window)) {
            self.space.raise_element(&window, false);
        }
        self.restack();
    }

    /// Settles the veil over each window's content: one shows while a
    /// modal dialog attached to the window shows, a hatch in high
    /// contrast, and another while its program does not answer. Returns
    /// whether any changed.
    pub(super) fn settle_veils(&mut self) -> bool {
        let hatched = self.dress.scheme == Scheme::HighContrast;
        let blocked: Vec<bool> =
            self.framed.iter().map(|framed| self.blocked(&framed.window)).collect();
        let mut changed = false;
        for (framed, blocked) in self.framed.iter_mut().zip(blocked) {
            changed |= framed.veil_with(match (blocked, hatched) {
                (true, true) => Veil::Hatch,
                (true, false) => Veil::Dim,
                (false, _) if framed.stuck => Veil::Stuck,
                (false, _) => Veil::None,
            });
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rectangle<i32, Logical> {
        Rectangle::new((-100, -50).into(), (1024, 768).into())
    }

    #[test]
    fn an_attached_dialog_is_in_the_middle_of_the_content_and_on_the_screen() {
        let content = Rect::new(4, 30, 320, 200);
        let at = |parent: (i32, i32), size: (i32, i32)| {
            attached_corner(parent.into(), content, size.into(), screen())
        };
        assert_eq!(at((10, 10), (200, 100)), Point::from((74, 40)));
        // One that would leave the screen is slid back onto it, and one
        // that is larger than the screen has its corner at the screen's.
        assert_eq!(at((900, 700), (200, 100)), Point::from((724, 618)));
        assert_eq!(at((-500, -500), (200, 100)), Point::from((-100, -50)));
        assert_eq!(at((10, 10), (2000, 1000)), Point::from((-100, -50)));
    }

    #[test]
    fn a_dialog_of_any_size_a_program_names_is_placed_without_overflow() {
        let extremes = [i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1, i32::MAX];
        let sizes = [0, 1, 320, i32::MAX - 1, i32::MAX];
        let screens = [
            screen(),
            Rectangle::new((i32::MIN, i32::MIN).into(), (i32::MAX, i32::MAX).into()),
            Rectangle::new((i32::MAX, i32::MAX).into(), (i32::MAX, i32::MAX).into()),
            Rectangle::new((0, 0).into(), (0, 0).into()),
        ];
        for screen in screens {
            for x in extremes {
                for y in extremes {
                    for (w, h) in sizes.into_iter().flat_map(|w| sizes.map(|h| (w, h))) {
                        for content in [Rect::new(x, y, x, y), Rect::new(0, 0, 320, 200)] {
                            attached_corner((x, y).into(), content, (w, h).into(), screen);
                        }
                        centered(Rectangle::new((x, y).into(), (w, h).into()), (x, y));
                        centered(screen, (w, h));
                    }
                }
            }
        }
    }
}
