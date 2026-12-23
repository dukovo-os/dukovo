// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the panels are to the screen reader and to the magnifier: each
//! one that shows is a window of desktopd's, named as desktopd named it
//! and described through an accessible object of its own
//! ([`crate::access`], [`crate::reader`]).

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use window_protocols::accessibility::Spot;

use super::{Panel, Surfaces};
use crate::access::Described;

impl Panel {
    /// The panel, as what its program describes.
    fn described(&self) -> Described {
        Described::Panel(self.surface.clone(), self.says.clone())
    }
}

impl Surfaces {
    /// The panel whose own surface is `surface`, as what its program
    /// describes.
    pub fn described(&self, surface: &WlSurface) -> Option<Described> {
        self.of(surface).map(Panel::described)
    }

    /// Every panel as what its program describes.
    pub fn all_described(&self) -> impl Iterator<Item = Described> {
        self.panels.iter().map(Panel::described)
    }

    /// Every panel that shows, with its name.
    pub fn all_named(&self) -> impl Iterator<Item = (&str, Described)> {
        let shown = self.panels.iter().filter(|panel| panel.mapped);
        shown.map(|panel| (&*panel.name, panel.described()))
    }

    /// Where on the desktop `spot` of the panel of `surface` is, as its
    /// program says.
    pub fn spot_on(&self, surface: &WlSurface, spot: Spot) -> Option<Rectangle<i32, Logical>> {
        let panel = self.of(surface)?;
        let area = panel.described().accessible().spot(spot)?;
        Some(Rectangle::new(panel.at() + area.loc, area.size))
    }
}
