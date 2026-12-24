// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu of file-kit as one of DukUI: the same lines with their words,
//! icons, keys, ticks and the reasons why one cannot be used, each of them a
//! command of the window.

use dukui::menu::{self, Collector, ContextMenu, Entry};
use dukui::prelude::*;
use file_kit::menus::{Line, Menu, Part, Ticked};

use crate::commands::{About, AtlasCommand};
use crate::common::Common;
use crate::window::Atlas;

/// `menu` as the person has it, whose lines are about `about`.
#[must_use]
pub fn context(common: &Common, menu: Menu, about: &About) -> ContextMenu<AtlasCommand> {
    let menu = common.edited(menu);
    menu::Menu::untitled(|entries| fill(&menu, about, entries))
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

/// Puts the lines of `menu` into `entries`.
pub fn fill(menu: &Menu, about: &About, entries: &mut Collector<AtlasCommand>) {
    if !menu.row.is_empty() {
        entries.push(menu::icon_row(menu.row.iter().map(|line| AtlasCommand::line(line, about))));
    }
    put(&menu.parts, about, entries);
}

/// Puts `parts` into `entries`.
pub fn put(parts: &[Part], about: &About, entries: &mut Collector<AtlasCommand>) {
    for part in parts {
        entries.push(entry(part, about));
    }
}

/// The entry for `part`.
pub fn entry(part: &Part, about: &About) -> Entry<AtlasCommand> {
    match part {
        Part::Line(line) => of_line(line, about),
        Part::Rule => separator(),
        Part::More { words, icon, parts, .. } => {
            let more = menu::submenu_of(words.clone(), |entries| put(parts, about, entries));
            match icon {
                Some(icon) => more.icon(icon),
                None => more,
            }
        }
    }
}

fn of_line(line: &Line, about: &About) -> Entry<AtlasCommand> {
    let command = AtlasCommand::line(line, about);
    match line.ticked {
        // It turns over whatever it is by then.
        Some(Ticked::Tick(on)) => menu::check_item(on, |_| command.clone()),
        Some(Ticked::Dot(on)) => menu::radio_item(on, command),
        None => item(command),
    }
}
