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
//! - `secret NAME`: a text was copied that is marked as a secret;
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
//! `dukui-test input pad|copier` runs one of two whole DukUI apps, through
//! `App::launch`, for the keys of the `dukui-input` test: the pad, whose
//! window shows four buttons and takes a paste, and the copier, whose
//! window copies a text. They are described in `input.rs`; each says a
//! line on its standard output for what its commands did, and they take
//! no socket.
//!
//! `dukui-test text` runs one whole DukUI app for the keys, the input
//! method and the primary selection of the `dukui-text` test: a window
//! with the text fields Name and Arabic and the text area Notes, which
//! says each text it makes in one line, `name=TEXT`, `arabic=TEXT` or
//! `notes=TEXT`. It is described in `text.rs`, and takes no socket.
//!
//! `dukui-test widgets` runs one whole DukUI app for the `dukui-widgets`
//! test: a window with a menu bar and a button, a menu opened by keys and
//! by the pointer, an item that runs, and a dialog attached to the window
//! that is answered. It is described in `widgets.rs`, and takes no socket.
//!
//! `dukui-test game` runs one whole DukUI app for the `dukui-game-canvas`
//! test: a game's window, full screen, whose loop holds the pointer, counts
//! what the mouse reports and goes on where the last start left it. It is
//! described in `game.rs`, and takes no socket.
//!
//! `dukui-test notes` runs one whole DukUI app whose windows come back,
//! for the `dukui-reconnect` test: a window with a button that counts,
//! which goes on while the window server ends and another is started.
//! `dukui-test notes LINK` opens a link with the app that runs. It is
//! described in `notes.rs`, and takes no socket.
//!
//! `dukui-test time FILE` runs one whole DukUI app for the `dukui-time`
//! test: it says each change of the clock, the time zone, the network and
//! the power, what becomes of FILE, and each second while somebody can see
//! its window. It is described in `time.rs`, and takes no socket.
//!
//! `dukui-test sample [LINK]` runs the app of notes for the `dukui-actions`
//! test, which has actions that AI clients call. The test installs the
//! program in a bundle. It is described in `sample.rs`, and takes no socket.
//!
//! `dukui-test slips [FILE]` runs the app of slips for the `atlas-apps`
//! test, which opens, saves and is handed files. The test installs the
//! program in a bundle. It is described in `slips.rs`, and takes no socket.
//!
//! `dukui-test works-in APP-ID` runs the app that works in a folder for the
//! `atlas-in-place` test. The test installs the program in two bundles. It is
//! described in `works_in.rs`, and takes no socket.
//!
//! `dukui-test mends` runs the app that changes a service's file for the
//! `text-system-file` test, as an administrator and checked. The test
//! installs the program in a bundle. It is described in `mends.rs`, and
//! takes no socket.
//!
//! `dukui-test asks` runs the app that asks for the screen, for control and
//! for the fonts, for the `dukui-permissions` test. The test installs the
//! program in a bundle. It is described in `asks.rs`, and takes no socket.
//!
//! `dukui-test pane` runs the app with Terminal in its window, for the
//! `desktop-pane` test. The test installs the program in a bundle. It is
//! described in `pane.rs`, and takes no socket.
//!
//! The window server going away ends the program with status 1, but for
//! the whole apps, which look for the next one for a minute. A window
//! that is not visible has no frame drawn, and the timeline is read on a
//! timer of its own only while a `shown`, `color` or `reshown` line waits.
//!
//! It listens on a Unix socket, `dukui-test/NAME` in the folder
//! `XDG_RUNTIME_DIR` names, or `/tmp/dukui-test/NAME` where the
//! environment names none; a program that starts while a window of the
//! same name listens ends with status 1. Each line written to the socket
//! asks for one thing, and `dukui-driver tell` writes it: `color RRGGBB`
//! (six hexadecimal digits of red, green and blue) draws the window in
//! that color and says `color` once the frame is presented, `secret` has
//! the window of the `window` mode copy `dukui-test-secret`, marked as a
//! secret as a password manager marks a password, at the next key that it
//! hears, `timeline` says the two timeline lines of the `frames` mode, and
//! `quit` closes the window, after its timeline lines in that mode. A line
//! that is none of these is said on the standard error and does nothing.
//!
//! It waits in DukUI's event loop for the window server and the socket
//! together. The `window` mode starts no thread and polls on no timer;
//! the `frames` mode runs the render thread, which wakes the loop. It ends
//! with status 0 when the window was closed, and 1 when it could not open,
//! the window server went away, or the command line is wrong, with the
//! reason or the usage on the standard error.

