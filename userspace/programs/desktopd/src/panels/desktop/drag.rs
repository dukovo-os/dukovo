// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dragging the icons of the desktop: what they carry, and the pale copies
//! that move with the pointer until they are dropped.

use dukui::drag::DragData;
use dukui::layout::Point;
use dukui::prelude::*;

use super::cell::{Cell, cell};
use super::{Desktop, DesktopCommand, name, picture};
use crate::panels::Dragged;
use crate::panels::views::parts::{Lie, at};

/// Icons of the desktop on their way to another place of it.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub(super) struct Moved {
    /// The chosen icons, by their launchers.
    pub launchers: Vec<String>,
    /// The one the pointer holds.
    pub pressed: String,
    /// Where it went down.
    from: (i32, i32),
}

impl Moved {
    /// Where the pointer went down.
    pub fn from(&self) -> Point {
        Point::new(f64::from(self.from.0), f64::from(self.from.1))
    }
}

impl Desktop {
    /// What a drag of the desktop takes along: the chosen icons, and the one
    /// the pointer holds as an app, for the taskbar to pin. A press on the
    /// ground takes nothing and draws a frame.
    pub(super) fn carry(&self) -> DragData {
        let Some(pressed) = self.surface.pressed().map(str::to_owned) else {
            return DragData::nothing();
        };
        let launchers = self.surface.chosen(&self.icons(&self.desk.get()));
        if !launchers.contains(&pressed) {
            return DragData::nothing();
        }
        // A point of a screen is far within an `i32`.
        #[expect(clippy::cast_possible_truncation)]
        let from = (self.from.x.round() as i32, self.from.y.round() as i32);
        let app = Dragged { launcher: pressed.clone(), elevated: false, from_bar: false };
        DragData::own(Moved { launchers, pressed, from }).and(DragData::own(app))
    }

    /// The chosen icons as they were, in a picture as large as the desktop,
    /// which the pointer holds where it went down.
    pub(super) fn copies(&self) -> Element<DesktopCommand> {
        let desk = self.desk.get();
        let icons = self.icons(&desk).into_iter();
        let chosen = icons.filter(|icon| self.surface.is_chosen(icon.launcher()));
        let copies = chosen.map(|icon| {
            let copy = Cell {
                launcher: icon.launcher().to_owned(),
                name: Text::data(&icon.name),
                icon: f64::from(desk.icon_settings().size),
                chosen: false,
                resting: false,
                shaded: false,
                position: (1, 1),
            };
            let copy = cell(copy, picture(&desk, icon.launcher()), name(&icon.name));
            (icon.rect, Lie::Fill, copy.key(icon.launcher().to_owned()))
        });
        at(self.area(&desk), true, copies.collect())
    }
}
