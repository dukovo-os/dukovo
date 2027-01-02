// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of a right press, drawn from their lines.

use dukui::menu::{self, Collector};
use dukui::prelude::*;
use dukui::{Attributes, Commands};

use super::PLAIN;
use crate::desk::Desk;
use crate::icons::Side;
use crate::menus::{self, Entry, Icon, Line};

/// The menu of `entries`, with the icons that `desk` has of the apps and the
/// keys that the desktop has for them. A line that is chosen is sent as the
/// panel's own `command`, whose words are [`message`]'s and whose look
/// [`attributes`]'.
pub(super) fn menu<C: Commands>(
    desk: &Desk,
    entries: Vec<Entry>,
    command: impl Fn(Line) -> C + Copy,
) -> Menu<C> {
    let entries = menus::keyed(entries, desk.keys());
    Menu::untitled(|menu| fill(menu, desk, entries, command))
}

/// Adds `entries` to `menu`, for one that also has lines of its own.
pub(super) fn fill<C: Commands>(
    menu: &mut Collector<C>,
    desk: &Desk,
    entries: Vec<Entry>,
    command: impl Fn(Line) -> C + Copy,
) {
    for entry in entries {
        menu.push(match entry {
            Entry::Separator => separator(),
            Entry::Heading(words) => heading(words),
            Entry::Choice(chosen, line) => radio_item(chosen, command(line)),
            Entry::Line(line) => {
                let (keys, icon) = (line.keys.clone(), line.icon.clone());
                let app = line.app.clone();
                let image = match &icon {
                    Some(Icon::App(app)) => {
                        desk.icons().get(app, Side::Bar).map(|icon| &icon.image)
                    }
                    Some(Icon::Own(own)) => desk.picture(*own),
                    Some(Icon::Set(_)) | None => None,
                };
                let asks = line.action.is_some();
                let own = if asks { line.submenu.clone() } else { Vec::new() };
                let made = match (line.ticked, icon) {
                    (Some(ticked), _) => check_item(ticked, |_| command(line.clone())),
                    (None, _) if asks => item(command(line)),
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
                let made = if own.is_empty() {
                    made
                } else {
                    made.own_menu(|menu| fill(menu, desk, own, command))
                };
                match (app, keys) {
                    (Some(app), _) => made.hint(app),
                    (None, Some(keys)) => made.keys(&keys),
                    (None, None) => made,
                }
            }
        });
    }
}

/// How `line` looks as a command.
pub(super) fn attributes(line: &Line) -> Attributes {
    let attributes = Attributes::new();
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
