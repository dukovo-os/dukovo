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
//! `dukui-test resize [--name NAME] [--screen WIDTHxHEIGHT]` opens the
//! stand-in for Mail's window (a column of rows beside a pane of wrapped
//! text and buttons, made of DukUI's widgets) at half of the screen's
//! size on each side, and resizes it through a fixed sequence: 16 steps
//! outward to the screen's size, which is 1920 by 1080 points unless
//! `--screen` gives another (from 64 to 8192 on each side), and 16 back.
//! Each size is asked of the window server once the frame of the size
//! before was committed. The window has the same title and app ID as
//! the other modes', and says these lines, with the `closed` line and
//! the `timeline` lines of the `frames` mode:
//!
//! - `shown NAME WIDTHxHEIGHT`: the first frame was committed, with that
//!   many pixels;
//! - `step NAME N of M WIDTHxHEIGHT us U`: step N of M was configured to
//!   that many pixels, and U microseconds passed from the configure to
//!   the commit of the frame that answers it;
//! - `resized NAME steps N median_us A p99_us B worst_us C scale S`: the
//!   steps are over, and what they took; the window then closes;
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
//! The program ends with status 1 when the window server does not take
//! a request for a size, or gives no configure for one within 5 seconds.
//! The same socket as the other modes' takes `timeline` and `quit`.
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

mod frames;
mod input;
mod notes;
mod resize;
mod sample;
mod socket;
mod text;
mod time;
mod told;
mod widgets;
mod window;

use std::process::ExitCode;

use dukui_platform::{EventLoop, Platform, PlatformError, Wayland};

use socket::Listening;
use window::TestWindow;

const USAGE: &str = "usage: dukui-test window|frames [--name NAME]\n       dukui-test resize [--name NAME] [--screen WIDTHxHEIGHT]\n       dukui-test input pad|copier\n       dukui-test text\n       dukui-test widgets\n       dukui-test notes [LINK]\n       dukui-test sample [LINK]\n       dukui-test time FILE";

/// How the window is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// One color, in frames the program hands over itself.
    Window,
    /// A base and a moving layer, through the render thread.
    Frames,
    /// The stand-in for Mail's window, resized through a fixed sequence
    /// of sizes up to the screen's, in points.
    Resize((u32, u32)),
    /// One of the two apps of the `dukui-input` test, run whole.
    Input(input::Which),
    /// The app of the `dukui-text` test, run whole.
    Text,
    /// The app of the `dukui-widgets` test, run whole.
    Widgets,
    /// The app of the `dukui-reconnect` test, run whole.
    Notes,
    /// The app of the `dukui-time` test, run whole.
    Time,
    /// The app of the `dukui-actions` test, run whole.
    Sample,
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
    if words.first().is_some_and(|word| word == "notes") && words.len() <= 2 {
        return Ok((Mode::Notes, "notes".to_owned()));
    }
    if words.first().is_some_and(|word| word == "sample") && words.len() <= 2 {
        return Ok((Mode::Sample, "sample".to_owned()));
    }
    if words.first().is_some_and(|word| word == "time") && words.len() == 2 {
        return Ok((Mode::Time, "time".to_owned()));
    }
    let mut mode = match words.first().map(String::as_str) {
        Some("window") => Mode::Window,
        Some("frames") => Mode::Frames,
        Some("resize") => Mode::Resize(resize::SCREEN),
        _ => return Err(USAGE.to_owned()),
    };
    let mut name = None;
    let mut screen = None;
    let mut rest = &words[1..];
    while let [option, value, tail @ ..] = rest {
        match option.as_str() {
            "--name" if name.is_none() => name = Some(value.clone()),
            "--screen" if screen.is_none() && matches!(mode, Mode::Resize(_)) => {
                screen = Some(screen_of(value)?);
            }
            _ => return Err(USAGE.to_owned()),
        }
        rest = tail;
    }
    if !rest.is_empty() {
        return Err(USAGE.to_owned());
    }
    if let (Mode::Resize(size), Some(given)) = (&mut mode, screen) {
        *size = given;
    }
    Ok((mode, name.unwrap_or_else(|| "test".to_owned())))
}

/// The size in points that `WIDTHxHEIGHT` writes: from 64 to 8,192 on
/// each side, so that the window's half is a window and its pixels fit a
/// frame.
fn screen_of(word: &str) -> Result<(u32, u32), String> {
    let side = |digits: &str| digits.parse::<u32>().ok().filter(|side| (64..=8_192).contains(side));
    word.split_once('x').and_then(|(width, height)| Some((side(width)?, side(height)?))).ok_or_else(
        || format!("`{word}` is not a screen size: WIDTHxHEIGHT in points, each from 64 to 8192"),
    )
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
        Mode::Resize(screen) => resize::run(&name, screen),
        Mode::Input(which) => input::run(which),
        Mode::Text => text::run(),
        Mode::Widgets => widgets::run(),
        Mode::Notes => notes::run(),
        Mode::Time => time::run(),
        Mode::Sample => sample::run(),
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
    fn the_resize_mode_takes_the_screen_s_size_in_points_or_the_default() {
        let default = Mode::Resize(resize::SCREEN);
        assert_eq!(command_of(&words("resize")), Ok((default, "test".to_owned())));
        assert_eq!(
            command_of(&words("resize --screen 3840x2160 --name r")),
            Ok((Mode::Resize((3840, 2160)), "r".to_owned()))
        );
        assert_eq!(
            command_of(&words("resize --name r --screen 640x480")),
            Ok((Mode::Resize((640, 480)), "r".to_owned()))
        );
    }

    #[test]
    fn a_screen_that_is_not_a_size_in_range_is_named() {
        for line in ["1920", "1920x", "x1080", "1920x1080x2", "63x1080", "1920x8193", "-1x5", "ax1"]
        {
            let refused = command_of(&words(&format!("resize --screen {line}"))).unwrap_err();
            assert!(refused.starts_with(&format!("`{line}` is not a screen size")), "{refused}");
        }
    }

    #[test]
    fn an_option_is_given_once_and_the_screen_only_to_resize() {
        for line in [
            "resize --name a --name b",
            "resize --screen 640x480 --screen 800x600",
            "frames --screen 640x480",
            "window --screen 640x480",
            "resize --screen",
            "resize 640x480",
        ] {
            assert_eq!(command_of(&words(line)), Err(USAGE.to_owned()), "{line}");
        }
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
