// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Atlas, the file manager: what a window opens on, how folders are shown,
//! and what its sidebar and its menus have. All of it is files.json(5)'s, but
//! for the lines that a person took out of the menus, which desktop.json(5)
//! has with those of the desktop's own menus.
//!
//! What the page draws itself is in the files beneath: [`opens`] is the
//! folder of a new window, [`views`] forgets how each folder was looked at,
//! and [`lists`] holds the [`sidebar`] and the [`lines`] of the menus.

mod lines;
mod lists;
mod opens;
mod sidebar;
mod views;

use dukui::t;
use file_kit::menus::look_words;
use serde_json::Value;
use settings_file::files::Look;

use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key::{self, Desktop, Files};
use crate::rows::{Row, choice, heading, own, ticks};

pub(super) const PAGE: Page = Page {
    id: "atlas",
    group: Group::Apps,
    title: || t!("atlas"),
    words: || t!("atlas-words"),
    rows,
    stays,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    let looks = Look::WORDS.map(|(word, look)| (word, look_words(look)));
    let mut rows = vec![
        heading(t!("atlas-opening")),
        own("open-at", [opens::KEY], opens::Opens::new)
            .label(t!("open-at"))
            .words(t!("open-at-words"))
            .ai(Ai::Read),
        choice(
            Files("new_in"),
            t!("new-in"),
            [("tab", t!("new-in-tab")), ("window", t!("new-in-window"))],
        )
        .words(t!("new-in-words"))
        .ai(Ai::Change),
        choice(
            Desktop("icons.one_press"),
            t!("press"),
            [("false", t!("press-two")), ("true", t!("press-one"))],
        )
        .across()
        .words(t!("press-words"))
        .ai(Ai::Change),
        ticks([(Files("tab_row"), t!("tab-row")), (Files("ask_trash"), t!("ask-trash"))])
            .words(t!("ask-trash-words"))
            .ai(Ai::Change),
    ];
    rows.extend([
        heading(t!("atlas-folders")),
        choice(Files("view.default"), t!("view-default"), looks)
            .words(t!("view-words"))
            .ai(Ai::Change),
        ticks([
            (Files("view.same"), t!("view-same")),
            (Files("folders_first"), t!("folders-first")),
            (Files("endings"), t!("endings")),
            (Files("hidden"), t!("hidden-files")),
        ])
        .words(t!("shown-words"))
        .ai(Ai::Change),
        choice(
            Files("folder_sizes"),
            t!("folder-sizes"),
            [
                ("here", t!("folder-sizes-here")),
                ("always", t!("folder-sizes-always")),
                ("never", t!("folder-sizes-never")),
            ],
        )
        .ai(Ai::Change),
        choice(
            Files("pictures"),
            t!("small-pictures"),
            [
                ("here", t!("folder-sizes-here")),
                ("always", t!("folder-sizes-always")),
                ("never", t!("folder-sizes-never")),
            ],
        )
        .words(t!("small-pictures-words"))
        .ai(Ai::Change),
        choice(
            Files("branches"),
            t!("folder-branches"),
            [
                ("here", t!("folder-sizes-here")),
                ("always", t!("folder-sizes-always")),
                ("never", t!("folder-sizes-never")),
            ],
        )
        .words(t!("folder-branches-words"))
        .ai(Ai::Change),
        choice(
            Files("check_boxes"),
            t!("check-boxes"),
            [
                ("auto", t!("check-boxes-touch")),
                ("always", t!("check-boxes-always")),
                ("never", t!("check-boxes-never")),
            ],
        )
        .words(t!("check-boxes-words"))
        .ai(Ai::Change),
        choice(
            Files("units"),
            t!("units"),
            [("1000", t!("units-1000")), ("1024", t!("units-1024"))],
        )
        .across()
        .words(t!("units-words"))
        .ai(Ai::Change),
        own("views", [], views::Forgets::new)
            .words(t!("views-forget"))
            .words(t!("views-words"))
            .ai(Ai::Read),
        heading(t!("atlas-lists")),
        own("lists", lists::KEYS, lists::Lists::new)
            .words(t!("atlas-lists"))
            .words(t!("lists-words"))
            .words(t!("sidebar-join"))
            .words(t!("menu-of"))
            .ai(Ai::Read),
    ]);
    rows
}

/// What the person made themselves stays when the page is put back: the
/// favorites, and the lines they took out of the desktop's own menus.
fn stays(key: Key, built: &Value, value: &Value, _plugged: Option<&[String]>) -> Option<Value> {
    if key == sidebar::FAVORITES {
        return Some(value.clone());
    }
    (key == lines::HIDDEN).then(|| lines::stays(built, value)).flatten()
}
