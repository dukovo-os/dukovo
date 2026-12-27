// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of what is wrong with the text, over the foot (design section
//! 7.1, drawing 01): a row for each finding, with its line and the button
//! that mends it. A press on a row goes there.

use std::ops::Range;

use dukui::prelude::*;
use dukui::{TextStyle, Weight};
use text_checks::{Finding, Severity as Grave};

use super::{Editor, EditorCommand};
use crate::checks;

/// How high the rows are at the most: four of them and a part of the next,
/// so that the text keeps its room where the letters are large.
const HIGHEST: f64 = 126.0;

impl Editor {
    /// The list with its header.
    pub(super) fn findings(&self) -> Element<EditorCommand> {
        let (mistakes, others) = self.checks.counts();
        let count = mistakes + others;
        let title = if count == 0 {
            t!("text-findings-none")
        } else {
            t!("text-findings-count", count = count)
        };
        let header = row![
            text(title)
                .heading_level(2)
                .style(TextStyle::body().weight(Weight::Semibold))
                .color(Token::Text)
                .single_line()
                .shrink_priority(2),
            text(t!("text-findings-as", kind = self.kind_words()))
                .color(Token::Muted)
                .single_line(),
            spacer(),
            (count > 0).then(|| keys_label("F8").shrink_priority(1)),
            (count > 0).then(|| {
                text(t!("text-findings-next")).color(Token::Muted).single_line().shrink_priority(1)
            }),
            button(EditorCommand::HideList)
                .flat()
                .content(text(t!("text-cross")))
                .shrink_priority(2),
        ];
        let header = header
            .spacing(Space::Related)
            .align(Align::Center)
            .padding(Inset::vertical(4.0).horizontal(12.0));
        let rows = self.checks.listed().map(|(at, finding)| self.finding_row(at, finding));
        let more = self.checks.more();
        let more = (more > 0).then(|| {
            text(t!("text-findings-more", count = more))
                .caption()
                .padding(Inset::vertical(4.0).horizontal(12.0))
        });
        let text_now = self.text();
        let said = self.checks.said_by_program(&text_now);
        let said = said.enumerate().map(|(at, (range, words))| self.program_row(at, range, words));
        let rows: Vec<_> = said.chain(rows).chain(more).collect();
        let rows = (!rows.is_empty()).then(|| {
            scroll(col(rows).spacing(0.0)).max_height(HIGHEST).accessible_name(t!("text-findings"))
        });
        col![divider(), header, rows].spacing(0.0)
    }

    /// A row for what the program that reads the file said of it.
    fn program_row(&self, at: usize, range: Range<usize>, words: &Text) -> Element<EditorCommand> {
        let line = self.doc.get().text.line_of(range.start) + 1;
        let row = row![
            icon("dialog-error", t!("text-is-mistake")),
            text(words.clone()).width(Length::Fill),
            text(t!("text-line", line = line)).color(Token::Muted).single_line().shrink_priority(1),
        ];
        let row = row.spacing(Space::Related).align(Align::Center).width(Length::Fill);
        let go = button(EditorCommand::GoTo(range)).flat().content(row);
        let go = go.accessible_name(words.clone()).width(Length::Fill);
        go.padding(Inset::vertical(2.0).horizontal(6.0)).key(("program", at))
    }

    fn finding_row(&self, at: usize, finding: &Finding) -> Element<EditorCommand> {
        let place = self.checks.place(&finding.range, &self.doc.get().text);
        let line = place.as_ref().map(|range| self.doc.get().text.line_of(range.start) + 1);
        let (sign, says) = match finding.severity {
            Grave::Mistake => ("dialog-error", t!("text-is-mistake")),
            Grave::Advice => ("dialog-warning", t!("text-is-advice")),
            Grave::Note => ("dialog-information", t!("text-is-note")),
        };
        let what = checks::words(finding);
        let words = row![
            icon(sign, says),
            text(what.clone()).width(Length::Fill),
            line.map(|line| text(t!("text-line", line = line))
                .color(Token::Muted)
                .single_line()
                .shrink_priority(1)),
        ];
        let words = words.spacing(Space::Related).align(Align::Center).width(Length::Fill);
        let go = button(EditorCommand::GoTo(place.unwrap_or_default()))
            .flat()
            .content(words)
            .accessible_name(what);
        let mend = finding.fix.as_ref().map(|fix| {
            let words = checks::fix_words(fix);
            button(EditorCommand::Mend(at))
                .content(text(words.clone()).single_line())
                .accessible_name(words)
        });
        row![go.width(Length::Fill), mend]
            .spacing(Space::Related)
            .align(Align::Center)
            .padding(Inset::vertical(2.0).horizontal(6.0))
            .key(at)
    }
}
