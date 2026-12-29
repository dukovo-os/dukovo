// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words, sentence by sentence.

use super::*;
use crate::rules::seen::Part;
use crate::rules::{BoardSize, Choice, Edges, Game, Help, Speed};

fn seen(edges: Edges) -> Seen {
    let choice = Choice::Classic { size: BoardSize::Small, edges, speed: Speed::Normal };
    Game::new(choice, Help::default(), 1).expect("a game").seen()
}

fn read(text: Option<Text>) -> String {
    Translations::english().format_plain(&text.expect("words"))
}

#[test]
fn the_berry_is_so_far_across_and_along_from_the_head() {
    let mut seen = seen(Edges::Walls);
    seen.berry = Some(Cell { x: 15, y: 3 });
    assert_eq!(read(berry(&seen)), "The berry is 9 to the right, 4 up.");
    seen.berry = Some(Cell { x: 6, y: 12 });
    assert_eq!(read(berry(&seen)), "The berry is 5 down.");
    seen.berry = None;
    assert_eq!(berry(&seen), None);
}

#[test]
fn where_the_sides_lead_round_the_shorter_way_is_said() {
    let mut seen = seen(Edges::WrapAround);
    seen.berry = Some(Cell { x: 19, y: 13 });
    assert_eq!(read(berry(&seen)), "The berry is 7 to the left, 6 down.");
}

#[test]
fn what_is_ahead_is_said_with_the_free_cells_before_it() {
    let mut seen = seen(Edges::Walls);
    assert_eq!(read(ahead(&seen)), "Ahead: 13 free, then the wall.");
    let head = seen.snakes[0].parts[0].cell;
    let at = usize::from(head.y) * 20 + usize::from(head.x) + 1;
    seen.tiles[at] = Some(Tile::Stone);
    assert_eq!(read(ahead(&seen)), "A stone is right ahead.");
    seen.tiles[at] = None;
    assert_eq!(read(ahead(&seen)), "The dark is right ahead.");
    seen.tiles[at] = Some(Tile::Gate(4));
    seen.gates = vec![(Cell { x: head.x + 1, ..head }, 0)];
    assert_eq!(read(ahead(&seen)), "Ahead: 13 free, then the wall.");
}

#[test]
fn a_body_that_will_have_moved_on_is_not_in_the_way() {
    let mut seen = seen(Edges::WrapAround);
    assert_eq!(read(ahead(&seen)), "Nothing is in the way ahead.");
    let part = seen.snakes[0].parts[0];
    let beside = Part { cell: Cell { x: part.cell.x + 2, ..part.cell }, ..part };
    seen.snakes[0].parts.insert(1, beside);
    assert_eq!(read(ahead(&seen)), "Ahead: 1 free, then your own side.");
}

#[test]
fn the_end_says_what_was_hit_and_what_was_free() {
    let mut seen = seen(Edges::Walls);
    let mut line = |hit, way| {
        seen.status = Status::Over(Ending::Crashed(Crash { hit, way }));
        read(end_line(&seen))
    };
    assert_eq!(
        line(Hit::Itself, Way::Free(Direction::Up)),
        "You bit your own side. The way up was still free."
    );
    assert_eq!(
        line(Hit::Edge, Way::Shut(Some(6))),
        "You ran into the wall. There was no way out. The last chance was 6 moves ago."
    );
    assert!(line(Hit::Gate, Way::Shut(Some(1))).ends_with("was 1 move ago."));
    assert!(line(Hit::Water, Way::Shut(None)).ends_with("more than 40 moves ago."));
    let hits = [
        Hit::Edge,
        Hit::Hedge,
        Hit::Stone,
        Hit::Water,
        Hit::Gate,
        Hit::Turnstile,
        Hit::Lamp,
        Hit::Itself,
        Hit::Other,
    ];
    for (hit, direction) in hits.into_iter().zip(Direction::ALL.into_iter().cycle()) {
        let said = line(hit, Way::Free(direction));
        assert!(!said.contains("say-"), "{said}");
    }
}

#[test]
fn every_ending_and_round_has_words() {
    let mut seen = seen(Edges::Walls);
    let endings = [
        Status::Over(Ending::Filled),
        Status::Over(Ending::AllMazes),
        Status::Over(Ending::Won(Player::Leaf)),
        Status::Over(Ending::Won(Player::River)),
        Status::RoundOver(Some(Player::Leaf)),
        Status::RoundOver(Some(Player::River)),
        Status::RoundOver(None),
    ];
    for status in endings {
        seen.status = status;
        assert!(!read(end_line(&seen)).contains("say-"));
    }
    seen.status = Status::Playing;
    assert_eq!(end_line(&seen), None);
}

#[test]
fn a_status_says_how_the_game_stands_and_that_it_had_help() {
    let mut seen = seen(Edges::Walls);
    seen.score = 1480;
    seen.helped = true;
    seen.berry = Some(Cell { x: 15, y: 7 });
    assert_eq!(
        sentences(&Translations::english(), &status(&seen)),
        "The snake waits for your first turn. Score 1,480, length 4. Played with help. The \
         berry is 9 to the right. Ahead: 13 free, then the wall."
    );
    let maze = Choice::Maze { number: 1, speed: Speed::Normal };
    let maze = Game::new(maze, Help::default(), 1).expect("a maze").seen();
    let said = sentences(&Translations::english(), &status(&maze));
    assert!(said.contains("Maze 1, 3 tries left. 0 of 12 berries."), "{said}");
    let two = Game::new(Choice::Two, Help::default(), 1).expect("two").seen();
    let said = sentences(&Translations::english(), &status(&two));
    assert!(said.contains("Leaf has 0 berries and River 0, of 15. Rounds: 0 to 0."), "{said}");
}
