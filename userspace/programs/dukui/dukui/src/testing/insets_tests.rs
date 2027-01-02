// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the keyboard on the screen covers of a window: the content gets the
//! room above it, what has the keyboard is scrolled into that room and back,
//! and `system::insets()` says how much is covered.

use dukui_platform::{Area, Event};

use super::TestApp;
use crate::access::Role;
use crate::command::{Attributes, Commands, SetsValue};
use crate::element::Element;
use crate::layout::scroll;
use crate::{Component, Cx, IntoElement, Text, col, system, text, text_field};

#[derive(Clone, Debug, PartialEq)]
enum Say {
    Type(String),
}

impl Commands for Say {
    fn id(&self) -> &'static str {
        "say.type"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Type"))
    }
}

impl SetsValue<String> for Say {
    fn with_value(self, value: String) -> Self {
        Say::Type(value)
    }
}

struct Form {
    values: Vec<String>,
}

impl Component for Form {
    type Command = Say;

    fn view(&self) -> Element<Say> {
        let field = |(index, value): (usize, &String)| {
            text_field(value, Say::Type)
                .accessible_name(Text::verbatim(format!("Field {index}").leak()))
        };
        let fields = col(self.values.iter().enumerate().map(field));
        let covered = text(Text::verbatim(format!("Covered {}", system::insets().bottom()).leak()));
        col![covered, scroll(fields)]
    }

    fn run(&mut self, _command: Say, _cx: &mut Cx<Form>) {}
}

fn form() -> TestApp {
    let mut app = TestApp::showing(Form { values: vec![String::new(); 24] });
    app.resize(400, 600);
    app.show();
    app
}

/// The top and the foot of the element the reader knows as `name`.
fn span(app: &mut TestApp, name: &str) -> (f64, f64) {
    app.show();
    let window = app.engine().window();
    let tree = app.engine().host.platform().tree(window).expect("the window is open");
    let found =
        tree.order().into_iter().filter_map(|id| tree.node(id)).find(|node| node.name == name);
    let [_, y, _, height] = found.and_then(|node| node.at).expect("the element is read");
    (f64::from(y), f64::from(y) + f64::from(height))
}

#[test]
fn the_field_typed_into_is_scrolled_above_the_keyboard_and_back() {
    let mut app = form();
    let before = span(&mut app, "Field 12");
    assert!(before.0 > 300.0 && before.1 <= 600.0, "{before:?}");
    app.click(Role::TextField, "Field 12");
    app.set_keyboard_inset(300);
    let above = span(&mut app, "Field 12");
    assert!(above.0 >= 0.0 && above.1 <= 300.0, "{above:?}");
    app.set_keyboard_inset(0);
    assert_eq!(span(&mut app, "Field 12"), before);
}

#[test]
fn a_view_reads_how_much_is_covered() {
    let mut app = form();
    app.set_keyboard_inset(250);
    assert!(app.has(Role::Label, "Covered 250"));
    app.set_keyboard_inset(0);
    assert!(app.has(Role::Label, "Covered 0"));
}

#[test]
fn what_does_not_reach_the_windows_foot_covers_nothing() {
    let mut app = form();
    let window = app.engine().window();
    let area = Area { x: 40, y: 100, width: 200, height: 120 };
    app.engine_mut().host.platform_mut().push(Event::Covered { window, area });
    app.show();
    assert!(app.has(Role::Label, "Covered 0"));
}

#[test]
fn a_window_covered_whole_keeps_room_for_what_is_typed() {
    let mut app = form();
    app.click(Role::TextField, "Field 2");
    app.set_keyboard_inset(10_000);
    let field = span(&mut app, "Field 2");
    assert!(field.0 >= 0.0 && field.1 <= 96.0, "{field:?}");
}
