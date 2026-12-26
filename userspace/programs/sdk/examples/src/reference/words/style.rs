// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The looks of text, by a file that is being sent.

use dukui::access::Role;
use dukui::format::DurationStyle;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Numerals, TextAlign, Truncate, Weight};

use crate::shown;

struct Upload {
    file: String,
    elapsed: Duration,
}

#[derive(Commands)]
enum TransferCommand {}

impl Component for Upload {
    type Command = TransferCommand;

    fn view(&self) -> Element<TransferCommand> {
        let elapsed = format::duration(self.elapsed, DurationStyle::Clock);
        col![
            // ANCHOR: Truncate
            // The middle is cut, so that the name keeps its kind.
            text(&self.file).single_line().truncate(Truncate::Middle),
            // ANCHOR_END: Truncate
            // ANCHOR: TextStyle
            text(t!("words-sending")).style(TextStyle::heading()),
            // ANCHOR_END: TextStyle
            // ANCHOR: Weight
            text(t!("words-keep-open")).style(TextStyle::body().weight(Weight::Bold)),
            // ANCHOR_END: Weight
            // ANCHOR: Numerals
            // Digits of one width keep a running time still.
            text(elapsed).style(TextStyle::body().numerals(Numerals::Tabular)),
            // ANCHOR_END: Numerals
            // ANCHOR: TextAlign
            text(t!("words-half")).text_align(TextAlign::End),
            // ANCHOR_END: TextAlign
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: TransferCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn upload() -> Upload {
    let file = "Holiday photos from the coast, second roll.zip".to_owned();
    Upload { file, elapsed: Duration::from_secs(71) }
}

#[dukui::preview]
fn text_style_picture() -> App {
    shown(upload, 260.0, 220.0)
}

#[test]
fn a_cut_name_still_reads_whole() {
    let mut app = TestApp::showing(upload());
    app.expect(Role::Label, "Holiday photos from the coast, second roll.zip");
}
