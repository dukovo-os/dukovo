// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list of a `Sorted`'s keys in a window: what it keeps of what it
//! measured when the order changes a step at a time, and the order a
//! `rebuild_later` makes taking the place of the list's rows by itself.

use std::cell::Cell;

use super::list;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::Vector;
use crate::sorted::Sorted;
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, MarkKind, ScrollMark, Text, text};

#[derive(Clone, Debug, PartialEq)]
enum Rank {
    /// Puts note 3 last, as an update of its sort key does.
    MoveThreeLast,
    /// Makes the order again from every note, with note 3 last.
    RebuildWithThreeLast,
    /// Makes the order again on the CPU pool with the notes below the limit
    /// reversed, with no command to send when it lands.
    ReverseLater(u32),
}

impl Commands for Rank {
    fn id(&self) -> &'static str {
        match self {
            Rank::MoveThreeLast => "rank.move-three-last",
            Rank::RebuildWithThreeLast => "rank.rebuild-with-three-last",
            Rank::ReverseLater(_) => "rank.reverse-later",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// How many notes the lists hold: enough that the rows a step changes are
/// far fewer than a fourth of them.
const NOTES: u32 = 1_000;

/// Notes numbered from 1 in the order of their sort keys, whose even
/// numbers are three times as tall as the odd.
struct Ranked {
    visible: Sorted<u32, u32>,
    /// The notes the scroll bar marks.
    marked: Vec<u32>,
}

thread_local! {
    /// How many times the list asked for a note's key.
    static KEYED: Cell<usize> = const { Cell::new(0) };
}

impl Ranked {
    fn new(count: u32) -> Ranked {
        let mut visible = Sorted::new();
        visible.rebuild(1..=count, |key| Some(*key));
        Ranked { visible, marked: Vec::new() }
    }

    fn marks(&self) -> Vec<ScrollMark<Rank>> {
        self.marked.iter().map(|note| ScrollMark::at_key(*note, MarkKind::Match)).collect()
    }

    fn keys(&self) -> crate::Keys<u32> {
        self.visible.keys()
    }
}

/// The sort key of `note` with note 3 last.
fn with_three_last(note: u32) -> u32 {
    if note == 3 { 1_000_000 } else { note }
}

impl Component for Ranked {
    type Command = Rank;

    fn view(&self) -> Element<Rank> {
        list(Ranked::keys, |_: &Ranked, note: &u32| {
            let row = text(format!("Note {note}"));
            if note.is_multiple_of(2) {
                row.min_height(72.0).into_element()
            } else {
                row.into_element()
            }
        })
        .key_by(|note: &u32| {
            KEYED.set(KEYED.get() + 1);
            *note
        })
        .marks(Ranked::marks)
        .accessible_name(Text::verbatim("Ranked"))
        .id("ranked")
    }

    fn run(&mut self, command: Rank, cx: &mut Cx<Ranked>) {
        match command {
            Rank::MoveThreeLast => self.visible.update([3], |note| Some(with_three_last(*note))),
            Rank::RebuildWithThreeLast => {
                self.visible.rebuild(1..=NOTES, |note| Some(with_three_last(*note)));
            }
            Rank::ReverseLater(limit) => {
                self.visible.rebuild_later(cx, 1..=NOTES, move |note| {
                    (*note <= limit).then(|| limit - *note)
                });
            }
        }
    }
}

fn showing(count: u32) -> TestApp {
    let mut app = TestApp::showing(Ranked::new(count));
    app.resize(400, 300);
    app
}

/// Scrolls down through every row, so each is measured.
fn measure_every_row(app: &mut TestApp) {
    // The rows described run a screen past each side of the view, so a
    // scroll of two screens skips none.
    for _ in 0..100 {
        app.scroll(Role::List, "Ranked", Vector::new(0.0, 600.0));
    }
}

/// How long the list's content is, in logical pixels.
fn content_length(app: &mut TestApp) -> f64 {
    let layers = app.scroll_layers();
    f64::from(layers.first().expect("the list draws a scroll layer").length)
}

#[test]
fn a_step_finds_the_marked_items_without_looking_at_every_item() {
    let mut ranked = Ranked::new(NOTES);
    // The last note is not among the items.
    ranked.marked = vec![500, 900, 5_000];
    let mut app = TestApp::showing(ranked);
    app.resize(400, 300);
    assert_eq!(app.scroll_layers()[0].marks.len(), 2);
    KEYED.take();
    app.run(Rank::MoveThreeLast);
    app.settle();
    let keyed = KEYED.take();
    assert!(keyed < NOTES as usize / 2, "{keyed} keys asked for after a step of one note");
    assert_eq!(app.scroll_layers()[0].marks.len(), 2);
}

#[test]
fn a_step_in_a_sorted_order_forgets_the_heights_of_the_rows_it_changed_and_no_others() {
    let mut app = showing(NOTES);
    measure_every_row(&mut app);
    let measured = content_length(&mut app);
    app.run(Rank::MoveThreeLast);
    let moved = content_length(&mut app);
    assert!(
        moved > measured * 0.75,
        "a step forgets the rows around two places, not all {measured}: {moved}"
    );
    assert!(moved < measured, "the rows around the two places are measured again when they show");
}

#[test]
fn an_order_made_again_in_one_piece_forgets_every_height() {
    let mut app = showing(NOTES);
    measure_every_row(&mut app);
    let measured = content_length(&mut app);
    app.run(Rank::RebuildWithThreeLast);
    let rebuilt = content_length(&mut app);
    assert!(rebuilt < measured * 0.75, "every row not in view is taken to be as tall as the first");
}

#[test]
fn an_order_that_lands_from_the_cpu_pool_replaces_the_rows_with_no_command_of_the_app() {
    let mut app = showing(NOTES);
    app.expect(Role::ListItem, "Note 1");
    app.run(Rank::ReverseLater(40));
    app.settle();
    // The order holds notes 1 to 40, the last first.
    app.scroll(Role::List, "Ranked", Vector::new(0.0, -10_000.0));
    app.expect(Role::ListItem, "Note 40");
    app.expect_none(Role::ListItem, "Note 100");
    let items = app.find(Role::List, "Ranked").items();
    assert_eq!(items.first().map(String::as_str), Some("Note 40"), "{items:?}");
    assert_eq!(items.get(1).map(String::as_str), Some("Note 39"), "{items:?}");
}
