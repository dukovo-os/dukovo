// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-test`: a DukUI window for the tests of test images, which
//! `dukui-driver` drives from outside (ADR 1039).
//!
//! `dukui-test window [--name NAME]` opens one window through DukUI's
//! Wayland platform, draws it in one color, and says a line on its
//! standard output for each thing it hears: `shown NAME WIDTHxHEIGHT` at
//! its first presented frame, `key NAME KEY` for each key press and
//! `closed NAME` when the window closes. Lines for `color RRGGBB` and
//! `quit` come on a Unix socket, which `dukui-driver tell` writes to.
//!
//! It waits in DukUI's event loop for the window server and the socket
//! together, and sleeps and polls on no timer.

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
    let mut platform = Wayland::connect().map_err(|why| format!("no window: {why}"))?;
    let mut listening = Listening::start(name)?;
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
    let name = name_of(&words).and_then(|name| {
        if socket::valid(&name) {
            return Ok(name);
        }
        Err(format!("`{name}` is not a name for a window: it is empty or has a `/` in it"))
    });
    match name.and_then(|name| run(&name)) {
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
