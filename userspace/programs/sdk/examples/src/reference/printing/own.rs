// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A job of an app's own, by the place cards of a dinner.

use dukui::prelude::*;
use dukui::print::{PageText, Tag};
use dukui::{TextStyle, pdf};

// ANCHOR: PrintJob
/// A card for each guest, one on a page.
struct PlaceCards {
    guests: Vec<String>,
}

impl PrintJob for PlaceCards {
    fn name(&self) -> Text {
        t!("place-cards")
    }

    fn pages(&self, _paper: &Paper) -> usize {
        self.guests.len()
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        draw_card(&self.guests[page], painter, paper);
    }
}
// ANCHOR_END: PrintJob

// ANCHOR: print-PageText
// ANCHOR: print-Tag
/// Draws a guest's name in the middle of the page, as its heading.
fn draw_card(guest: &str, painter: &mut Painter<'_>, paper: &Paper) {
    let area = paper.printable();
    let name: PageText = paper.layout_text(guest, &TextStyle::display(), Some(area.width()));
    let left = area.left() + (area.width() - name.width()) / 2.0;
    let top = area.top() + (area.height() - name.height()) / 2.0;
    painter.tagged(Tag::Heading(1), None, |painter| {
        name.draw(painter, Point::new(left, top), paper.ink(Token::Text));
    });
}
// ANCHOR_END: print-Tag
// ANCHOR_END: print-PageText

#[test]
fn there_is_a_card_for_each_guest() {
    let cards = PlaceCards { guests: vec!["Dana".to_owned(), "Eli".to_owned()] };
    let paper = Paper::A4.landscape();
    assert_eq!(cards.pages(&paper), 2);
    assert!(pdf::write(&cards, &paper).is_ok());
}