#![forbid(unsafe_code)]

mod asks;
mod frames;
mod game;
mod input;
mod mends;
mod notes;
mod pane;
mod sample;
mod slips;
mod socket;
mod text;
mod time;
mod told;
mod widgets;
mod window;
mod works_in;

use std::process::ExitCode;

use dukui_platform::{EventLoop, Platform, PlatformError, Wayland};

use socket::Listening;
use window::TestWindow;

const USAGE: &str = "usage: dukui-test window|frames [--name NAME]\n       dukui-test input pad|copier\n       dukui-test text\n       dukui-test widgets\n       dukui-test game\n       dukui-test notes [LINK]\n       dukui-test sample [LINK]\n       dukui-test slips [FILE]\n       dukui-test works-in APP-ID\n       dukui-test mends\n       dukui-test asks\n       dukui-test time FILE";

/// How the window is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// One color, in frames the program hands over itself.
    Window,
    /// A base and a moving layer, through the render thread.
    Frames,
    /// One of the two apps of the `dukui-input` test, run whole.
    Input(input::Which),
    /// The app of the `dukui-text` test, run whole.
    Text,
    /// The app of the `dukui-widgets` test, run whole.
    Widgets,
    /// The app of the `dukui-game-canvas` test, run whole.
    Game,
    /// The app of the `dukui-reconnect` test, run whole.
    Notes,
    /// The app of the `dukui-time` test, run whole.
    Time,
    /// The app of the `dukui-actions` test, run whole.
    Sample,
    /// The app of the `atlas-apps` test, run whole.
    Slips,
    /// The app of the `atlas-in-place` test, run whole.
    WorksIn,
    /// The app of the `text-system-file` test, run whole.
    Mends,
    /// The app of the `dukui-permissions` test, run whole.
    Asks,
    /// The app of the `desktop-pane` test, run whole.
    Pane,
}

