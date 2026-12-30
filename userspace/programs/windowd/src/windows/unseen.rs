// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which windows nobody can see.
//!
//! A program draws nothing for a window nobody sees (xdg-shell's
//! suspended state, windowd(1)). Nobody sees a window while the desktop
//! is not in front, while it is minimized, while the desktop it is on
//! is not the one its screen shows, while another tab shows in its place,
//! and while the windows in front of
//! it hide all of it on every screen it is on, unless a view of the
//! desktop's shows it all the same ([`super::views`]). Whether they do is
//! reckoned in rectangles of the desktop: what a window hides is the
//! places where it covers all, the frame's own pixels that do, and the
//! window's surface where its program said so with an opaque region or
//! drew pixels that have no alpha channel.

use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;

use super::{Framed, Windows};
use crate::picture::Picture;

impl Framed {
    /// The rectangles of the desktop where the window hides what is
    /// under it: no pixel of what is behind one shows through.
    fn hides(&self) -> Vec<Rectangle<i32, Logical>> {
        let corner = self.at;
        let frame = self.strips.iter().chain(&self.under);
        let mut hides: Vec<Rectangle<i32, Logical>> = frame
            .flat_map(Picture::opaque)
            .map(|rect| Rectangle::new(rect.loc + corner, rect.size))
            .collect();
        hides.extend(self.around().map(|(_, around)| around));
        let layout = &self.layout;
        let parts = [Some(layout.content), layout.region].into_iter().flatten();
        let parts: Vec<Rectangle<i32, Logical>> = parts
            .map(|part| {
                Rectangle::new(corner + Point::from((part.x, part.y)), (part.w, part.h).into())
            })
            .filter_map(|part| match self.shows_within() {
                Some(within) => part.intersection(within),
                None => Some(part),
            })
            .collect();
        let origin = self.surface_at();
        for rect in self.surface_hides() {
            let rect = Rectangle::new(rect.loc + origin, rect.size);
            hides.extend(parts.iter().filter_map(|part| part.intersection(rect)));
        }
        hides
    }

    /// The rectangles of the window's own surface, from its corner,
    /// where its pixels cover all: its committed opaque region, or the
    /// whole surface when its buffer has no alpha channel.
    fn surface_hides(&self) -> Vec<Rectangle<i32, Logical>> {
        let Some(surface) = self.window.wl_surface() else { return Vec::new() };
        let kept = with_states(&surface, |states| {
            let state = states.data_map.get::<RendererSurfaceStateUserData>()?;
            let state = state.lock().ok()?;
            state.opaque_regions().map(<[_]>::to_vec)
        });
        kept.unwrap_or_default()
    }
}

impl Windows {
    /// The windows nobody can see. `in_front` is whether the desktop is
    /// in front of the consoles and of any program the screens are
    /// lent to.
    pub fn unseen(&self, in_front: bool) -> Vec<Window> {
        self.unseen_without(in_front, None)
    }

    /// The windows nobody could see if `gone`, if there is one, were
    /// not there: what a minimize or a close of it would uncover is
    /// what `unseen` has and this has not.
    pub fn unseen_without(&self, in_front: bool, gone: Option<&Window>) -> Vec<Window> {
        let screens: Vec<Rectangle<i32, Logical>> =
            self.screens().into_iter().map(|(_, area)| area).collect();
        let mut hidden: Vec<Rectangle<i32, Logical>> = Vec::new();
        let mut unseen = Vec::new();
        for framed in self.stacked().filter(|framed| Some(&framed.window) != gone) {
            let on_screens =
                screens.iter().filter_map(|screen| framed.frame().intersection(*screen));
            let left = Rectangle::subtract_rects_many(on_screens, hidden.iter().copied());
            if !in_front || (left.is_empty() && !self.in_a_view(framed)) {
                unseen.push(framed.window.clone());
            }
            hidden.extend(framed.hides());
        }
        let seen =
            |framed: &Framed| self.showing(&framed.window) || (in_front && self.in_a_view(framed));
        let not_shown = self.framed.iter().filter(|framed| !seen(framed));
        // A tab that catches up with its frame is to draw.
        let not_shown = not_shown
            .filter(|framed| Some(&framed.window) != gone && !(in_front && framed.catches_up()));
        unseen.extend(not_shown.map(|framed| framed.window.clone()));
        unseen
    }
}
