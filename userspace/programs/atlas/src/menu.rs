// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu of file-kit as one of DukUI, whose lines are commands of the
//! window.

use dukui::menu::{Collector, ContextMenu, Entry};
use file_kit::menus::{Menu, Part, shown};

use crate::commands::{About, AtlasCommand};
use crate::common::Common;
use crate::window::Atlas;

/// `menu` as the person has it, whose lines are about `about`.
#[must_use]
pub fn context(common: &Common, menu: Menu, about: &About) -> ContextMenu<AtlasCommand> {
    let menu = common.edited(menu);
    shown::context(&menu, &|line| AtlasCommand::line(line, about))
}

impl Atlas {
    /// `menu` as the person has it, whose lines are about `about`, with what
    /// can be done in this window.
    pub(crate) fn context(
        &self,
        common: &Common,
        menu: Menu,
        about: &About,
    ) -> ContextMenu<AtlasCommand> {
        let menu = if self.chooser.is_some() { menu.for_chooser() } else { menu };
        context(common, menu, about)
    }
}

/// Puts `parts` into `entries`.
pub fn put(parts: &[Part], about: &About, entries: &mut Collector<AtlasCommand>) {
    shown::put(parts, &|line| AtlasCommand::line(line, about), entries);
}

/// The entry for `part`.
pub fn entry(part: &Part, about: &About) -> Entry<AtlasCommand> {
    shown::entry(part, &|line| AtlasCommand::line(line, about))
}
