// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Motion, by the packing list of a trip.

use dukui::Frame;
use dukui::access::Role;
use dukui::motion::{Spring, ease};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

const THINGS: [&str; 4] = ["Rain jacket", "Walking shoes", "Map", "Camera"];

/// How many of the things are in the bag.
#[derive(Default)]
struct Packing {
    packed: usize,
}

#[derive(Commands)]
enum LuggageCommand {
    /// Adds a thing to pack.
    AddItem,
}

impl Component for Packing {
    type Command = LuggageCommand;

    fn view(&self) -> Element<LuggageCommand> {
        let cards = THINGS[..self.packed].iter().map(|thing| {
            card(text(Text::data(thing)))
                .into_element()
                // ANCHOR: Motion
                // Glides to its new place when the list around it changes.
                .animate(Motion::spring(0.3, 0.8))
                // ANCHOR_END: Motion
                // ANCHOR: Transition
                .transition(Transition::Fade.and(Transition::Grow))
                // ANCHOR_END: Transition
                .key(*thing)
        });
        col![button(LuggageCommand::AddItem), col(cards)].padding(Space::Margin)
    }

    fn run(&mut self, command: LuggageCommand, _cx: &mut Cx<Self>) {
        match command {
            LuggageCommand::AddItem => self.packed += 1,
        }
    }

    fn command_state(&self, command: &LuggageCommand) -> CommandState {
        match command {
            LuggageCommand::AddItem if self.packed == THINGS.len() => {
                CommandState::unavailable(t!("luggage-full"))
            }
            LuggageCommand::AddItem => CommandState::available(),
        }
    }
}

// ANCHOR: ease
/// How far a line that takes a second to draw is, `since` it began: most of
/// it in the first third, and the rest slowly.
#[allow(dead_code, reason = "a canvas calls it from its frames")]
fn drawn(since: Duration) -> f64 {
    ease(since.as_secs_f64())
}
// ANCHOR_END: ease

// ANCHOR: Spring
/// Moves a needle that a canvas draws, once a frame, toward `target`.
#[allow(dead_code, reason = "a canvas calls it from its frames")]
fn follow(needle: &mut Spring, target: f64, frame: Frame) -> f64 {
    needle.advance(target, frame.since_last())
}
// ANCHOR_END: Spring

#[dukui::preview]
fn motion_picture() -> App {
    shown(|| Packing { packed: 2 }, 240.0, 180.0)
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
    app.expect(Role::Label, "Rain jacket");
}

#[test]
fn most_of_a_line_is_drawn_in_the_first_third() {
    assert!(drawn(Duration::from_millis(333)) > 0.6);
    assert_eq!(drawn(Duration::from_secs(2)), 1.0);
}
