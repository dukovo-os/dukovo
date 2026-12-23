// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a window: its tabs, the whole screen, and a layout of the
//! app's own laid out again as the window changes width.

use dukui_driver::command::Button;
use dukui_speed::WINDOW;

use super::notes::{DRAGS, drag_edge};
use super::{Pace, Play, Row, Step};
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-window", app_id: WINDOW };

/// The steps of a row that goes there and back: even, so that each pass ends
/// where it began.
const THERE_AND_BACK: u32 = 20;

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "tabs",
        about: "a switch between two tabs that each hold a list of 1,000 rows",
        play: Play::Steps {
            counted: Some(Pace::counted(THERE_AND_BACK)),
            timed: Some(Pace::timed(100)),
            wire: None,
            set: tabs,
        },
    },
    Row {
        name: "full_screen",
        about: "the window enters full screen or leaves it",
        play: Play::Steps {
            counted: Some(Pace::counted(THERE_AND_BACK)),
            timed: Some(Pace::timed(40)),
            wire: None,
            set: full_screen,
        },
    },
    Row {
        name: "layout",
        about: "the pointer drags the edge of a masonry of 200 pictures, a layout of the app's own",
        play: Play::Steps {
            counted: Some(Pace::counted(2 * DRAGS)),
            timed: Some(Pace::timed(8 * DRAGS)),
            wire: None,
            set: masonry,
        },
    },
];

fn tabs(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open(PROGRAM, &[])?;
    let first = stage.find(window, "tab", "First")?;
    // The strip has the keyboard after a click on a tab of it.
    stage.click(Button::Left, first)?;
    Ok(Box::new(|stage, _| stage.press("Ctrl+Tab")))
}

fn full_screen(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open(PROGRAM, &[])?;
    stage.find(window, "tab", "First")?;
    Ok(Box::new(|stage, _| stage.press("F11")))
}

fn masonry(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open(PROGRAM, &["--masonry"])?;
    stage.find(window, "image", "Picture 1")?;
    drag_edge(stage, window)
}
