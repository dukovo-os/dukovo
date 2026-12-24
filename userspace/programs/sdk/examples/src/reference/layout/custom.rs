// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A layout of an app's own, by a pile of postcards.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{card, text};

use crate::shown;

// ANCHOR: layout-Layout
/// Each card a step below and to the side of the one before it.
struct Pile {
    step: f64,
}

impl Layout for Pile {
    // ANCHOR: Constraints
    // ANCHOR: Size
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let steps = self.step * children.len().saturating_sub(1) as f64;
        let inside = Constraints::loose(Size::new(room.max.width - steps, room.max.height - steps));
        let mut size = Size::new(0.0, 0.0);
        for index in 0..children.len() {
            let child = children.measure(index, inside);
            size = Size::new(size.width.max(child.width), size.height.max(child.height));
        }
        Size::new(size.width + steps, size.height + steps)
    }
    // ANCHOR_END: Size
    // ANCHOR_END: Constraints

    // ANCHOR: Children
    // ANCHOR: Point
    // ANCHOR: Vector
    // ANCHOR: Rect
    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let steps = self.step * children.len().saturating_sub(1) as f64;
        let each = Size::new(bounds.size.width - steps, bounds.size.height - steps);
        for index in 0..children.len() {
            let by = self.step * index as f64;
            children.place(index, Point::new(0.0, 0.0) + Vector::new(by, by), each);
        }
    }
    // ANCHOR_END: Rect
    // ANCHOR_END: Vector
    // ANCHOR_END: Point
    // ANCHOR_END: Children
}
// ANCHOR_END: layout-Layout

#[derive(Default)]
struct Postcards;

#[derive(Commands)]
enum PileCommand {}

impl Component for Postcards {
    type Command = PileCommand;

    fn view(&self) -> Element<PileCommand> {
        let cards = ["Lisbon", "Porto", "Faro"]
            .map(|city| card(text(Text::data(city)).display()).into_element().key(city));
        // ANCHOR: layout
        layout(Pile { step: 16.0 }, cards)
            // ANCHOR_END: layout
            .padding(Space::Margin)
    }

    fn run(&mut self, command: PileCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn layout_picture() -> App {
    shown(Postcards::default, 240.0, 140.0)
}

#[dukui::preview]
fn layout_layout_picture() -> App {
    layout_picture()
}

#[test]
fn every_card_of_the_pile_is_read() {
    let mut app = TestApp::showing(Postcards);
    app.expect(Role::Label, "Faro");
}
