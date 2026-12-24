// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A button that waits for a key, by the key for a jump in a game.

use dukui::access::Role;
use dukui::next_keys;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::widget::{Key, Named};

use crate::shown;

struct Controls {
    jump: Key,
}

impl Default for Controls {
    fn default() -> Controls {
        Controls { jump: Key::Named(Named::Space) }
    }
}

#[derive(Commands)]
enum ControlCommand {
    /// Puts the jump on a key.
    #[command(internal)]
    Jump(Key),
}

// ANCHOR: Key
// ANCHOR: Named
fn name_of(key: &Key) -> Text {
    match key {
        Key::Character(typed) => Text::data(&typed.to_uppercase()),
        Key::Named(Named::Space) => t!("controls-space"),
        _ => t!("controls-other"),
    }
}
// ANCHOR_END: Named
// ANCHOR_END: Key

impl Component for Controls {
    type Command = ControlCommand;

    fn view(&self) -> Element<ControlCommand> {
        // ANCHOR: next_keys
        // Once it is pressed, the next key goes to it and nowhere else.
        let jump = row![text(t!("controls-jump")), text(name_of(&self.jump))];
        next_keys(jump.spacing(Space::Related))
            .on_keys(|pressed| Some(ControlCommand::Jump(pressed.key().clone())))
            // ANCHOR_END: next_keys
            .padding(Space::Margin)
    }

    fn run(&mut self, command: ControlCommand, _cx: &mut Cx<Self>) {
        match command {
            ControlCommand::Jump(key) => self.jump = key,
        }
    }
}

#[dukui::preview]
fn next_keys_picture() -> App {
    shown(Controls::default, 200.0, 80.0)
}

#[test]
fn the_next_key_is_the_jump() {
    let mut app = TestApp::showing(Controls::default());
    app.click(Role::Button, "Jump");
    app.press("J");
    assert_eq!(app.find(Role::Button, "Jump").value(), "J");
}
