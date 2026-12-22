// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app gives back when memory is low, and when nobody has seen it
//! for a while.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    App, Attributes, Commands, Component, Cx, Model, ModelCommands, ModelCx, Shared, Text,
    TrimLevel, Window, button, col, text,
};

#[derive(Clone, Debug, PartialEq)]
struct Add;

impl Commands for Add {
    fn id(&self) -> &'static str {
        "shelf.add"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for Add {
    type Model = Shelf;
}

#[derive(Clone, Debug, PartialEq)]
struct Press;

impl Commands for Press {
    fn id(&self) -> &'static str {
        "shelf-view.press"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Add"))
    }
}

/// A model with books the person added, and covers made from them.
#[derive(Default)]
struct Shelf {
    books: u32,
    covers: u32,
}

impl Model for Shelf {
    type Command = Add;

    fn run(&mut self, _: Add, _cx: &mut ModelCx<Shelf>) {
        self.books += 1;
        self.covers += 1;
    }

    fn trim(&mut self, _level: TrimLevel) {
        self.covers = 0;
    }
}

struct ShelfView {
    shelf: Shared<Shelf>,
    asked: Option<TrimLevel>,
    /// How often the view was built.
    built: Rc<Cell<u32>>,
}

impl Component for ShelfView {
    type Command = Press;

    fn view(&self) -> Element<Press> {
        self.built.set(self.built.get() + 1);
        let shelf = self.shelf.get();
        col![
            text(format!("Books {}, covers {}", shelf.books, shelf.covers)),
            text(format!("Asked {:?}", self.asked)),
            button(Press),
        ]
        .into_element()
    }

    fn run(&mut self, _: Press, cx: &mut Cx<ShelfView>) {
        cx.send(&self.shelf, Add);
    }

    fn trim(&mut self, level: TrimLevel) {
        self.asked = Some(level);
    }
}

fn shelf() -> (TestApp, Rc<Cell<u32>>) {
    let built = Rc::new(Cell::new(0));
    let counted = Rc::clone(&built);
    let app = App::new("org.dukovo.shelf").model(Shelf::default()).window(move || {
        Window::new(ShelfView { shelf: Shared::of_app(), asked: None, built: Rc::clone(&counted) })
    });
    (TestApp::new(app), built)
}

#[test]
fn models_and_components_give_back_what_they_can_make_again() {
    let (mut app, _) = shelf();
    app.click(Role::Button, "Add");
    app.expect(Role::Label, "Books 1, covers 1");
    for level in [TrimLevel::Low, TrimLevel::Critical] {
        app.trim(level);
        app.expect(Role::Label, "Books 1, covers 0");
        app.expect(Role::Label, &format!("Asked Some({level:?})"));
    }
    app.click(Role::Button, "Add");
    app.expect(Role::Label, "Books 2, covers 1");
}

#[test]
fn an_app_no_window_of_which_is_seen_gives_memory_back_after_a_while() {
    let (mut app, _) = shelf();
    app.click(Role::Button, "Add");
    app.window(0).hide();
    app.advance(Duration::from_secs(29));
    app.window(0).show();
    app.expect(Role::Label, "Asked None");
    app.window(0).hide();
    app.advance(Duration::from_secs(29));
    app.advance(Duration::from_secs(2));
    app.window(0).show();
    app.expect(Role::Label, "Asked Some(Hidden)");
}

#[test]
fn a_trim_shows_the_same_window_again() {
    let (mut app, built) = shelf();
    app.click(Role::Button, "Add");
    let before = built.get();
    app.trim(TrimLevel::Low);
    assert_eq!(built.get(), before + 1, "the view is built once more");
    app.expect(Role::Button, "Add");
}
