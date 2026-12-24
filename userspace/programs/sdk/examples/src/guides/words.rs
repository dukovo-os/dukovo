// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parcel window of the guide to words and languages.

use dukui::access::Role;
use dukui::format::DurationStyle;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Parcel {
    sender: String,
    items: u32,
    due: Date,
}

#[derive(Commands)]
#[commands(prefix = "parcel")]
enum ParcelCommand {
    /// Marks the parcel as received.
    Receive,
}

impl Component for Parcel {
    type Command = ParcelCommand;

    // ANCHOR: view
    fn view(&self) -> Element<ParcelCommand> {
        col![
            text(t!("parcel-from", sender = Text::data(&self.sender))).heading(),
            text(t!("parcel-items", count = self.items)),
            text(t!("parcel-due", day = format::date(self.due, DateStyle::Long))),
            text(Text::data(&self.sender)).caption(),
            button(ParcelCommand::Receive).primary(),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }
    // ANCHOR_END: view

    fn run(&mut self, command: ParcelCommand, _cx: &mut Cx<Self>) {
        match command {
            ParcelCommand::Receive => self.items = 0,
        }
    }
}

// ANCHOR: formats
fn receipt<C: 'static>(weight: u64, paid: f64) -> Element<C> {
    col![
        text(format::number(1_250_000)),
        text(format::percent(paid)),
        text(format::bytes(weight)),
        text(format::list(["Ada", "Grace", "Alan"])),
        text(format::duration(Duration::from_mins(90), DurationStyle::Spoken)),
        text(Text::verbatim("Dukovo")),
    ]
}
// ANCHOR_END: formats

struct Receipt;

#[derive(Commands)]
#[commands(prefix = "receipt")]
enum ReceiptCommand {}

impl Component for Receipt {
    type Command = ReceiptCommand;

    fn view(&self) -> Element<ReceiptCommand> {
        receipt(2_400_000, 0.75).padding(Space::Margin)
    }

    fn run(&mut self, command: ReceiptCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn parcel() -> Parcel {
    let due = "2026-03-14".parse().expect("a date");
    Parcel { sender: "Zoë Novak".into(), items: 3, due }
}

#[dukui::preview]
fn view_picture() -> App {
    shown(parcel, 360.0, 220.0)
}

#[dukui::preview]
fn formats_picture() -> App {
    shown(|| Receipt, 280.0, 200.0)
}

// ANCHOR: test
#[test]
fn the_parcel_reads_in_german_and_in_a_longer_and_a_right_to_left_language() {
    let mut app = TestApp::showing(parcel());
    app.expect(Role::Label, "3 things inside");
    app.set_languages(&["de-DE"], "de-DE");
    app.expect(Role::Label, "3 Sachen darin");
    app.set_languages(&["en-XA"], "en-US");
    app.expect_none(Role::Label, "3 things inside");
    app.set_languages(&["ar-XB"], "en-US");
    app.expect_none(Role::Label, "3 things inside");
}

#[test]
fn the_translations_match_the_english_messages() {
    assert_eq!(dukui::i18n::check(), Ok(()));
}
// ANCHOR_END: test
