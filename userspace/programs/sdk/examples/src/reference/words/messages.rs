// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Messages, by the shelf of a small library.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::text::contains;

use crate::shown;

// ANCHOR: Reason
/// Why a book cannot be borrowed.
#[derive(Clone, Debug, Reason)]
enum LoanError {
    #[reason("words-loan-limit")]
    Limit { most: u32 },
    #[reason("words-loan-reserved")]
    Reserved,
}
// ANCHOR_END: Reason

#[derive(Default)]
struct Shelf {
    books: Vec<String>,
    search: String,
    failed: Option<LoanError>,
}

#[derive(Commands)]
enum BooksCommand {
    /// Searches the shelf.
    Search(String),
    /// Borrows the first book.
    Borrow,
}

impl Component for Shelf {
    type Command = BooksCommand;

    fn view(&self) -> Element<BooksCommand> {
        // ANCHOR: contains
        let found = self.books.iter().filter(|book| contains(book, &self.search));
        // ANCHOR_END: contains
        let found = found.map(|book| text(book).into_element());
        // ANCHOR: t!
        let count = text(t!("words-books", count = self.books.len()));
        // ANCHOR_END: t!
        // ANCHOR: Text
        let title: Text = t!("words-shelf");
        let owner: Text = Text::data("Ada");
        let maker: Text = Text::verbatim("Dukovo");
        // ANCHOR_END: Text
        let failed = self.failed.as_ref().map(|error| text(error.reason()));
        col![
            row![text(title).heading(), text(owner).caption(), text(maker).caption()]
                .spacing(Space::Related),
            search_field(&self.search, BooksCommand::Search),
            col(found.collect::<Vec<_>>()),
            count,
            failed,
            button(BooksCommand::Borrow),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: BooksCommand, _cx: &mut Cx<Self>) {
        match command {
            BooksCommand::Search(words) => self.search = words,
            BooksCommand::Borrow => self.failed = Some(LoanError::Limit { most: 3 }),
        }
    }
}

fn shelf() -> Shelf {
    let books = ["Café stories", "Sea charts", "The orchard"];
    Shelf { books: books.map(String::from).to_vec(), ..Shelf::default() }
}

#[dukui::preview]
fn t_picture() -> App {
    shown(shelf, 320.0, 260.0)
}

#[dukui::preview]
fn text_picture() -> App {
    shown(shelf, 320.0, 260.0)
}

#[test]
fn a_search_ignores_accents_and_a_loan_past_the_limit_says_why() {
    let mut app = TestApp::showing(shelf());
    app.click(Role::SearchField, "Search");
    app.type_text("cafe");
    app.expect(Role::Label, "Café stories");
    app.click(Role::Button, "Borrow");
    app.expect(Role::Label, "You can borrow 3 books at a time.");
}

#[test]
fn a_reason_is_one_whole_sentence() {
    assert_eq!(LoanError::Reserved.reason().in_english(), "Someone else reserved this book.");
}
