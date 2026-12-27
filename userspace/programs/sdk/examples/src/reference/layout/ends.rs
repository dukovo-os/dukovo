// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands at the two ends of a line, what is known of something, and
//! the room around it, by a book on loan.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Loan {
    days: u32,
}

#[derive(Commands)]
enum LoanCommand {
    /// Keeps the book for another week.
    Renew,
}

impl Component for Loan {
    type Command = LoanCommand;

    fn view(&self) -> Element<LoanCommand> {
        col![
            // ANCHOR: row_ends
            // The button goes beneath the words where a line cannot hold both.
            row_ends(text(t!("loan-due", days = self.days)), button(LoanCommand::Renew)),
            // ANCHOR_END: row_ends
            // ANCHOR: facts
            facts([
                (t!("loan-author"), text(t!("loan-author-name"))),
                (t!("loan-shelf"), text(t!("loan-shelf-name"))),
            ]),
            // ANCHOR_END: facts
        ]
        .spacing(Space::Unrelated)
        // ANCHOR: Inset
        .padding(Inset::vertical(Space::Related).horizontal(Space::Margin).top(Space::Margin))
        // ANCHOR_END: Inset
    }

    fn run(&mut self, command: LoanCommand, _cx: &mut Cx<Self>) {
        match command {
            LoanCommand::Renew => self.days += 7,
        }
    }
}

fn loan() -> Loan {
    Loan { days: 3 }
}

#[dukui::preview]
fn row_ends_picture() -> App {
    shown(loan, 280.0, 130.0)
}

#[dukui::preview]
fn facts_picture() -> App {
    row_ends_picture()
}

#[dukui::preview]
fn inset_picture() -> App {
    row_ends_picture()
}

#[test]
fn a_book_is_kept_for_a_week_more() {
    let mut app = TestApp::showing(loan());
    app.expect(Role::Label, "Due in 3 days");
    app.click(Role::Button, "Renew");
    app.expect(Role::Label, "Due in 10 days");
}
