// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-test`: a DukUI window for the tests of test images, which
//! `dukui-driver` drives from outside (ADR 1039). Like the driver, it is
//! carried by a test and is in no image's programs.
//!
//! `dukui-test window [--name NAME]` opens one window through DukUI's
//! Wayland platform and draws it in one color. The window is titled
//! `DukUI test NAME` and has the app ID `org.dukovo.DukuiTest`. NAME is
//! `test` if none is given, and is the name of a file: it has no `/` in
//! it. The program says a line on its standard output for each thing it
//! hears, a word and the name first:
//!
//! - `shown NAME WIDTHxHEIGHT`: the window's first frame was presented on
//!   a screen, with that many pixels;
//! - `key NAME KEY`: a key was pressed while the window had the keyboard,
//!   where KEY is the character it types, or its name in lowercase if it
//!   types none (`enter`, `tab`, `f5`, `shift`); a key held down says it
//!   once, and a release says nothing;
//! - `color NAME RRGGBB`: the frame in the color that was asked for was
//!   presented;
//! - `closed NAME`: the window is closed, by the window server's request
//!   or by `quit`, and the program ends.
//!
//! `dukui-test frames [--name NAME]` opens a window of 160 by 100 points
//! with the same title and app ID and draws it through DukUI's render
//! thread: a base of one color, and a square layer that a spring moves
//! along X, back and forth, so that a window that shows is never still.
//! It says these lines of the `window` mode, `color` and `closed`, and
//! these of its own:
//!
//! - `shown NAME WIDTHxHEIGHT`: the first frame was presented, with that
//!   many pixels;
//! - `hidden NAME` and `visible NAME`: the window server says nobody can
//!   see the window, and that somebody can again;
//! - `hinted NAME` and `canceled NAME`: the window server says the hidden
//!   window will likely show soon, and that it will not;
//! - `spare NAME made` and `spare NAME freed`: the render thread made a
//!   buffer for the hinted window, and let it go as the show did not
//!   come;
//! - `reshown NAME made M`: the first frame drawn after the window was
//!   visible again was presented, and M buffers were made for it;
//! - `timeline NAME frames F missed M`: the window's timeline holds F
//!   frames, M of them presented after the refresh they were drawn for,
//!   and the next line, `timeline NAME kept` or `timeline NAME short`,
//!   says whether F is 30 or more;
//! - `failed NAME WHY`: the render thread could not draw the window.
//!
//! The window server going away ends the program with status 1. A
//! window that is not visible has no frame drawn, and the timeline is
//! read on a timer of its own only while a `shown`, `color` or `reshown`
//! line waits.
//!
//! It listens on a Unix socket, `dukui-test/NAME` in the folder
//! `XDG_RUNTIME_DIR` names, or `/tmp/dukui-test/NAME` where the
//! environment names none; a program that starts while a window of the
//! same name listens ends with status 1. Each line written to the socket
//! asks for one thing, and `dukui-driver tell` writes it: `color RRGGBB`
//! (six hexadecimal digits of red, green and blue) draws the window in
//! that color and says `color` once the frame is presented, `timeline`
//! says the two timeline lines of the `frames` mode, and `quit` closes
//! the window, after its timeline lines in that mode. A line that is
//! none of these is said on the standard error and does nothing.
//!
//! It waits in DukUI's event loop for the window server and the socket
//! together. The `window` mode starts no thread and polls on no timer;
//! the `frames` mode runs the render thread, which wakes the loop. It ends
//! with status 0 when the window was closed, and 1 when it could not open,
//! the window server went away, or the command line is wrong, with the
//! reason or the usage on the standard error.

#![forbid(unsafe_code)]

mod frames;
mod socket;
mod told;
mod window;

use std::process::ExitCode;

use dukui_platform::{EventLoop, Platform, PlatformError, Wayland};

use socket::Listening;
use window::TestWindow;

const USAGE: &str = "usage: dukui-test window|frames [--name NAME]";

/// How the window is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// One color, in frames the program hands over itself.
    Window,
    /// A base and a moving layer, through the render thread.
    Frames,
}

/// What the command line asks for: the mode and the window's name.
fn command_of(words: &[String]) -> Result<(Mode, String), String> {
    let mode = match words.first().map(String::as_str) {
        Some("window") => Mode::Window,
        Some("frames") => Mode::Frames,
        _ => return Err(USAGE.to_owned()),
    };
    match &words[1..] {
        [] => Ok((mode, "test".to_owned())),
        [option, name] if option == "--name" => Ok((mode, name.clone())),
        _ => Err(USAGE.to_owned()),
    }
}

/// Opens the window `name` of the `window` mode and runs until it closes.
fn run(name: &str) -> Result<(), String> {
    let mut listening = Listening::start(name)?;
    let mut platform = Wayland::connect().map_err(|why| format!("no window: {why}"))?;
    let mut waits = EventLoop::new().map_err(|why| format!("the event loop: {why}"))?;
    let mut window = TestWindow::open(&mut platform, name).map_err(|why| why.to_string())?;
    while !window.over() {
        listening.wait(&mut waits, &mut platform).map_err(|why| why.to_string())?;
        let mut said = Vec::new();
        for event in platform.events() {
            said.extend(window.heard(&mut platform, event).map_err(|why| why.to_string())?);
        }
        for told in listening.told() {
            said.extend(window.told(&mut platform, told).map_err(|why| why.to_string())?);
        }
        for line in said {
            println!("{line}");
        }
    }
    // The requests that close the window are sent before the program
    // ends. Nothing is read: the window server is told, and that is all.
    match platform.prepare() {
        Ok(_) | Err(PlatformError::Gone) => Ok(()),
        Err(why) => Err(why.to_string()),
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let ran = command_of(&words).and_then(|(mode, name)| match mode {
        Mode::Window => run(&name),
        Mode::Frames => frames::run(&name),
    });
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("dukui-test: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_name_is_test_unless_it_is_given() {
        assert_eq!(command_of(&words("window")), Ok((Mode::Window, "test".to_owned())));
        assert_eq!(command_of(&words("window --name one")), Ok((Mode::Window, "one".to_owned())));
        assert_eq!(command_of(&words("frames")), Ok((Mode::Frames, "test".to_owned())));
        assert_eq!(command_of(&words("frames --name f3")), Ok((Mode::Frames, "f3".to_owned())));
    }

    #[test]
    fn anything_else_is_the_usage() {
        for line in
            ["", "windows", "window --name", "window --title one", "window one", "frames --name"]
        {
            assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
    }
}
