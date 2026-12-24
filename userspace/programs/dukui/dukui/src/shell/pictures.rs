// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Small pictures of windows and of desktops in a panel: an element that
//! only keeps a place, which the window server draws in (ADR 1202).
//!
//! The app is never given what a window shows. After each turn of the loop
//! the host tells the window server which pictures the panel has and where
//! ([`WindowTree::pictures`], `host/pictures.rs`), and the window server
//! draws them over the panel, under its popups. So nothing of the panel's
//! shows over a picture: what goes with one, as a window's title or the
//! button that closes it, stands beside it.
//!
//! No screen reader hears of a picture: what holds it says whose it is. In
//! a test a plain plate stands where the picture would be, so a golden image
//! shows where that is and never what it holds.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use dukui_platform::shell::{PictureOf, WHOLE};
use dukui_render::geometry::{Rect, Size};

use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
#[cfg(any(test, feature = "testing"))]
use crate::style::Color;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::WindowTree;
use crate::{Commands, IntoElement};

/// The place of a small picture, built with [`window_picture`] or
/// [`desktop_picture`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowPicture {
    of: PictureOf,
    strength: u32,
}

/// A small picture of the window `id`
/// ([`ShellWindow::id`](super::ShellWindow::id)) as it looks now, in all the
/// room it is given: the window server fits the window into that, whole and
/// never larger than it is. A window whose contents are not to be shown has
/// none.
#[must_use]
pub fn window_picture(id: u64) -> WindowPicture {
    WindowPicture { of: PictureOf::Window(id), strength: WHOLE }
}

/// A small picture of the desktop `number` of the panel's screen: the
/// wallpaper and the windows there, in all the room it is given.
#[must_use]
pub fn desktop_picture(number: u32) -> WindowPicture {
    WindowPicture { of: PictureOf::Desktop(number), strength: WHOLE }
}

impl WindowPicture {
    /// Has only `strength` of it, up to 1, cover what is under it, as the
    /// picture of a minimized window is dimmed.
    #[must_use]
    pub fn strength(self, strength: f64) -> WindowPicture {
        let all = f64::from(WHOLE);
        WindowPicture { strength: (strength.clamp(0.0, 1.0) * all).round() as u32, ..self }
    }
}

impl<C: Commands> IntoElement<C> for WindowPicture {
    fn into_element(self) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false)
    }
}

impl ElementKind for WindowPicture {
    fn name(&self) -> &'static str {
        "window_picture"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let held = Rc::clone(&cx.env.picture_widgets);
        held.set(held.get() + 1);
        Box::new(PictureWidget { shows: *self, held })
    }
}

/// The widget half.
struct PictureWidget {
    shows: WindowPicture,
    /// How many there are in the tree, this one among them.
    held: Rc<Cell<usize>>,
}

impl Drop for PictureWidget {
    fn drop(&mut self) {
        self.held.set(self.held.get().saturating_sub(1));
    }
}

impl AnyWidget for PictureWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(element) = element.downcast_ref::<WindowPicture>() else { return };
        if self.shows != *element {
            self.shows = *element;
            cx.repaint();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // An axis that nothing bounds has no length to fill.
        let all = |most: f64| if most.is_finite() { most } else { 0.0 };
        room.fit(Size::new(all(room.max.width), all(room.max.height)))
    }

    #[cfg(any(test, feature = "testing"))]
    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let strength = f64::from(self.shows.strength) / f64::from(WHOLE);
        let plate = match self.shows.of {
            PictureOf::Window(_) => Color::rgb8(0x8c, 0xa0, 0xb4),
            PictureOf::Desktop(_) => Color::rgb8(0x5a, 0x46, 0x78),
        };
        painter.fill(&cx.bounds(), plate.with_alpha(strength as f32));
    }

    #[cfg(not(any(test, feature = "testing")))]
    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// A picture that the window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    /// What it is of.
    pub(crate) of: PictureOf,
    /// Its place in the window, in logical pixels.
    pub(crate) place: Rect,
    /// How much of it covers what is under it, of [`WHOLE`].
    pub(crate) strength: u32,
}

impl WindowTree {
    /// The pictures of windows and desktops that the window's own content
    /// holds, in view order.
    pub(crate) fn pictures(&self) -> Vec<Shown> {
        let mut shown = Vec::new();
        // Asked after each turn of the loop: most panels have none, and
        // their trees are not walked.
        if self.env().picture_widgets.get() == 0 {
            return shown;
        }
        self.each_widget(&mut |widget, path| {
            let widget: &dyn Any = widget;
            if let Some(PictureWidget { shows, .. }) = widget.downcast_ref()
                && let Some(place) = self.window_place(path)
            {
                shown.push(Shown { of: shows.of, place, strength: shows.strength });
            }
        });
        shown
    }
}
