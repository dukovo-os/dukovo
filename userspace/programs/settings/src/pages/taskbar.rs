// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar: where it is and how it looks, its buttons and its clock.

use dukui::Attributes;
use dukui::prelude::*;
use serde_json::{Value, json};
use settings_file::desktop::{AreaIcon, Edge, SIZE_STEP, SIZES, TRANSPARENCIES, WAITS};

use super::{Group, Page};
use crate::ai::Ai;
use crate::change::Edit;
use crate::key::Key::{self, Desktop, Windows};
use crate::rows::{Row, TARGET, choice, heading, own, screens, slider, ticks};
use crate::store::{Store, StoreCommand};

const WINDOWS: Key = Desktop("taskbar.windows");
const SCREENS: Key = Desktop("taskbar.screens");
const HIDDEN: Key = Desktop("taskbar.hidden_icons");
const PREVIEWS: Key = Desktop("previews.show");

/// Why the rows of the previews do nothing.
fn no_previews(store: &Store) -> Option<Text> {
    (!store.is_on(PREVIEWS)).then(|| t!("previews-off"))
}

pub(super) const PAGE: Page = Page {
    id: "taskbar",
    group: Group::Personalize,
    title: || t!("taskbar"),
    words: || t!("taskbar-words"),
    rows,
    pins: &[Desktop("taskbar.pinned")],
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        heading(t!("place-and-look")),
        screens(
            Desktop("taskbar.edge"),
            t!("screen-edge"),
            [
                ("bottom", t!("edge-bottom"), Edge::Bottom),
                ("left", t!("edge-left"), Edge::Left),
                ("right", t!("edge-right"), Edge::Right),
                ("top", t!("edge-top"), Edge::Top),
            ],
        )
        .ai(Ai::Change),
        slider(Desktop("taskbar.size"), t!("bar-size"))
            .whole(SIZES, SIZE_STEP)
            .ends(t!("small"), t!("large"))
            .ai(Ai::Change),
        slider(Desktop("taskbar.transparency"), t!("transparency"))
            .whole(TRANSPARENCIES, 1)
            .percent()
            .ends(t!("solid"), t!("clear"))
            // The bar is solid then, whatever this says.
            .dimmed(|store| {
                if store.value(Windows("look.theme")) == "high-contrast" {
                    Some(t!("solid-in-contrast"))
                } else if store.value(Windows("look.transparency")) == "reduced" {
                    Some(t!("solid-when-reduced"))
                } else {
                    None
                }
            })
            .ai(Ai::Change),
        ticks([
            (Desktop("taskbar.locked"), t!("bar-locked")),
            (Desktop("taskbar.hide"), t!("bar-hide")),
        ])
        .ai(Ai::Change),
        choice(
            SCREENS,
            t!("bar-screens"),
            [("all", t!("screens-all")), ("main", t!("screens-main"))],
        )
        .ai(Ai::Change),
        choice(
            WINDOWS,
            t!("other-screens"),
            [("this-screen", t!("windows-this-screen")), ("every", t!("windows-every"))],
        )
        .dimmed(|store| (store.value(SCREENS) == "main").then(|| t!("one-bar")))
        .ai(Ai::Change),
        heading(t!("buttons")),
        choice(
            Desktop("taskbar.labels"),
            t!("titles"),
            [
                ("never", t!("labels-never")),
                ("when-room", t!("labels-when-room")),
                ("always", t!("labels-always")),
            ],
        )
        .ai(Ai::Change),
        choice(
            Desktop("taskbar.desktops_button"),
            t!("desktops-button"),
            [
                ("when-used", t!("desktops-button-used")),
                ("always", t!("desktops-button-always")),
                ("never", t!("desktops-button-never")),
            ],
        )
        .ai(Ai::Change),
        heading(t!("previews")),
        ticks([(PREVIEWS, t!("previews-show"))]).ai(Ai::Change),
        choice(
            Desktop("previews.size"),
            t!("preview-size"),
            [("small", t!("small")), ("medium", t!("preview-medium")), ("large", t!("large"))],
        )
        .spoken(t!("preview-size-spoken"))
        .dimmed(no_previews)
        .ai(Ai::Change),
        slider(Desktop("previews.wait_ms"), t!("preview-wait"))
            .whole(WAITS, 100)
            .seconds()
            .dimmed_as_above(no_previews)
            .ai(Ai::Change),
        ticks([(Desktop("previews.peek"), t!("preview-peek"))])
            .dimmed_as_above(no_previews)
            .ai(Ai::Change),
        heading(t!("notification-area")),
        own("icons", [HIDDEN], Icons::new)
            .label(t!("icons"))
            .words(t!("icons-words"))
            .only_with(|store| !store.area_icons().is_empty())
            .ai(Ai::Read),
        ticks([
            (Desktop("taskbar.date"), t!("clock-date")),
            (Desktop("taskbar.seconds"), t!("clock-seconds")),
        ])
        .label(t!("clock"))
        .ai(Ai::Change),
        ticks([(Desktop("taskbar.battery_percent"), t!("battery-percent"))])
            .label(t!("battery"))
            .only_with(|store| store.area_icons().contains(&AreaIcon::Battery))
            .ai(Ai::Change),
    ]
}

