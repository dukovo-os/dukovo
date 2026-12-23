// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar: where it is and how it looks, its buttons and its clock.

use dukui::t;
use settings_file::desktop::{Edge, SIZE_STEP, SIZES, TRANSPARENCIES};

use super::{Group, Page};
use crate::key::Key::{self, Desktop, Windows};
use crate::rows::{Row, choice, heading, screens, slider, ticks};

const WINDOWS: Key = Desktop("taskbar.windows");
const SCREENS: Key = Desktop("taskbar.screens");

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
        ),
        slider(Desktop("taskbar.size"), t!("bar-size"))
            .whole(SIZES, SIZE_STEP)
            .ends(t!("small"), t!("large")),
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
            }),
        ticks([
            (Desktop("taskbar.locked"), t!("bar-locked")),
            (Desktop("taskbar.hide"), t!("bar-hide")),
        ]),
        choice(
            SCREENS,
            t!("bar-screens"),
            [("all", t!("screens-all")), ("main", t!("screens-main"))],
        ),
        choice(
            WINDOWS,
            t!("other-screens"),
            [("this-screen", t!("windows-this-screen")), ("every", t!("windows-every"))],
        )
        .dimmed(|store| (store.value(SCREENS) == "main").then(|| t!("one-bar"))),
        heading(t!("buttons")),
        choice(
            Desktop("taskbar.labels"),
            t!("titles"),
            [
                ("never", t!("labels-never")),
                ("when-room", t!("labels-when-room")),
                ("always", t!("labels-always")),
            ],
        ),
        heading(t!("notification-area")),
        ticks([
            (Desktop("taskbar.date"), t!("clock-date")),
            (Desktop("taskbar.seconds"), t!("clock-seconds")),
        ])
        .label(t!("clock")),
        ticks([(Desktop("taskbar.battery_percent"), t!("battery-percent"))]).label(t!("battery")),
    ]
}
