// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text input (`zwp_text_input_v3`, ADR 1034): a program's text input is
//! entered for its window when the window gets the keyboard and left
//! when it loses it, and no other program's is. What an input method
//! sends is in `input_method`, which a windowd with the feature
//! `test-input` has.

use std::time::Duration;

use window_test::Heard;

use super::{Program, World};

impl World {
    /// What `program` heard of text input since it was last asked,
    /// once the desktop has settled.
    pub(super) fn text_input_heard(&mut self, program: &Program) -> Vec<Heard> {
        self.settle();
        self.ask(program, |client| {
            client.listen(Duration::from_millis(20)).unwrap();
            let text_input = |heard: &Heard| matches!(heard, Heard::TextInput(_) | Heard::Text(_));
            client.take_heard().into_iter().filter(text_input).collect()
        })
    }

    /// Shows a window of a program of the person's own, which has the
    /// keyboard then, and has the program make a text input.
    fn window_with_text_input(&mut self, seed: u32) -> Program {
        let program = self.program();
        self.show(&program, (320, 200), seed);
        self.ask(&program, |client| client.use_text_input().unwrap());
        program
    }
}

#[test]
fn a_text_input_is_entered_with_the_keyboard_and_left_without_it() {
    let mut world = World::one_screen();
    let first = world.window_with_text_input(7);
    assert_eq!(world.text_input_heard(&first), [Heard::TextInput(true)]);
    // The second window gets the keyboard, and only its text input is
    // entered.
    let second = world.window_with_text_input(8);
    assert_eq!(world.text_input_heard(&first), [Heard::TextInput(false)]);
    assert_eq!(world.text_input_heard(&second), [Heard::TextInput(true)]);
    world.switch();
    assert_eq!(world.text_input_heard(&second), [Heard::TextInput(false)]);
    assert_eq!(world.text_input_heard(&first), [Heard::TextInput(true)]);
}

#[test]
fn a_text_input_made_while_another_window_has_the_keyboard_is_not_entered() {
    let mut world = World::one_screen();
    let behind = world.program();
    world.show(&behind, (320, 200), 7);
    let front = world.program();
    world.show(&front, (320, 200), 8);
    world.ask(&behind, |client| client.use_text_input().unwrap());
    assert_eq!(world.text_input_heard(&behind), []);
    world.switch();
    assert_eq!(world.text_input_heard(&behind), [Heard::TextInput(true)]);
    assert_eq!(world.text_input_heard(&front), []);
}
