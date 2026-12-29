// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard: whether the desktop keeps what was copied, for how long,
//! and what it never keeps.

use dukui::t;
use settings_file::desktop::CLIPBOARD_HOURS;

use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key::{self, Desktop};
use crate::rows::{Row, heading, note, slider, switch};

const HISTORY: Key = Desktop("clipboard.history");

pub(super) const PAGE: Page = Page {
    id: "clipboard",
    group: Group::System,
    title: || t!("clipboard"),
    words: || t!("clipboard-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        heading(t!("copies")),
        switch(HISTORY, t!("copies-keep"))
            .label(t!("copies-history"))
            .also(t!("also-clipboard"))
            .ai(Ai::Change),
        slider(Desktop("clipboard.hours"), t!("copies-hours"))
            .whole(CLIPBOARD_HOURS, 1)
            .ends(t!("copies-shortest"), t!("copies-longest"))
            .dimmed(|store| (store.value(HISTORY) == false).then(|| t!("copies-off")))
            .ai(Ai::Change),
        note(t!("copies-stay")),
        heading(t!("copies-never")),
        note(t!("copies-secret")),
        note(t!("copies-elevated")),
    ]
}
