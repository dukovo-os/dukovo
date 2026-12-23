// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors and theme: dark, light or high contrast, the window color and its
//! strength, transparency, the size of bars and words, and motion.

use dukui::t;

use super::{Group, Page};
use crate::key::Key::Windows;
use crate::rows::{Row, choice, heading, named_swatches, slider};

pub(super) const PAGE: Page = Page {
    id: "colors",
    group: Group::Personalize,
    title: || t!("colors"),
    words: || t!("colors-words"),
    rows,
    ..Page::PLAIN
};

/// The window colors that the built-in theme names (windowd.json(5)), with
/// the color of each as it has it.
fn window_colors() -> [(&'static str, dukui::Text, &'static str); 8] {
    [
        ("sky", t!("color-sky"), "#3A87C8"),
        ("twilight", t!("color-twilight"), "#27508C"),
        ("steel", t!("color-steel"), "#5A6B80"),
        ("lagoon", t!("color-lagoon"), "#1F8A8A"),
        ("fern", t!("color-fern"), "#3F7F45"),
        ("duke", t!("color-duke"), "#C2571A"),
        ("orchid", t!("color-orchid"), "#7A4E9E"),
        ("graphite", t!("color-graphite"), "#3A3F46"),
    ]
}

fn rows() -> Vec<Row> {
    vec![
        heading(t!("colors-heading")),
        choice(
            Windows("look.theme"),
            t!("theme"),
            [
                ("dark", t!("theme-dark")),
                ("light", t!("theme-light")),
                ("high-contrast", t!("theme-high-contrast")),
            ],
        )
        .across(),
        heading(t!("windows-heading")),
        named_swatches(Windows("look.color"), t!("window-color"), window_colors(), "twilight")
            .dimmed(|store| {
                let contrast = store.value(Windows("look.theme")) == "high-contrast";
                contrast.then(|| t!("no-color-in-contrast"))
            }),
        slider(Windows("look.intensity"), t!("strength")).ends(t!("faint"), t!("strong")),
        choice(
            Windows("look.transparency"),
            t!("transparency"),
            [("full", t!("transparency-full")), ("reduced", t!("transparency-reduced"))],
        )
        .across(),
        heading(t!("size-and-motion")),
        choice(
            Windows("look.size"),
            t!("bars-and-words"),
            [
                ("normal", t!("size-normal")),
                ("larger", t!("size-larger")),
                ("largest", t!("size-largest")),
            ],
        )
        .across(),
        choice(
            Windows("look.motion"),
            t!("motion"),
            [("full", t!("motion-full")), ("reduced", t!("motion-reduced"))],
        )
        .across(),
    ]
}
