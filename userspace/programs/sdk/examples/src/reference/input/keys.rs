// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shared list of keys, by the notes a search finds.

use dukui::prelude::*;
use dukui::widget;
use dukui::{FileErrorKind, col, text};

use dukui::access::Role;
use dukui::testing::TestApp;

use crate::shown;

struct Notes {
    all: Keys<u32>,
}

impl Default for Notes {
    fn default() -> Notes {
        Notes { all: [3, 1, 2].into_iter().collect() }
    }
}

#[derive(Commands)]
enum HintCommand {}

impl Notes {
    // ANCHOR: Keys
    /// `Keys` clones in constant time, so a list and a menu can share it.
    fn odd(&self) -> Keys<u32> {
        self.all.iter().copied().filter(|id| id % 2 == 1).collect()
    }
    // ANCHOR_END: Keys
}

// ANCHOR: FileErrorKind
fn advice(kind: FileErrorKind) -> Text {
    match kind {
        FileErrorKind::Full => t!("hint-full"),
        FileErrorKind::Denied => t!("hint-denied"),
        _ => t!("hint-failed"),
    }
}
// ANCHOR_END: FileErrorKind

impl Component for Notes {
    type Command = HintCommand;

    fn view(&self) -> Element<HintCommand> {
        col![
            text(t!("hint-odd", count = self.odd().len())),
            text(advice(FileErrorKind::Full)),
            // ANCHOR: widget-Edge
            // The tooltip opens above its element.
            text(t!("hint-more"))
                .into_element()
                .tooltip(t!("hint-tip"))
                .placement(widget::Edge::Top),
            // ANCHOR_END: widget-Edge
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: HintCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn keys_picture() -> App {
    shown(Notes::default, 300.0, 120.0)
}

#[dukui::preview]
fn file_error_kind_picture() -> App {
    keys_picture()
}

#[test]
fn a_full_disk_is_said_in_words() {
    let mut app = TestApp::showing(Notes::default());
    app.expect(Role::Label, "The disk is full. Make room and try again.");
}