/// A box for each icon of the notification area that this computer can
/// show, ticked while it shows beside the clock.
struct Icons {
    store: Shared<Store>,
}

/// What is done with the boxes.
#[derive(Clone, Debug, PartialEq)]
enum IconsCommand {
    /// The icon shows beside the clock, or behind the arrow.
    Show(AreaIcon, bool),
}

/// What an icon is called.
fn name(icon: AreaIcon) -> Text {
    match icon {
        AreaIcon::Network => t!("icon-network"),
        AreaIcon::Volume => t!("icon-volume"),
        AreaIcon::Battery => t!("battery"),
    }
}

impl Commands for IconsCommand {
    fn id(&self) -> &'static str {
        match self {
            IconsCommand::Show(..) => "icons.show",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            IconsCommand::Show(icon, _) => Some(name(*icon)),
        }
    }
}

impl SetsValue<bool> for IconsCommand {
    fn with_value(self, value: bool) -> IconsCommand {
        match self {
            IconsCommand::Show(icon, _) => IconsCommand::Show(icon, value),
        }
    }
}

/// The words of `value`, the key's own, with `icon`'s taken out, or added
/// where it is not to show. Words of icons that are not known here stay.
fn hidden(value: &Value, icon: AreaIcon, shown: bool) -> Value {
    let words = value.as_array().into_iter().flatten().filter_map(Value::as_str);
    let mut words: Vec<&str> = words.filter(|word| *word != icon.word()).collect();
    if !shown {
        words.push(icon.word());
    }
    json!(words)
}

impl Icons {
    fn new(store: Shared<Store>) -> Icons {
        Icons { store }
    }
}

impl Component for Icons {
    type Command = IconsCommand;

    fn view(&self) -> Element<IconsCommand> {
        let store = self.store.get();
        let boxes = store.area_icons().iter().map(|&icon| {
            let shown = !store.desktop().taskbar.hides(icon);
            let tick = toggle(shown, move |on| IconsCommand::Show(icon, on));
            tick.id(icon.word()).key(icon.word()).min_height(TARGET)
        });
        wrap(boxes).spacing(Space::Unrelated)
    }

    fn command_state(&self, _: &IconsCommand) -> CommandState {
        if self.store.get().is_fixed(HIDDEN) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: IconsCommand, cx: &mut Cx<Icons>) {
        let IconsCommand::Show(icon, shown) = command;
        let edit = Edit::new(move |value| hidden(&value, icon, shown));
        cx.send(&self.store, StoreCommand::Edit(HIDDEN, edit));
    }
}
