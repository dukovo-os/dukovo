// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Motion, by the packing list of a trip.

use dukui::access::Role;
use dukui::motion::{Spring, ease};
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Frame, card, col, progress, text};

use crate::shown;

#[derive(Default)]
struct Packing {
    items: Vec<u32>,
}

#[derive(Commands)]
enum LuggageCommand {
    /// Adds a thing to pack.
    AddItem,
}

impl Component for Packing {
    type Command = LuggageCommand;

    fn view(&self) -> Element<LuggageCommand> {
        let cards = self.items.iter().map(|item| {
            card(text(t!("luggage-item", n = *item)))
                .into_element()
                // ANCHOR: Motion
                // Glides to its new place when the list around it changes.
                .animate(Motion::spring(0.3, 0.8))
                // ANCHOR_END: Motion
                // ANCHOR: Transition
                .transition(Transition::Fade.and(Transition::Grow))
                // ANCHOR_END: Transition
                .key(*item)
        });
        col![
            button(LuggageCommand::AddItem),
            col(cards).spacing(Space::Related),
            // ANCHOR: ease
            // A third of the time has passed: most of the way is done.
            progress(ease(1.0 / 3.0)).accessible_name(t!("luggage-done")),
            // ANCHOR_END: ease
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LuggageCommand, _cx: &mut Cx<Self>) {
        match command {
            LuggageCommand::AddItem => self.items.push(self.items.len() as u32 + 1),
        }
    }
}

// ANCHOR: Spring
/// Moves a needle that a canvas draws, once a frame, toward `target`.
#[allow(dead_code, reason = "a canvas calls it from its frames")]
fn follow(needle: &mut Spring, target: f64, frame: Frame) -> f64 {
    needle.advance(target, frame.since_last())
}
// ANCHOR_END: Spring

#[dukui::preview]
fn motion_picture() -> App {
    shown(|| Packing { items: vec![1, 2] }, 240.0, 180.0)
}

#[dukui::preview]
fn transition_picture() -> App {
    motion_picture()
}

#[test]
fn a_new_thing_shows_in_the_list() {
    let mut app = TestApp::showing(Packing::default());
    app.click(Role::Button, "Add item");
    app.settle();
    app.expect(Role::Label, "Thing 1");
}
