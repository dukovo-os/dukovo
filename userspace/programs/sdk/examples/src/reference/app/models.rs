// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A model that two places of an app read, by a shelf of books.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

// ANCHOR: Model
#[derive(Default)]
struct Shelf {
    books: Vec<String>,
}

#[derive(Commands)]
#[commands(model = Shelf)]
enum ShelfCommand {
    /// Puts a new book on the shelf.
    Add,
}

impl Model for Shelf {
    type Command = ShelfCommand;

    // ANCHOR: ModelCx
    fn run(&mut self, command: ShelfCommand, cx: &mut ModelCx<Self>) {
        match command {
            ShelfCommand::Add => {
                let title = format!("Book {}", self.books.len() + 1);
                cx.touched(title.clone());
                self.books.push(title);
            }
        }
    }
    // ANCHOR_END: ModelCx

    // ANCHOR: Declare
    fn declare(d: &mut Declare<Self>) {
        // Every change names its key with `cx.touched`.
        d.reports_touched();
    }
    // ANCHOR_END: Declare
}
// ANCHOR_END: Model

/// A window that shows the app's shelf.
struct Reading;

/// A window with a shelf of its own.
struct Wishing {
    wishes: Shared<Shelf>,
}

#[derive(Commands)]
#[commands(uses(ShelfCommand))]
enum ReadingCommand {}

impl Component for Reading {
    type Command = ReadingCommand;

    // ANCHOR: Shared
    fn view(&self) -> Element<ReadingCommand> {
        // The app's one shelf, which every window reads.
        let owned = Shared::<Shelf>::of_app().get().books.len();
        col![text(t!("shelf-owned", count = owned)), button(ShelfCommand::Add)]
            // ANCHOR_END: Shared
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: ReadingCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[derive(Commands)]
#[commands(uses(ShelfCommand))]
enum WishingCommand {}

impl Component for Wishing {
    type Command = WishingCommand;

    // ANCHOR: Read
    fn view(&self) -> Element<WishingCommand> {
        let wished = self.wishes.get().books.len();
        col![text(t!("shelf-wished", count = wished)), button(ShelfCommand::Add)]
            // The button's command goes to this window's own shelf.
            .model(&self.wishes)
            // ANCHOR_END: Read
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: WishingCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn reading() -> App {
    App::new("org.example.reading")
        .model(Shelf::default())
        .window(|| Window::new(Reading).size(320.0, 140.0))
}

fn wishing() -> App {
    App::new("org.example.wishing").window(|| {
        Window::new(Wishing { wishes: Shared::new(Shelf::default()) }).size(320.0, 140.0)
    })
}

#[dukui::preview]
fn shared_picture() -> App {
    reading()
}

#[test]
fn the_apps_shelf_takes_a_book() {
    let mut app = TestApp::new(reading());
    app.click(Role::Button, "Add book");
    app.expect(Role::Label, "1 book on the shelf");
}

#[test]
fn a_windows_own_shelf_takes_a_book() {
    let mut app = TestApp::new(wishing());
    app.click(Role::Button, "Add book");
    app.expect(Role::Label, "1 book wished for");
}
