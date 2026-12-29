// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A hundred games whose ends stand in `recorded.txt`, so that debug and
//! release builds, this computer and any other, come to the same. A change
//! of a rule or a level changes them: `RUBBLE_BLESS=1` writes them anew.

use std::fmt::Write as _;

use super::player::Player;
use super::*;

const GAMES: u64 = 100;
/// The steps that are recorded of each.
const LONG: u32 = 45 * STEPS;

/// The state as one number: FNV-1a of the game as it is kept.
fn digest(game: &Game) -> u64 {
    let kept = serde_json::to_string(game).expect("kept");
    kept.bytes().fold(0xcbf2_9ce4_8422_2325, |digest, byte| {
        (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A line for how the game of `number` stands after [`LONG`] steps.
fn line(number: u64) -> String {
    let level = (number % 24) as u8 + 1;
    let speed = [Speed::Fast, Speed::Normal, Speed::Relaxed][(number / 24 % 3) as usize];
    let choice = Choice::Journey { level, speed };
    let mut game = Game::new(choice, Help::default(), number).expect("a level");
    let mut player = Player::new(number, 12);
    for _ in 0..LONG {
        if game.status() == Status::Cleared {
            game.go_on();
        }
        let input = player.plays(&game);
        let _ = game.step(input);
    }
    let seen = game.seen();
    format!(
        "{number} level {} score {} lives {} left {} fallen {} paddle {} state {:016x}",
        game.level,
        seen.score,
        seen.lives,
        seen.left,
        seen.fallen,
        seen.paddle.at,
        digest(&game)
    )
}

#[test]
fn recorded_games_end_as_they_did() {
    // REUSE-IgnoreStart
    let mut text = "# SPDX-FileCopyrightText: 2026 The Dukovo contributors\n\
                    # SPDX-License-Identifier: Apache-2.0 OR MIT\n"
        .to_owned();
    // REUSE-IgnoreEnd
    for number in 0..GAMES {
        writeln!(text, "{}", line(number)).expect("a line");
    }
    if std::env::var_os("RUBBLE_BLESS").is_some() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/rules/tests/recorded.txt");
        std::fs::write(path, &text).expect("written");
        return;
    }
    for (game, recorded) in text.lines().zip(include_str!("recorded.txt").lines()) {
        assert_eq!(game, recorded);
    }
    assert_eq!(text.lines().count(), include_str!("recorded.txt").lines().count());
}
