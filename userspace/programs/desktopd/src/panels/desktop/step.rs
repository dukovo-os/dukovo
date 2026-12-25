// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Moving icons with the keys. Each press shows at once; the places are
//! written when the keys rest, so that a held key writes the file once.

use std::time::Duration;

use dukui::prelude::*;
use settings_file::desktop::At;

use super::Desktop;
use crate::desktop_icons::grid::{self, Placed};
use crate::desktop_icons::{Arrow, Id};

/// How long the keys rest before the places are written.
const REST: Duration = Duration::from_millis(600);

/// Where the icons stand while keys move some of them.
pub(super) struct Moving {
    placed: Vec<Placed>,
    moved: Vec<Id>,
    /// When the keys have rested; none once the places are sent to be
    /// written, which show until the desk has them.
    due: Option<DateTime>,
}

impl Moving {
    /// Where the icon of `id` stands meanwhile.
    pub fn of(&self, id: &Id) -> Option<At> {
        self.placed.iter().find(|icon| icon.id == *id).map(|icon| icon.at)
    }

    /// When the places are to be written.
    pub fn due(&self) -> Option<DateTime> {
        self.due
    }

    /// Has the keys rest anew from `now`, if the places are still to be sent.
    pub(super) fn restart(&mut self, now: DateTime) {
        self.due = self.due.map(|_| now.plus(REST));
    }
}

impl Desktop {
    /// Moves the icons of `moved` one place `way`.
    pub(super) fn step(&mut self, way: Arrow, mut moved: Vec<Id>, cx: &mut Cx<Desktop>) {
        if self.has_fixed_apps() {
            moved.retain(|id| id.app().is_none());
        }
        if self.moving.as_ref().is_some_and(|moving| moving.moved != moved) {
            self.rest(cx);
        }
        let placed = {
            let desk = self.desk.get();
            let (grid, rules) = (self.grid(&desk), Self::rules(&desk));
            grid::stepped(&grid, rules, &self.placed(&desk), &moved, way)
        };
        let Some(placed) = placed else { return };
        self.moving = Some(Moving { placed, moved, due: Some(cx.now().plus(REST)) });
        // Its place in the list may be another.
        let focus = self.surface.focus().cloned();
        self.focus(focus.as_ref(), cx);
    }

    /// Sends the places of icons the keys moved, if they are not sent yet.
    pub(super) fn rest(&mut self, cx: &mut Cx<Desktop>) {
        let Some(moving) = &mut self.moving else { return };
        if moving.due.take().is_none() {
            return;
        }
        let rules = Self::rules(&self.desk.get());
        let change = grid::step_change(rules, &moving.placed, &moving.moved);
        self.change(change, cx);
    }

    /// The desk's state changed, so what was sent is in it.
    pub(super) fn written(&mut self) {
        self.moving = self.moving.take().filter(|moving| moving.due.is_some());
    }
}
