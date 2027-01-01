// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every control does when its command cannot run: it looks so, in
//! each of the three schemes.

use std::rc::Rc;

use dukui_render::geometry::Size;
use dukui_tokens::Resolved;

use super::tests::pixels;
use super::{
    button, calendar, key_field, number_field, search_field, slider, stepper, text_area,
    text_editor, text_field, toggle,
};
use crate::command::AnyCommand;
use crate::element::Element;
use crate::style::Scheme;
use crate::time::Date;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Env, Shared};
use crate::{
    Attributes, CommandState, Commands, Edit, KeyCode, SetsValue, Text, TextDocument, col,
};

/// A command for each kind of value that a control holds.
#[derive(Clone, Debug, PartialEq)]
enum Set {
    Go,
    Flag(bool),
    Words(String),
    Count(i32),
    Level(f64),
    Notes(Edit),
    Day(Date),
    Key(Option<KeyCode>),
}

impl Commands for Set {
    fn id(&self) -> &'static str {
        "page.set"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// `Set`'s variant for each type of value.
macro_rules! sets {
    ($($variant:ident($value:ty)),*) => {$(
        impl SetsValue<$value> for Set {
            fn with_value(self, value: $value) -> Set {
                Set::$variant(value)
            }
        }
    )*};
}

sets!(
    Flag(bool),
    Words(String),
    Count(i32),
    Level(f64),
    Notes(Edit),
    Day(Date),
    Key(Option<KeyCode>)
);

/// Each control that a command makes, with its name.
fn controls() -> Vec<(&'static str, Element<Set>)> {
    let day = Date::new(2026, 7, 17).unwrap();
    let notes = TextDocument::from("Words");
    let notes = text_editor(&notes, Set::Notes).accessible_name(Text::verbatim("Notes"));
    vec![
        ("button", col![button(Set::Go)]),
        ("check box", col![toggle(true, Set::Flag)]),
        ("switch", col![toggle(true, Set::Flag).switch()]),
        ("slider", col![slider(0.5, Set::Level).range(0.0..=1.0)]),
        ("text field", col![text_field("Words", Set::Words)]),
        ("search field", col![search_field("Words", Set::Words)]),
        ("text area", col![text_area("Words", Set::Words)]),
        ("number field", col![number_field(4, Set::Count)]),
        ("stepper", col![stepper(4, Set::Count)]),
        ("text editor", col![notes]),
        ("calendar", col![calendar(day, Set::Day)]),
        ("calendar of tiles", col![calendar(day, Set::Day).tiles()]),
        ("key field", col![key_field(Some(KeyCode::KeyW), Set::Key)]),
    ]
}

#[test]
fn a_control_whose_command_cannot_run_looks_so_in_every_scheme() {
    let schemes = [
        (Scheme::Dark, Resolved::built_in()),
        (Scheme::Light, Resolved::built_in_light()),
        (Scheme::HighContrast, Resolved::built_in_high_contrast()),
    ];
    let mut same = Vec::new();
    for (scheme, tokens) in schemes {
        let tokens = Rc::new(tokens.clone());
        for (name, control) in controls() {
            let drawn = |state: fn() -> CommandState| {
                let mut env = Env::new(scheme, Rc::clone(&tokens), &Shared::for_tests());
                env.set_command_states(Rc::new(move |_: &dyn AnyCommand| state()));
                let mut window = WindowTree::new(env);
                window.show(&control.node);
                window.layout(Size::new(400.0, 400.0));
                pixels(&mut window, 400, 400)
            };
            let locked = || CommandState::unavailable(Text::verbatim("The page is locked"));
            if drawn(CommandState::available) == drawn(locked) {
                same.push((scheme, name));
            }
        }
    }
    assert_eq!(same, [], "these look as if they could be used");
}
