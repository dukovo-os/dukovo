// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of games: the busiest frame of one, drawn by its loop at each
//! refresh (`dukui_speed::game`), in a window and over the whole screen. By
//! the clock, `draw` is the loop's work and the drawing of its frame, which a
//! screen of 60 a second leaves 16 ms for, and `missed` counts the frames
//! that came a refresh late.

use dukui_speed::GAME;
use dukui_speed::game::FIELD;

use super::motion::{MOVES, moving};
use super::{Play, Row, Way};
use crate::report::Report;
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-game", app_id: GAME };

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
    let window = stage.open(PROGRAM, args)?;
    stage.find(window, "image", FIELD)?;
    stage.put_pointer_away()?;
    moving(stage, way, report)
}
