// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a widget of an app's own reads of the person's writing.

use dukui::widget::{Composition, Direction, Event};

// ANCHOR: Direction
/// Where the next step of a progress trail sits from the one before it.
fn step(direction: Direction) -> f64 {
    match direction {
        Direction::LeftToRight => 24.0,
        Direction::RightToLeft => -24.0,
    }
}
// ANCHOR_END: Direction

// ANCHOR: Composition
/// The text an input method is composing, for a widget to show underlined.
fn composing(event: &Event) -> Option<&str> {
    match event {
        Event::Compose(Composition { text, .. }) => Some(text),
        _ => None,
    }
}
// ANCHOR_END: Composition

#[test]
fn a_trail_runs_the_way_the_person_reads() {
    assert!(step(Direction::LeftToRight) > 0.0);
    assert!(step(Direction::RightToLeft) < 0.0);
}

#[test]
fn only_a_composition_is_underlined() {
    let composed = Composition { text: "ni".into(), cursor: None };
    assert_eq!(composing(&Event::Compose(composed)), Some("ni"));
    assert_eq!(composing(&Event::Text("n".into())), None);
}
