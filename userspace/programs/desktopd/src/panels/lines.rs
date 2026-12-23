// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of a right press, drawn from their lines.

use dukui::menu::{self, Collector};
use dukui::prelude::*;
use dukui::{Attributes, Commands};

use crate::menus::{Action, Entry, Line};

/// The menu of `entries`. A line that is chosen is sent as the panel's own
/// `command`, whose words are [`message`]'s and whose look [`attributes`]'.
pub(super) fn menu<C: Commands>(entries: Vec<Entry>, command: fn(Line) -> C) -> Menu<C> {
    Menu::untitled(|menu| fill(menu, entries, command))
}

fn fill<C: Commands>(menu: &mut Collector<C>, entries: Vec<Entry>, command: fn(Line) -> C) {
    for entry in entries {
        menu.push(match entry {
            Entry::Separator => separator(),
            Entry::Line(line) if !line.submenu.is_empty() => {
                menu::submenu_of(line.words, |menu| fill(menu, line.submenu, command))
            }
            Entry::Line(line) => match line.ticked {
                Some(ticked) => check_item(ticked, |_| command(line.clone())),
                None => item(command(line)),
            },
        });
    }
}

/// How `line` looks as a command.
pub(super) fn attributes(line: &Line) -> Attributes {
    let keys = line.action.as_ref().map_or(&[][..], Action::keys);
    let attributes = Attributes::new().shortcuts(keys);
    match line.icon {
        Some(icon) => attributes.icon(icon),
        None => attributes,
    }
}

/// What `line` reads as.
pub(super) fn message(line: &Line) -> Option<Text> {
    Some(line.words.clone())
}
