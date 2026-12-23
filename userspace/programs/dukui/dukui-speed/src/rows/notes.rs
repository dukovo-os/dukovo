// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the Notes app over a million notes.

use std::time::Duration;

use dukui_driver::command::Button;
use dukui_speed::NOTES;

use super::{Pace, Play, Row, Step};
use crate::stage::{Place, Program, Stage};

const PROGRAM: Program = Program { file: "speed-notes", app_id: NOTES };

/// The newest note, which the list shows first once the notes are read.
const NEWEST: &str = "Note 1000000";

/// What the window says where the open note would be, before one is open.
const NONE_OPEN: &str = "Pick a note, or make a new one";

/// How far two fingers scroll in a step, in logical pixels: a brisk scroll
/// at 60 steps a second.
const FINGERS: f64 = 24.0;

/// The steps a list is scrolled one way before it is scrolled back.
const ONE_WAY: u32 = 100;

/// How far the pointer drags a window's edge in a step.
const DRAG: f64 = 4.0;

/// The steps an edge is dragged one way before it is dragged back.
const DRAGS: u32 = 25;

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "typing",
        about: "a letter in a note's title, with a million notes and two windows",
        play: Play::Steps {
            counted: Some(Pace::counted(50)),
            timed: Some(Pace::timed(200)),
            set: typing,
        },
    },
    Row {
        name: "typing_busy",
        about: "the same while the app keeps every core busy",
        play: Play::Steps { counted: None, timed: Some(Pace::timed(200)), set: typing_busy },
    },
    Row {
        name: "scroll",
        about: "two fingers scroll the million notes",
        play: Play::Steps {
            counted: Some(Pace::counted(2 * ONE_WAY)),
            timed: Some(SCROLL),
            set: scroll,
        },
    },
    Row {
        name: "scroll_busy",
        about: "the same while the app keeps every core busy",
        play: Play::Steps { counted: None, timed: Some(SCROLL), set: scroll_busy },
    },
    Row {
        name: "resize",
        about: "the pointer drags the window's edge out and back",
        play: Play::Steps {
            counted: Some(Pace::counted(2 * DRAGS)),
            timed: Some(Pace::timed(8 * DRAGS)),
            set: resize,
        },
    },
];

/// Ten seconds at the rate of a touchpad.
const SCROLL: Pace = Pace::new(600, Duration::from_nanos(16_666_667));

fn typing(stage: &mut Stage) -> Result<Step, String> {
    set_to_type(stage, &[])
}

fn typing_busy(stage: &mut Stage) -> Result<Step, String> {
    set_to_type(stage, &["busy"])
}

/// Two windows, of which the second has a new note's title in hand. The
/// note is the newest, so each letter changes the first row of both lists.
fn set_to_type(stage: &mut Stage, args: &[&str]) -> Result<Step, String> {
    let first = open(stage, args)?;
    stage.press("Ctrl+Shift+N")?;
    let second = stage.new_window(PROGRAM, &[first])?;
    stage.find(second, "item", NEWEST)?;
    let aside = stage.find(second, "label", NONE_OPEN)?;
    stage.bring_forward(second, aside)?;
    stage.press("Ctrl+N")?;
    stage.wait_for_text_field()?;
    Ok(Box::new(|stage, number| {
        let letter = char::from(b'a' + u8::try_from(number % 26).unwrap_or_default());
        stage.type_text(letter.encode_utf8(&mut [0; 4]))
    }))
}

fn scroll(stage: &mut Stage) -> Result<Step, String> {
    set_to_scroll(stage, &[])
}

fn scroll_busy(stage: &mut Stage) -> Result<Step, String> {
    set_to_scroll(stage, &["busy"])
}

/// The pointer over the list, and the fingers down.
fn set_to_scroll(stage: &mut Stage, args: &[&str]) -> Result<Step, String> {
    let window = open(stage, args)?;
    let row = stage.find(window, "item", NEWEST)?;
    stage.point(row)?;
    Ok(Box::new(|stage, number| {
        let down = (number / ONE_WAY).is_multiple_of(2);
        stage.fingers(if down { FINGERS } else { -FINGERS })
    }))
}

/// The pointer on the right edge of the window, with the button down.
fn resize(stage: &mut Stage) -> Result<Step, String> {
    let window = open(stage, &[])?;
    let area = stage.area(window)?;
    // The window server's frame begins right after the window.
    let edge = Place {
        x: area.corner.x + area.width + 1.0,
        y: area.corner.y + (area.height / 2.0).round(),
    };
    stage.point(edge)?;
    stage.button(Button::Left, true)?;
    Ok(Box::new(move |stage, number| {
        let place = number % (2 * DRAGS);
        let out = if place < DRAGS { place + 1 } else { 2 * DRAGS - place - 1 };
        stage.point(Place { x: edge.x + DRAG * f64::from(out), ..edge })
    }))
}

/// Opens the app and waits until it has read its notes.
fn open(stage: &mut Stage, args: &[&str]) -> Result<u32, String> {
    let window = stage.open(PROGRAM, args)?;
    stage.find(window, "item", NEWEST)?;
    Ok(window)
}
