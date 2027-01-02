// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu of files as one of DukUI's: the same lines with their words,
//! icons and ticks, each of them a command of the window that shows it.

use dukui::menu::{self, Collector, Entry};
use dukui::{Attributes, Commands};

use super::{Line, Menu, Part, Ticked};

/// `menu`, each line of which is what `command` makes of it.
#[must_use]
pub fn context<C: Commands>(menu: &Menu, command: &dyn Fn(&Line) -> C) -> menu::Menu<C> {
    menu::Menu::untitled(|entries| {
        if !menu.row.is_empty() {
            entries.push(menu::icon_row(menu.row.iter().map(command)));
        }
        put(&menu.parts, command, entries);
    })
}

/// Puts `parts` into `entries`.
pub fn put<C: Commands>(parts: &[Part], command: &dyn Fn(&Line) -> C, entries: &mut Collector<C>) {
    for part in parts {
        entries.push(entry(part, command));
    }
}

/// The entry for `part`.
pub fn entry<C: Commands>(part: &Part, command: &dyn Fn(&Line) -> C) -> Entry<C> {
    match part {
        Part::Line(line) => {
            let said = command(line);
            let entry = match line.ticked {
                // It turns over whatever it is by then.
                Some(Ticked::Tick(on)) => menu::check_item(on, |_| said.clone()),
                Some(Ticked::Dot(on)) => menu::radio_item(on, said),
                None => menu::item(said),
            };
            match (&line.app, line.does.key_shown()) {
                (Some(app), _) => entry.hint(app.clone()),
                (None, Some(keys)) => entry.keys(keys),
                (None, None) => entry,
            }
        }
        Part::Rule => menu::separator(),
        Part::More { words, icon, parts, .. } => {
            let more = menu::submenu_of(words.clone(), |entries| put(parts, command, entries));
            match icon {
                Some(icon) => more.icon(icon),
                None => more,
            }
        }
    }
}

impl Line {
    /// How a command that is this line looks, with its keys.
    #[must_use]
    pub fn attributes(&self) -> Attributes {
        let attributes = Attributes::new().shortcuts(self.does.keys());
        let attributes =
            if self.does.is_for_files() { attributes.not_while_typing() } else { attributes };
        let attributes = match self.icon {
            Some(icon) => attributes.icon(icon),
            None => attributes,
        };
        match self.does.standard() {
            Some(standard) => attributes.standard(standard.id()),
            None => attributes,
        }
    }
}