/// What the command line asks for: the mode and the window's name.
fn command_of(words: &[String]) -> Result<(Mode, String), String> {
    if let [input, which] = words
        && input == "input"
    {
        return match which.as_str() {
            "pad" => Ok((Mode::Input(input::Which::Pad), which.clone())),
            "copier" => Ok((Mode::Input(input::Which::Copier), which.clone())),
            _ => Err(USAGE.to_owned()),
        };
    }
    if words == ["text"] {
        return Ok((Mode::Text, "text".to_owned()));
    }
    if words == ["widgets"] {
        return Ok((Mode::Widgets, "widgets".to_owned()));
    }
    if words == ["game"] {
        return Ok((Mode::Game, "game".to_owned()));
    }
    if words.first().is_some_and(|word| word == "notes") && words.len() <= 2 {
        return Ok((Mode::Notes, "notes".to_owned()));
    }
    if words.first().is_some_and(|word| word == "sample") && words.len() <= 2 {
        return Ok((Mode::Sample, "sample".to_owned()));
    }
    if words.first().is_some_and(|word| word == slips::MODE) && words.len() <= 2 {
        return Ok((Mode::Slips, slips::MODE.to_owned()));
    }
    if let [mode, app] = words
        && mode == works_in::MODE
    {
        return Ok((Mode::WorksIn, app.clone()));
    }
    if words == [mends::MODE] {
        return Ok((Mode::Mends, mends::MODE.to_owned()));
    }
    if words == [asks::MODE] {
        return Ok((Mode::Asks, asks::MODE.to_owned()));
    }
    if words == [pane::MODE] {
        return Ok((Mode::Pane, pane::MODE.to_owned()));
    }
    if words.first().is_some_and(|word| word == "time") && words.len() == 2 {
        return Ok((Mode::Time, "time".to_owned()));
    }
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
        Mode::Input(which) => input::run(which),
        Mode::Text => text::run(),
        Mode::Widgets => widgets::run(),
        Mode::Game => game::run(),
        Mode::Notes => notes::run(),
        Mode::Time => time::run(),
        Mode::Sample => sample::run(),
        Mode::Slips => slips::run(),
        Mode::WorksIn => works_in::run(&name),
        Mode::Mends => mends::run(),
        Mode::Asks => asks::run(),
        Mode::Pane => pane::run(),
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
    fn the_name_is_given_once() {
        let line = "window --name a --name b";
        assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
    }

    #[test]
    fn the_input_mode_takes_the_pad_or_the_copier_and_names_the_window_for_it() {
        assert_eq!(
            command_of(&words("input pad")),
            Ok((Mode::Input(input::Which::Pad), "pad".to_owned()))
        );
        assert_eq!(
            command_of(&words("input copier")),
            Ok((Mode::Input(input::Which::Copier), "copier".to_owned()))
        );
        for line in ["input", "input paste", "input pad --name p", "input pad copier"] {
            assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
    }

    #[test]
    fn the_text_mode_takes_nothing_else_and_names_the_window_for_it() {
        assert_eq!(command_of(&words("text")), Ok((Mode::Text, "text".to_owned())));
        for line in ["text --name t", "text pad", "text text"] {
            assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
    }

    #[test]
    fn the_widgets_mode_takes_nothing_else_and_names_the_window_for_it() {
        assert_eq!(command_of(&words("widgets")), Ok((Mode::Widgets, "widgets".to_owned())));
        for line in ["widgets --name w", "widgets menu", "widgets widgets"] {
            assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
    }

    #[test]
    fn the_game_mode_takes_nothing_else() {
        assert_eq!(command_of(&words("game")), Ok((Mode::Game, "game".to_owned())));
        assert_eq!(command_of(&words("game --name g")), Err(USAGE.to_owned()));
    }

    #[test]
    fn the_slips_mode_takes_one_file_at_most() {
        for line in ["slips", "slips one.md"] {
            assert_eq!(command_of(&words(line)), Ok((Mode::Slips, "slips".to_owned())), "{line}");
        }
        assert_eq!(command_of(&words("slips one.md two.md")), Err(USAGE.to_owned()));
    }

    #[test]
    fn the_mends_mode_takes_nothing_else() {
        assert_eq!(command_of(&words("mends")), Ok((Mode::Mends, "mends".to_owned())));
        assert_eq!(command_of(&words("mends web.toml")), Err(USAGE.to_owned()));
    }

    #[test]
    fn the_asks_mode_takes_nothing_else() {
        assert_eq!(command_of(&words("asks")), Ok((Mode::Asks, "asks".to_owned())));
        assert_eq!(command_of(&words("asks fonts")), Err(USAGE.to_owned()));
    }

    #[test]
    fn the_sample_mode_takes_the_links_it_is_opened_with_and_names_the_app_for_it() {
        for line in ["sample", "sample notes://send/1"] {
            assert_eq!(command_of(&words(line)), Ok((Mode::Sample, "sample".to_owned())), "{line}");
        }
    }

    #[test]
    fn the_time_mode_takes_the_file_to_follow() {
        assert_eq!(command_of(&words("time plans.txt")), Ok((Mode::Time, "time".to_owned())));
        for line in ["time", "time a b"] {
            assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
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
