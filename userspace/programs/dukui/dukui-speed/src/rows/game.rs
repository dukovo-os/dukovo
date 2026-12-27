// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of games: the busiest frame of one, drawn by its loop at each
//! refresh (`dukui_speed::game`), in a window and over the whole screen. By
//! the clock, `draw` is the loop's work and the drawing of its frame, which a
//! screen of 60 a second leaves 16 ms for, and `missed` counts the frames
//! that came a refresh late. Counted, a step is a round of
//! [`ROUND`](dukui_speed::game::ROUND) frames.

use std::time::Duration;

use dukui_speed::GAME;
use dukui_speed::game::{FIELD, ROUND_KEYS};

use super::motion::{MOVES, moving};
use super::{Pace, Play, Row, Way, count};
use crate::report::Report;
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-game", app_id: GAME };

/// The rounds that are counted. Each ends before the next also where a frame
/// takes two refreshes, as a frame over the whole screen does on the counting
/// machine.
const ROUNDS: Pace = Pace::new(20, Duration::from_millis(503));

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "game",
        about: "a game at its busiest is played in a window for ten seconds",
        play: Play::Own { ways: MOVES, measure: in_window },
    },
    Row {
        name: "game_full",
        about: "a game at its busiest is played over the whole screen for ten seconds",
        play: Play::Own { ways: MOVES, measure: full_screen },
    },
];

fn in_window(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    played(stage, &[], way, report)
}

fn full_screen(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    played(stage, &["--full-screen"], way, report)
}

fn played(stage: &mut Stage, args: &[&str], way: Way, report: &mut Report) -> Result<(), String> {
    let in_rounds: &[&str] = if way == Way::Counted { &["--in-rounds"] } else { &[] };
    let window = stage.open(PROGRAM, &[args, in_rounds].concat())?;
    stage.find(window, "image", FIELD)?;
    stage.put_pointer_away()?;
    if way != Way::Counted {
        return moving(stage, way, report);
    }
    stage.wait_active(window)?;
    count(stage, ROUNDS, Box::new(|stage, _| stage.press(ROUND_KEYS)), report)
}
