// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A whole window drawn anew at each step (`dukui_speed::redraw`): timed as
//! it ships, and counted with the drawing split as on four CPUs, which the
//! one CPU of the counting machine would not do.

use dukui_speed::REDRAW;
use dukui_speed::redraw::{COOL, FLIP_KEYS};

use super::{Pace, Play, Row, Step};
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-redraw", app_id: REDRAW };

/// What has the app of the measuring build split its work as on four CPUs.
const FOUR_CPUS: (&str, &str) = ("DUKUI_POOL_CPUS", "4");

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "redraw",
        about: "Space changes every pixel of a window",
        play: Play::Steps { counted: None, timed: Some(Pace::timed(200)), wire: None, set: redraw },
    },
    Row {
        name: "redraw_split",
        about: "the same, the frame split as on four CPUs",
        play: Play::Steps {
            counted: Some(Pace::counted(50)),
            timed: None,
            wire: None,
            set: redraw_split,
        },
    },
];

fn redraw(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open(PROGRAM, &[])?;
    flips(stage, window)
}

fn redraw_split(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open_measuring(PROGRAM, &[], &[FOUR_CPUS])?;
    flips(stage, window)
}

fn flips(stage: &mut Stage, window: u32) -> Result<Step, String> {
    stage.find(window, "image", COOL)?;
    stage.wait_active(window)?;
    Ok(Box::new(|stage, _| stage.press(FLIP_KEYS)))
}
