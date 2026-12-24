// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The looks of text, by a file that is being sent.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Numerals, TextAlign, Truncate, Weight};

use crate::shown;

struct Upload;

#[derive(Commands)]
enum TransferCommand {}

impl Component for Upload {
    type Command = TransferCommand;

    fn view(&self) -> Element<TransferCommand> {
        col![
            // ANCHOR: Truncate
            // The middle is cut, so that the name keeps its kind.
            text(t!("words-file")).single_line().truncate(Truncate::Middle),
            // ANCHOR_END: Truncate
            // ANCHOR: TextStyle
            text(t!("words-sending")).style(TextStyle::heading()),
            // ANCHOR_END: TextStyle
            // ANCHOR: Weight
            text(t!("words-keep-open")).style(TextStyle::body().weight(Weight::Bold)),
            // ANCHOR_END: Weight
            // ANCHOR: Numerals
            // Digits of one width keep a running time still.
            text(t!("words-elapsed")).style(TextStyle::body().numerals(Numerals::Tabular)),
            // ANCHOR_END: Numerals
            // ANCHOR: TextAlign
            text(t!("words-half")).text_align(TextAlign::End),
            // ANCHOR_END: TextAlign
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: TransferCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn text_style_picture() -> App {
    shown(|| Upload, 260.0, 220.0)
}

#[test]
fn a_cut_name_still_reads_whole() {
    let mut app = TestApp::showing(Upload);
    app.expect(Role::Label, "Holiday photos from the coast, second roll.zip");
}
