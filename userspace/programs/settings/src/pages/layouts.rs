// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Window layouts: what snaps a window into a part of the screen, and the
//! views in which the person chooses among the windows.

use dukui::prelude::*;

use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key::{Desktop, Windows};
use crate::rows::{Row, choice, heading, said_of, ticks};
use crate::store::Store;

pub(super) const PAGE: Page = Page {
    id: "layouts",
    group: Group::Personalize,
    title: || t!("layouts"),
    words: || t!("layouts-words"),
    rows,
    ..Page::PLAIN
};

/// The keys that open the layouts, as the person has them.
fn opens(store: &Store) -> Option<String> {
    store.windows().keys().table().0.shown("layouts")
}

fn rows() -> Vec<Row> {
    vec![
        heading(t!("snapping")),
        ticks([(Windows("windows.snap_bar"), t!("snap-bar"))]).ai(Ai::Change),
        ticks([(Windows("windows.picker"), t!("snap-picker"))]).ai(Ai::Change),
        ticks([(Windows("windows.assist"), t!("snap-assist"))]).ai(Ai::Change),
        ticks([(Windows("windows.groups"), t!("snap-groups"))]).ai(Ai::Change),
        ticks([(Windows("windows.shake"), t!("snap-shake"))]).ai(Ai::Change),
        said_of(|store| {
            let keys = opens(store).unwrap_or_default();
            t!("layouts-keys", keys = Text::data(&keys))
        })
        .only_with(|store| opens(store).is_some())
        .beside(),
        heading(t!("switching")),
        choice(
            Desktop("switcher.desktops"),
            t!("switch-windows-of"),
            [("this", t!("switch-this-desktop")), ("all", t!("switch-all-desktops"))],
        )
        .ai(Ai::Change),
        choice(
            Desktop("switcher.screens"),
            t!("switch-on"),
            [("all", t!("screens-all")), ("this", t!("switch-this-screen"))],
        )
        .ai(Ai::Change),
        ticks([(Desktop("switcher.minimized"), t!("show-minimized"))]).ai(Ai::Change),
        heading(t!("side-by-side")),
        ticks([(Desktop("spread.minimized"), t!("show-minimized"))])
            .spoken(t!("show-minimized-side-by-side"))
            .ai(Ai::Change),
        ticks([(Desktop("spread.titles"), t!("show-titles"))]).ai(Ai::Change),
    ]
}
