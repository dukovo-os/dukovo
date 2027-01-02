// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of two versions of a text, in the variants of every widget's
//! sheet (see `controls::golden`).

use dukui_platform::{Modifiers, Named};
use dukui_render::geometry::Size;

use super::super::{PartHeading, diff_editor};
use super::of_texts;
use crate::controls::display_tests::held_key;
use crate::controls::golden::{sheets, sheets_after};
use crate::controls::tests::{Cmd, E};
use crate::standard::Standard;
use crate::style::Token;
use crate::versions::{Side, VersionLines, VersionOptions, Versions};
use crate::widget::Event;
use crate::window_tree::WindowTree;
use crate::{Decoration, Decorations, IntoElement, Text, TextDocument, button, card, col, text};

const OLD: &str = "\
//! The laps of a race.

/// Runs the race.
fn race(hounds: &[Hound]) -> Order {
    let start = Instant::now();
    let laps = 3;
    rest(laps);
    for hound in hounds {
        hound.run(laps);
    }
    Order::of(hounds, start)
}

/// The fastest of them.
fn fastest(order: &Order) -> &Hound {
    order.first()
}

/// A nap between two laps.
fn rest(laps: u32) {
    nap(laps * MINUTE);
    drink(WATER);
    stretch(LEGS);
}
";

const NEW: &str = "\
//! The laps of a race.

/// Runs the race.
fn race(hounds: &[Hound], laps: u32) -> Order {
    let start = Instant::now();
    for hound in hounds {
        hound.run(laps);
        hound.cheer();
    }
    Order::of(hounds, start)
}

/// The fastest of them.
fn fastest(order: &Order) -> &Hound {
    order.first()
}

/// A nap between two laps.
fn rest(laps: u32) {
    nap(laps * HOUR);
    drink(WATER);
    stretch(LEGS);
}
";

/// Some words of `document` in the colors of code.
fn colors(document: &TextDocument) -> Decorations {
    let text = document.to_string();
    let words = ["fn ", "let ", "for ", "in "].into_iter().flat_map(|word| {
        let found: Vec<usize> = text.match_indices(word).map(|(at, _)| at).collect();
        let color = move |at| Decoration::new(at..at + word.len() - 1).color(Token::Link);
        found.into_iter().map(color)
    });
    Decorations::new(document, words.collect::<Vec<_>>())
}

#[test]
fn two_versions_in_one_column_with_all_that_stands_between_the_lines() {
    let (old, new) = (TextDocument::from(OLD), TextDocument::from(NEW));
    let versions = Versions::new(&old, &new, &VersionOptions::new().lines_around(1));
    let mut ticked = VersionLines::new();
    ticked.add(Side::Old, 3..4);
    ticked.add(Side::New, 3..4);
    let note = card(col![text(Text::verbatim("Is an hour not too long?")), button(Cmd::Save),]);
    let view: E = diff_editor(&versions)
        .inline(true)
        .colors(Side::Old, &colors(&old))
        .colors(Side::New, &colors(&new))
        .ticks(&ticked, Text::verbatim("taken"), |_, on| Cmd::Pin(on))
        .headings(|part| {
            let words = if part.old.start < 12 { "fn race" } else { "fn rest" };
            PartHeading::new(Text::verbatim(words)).command(Cmd::Save)
        })
        .note(Side::New, 19, note)
        .into_element();
    sheets("versions", Size::new(440.0, 480.0), &view);
}

/// The keyboard is in the view, with a letter and a line selected.
fn selected(window: &mut WindowTree) {
    window.deliver(&[Vec::new()], &Event::Focus(true));
    for named in [Named::Right, Named::Down] {
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        window.deliver(&[Vec::new()], &held_key(named, shift));
        window.layout(BESIDE);
    }
}

const BESIDE: Size = Size::new(740.0, 270.0);

#[test]
fn two_versions_side_by_side_with_the_sides_that_have_no_line() {
    let moved = "/// How far it is around the lake.\nfn around(lake: &Lake) -> Length {\n    \
                 lake.shore().length()\n}\n";
    let after = "\n/// How long the nap is.\nconst NAP: Minutes = 40;\n\n/// What is drunk.\n\
                 const DRINK: Drink = WATER;\n\n";
    let old = format!("one line\nanother line\n{moved}{after}");
    let new = format!(
        "one line\nanother word\n\tand\u{200b} one more\n// wider than its side: {}\n{after}{moved}",
        "0123456789 ".repeat(4)
    );
    let view: E = diff_editor(&of_texts(&old, &new)).into_element();
    sheets_after("versions-beside", BESIDE, &view, &selected);
}

/// The bar is open for a word that is in lines that went, came and stayed.
fn finding(window: &mut WindowTree) {
    window.deliver(&[Vec::new()], &Event::Standard(Standard::Find));
    window.layout(FINDING);
    window.deliver(&[Vec::new()], &Event::Focus(true));
    window.deliver(&[Vec::new()], &Event::Text("laps".into()));
    window.layout(FINDING);
}

const FINDING: Size = Size::new(740.0, 330.0);

#[test]
fn the_find_bar_over_two_versions_and_its_matches() {
    let view: E = diff_editor(&of_texts(OLD, NEW)).into_element();
    sheets_after("versions-find", FINDING, &view, &finding);
}
