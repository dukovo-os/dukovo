// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a pane knows of the past of the folder that it shows as it was: the
//! moments that it can be seen at, and what of it is there no longer.

use std::collections::HashSet;
use std::io;

use dukui::Cx;
use file_kit::earlier::{self, Was};
use file_kit::names::Name;
use file_kit::places::Where;

use super::{Pane, With};
use crate::window::Atlas;

/// The past of a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Moments {
    /// The path of the folder now.
    folder: String,
    /// The folder at each moment, the newest first.
    pub rows: Vec<Was>,
    /// What is in it now.
    there: HashSet<Name>,
}

impl Moments {
    /// The past of the folder that `was` is from. It waits for the disk.
    ///
    /// # Errors
    ///
    /// What the system says when it cannot be read.
    pub fn read(was: &Was) -> io::Result<Moments> {
        let folder = was.now();
        let rows = earlier::moments(&folder)?.rows;
        Ok(Moments { rows, there: earlier::names_now(&folder)?, folder })
    }

    /// Whether what was called `name` in the folder is there no longer.
    #[must_use]
    pub fn is_gone(&self, name: &str) -> bool {
        !self.there.contains(name)
    }
}

/// What is known of the past of the folder that shows.
#[derive(Debug, Default)]
pub(super) struct Known {
    moments: Option<Moments>,
    /// Whether it is to be read, or read again.
    is_old: bool,
}

impl Known {
    /// For a pane that comes to `place`, with what was known before that.
    pub(super) fn at(self, place: &Where) -> Known {
        let Where::Earlier(was) = place else { return Known::default() };
        let is_same = self.moments.as_ref().is_some_and(|moments| moments.folder == was.now());
        if is_same { self } else { Known { moments: None, is_old: true } }
    }
}

impl Pane {
    /// The folder as it was that it shows, if it shows one.
    #[must_use]
    pub fn was(&self) -> Option<&Was> {
        match self.place() {
            Where::Earlier(was) => Some(was),
            _ => None,
        }
    }

    /// The past of that folder, once it is read.
    #[must_use]
    pub fn moments(&self) -> Option<&Moments> {
        self.earlier.moments.as_ref()
    }

    /// The folder whose past is to be read now, once for each time that it
    /// may be another.
    pub fn moments_to_read(&mut self) -> Option<Was> {
        let is_old = std::mem::take(&mut self.earlier.is_old);
        self.was().filter(|_| is_old).cloned()
    }

    /// Something changed that may be in the past of the folder, or in the
    /// folder as it is now.
    pub fn moments_are_old(&mut self) {
        self.earlier.is_old = true;
    }

    /// `moments` were read, for the folder that showed then.
    pub fn take_moments(&mut self, moments: Moments) {
        if self.was().is_some_and(|was| was.now() == moments.folder) {
            self.earlier.moments = Some(moments);
        }
    }

    /// Shows the same folder as `to` says it was, and leaves the keyboard
    /// where it is. All the moments that the person looks at are one place
    /// in the history.
    pub fn turn_time(&mut self, to: Was, with: With<'_>, cx: &mut Cx<Atlas>) {
        let left = self.left();
        if self.history.instead(Where::Earlier(to)) {
            self.arrive(left, with, cx);
        }
    }
}
