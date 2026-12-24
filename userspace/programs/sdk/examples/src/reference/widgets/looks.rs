// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The standard looks, by a row of tags that an app draws itself.

use dukui::prelude::*;
use dukui::style::Token;
use dukui::testing::TestApp;
use dukui::widget::{Look, LookState};
use dukui::{TextStyle, canvas};

use crate::shown;

#[derive(Default)]
struct Tags;

#[derive(Commands)]
enum TagCommand {}

impl Component for Tags {
    type Command = TagCommand;

    fn view(&self) -> Element<TagCommand> {
        canvas(|painter, cx| {
            let chip = |left| Rect::new(Point::new(left, 8.0), Size::new(88.0, 28.0));
            for (left, name, chosen) in [(8.0, "Holiday", true), (104.0, "Work", false)] {
                // ANCHOR: Look
                // ANCHOR: LookState
                let state =
                    if chosen { LookState::default().selected() } else { LookState::default() };
                cx.control(painter, Look::Toggle, state, chip(left));
                // ANCHOR_END: LookState
                // ANCHOR_END: Look
                let ink = cx.color(Token::Text);
                cx.text(painter, name, &TextStyle::body(), Point::new(left + 16.0, 14.0), ink);
            }
        })
        .describe(t!("tags-picture"))
        .padding(Space::Margin)
    }

    fn run(&mut self, command: TagCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn look_picture() -> App {
    shown(Tags::default, 240.0, 120.0)
}

#[dukui::preview]
fn look_state_picture() -> App {
    look_picture()
}

#[test]
fn the_tags_are_described() {
    let mut app = TestApp::showing(Tags);
    app.expect(dukui::access::Role::Image, "Tags: Holiday and Work");
}
