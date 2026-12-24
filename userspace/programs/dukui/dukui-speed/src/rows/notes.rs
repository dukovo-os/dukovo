// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the Notes app over a million notes.

use std::time::Duration;

use dukui_actions_protocol::Arguments;
use dukui_driver::command::Button;
use dukui_speed::NOTES;
use wire_times::Input;

use super::{Asks, Pace, Play, Row, Step, Way, frames_of};
use crate::caller::Caller;
use crate::frames::Times;
use crate::report::{Amount, Report};
use crate::stage::{Place, Program, Stage};

const PROGRAM: Program = Program { file: "speed-notes", app_id: NOTES };

/// The newest note, which the list shows first once the notes are read.
const NEWEST: &str = "Note 1000000";

/// The ID of the oldest note, as an AI client writes it.
const OLDEST: &str = "1";

/// How far two fingers scroll in a step, in logical pixels: a brisk scroll
/// at 60 steps a second.
const FINGERS: f64 = 24.0;

/// The steps a list is scrolled one way before it is scrolled back.
pub(super) const ONE_WAY: u32 = 100;

/// How far the pointer drags a window's edge in a step.
const DRAG: f64 = 4.0;

/// The steps an edge is dragged one way before it is dragged back.
pub(super) const DRAGS: u32 = 25;

/// The word typed to the list, and the gap between its letters.
const WORD: &str = "note 5";
const BETWEEN_LETTERS: Duration = Duration::from_millis(100);

/// From one word to the next: long after the list has taken the word before
/// as ended, and shown its match.
const BETWEEN_WORDS: Duration = Duration::from_secs(3);

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "typing",
        about: "a letter in a note's title, with a million notes and two windows",
        play: Play::Steps {
            counted: Some(Pace::counted(50)),
            timed: Some(Pace::timed(200)),
            wire: Some(Asks::Input(Input::Key)),
            set: typing,
        },
    },
    Row {
        name: "typing_busy",
        about: "the same while the app keeps every core busy",
        play: Play::Steps {
            counted: None,
            timed: Some(Pace::timed(200)),
            wire: None,
            set: typing_busy,
        },
    },
    Row {
        name: "typing_called",
        about: "the same while an AI client asks the app for a note 1,000 times a second",
        play: Play::Own { ways: &[Way::Timed], measure: typing_called },
    },
    Row {
        name: "scroll",
        about: "two fingers scroll the million notes",
        play: Play::Steps {
            counted: Some(Pace::counted(2 * ONE_WAY)),
            timed: Some(SCROLL),
            wire: Some(Asks::Input(Input::Wheel)),
            set: scroll,
        },
    },
    Row {
        name: "scroll_busy",
        about: "the same while the app keeps every core busy",
        play: Play::Steps { counted: None, timed: Some(SCROLL), wire: None, set: scroll_busy },
    },
    Row {
        name: "type_ahead",
        about: "the letters \"note 5\" typed to the list of a million notes, which shows the match",
        play: Play::Steps {
            counted: Some(Pace::new(5, BETWEEN_WORDS)),
            timed: Some(Pace::new(20, BETWEEN_WORDS)),
            wire: None,
            set: type_ahead,
        },
    },
    Row {
        name: "resize",
        about: "the pointer drags the window's edge out and back",
        play: Play::Steps {
            counted: Some(Pace::counted(2 * DRAGS)),
            timed: Some(Pace::timed(8 * DRAGS)),
            wire: Some(Asks::Size),
            set: resize,
        },
    },
];

/// Ten seconds at the rate of a touchpad.
pub(super) const SCROLL: Pace = Pace::new(600, Duration::from_nanos(16_666_667));

fn typing(stage: &mut Stage) -> Result<Step, String> {
    set_to_type(stage, &[])
}

fn typing_busy(stage: &mut Stage) -> Result<Step, String> {
    set_to_type(stage, &["--busy"])
}

/// The query is for the text of the first note there is, whose digest and
/// answer are short: what is measured is the calls, not the copying.
fn typing_called(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    let socket = stage.take_calls(PROGRAM)?;
    let step = set_to_type(stage, &[])?;
    let note = Arguments::from_iter([("note".to_owned(), OLDEST.into())]);
    let caller = Caller::start(&socket, "note.text", note)?;
    let frames = frames_of(stage, 10, Pace::timed(200), step);
    // What the client met says more than what the frames then lack.
    let tally = caller.finish()?;
    report.say_times(&Times::of(&frames?));
    report.say("calls", Amount::Times(tally.due));
    report.say("calls_answered", Amount::Times(tally.answered));
    Ok(())
}

/// Two windows, of which the second has a new note's title in hand. The
/// note is the newest, so each letter changes the first row of both lists.
pub(super) fn set_to_type(stage: &mut Stage, args: &[&str]) -> Result<Step, String> {
    let first = open(stage, args)?;
    stage.press("Ctrl+Shift+N")?;
    let second = stage.new_window(PROGRAM, &[first])?;
    stage.find(second, "item", NEWEST)?;
    stage.bring_forward(second)?;
    stage.press("Ctrl+N")?;
    stage.wait_for_field(second, "Title")?;
    Ok(letters())
}

/// A letter a step, the alphabet over and over.
pub(super) fn letters() -> Step {
    Box::new(|stage, number| {
        let letter = char::from(b'a' + u8::try_from(number % 26).unwrap_or_default());
        stage.type_text(letter.encode_utf8(&mut [0; 4]))
    })
}

/// The list with the keyboard. Each word is typed from the top of the list,
/// where Home takes it.
fn type_ahead(stage: &mut Stage) -> Result<Step, String> {
    let window = open(stage, &[])?;
    let row = stage.find(window, "item", NEWEST)?;
    stage.click(Button::Left, row)?;
    Ok(Box::new(|stage, _| {
        stage.press("Home")?;
        for letter in WORD.chars() {
            stage.type_text(letter.encode_utf8(&mut [0; 4]))?;
            std::thread::sleep(BETWEEN_LETTERS);
        }
        Ok(())
    }))
}

fn scroll(stage: &mut Stage) -> Result<Step, String> {
    set_to_scroll(stage, &[])
}

fn scroll_busy(stage: &mut Stage) -> Result<Step, String> {
    set_to_scroll(stage, &["--busy"])
}

/// The pointer over the list, and the fingers down.
fn set_to_scroll(stage: &mut Stage, args: &[&str]) -> Result<Step, String> {
    let window = open(stage, args)?;
    let row = stage.find(window, "item", NEWEST)?;
    stage.point(row)?;
    Ok(fingers())
}

/// Two fingers over what the pointer is on, a while down and as far up again.
/// Off the wire it is a wheel that turns, which the desktops of other toolkits
/// have too: a frame answers a click of it, where fingers would never leave a
/// silence.
pub(super) fn fingers() -> Step {
    Box::new(|stage, number| {
        let down = (number / ONE_WAY).is_multiple_of(2);
        if stage.way() == Way::Wire {
            return stage.wheel(down);
        }
        stage.fingers(if down { FINGERS } else { -FINGERS })
    })
}

fn resize(stage: &mut Stage) -> Result<Step, String> {
    set_to_resize(stage, &[])
}

/// The Notes app, opened with `args`, with its edge ready to be dragged.
pub(super) fn set_to_resize(stage: &mut Stage, args: &[&str]) -> Result<Step, String> {
    let window = open(stage, args)?;
    drag_edge(stage, window)
}

/// The pointer on the right edge of `window`, with the button down, to be
/// dragged out and back.
pub(super) fn drag_edge(stage: &mut Stage, window: u32) -> Result<Step, String> {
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
