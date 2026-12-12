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
//! It listens on a Unix socket, `dukui-test/NAME` in the folder
//! `XDG_RUNTIME_DIR` names, or `/tmp/dukui-test/NAME` where the
//! environment names none; a program that starts while a window of the
//! same name listens ends with status 1. Each line written to the socket
//! asks for one thing, and `dukui-driver tell` writes it: `color RRGGBB`
//! (six hexadecimal digits of red, green and blue) draws the window in
//! that color and says `color` once the frame is presented, and `quit`
//! closes the window. A line that is neither is said on the standard
//! error and does nothing.
//!
//! It waits in DukUI's event loop for the window server and the socket
//! together, starts no thread, and sleeps and polls on no timer. It ends
//! with status 0 when the window was closed, and 1 when it could not open,
//! the window server went away, or the command line is wrong, with the
//! reason or the usage on the standard error.

#![forbid(unsafe_code)]

mod socket;
mod told;
mod window;

use std::process::ExitCode;

use dukui_platform::{EventLoop, Platform, PlatformError, Wayland};

use socket::Listening;
use window::TestWindow;

const USAGE: &str = "usage: dukui-test window [--name NAME]";

/// What the command line asks for: the window's name.
fn name_of(words: &[String]) -> Result<String, String> {
    match words {
        [window] if window == "window" => Ok("test".to_owned()),
        [window, option, name] if window == "window" && option == "--name" => Ok(name.clone()),
        _ => Err(USAGE.to_owned()),
    }
}

/// Opens the window `name` and runs until it closes.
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
    match name_of(&words).and_then(|name| run(&name)) {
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
        assert_eq!(name_of(&words("window")), Ok("test".to_owned()));
        assert_eq!(name_of(&words("window --name one")), Ok("one".to_owned()));
    }

    #[test]
    fn anything_else_is_the_usage() {
        for line in ["", "windows", "window --name", "window --title one", "window one"] {
            assert_eq!(name_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
    }
}
