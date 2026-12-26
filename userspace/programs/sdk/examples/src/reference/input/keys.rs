// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shared list of keys, by the notes a search finds.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{FileErrorKind, widget};

use crate::shown;

struct Notes {
    all: Keys<u32>,
    read: Keys<u32>,
}

impl Default for Notes {
    fn default() -> Notes {
        Notes { all: Keys::from([3, 1, 2]), read: Keys::from([1]) }
    }
}

#[derive(Commands)]
enum HintCommand {}

impl Notes {
    // ANCHOR: Keys
    /// `Keys` clones in constant time, so a list and a menu can share it.
    fn unread(&self) -> Keys<u32> {
        self.all.iter().copied().filter(|id| !self.read.contains(id)).collect()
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
            text(t!("hint-unread", count = self.unread().len())),
            text(advice(FileErrorKind::Full)),
            // ANCHOR: widget-Edge
            // The tooltip opens above its element.
            text(t!("hint-more"))
                .into_element()
                .tooltip(t!("hint-tip"))
                .placement(widget::Edge::Top),
            // ANCHOR_END: widget-Edge
        ]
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
