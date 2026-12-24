// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Avatars, by the people of a mail thread.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Presence, avatar, avatar_stack};

use crate::shown;

#[derive(Default)]
struct Thread;

#[derive(Commands)]
enum ThreadCommand {}

impl Component for Thread {
    type Command = ThreadCommand;

    fn view(&self) -> Element<ThreadCommand> {
        let ada = PersonName::new("Ada", "Byron");
        let grace = PersonName::new("Grace", "Hopper");
        let alan = PersonName::new("Alan", "Kay");
        col![
            // ANCHOR: avatar
            // ANCHOR: Presence
            avatar(&ada, None).presence(Presence::Online).size(48.0),
            // ANCHOR_END: Presence
            // ANCHOR_END: avatar
            // ANCHOR: avatar_stack
            avatar_stack([&ada, &grace, &alan].map(|name| avatar(name, None))).most(2),
            // ANCHOR_END: avatar_stack
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: ThreadCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn avatar_picture() -> App {
    shown(Thread::default, 240.0, 130.0)
}

#[dukui::preview]
fn presence_picture() -> App {
    avatar_picture()
}

#[dukui::preview]
fn avatar_stack_picture() -> App {
    avatar_picture()
}

#[test]
fn a_person_is_named_for_the_screen_reader() {
    let mut app = TestApp::showing(Thread);
    app.expect(Role::Image, "Ada Byron");
}
