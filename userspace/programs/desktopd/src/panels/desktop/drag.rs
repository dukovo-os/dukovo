// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dragging the icons of the desktop: what they carry, and the pale copies
//! that move with the pointer until they are dropped.

use dukui::drag::DragData;
use dukui::layout::Point;
use dukui::prelude::*;

use super::{Desktop, DesktopCommand};
use crate::desktop_icons::grid::{ABOVE, LINE};
use crate::icons::Side;
use crate::look::words;
use crate::panels::views::parts::{Lie, at};
use crate::panels::{Dragged, app_icon};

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
        let size = desk.icon_settings().size;
        let side = f64::from(size);
        let chosen = self.icons(&desk).into_iter();
        let chosen = chosen.filter(|icon| self.surface.is_chosen(icon.launcher()));
        let copies = chosen.map(|icon| {
            let picture = app_icon(&desk, Some(icon.launcher()), Side::Desktop(size as u16), side);
            let name = words(Text::data(&icon.name)).two_lines().centered().halo();
            let copy = col![picture, name.into_element().height(Length::Fixed(2.0 * LINE))]
                .spacing(0.0)
                .padding(ABOVE)
                .align(Align::Center)
                .width(Length::Fill);
            (icon.rect, Lie::Fill, copy.into_element())
        });
        at(self.area(&desk), true, copies.collect())
    }
}
