// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Help with playing, rule by rule.

use super::*;

fn helped(help: Help) -> Game {
    let choice =
        Choice::Classic { size: BoardSize::Small, edges: Edges::Walls, speed: Speed::Normal };
    Game::new(choice, help, 1).expect("a game")
}

fn holding() -> Game {
    let mut game = helped(Help { stop_before_crash: true, ..Help::default() });
    game.turn(Player::Leaf, Up);
    while game.step() != [Event::Held] {
        assert_eq!(game.status, Status::Playing);
    }
    game
}

#[test]
fn no_help_is_the_default_and_leaves_no_mark() {
    assert!(!Help::default().is_help());
    assert!(!helped(Help::default()).seen().helped);
}

#[test]
fn the_speed_is_a_share_in_whole_numbers() {
    let full = helped(Help::default()).moves_a_second();
    let slow = helped(Help { speed: 60, ..Help::default() }).moves_a_second();
    assert_eq!((full, slow), (9 << 8, (9 << 8) * 60 / 100));
}

#[test]
fn numbers_out_of_bounds_are_brought_within() {
    let game = helped(Help { speed: 5, tries: 200, ..Help::default() });
    assert_eq!((game.help().speed, game.help().tries), (60, 9));
}

#[test]
fn the_mark_stays_when_help_is_taken_back() {
    let mut game = helped(Help { speed: 60, ..Help::default() });
    game.set_help(Help::default());
    assert!(game.seen().helped);
    assert_eq!(game.moves_a_second(), 9 << 8);
}

#[test]
fn a_move_of_a_client_marks_the_game() {
    let mut game = helped(Help::default());
    game.mark_helped();
    assert!(game.seen().helped);
}

#[test]
fn a_game_for_two_takes_no_help() {
    let help = Help { speed: 60, no_edges: true, ..Help::default() };
    let mut game = Game::new(Choice::Two, help, 1).expect("two");
    game.set_help(help);
    assert_eq!(game.help(), Help::default());
    assert!(!game.seen().helped && !game.seen().wraps);
}

#[test]
fn without_edges_the_snake_comes_back_at_the_other_side() {
    let mut game = helped(Help { no_edges: true, ..Help::default() });
    game.turn(Player::Leaf, Up);
    for _ in 0..14 {
        game.step();
    }
    assert_eq!(game.status, Status::Playing);
    game.set_help(Help::default());
    assert!(!game.seen().wraps);
}

#[test]
fn tries_count_in_the_maze_at_hand_and_the_next() {
    let choice = Choice::Maze { number: 1, speed: Speed::Normal };
    let mut game = Game::new(choice, Help { tries: 9, ..Help::default() }, 1).expect("a maze");
    assert_eq!(game.tries, 9);
    game.set_help(Help { tries: 5, ..Help::default() });
    assert_eq!(game.tries, 5);
    game.status = Status::Cleared;
    assert!(game.go_on().expect("a maze"));
    assert_eq!(game.tries, 5);
}

#[test]
fn the_snake_holds_for_a_second_and_then_crashes() {
    let mut game = holding();
    let (at, length) = (head(&game), game.snakes[0].body.len());
    // The move that was held back was the first of the second's nine.
    for _ in 0..8 {
        assert_eq!(game.step(), []);
        assert_eq!((head(&game), game.snakes[0].body.len()), (at, length));
    }
    assert!(matches!(game.step()[..], [Event::Ended(_)]));
}

#[test]
fn a_turn_while_the_snake_holds_saves_it() {
    let mut game = holding();
    let at = head(&game);
    assert_eq!(game.turn(Player::Leaf, Down), Turned::Back);
    assert_eq!(game.turn(Player::Leaf, Left), Turned::Taken);
    assert_eq!(game.step()[0], Event::Moved);
    assert_eq!(head(&game).x, at.x - 1);
}

#[test]
fn a_turn_that_takes_the_place_of_a_waiting_one_saves_too() {
    let mut game = holding();
    game.snakes[0].turns = [Up, Left].into();
    assert_eq!(game.turn(Player::Leaf, Right), Turned::Taken);
    assert_eq!(game.snakes[0].turns, [Right]);
}

#[test]
fn a_held_game_is_kept_and_read_back_as_it_was() {
    let game = holding();
    let text = serde_json::to_string(&game).expect("kept");
    assert_eq!(serde_json::from_str::<Game>(&text).expect("read"), game);
}
