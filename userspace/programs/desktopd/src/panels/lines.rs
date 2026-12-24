// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of a right press, drawn from their lines.

use dukui::menu::{self, Collector};
use dukui::prelude::*;
use dukui::{Attributes, Commands};

use super::PLAIN;
use crate::desk::Desk;
use crate::icons::Side;
use crate::menus::{Action, Entry, Icon, Line};

/// The menu of `entries`, with the icons that `desk` has of the apps. A
/// line that is chosen is sent as the panel's own `command`, whose words
/// are [`message`]'s and whose look [`attributes`]'.
pub(super) fn menu<C: Commands>(
    desk: &Desk,
    entries: Vec<Entry>,
    command: fn(Line) -> C,
) -> Menu<C> {
    Menu::untitled(|menu| fill(menu, desk, entries, command))
}

/// Adds `entries` to `menu`, for one that also has lines of its own.
pub(super) fn fill<C: Commands>(
    menu: &mut Collector<C>,
    desk: &Desk,
    entries: Vec<Entry>,
    command: fn(Line) -> C,
) {
    for entry in entries {
        menu.push(match entry {
            Entry::Separator => separator(),
            Entry::Heading(words) => heading(words),
            Entry::Choice(chosen, line) => radio_item(chosen, command(line)),
            Entry::Line(line) => {
                let key = line.action.as_ref().and_then(Action::key_here);
                let image = match &line.icon {
                    Some(Icon::App(app)) => {
                        desk.icons().get(app, Side::Bar).map(|icon| &icon.image)
                    }
                    Some(Icon::Own(own)) => desk.picture(*own),
                    Some(Icon::Set(_)) | None => None,
                };
                let made = match (line.ticked, line.icon.clone()) {
                    (Some(ticked), _) => check_item(ticked, |_| command(line.clone())),
                    (None, _) if line.submenu.is_empty() => item(command(line)),
                    (None, icon) => {
                        let under = menu::submenu_of(line.words, |menu| {
                            fill(menu, desk, line.submenu, command);
                        });
                        match icon {
                            Some(Icon::Set(icon)) => under.icon(icon),
                            _ => under,
                        }
                    }
                };
                let made = match image {
                    Some(image) => made.picture(image),
                    None => made,
                };
                match key {
                    Some(key) => made.shows_keys(key),
                    None => made,
                }
            }
        });
    }
}

/// How `line` looks as a command.
pub(super) fn attributes(line: &Line) -> Attributes {
    let keys = line.action.as_ref().filter(|_| line.keys).map_or(&[][..], Action::keys);
    let attributes = Attributes::new().shortcuts(keys);
    match line.icon {
        Some(Icon::Set(icon)) => attributes.icon(icon),
        // The menu draws an app's own, and this one where it has none.
        Some(Icon::App(_)) => attributes.icon(PLAIN),
        Some(Icon::Own(_)) | None => attributes,
    }
}

/// What `line` reads as.
pub(super) fn message(line: &Line) -> Option<Text> {
    Some(line.words.clone())
}
