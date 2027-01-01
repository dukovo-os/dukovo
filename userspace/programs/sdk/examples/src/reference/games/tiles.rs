// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tiles that a person takes and turns, by a word that was mixed up.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Gesture, Panned, Random, long_press, long_press_at, pan};

use crate::shown;

/// A tile, by its letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Letter(char);

struct Word {
    letters: Vec<Letter>,
    /// The tile in the hand.
    held: Option<Letter>,
    marked: Option<Letter>,
    note: Option<Point>,
}

#[derive(Commands)]
enum WordCommand {
    #[command(internal)]
    Take(Letter),
    #[command(internal)]
    PutDown(Panned),
    #[command(internal)]
    Mark(Letter),
    #[command(internal)]
    Note(Point),
}

// ANCHOR: Random
/// The letters of the puzzle that belongs to `seed`, on every computer.
fn mixed(word: &str, seed: u64) -> Vec<Letter> {
    let mut letters: Vec<Letter> = word.chars().map(Letter).collect();
    Random::from_seed(seed).shuffle(&mut letters);
    letters
}
// ANCHOR_END: Random

impl Word {
    fn tile(&self, letter: Letter) -> Element<WordCommand> {
        let marked = self.marked == Some(letter);
        let color = if marked { Token::Accent } else { Token::Text };
        let face = text(Text::data(&letter.0.to_string())).color(color);
        // ANCHOR: pan
        let tile = card(face)
            .gesture(pan().on_start(WordCommand::Take(letter)).on_end(WordCommand::PutDown))
            // It goes with the hand, and glides to its place once it is let go.
            .lifted(self.held == Some(letter))
            .transition_id(letter)
            // Another tile can be let go over this one.
            .landing(letter);
        // ANCHOR_END: pan
        // ANCHOR: long_press
        tile.gesture(long_press(WordCommand::Mark(letter)))
        // ANCHOR_END: long_press
    }

    // ANCHOR: Panned
    /// Puts the tile in the hand where the one it was let go over is.
    fn put_down(&mut self, panned: &Panned) {
        let (Some(held), Some(over)) = (self.held.take(), panned.over::<Letter>()) else {
            return;
        };
        let place = |letter| self.letters.iter().position(|other| *other == letter);
        if let (Some(from), Some(to)) = (place(held), place(over)) {
            self.letters.swap(from, to);
        }
    }
    // ANCHOR_END: Panned
}

// ANCHOR: Gesture
/// A board on which `gesture` does something.
fn board(gesture: impl Gesture<WordCommand>) -> Element<WordCommand> {
    // ANCHOR_END: Gesture
    text(t!("tiles-board")).into_element().padding(Space::Margin).gesture(gesture)
}

impl Component for Word {
    type Command = WordCommand;

    fn view(&self) -> Element<WordCommand> {
        let tiles = self.letters.iter().map(|letter| self.tile(*letter));
        // ANCHOR: long_press_at
        // A finger that rests on the board leaves a note there.
        let board = board(long_press_at(WordCommand::Note));
        // ANCHOR_END: long_press_at
        col![grid_auto(48.0, tiles), board, self.note.map(|_| text(t!("tiles-note"))),]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: WordCommand, _cx: &mut Cx<Self>) {
        match command {
            WordCommand::Take(letter) => self.held = Some(letter),
            WordCommand::PutDown(panned) => self.put_down(&panned),
            WordCommand::Mark(letter) => self.marked = Some(letter),
            WordCommand::Note(at) => self.note = Some(at),
        }
    }
}

fn word() -> Word {
    Word { letters: mixed("LAMP", 7), held: None, marked: None, note: None }
}

#[dukui::preview]
fn pan_picture() -> App {
    shown(word, 280.0, 140.0)
}

#[dukui::preview]
fn long_press_picture() -> App {
    pan_picture()
}

#[test]
fn a_seed_mixes_the_word_the_same_way_every_time() {
    let mut letters = mixed("LAMP", 7);
    assert_eq!(letters, mixed("LAMP", 7));
    letters.sort_by_key(|letter| letter.0);
    assert_eq!(letters, ['A', 'L', 'M', 'P'].map(Letter));
}

#[test]
fn a_tile_let_go_over_another_changes_places_with_it() {
    let mut app = TestApp::showing(word());
    let corner = |app: &mut TestApp, letter: &str| {
        let [left, top, ..] = app.find(Role::Label, letter).place().expect("the tile shows");
        (f64::from(left), f64::from(top))
    };
    let (lamp, mill) = (corner(&mut app, "L"), corner(&mut app, "M"));
    let from = (lamp.0 + 3.0, lamp.1 + 3.0);
    app.drag_by(from, Vector::new(mill.0 - lamp.0, mill.1 - lamp.1));
    app.settle();
    assert_eq!((corner(&mut app, "L"), corner(&mut app, "M")), (mill, lamp));
}

#[test]
fn a_finger_that_rests_on_the_board_leaves_a_note() {
    let mut app = TestApp::showing(word());
    app.long_press(Role::Label, "Rest a finger here for a note");
    app.expect(Role::Label, "A note for later");
}
