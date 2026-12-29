// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Games, walls and results for the previews and the tests.

use std::sync::Arc;

use dukui::prelude::*;

use super::book::Kept;
use crate::kept::Results;
use crate::rules::seen::Seen;
use crate::rules::tests::player::Player;
use crate::rules::{Choice, Ending, Game, Help, STEPS, Speed, Status};
use crate::walls::{Wall, read};

/// The wall of the drawing "Your wall".
const CASTLE: &str = "rubble 1\nname: My first castle\nplace: Summit\n\n\
    ......tttt......\n\
    .....tcccct.....\n\
    ....tcssssct....\n\
    ....cs....sc....\n\
    ...ts..gg..st...\n\
    ...ii......ii...\n";
const TOWER: &str = "rubble 1\nname: Two towers\nplace: Quarry\n\n\
    .cccc......cccc.\n\
    .cssc......cssc.\n\
    .cttc......cttc.\n\
    ..tt........tt..\n\
    ..tt........tt..\n";
const RACK: &str = "rubble 1\nname: Glass rack\nplace: Glassworks\n\n\
    gggggggggggggggg\n\
    g..g..g..g..g..g\n\
    gggggggggggggggg\n\
    ..m..........m..\n";

pub(super) fn december(day: u8) -> Date {
    Date::new(2026, 12, day).expect("the day is one there is")
}

pub(super) fn wall(text: &str) -> Wall {
    read(text.as_bytes()).unwrap_or_else(|wrong| panic!("{wrong}"))
}

/// The walls of the drawing "Your walls", each with its ID. The castle has
/// a gap under its top, so it stands on nothing.
pub(super) fn walls() -> Vec<(String, Wall)> {
    let named = |id: &str, text| (id.to_owned(), wall(text));
    vec![named("castle", CASTLE), named("two-towers", TOWER), named("glass-rack", RACK)]
}

pub(super) fn game(choice: Choice) -> Game {
    Game::new(choice, Help::default(), 7).expect("the choice is one there is")
}

pub(super) fn journey(level: u8) -> Choice {
    Choice::Journey { level, speed: Speed::Normal }
}

/// A game of `choice` as a simple player has it once `is_enough`.
pub(super) fn until(choice: Choice, is_enough: impl Fn(&Game) -> bool) -> Game {
    let mut game = game(choice);
    let mut player = Player::new(3, 0);
    for _ in 0..STEPS * 60 * 6 {
        if is_enough(&game) {
            return game;
        }
        let input = player.plays(&game);
        let _ = game.step(input).count();
    }
    panic!("the player never came so far")
}

/// The game of level 8 after so many seconds of play.
pub(super) fn played(seconds: u64) -> Game {
    until(journey(8), |game| {
        game.status() == Status::Playing && game.seen().played_ms >= seconds * 1000
    })
}

/// The game of level 8 whose level is cleared.
pub(super) fn cleared() -> Game {
    until(journey(8), |game| game.status() == Status::Cleared)
}

/// The game of level 8 after its last ball.
pub(super) fn lost() -> Game {
    let mut game = played(40);
    while !matches!(game.status(), Status::Over(_)) {
        let send = game.status() == Status::Waiting;
        let _ = game.step(crate::rules::Input { send, ..Default::default() }).count();
    }
    assert_eq!(game.status(), Status::Over(Ending::NoLives));
    game
}

pub(super) fn kept(game: Game) -> Kept {
    Kept { game: Arc::new(game), wall: None }
}

/// What a game with these numbers shows at its end.
fn seen(level: u8, points: u32, fall: u32) -> Seen {
    let mut seen = game(journey(level)).seen();
    (seen.score, seen.score_here, seen.largest_fall) = (points, points, fall);
    (seen.broken, seen.fallen, seen.played_ms) = (points / 60, points / 40, 240_000);
    seen.status = Status::Over(Ending::NoLives);
    seen
}

/// The results after some games of the journey up to level 8, and of the
/// person's own walls.
pub(super) fn results() -> Results {
    let mut results = Results::default();
    let games = [(3, 4100, 6), (4, 7350, 9), (5, 9800, 11), (6, 12_400, 8), (7, 18_120, 14)];
    for (day, (level, points, fall)) in (10..).zip(games) {
        results.record(&seen(level, points, fall), &journey(level), None, december(day));
    }
    for (day, points) in [(18, 16_400), (21, 21_300)] {
        results.record(&seen(8, points, 14), &journey(8), None, december(day));
    }
    for level in 1..8 {
        results.level_cleared(&seen(level, 1200 + u32::from(level) * 290, 6 + u32::from(level)));
    }
    results.level_cleared(&seen(8, 3240, 14));
    results.reached = 8;
    let own = Choice::Wall { wall: Box::new(wall(TOWER)), speed: Speed::Normal };
    let mut cleared = seen(1, 4120, 9);
    (cleared.level, cleared.status) = (None, Status::Over(Ending::WallCleared));
    results.record(&cleared, &own, Some("two-towers"), december(22));
    results.made_by("glass-rack", Some("Assistant".to_owned()));
    results
}
