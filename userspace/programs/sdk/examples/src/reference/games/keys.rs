// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys a person chose for a game, on its page of preferences.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{GameKeys, key_field};
use serde::{Deserialize, Serialize};

use crate::shown;

// ANCHOR: GameKeys
/// What the keys of the game do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Left,
    Right,
}

/// The keys of the game's first set, two for each action.
fn first_keys() -> GameKeys<Action> {
    GameKeys::new([
        (Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
        (Action::Right, [KeyCode::ArrowRight, KeyCode::KeyD]),
    ])
}
// ANCHOR_END: GameKeys

struct KeysPage {
    keys: GameKeys<Action>,
}

#[derive(Commands)]
enum KeysCommand {
    /// Flies to the left.
    Left(Option<KeyCode>),
    /// Flies to the right.
    Right(Option<KeyCode>),
}

impl KeysPage {
    // ANCHOR: key_field
    fn field(
        &self,
        action: Action,
        make: fn(Option<KeyCode>) -> KeysCommand,
    ) -> Element<KeysCommand> {
        let keys = self.keys.clone();
        key_field(self.keys.places(action)[0], make)
            .first(self.keys.first_key(action, 0))
            // Pressed once more, the key goes from that action to this one.
            .used_by(move |code| match keys.action(code)? {
                Action::Left => Some(t!("firefly-left")),
                Action::Right => Some(t!("firefly-right")),
            })
            .into_element()
    }
    // ANCHOR_END: key_field
}

impl Component for KeysPage {
    type Command = KeysCommand;

    fn view(&self) -> Element<KeysCommand> {
        form![
            self.field(Action::Left, KeysCommand::Left),
            self.field(Action::Right, KeysCommand::Right),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: KeysCommand, _cx: &mut Cx<Self>) {
        match command {
            KeysCommand::Left(key) => self.keys.set(Action::Left, 0, key),
            KeysCommand::Right(key) => self.keys.set(Action::Right, 0, key),
        };
    }
}

fn page() -> KeysPage {
    KeysPage { keys: first_keys() }
}

#[dukui::preview]
fn key_field_picture() -> App {
    shown(page, 280.0, 100.0)
}

#[test]
fn a_key_that_is_pressed_twice_changes_hands() {
    let mut app = TestApp::showing(page());
    let shown = |app: &mut TestApp, name: &str| app.find(Role::Button, name).value();
    assert_eq!(shown(&mut app, "Fly to the left"), "Left arrow");
    app.click(Role::Button, "Fly to the left");
    app.press("Right");
    assert_eq!(shown(&mut app, "Fly to the left"), "Left arrow");
    app.press("Right");
    assert_eq!(shown(&mut app, "Fly to the left"), "Right arrow");
    assert_eq!(shown(&mut app, "Fly to the right"), "None");
}
