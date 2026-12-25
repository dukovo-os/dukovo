// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long a pane looks into folders as administrator: from when one let
//! it look into the first of them, for [`LOOK_SECONDS`], in that folder and
//! in those beneath it. It is over sooner when the pane goes elsewhere.
//!
//! docd ends its look when the pane does, and the one that lists the folders
//! keeps the same time by itself. The minutes here are for what the window
//! says of it, and so that no name stays on the screen that nobody could
//! list any more.

use std::time::Duration;

use dukui::{Cx, DateTime, Subscription, at};
use file_kit::list::Phase;
use file_kit::places::Where;
use file_kit::work::{Docd, KeptLook};
use file_work::is_in;
use file_work::plan::LOOK_SECONDS;

use super::{Pane, PaneId, With};
use crate::commands::{AtlasCommand, Said};
use crate::window::Atlas;

const MINUTE: Duration = Duration::from_mins(1);

/// A look as administrator that goes on.
#[derive(Debug)]
pub struct Looking {
    /// The folder that an administrator let the person look into.
    top: String,
    until: DateTime,
    /// How many minutes are left, with the one that has begun.
    minutes: u32,
    _kept: KeptLook,
}

impl Looking {
    fn from(top: &str, docd: &Docd, now: DateTime) -> Looking {
        let time = Duration::from_secs(LOOK_SECONDS);
        Looking {
            top: top.to_owned(),
            until: now + time,
            minutes: minutes(time),
            _kept: docd.keep_look(top),
        }
    }

    /// How many minutes are left, with the one that has begun.
    #[must_use]
    pub fn minutes(&self) -> u32 {
        self.minutes
    }

    /// Tells the pane `id` when there is a minute less.
    #[must_use]
    pub fn passes(&self, id: PaneId) -> Subscription<AtlasCommand> {
        let next = self.until - MINUTE * self.minutes.saturating_sub(1);
        at(next, move |now| AtlasCommand::Pane(id, Said::LookedUntil(now))).key((id.0, next))
    }

    /// Whether `place` is one that it covers.
    fn covers(&self, place: &Where) -> bool {
        matches!(place, Where::Administrator(path) if *path == self.top || is_in(path, &self.top))
    }
}

/// How many minutes `time` is, with the one that has begun.
fn minutes(time: Duration) -> u32 {
    let whole = time.as_millis().div_ceil(MINUTE.as_millis());
    u32::try_from(whole).unwrap_or(u32::MAX)
}

impl Pane {
    /// The look as administrator that goes on, if one does.
    #[must_use]
    pub fn looking(&self) -> Option<&Looking> {
        self.looking.as_ref()
    }

    /// The time runs from when the first folder is there.
    pub fn began_to_look(&mut self, docd: &Docd, now: DateTime) {
        let Where::Administrator(path) = self.history.now() else { return };
        let is_there = self.rows().is_some_and(|rows| *rows.phase() == Phase::Ready);
        if is_there && self.looking.is_none() {
            self.looking = Some(Looking::from(path, docd, now));
        }
    }

    /// The pane came to another place. What it saw as administrator is
    /// closed to it again unless that goes on there: Back says so, and asks
    /// nobody for a password by itself.
    pub(super) fn looks_elsewhere(&mut self) {
        let place = self.history.now();
        if self.looking.as_ref().is_some_and(|looking| !looking.covers(place)) {
            self.looking = None;
        }
        if self.looking.is_none() {
            self.history.others(as_person);
        }
    }

    /// It is `now`: the look is over, or there is a minute less.
    pub fn looked_until(&mut self, now: DateTime, with: With<'_>, cx: &mut Cx<Atlas>) {
        let Some(looking) = &mut self.looking else { return };
        looking.minutes = minutes(looking.until.since(now));
        if looking.minutes == 0 {
            self.stop_looking(with, cx);
        }
    }

    /// The person sees what they see by themselves from now on.
    pub fn stop_looking(&mut self, with: With<'_>, cx: &mut Cx<Atlas>) {
        self.looking = None;
        let left = self.left();
        self.history.all(as_person);
        self.arrive(left, with, cx);
    }
}

/// `place` as the person comes there by themselves.
fn as_person(place: &mut Where) {
    if let Where::Administrator(path) = place {
        *place = Where::Folder(std::mem::take(path));
    }
}
