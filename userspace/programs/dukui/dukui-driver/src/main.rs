// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-driver`, the command: drives the desktop and its apps from
//! outside their process, in test images (ADR 1039). It is the test
//! program of the boot tests of DukUI, which carry it, with a window server
//! built with test input, on a disk, and that of the SDK's test machine
//! (ADR 1243), where `dukovo test` has it drive the app. No other image has
//! it.
//!
//! It connects to the socket that `WAYLAND_DISPLAY` names in
//! `XDG_RUNTIME_DIR`, as `desktop` sets them for the command it starts.
//! Without that variable, as over SSH, it connects to the newest desktop
//! that the person is signed in to at the screen. It binds the test input
//! (`dukovo_test_input_v1`), does what its command line says and ends. A
//! release image's windowd offers no test input, and the driver says so and
//! ends with status 1. Input goes through the desktop as a keyboard's and a
//! mouse's does: the desktop's own keys, its choice of the window that has
//! the keyboard and its rules for the pointer apply to it as they do to a
//! person's. Each command that says anything says it in one line on the
//! standard output, which a test can wait for:
//!
//! - `windows`: a line for each mapped window: `*` if it has the keyboard
//!   and a space if not, its number, its app ID (`-` for none) and its
//!   title. The number is the test input's own, kept until the window is
//!   gone and given to no other window.
//! - `wait APP_ID [SECONDS]`: waits until a window with the app ID is
//!   mapped, 10 seconds if no time is given, and says its number; a window
//!   already mapped is found at once.
//! - `find ROLE NAME...`: says each node of the windows' accessibility
//!   trees that has the role and the name, one line each: the role, the
//!   name, then its x, y, width and height in the window's logical
//!   pixels, from the top left corner of the window's geometry. The role
//!   is spelled as dukovo-accessibility(7) spells it, in lower case
//!   (`button`, `heading`); the words after it, joined with single
//!   spaces, are the name, which must match whole and with its case. The
//!   trees are those the windows' programs last described, which a test
//!   windowd asks them for while a test program is bound. Ends with
//!   status 1 if no node matches, and says what the nodes of that role are
//!   called.
//! - `focus`: says `focus`, the role and the name of the node that has
//!   the keyboard focus in the tree of the window that has the keyboard,
//!   as the screen reader says it when the keyboard comes to the node:
//!   `focus button Save`. Ends with status 1, and says so, if no window
//!   has the keyboard or no node of its tree has the focus.
//! - `click ROLE NAME...`: moves the pointer to the middle of the first
//!   node `find` would say, in the order of `windows`, and clicks it with
//!   the left button, or with the button named before the role
//!   (`click middle field Notes`). Ends with status 1 if no node matches.
//!   `click` with a button's name or none, as below, clicks where the
//!   pointer is.
//! - `keys KEY...`: presses each key in turn, down and up. A key is named
//!   as Linux names it without `KEY_`, in any case (`enter`, `f5`,
//!   `leftctrl`; `ctrl`, `shift`, `alt` and `super` name the left key of
//!   each). Letters are named by the key, and Shift is a key of its own:
//!   `keys A` presses the key `a`, and `keys shift+a` is the capital. A
//!   chord joins modifiers and a key with `+`: the modifiers go down in
//!   the order written, the key goes down and up, and the modifiers are
//!   released in the opposite order.
//! - `type TEXT...`: types the words, joined with single spaces, with the
//!   person's layout, with Shift or AltGr where the layout needs them. A
//!   character no key of the layout types, a new line or a tab among
//!   them, has the window server end the connection, and none of the text
//!   is typed; `keys` presses Enter and Tab.
//! - `compose TEXT...`: plays an input method that is composing the text,
//!   the words joined with single spaces: the window that has the keyboard
//!   shows it in place, with no cursor of its own, and it is not yet the
//!   window's text. It reaches only a window whose program enabled a text
//!   input. Ends with status 1 if the window server's test input is older
//!   than version 3.
//! - `commit TEXT...`: plays an input method that commits the text, which
//!   replaces what was being composed.
//! - `delete-around BEFORE AFTER`: plays an input method that deletes that
//!   many bytes of the text before the cursor and after it, as
//!   text-input-v3 counts them; a count that ends inside a character takes
//!   the whole character in.
//! - `power mains|battery [saving]`: has every program told that the
//!   machine runs on mains or on its battery, and that it saves power or,
//!   without `saving`, that it does not. Ends with status 1 if the window
//!   server's test input is older than version 4.
//! - `text-input [wait SECONDS]`: says what the program of the window that
//!   has the keyboard last told of its text input, in one line: `text-input
//!   purpose P hints H cursor C text "TEXT"`, the content purpose and the
//!   content hints as numbers, the cursor's place in bytes of the text
//!   around it, and that text as Rust writes a string (`\n` for a new
//!   line, `\"` for a quote), cut to 512 bytes. With `wait` it waits for
//!   that many seconds for the program to enable a text input if it has not.
//!   Ends with status 1, and says so, if none is enabled in time.
//! - `pointer X Y`: moves the pointer to that place of the desktop, in
//!   logical pixels from the top left corner of the first screen; a place
//!   off the screens is the nearest on them.
//! - `click [left|right|middle]`: presses and releases a button, the left
//!   one if none is named, where the pointer is.
//! - `press [left|right|middle]` and `release [left|right|middle]`: press a
//!   button and keep it down, or let it go, where the pointer is; the left
//!   one if none is named.
//! - `drag ROLE NAME to ROLE NAME`: moves the pointer to the middle of the
//!   first node of the first role and name, presses the left button,
//!   moves to the middle of the first node of the second in steps of 8
//!   logical pixels and releases there. The first `to` after the role
//!   ends the first name. Ends with status 1 if either node is missing.
//! - `scroll up|down|left|right [CLICKS]`: turns the vertical or the
//!   horizontal wheel by that many clicks, one if none is given, for the
//!   window under the pointer.
//! - `fingers DX DY`: scrolls what is under the pointer as two fingers on
//!   a touchpad do, DX logical pixels to the right and DY down, with no
//!   notches, and says `fingers DX DY`. A distance is 10000 pixels either
//!   way at the most.
//! - `fingers up`: lifts the fingers, which stops the axes they scrolled
//!   and may start a program's fling, and says `fingers up`; `fingers 0 0`
//!   does the same. Both end with status 1 if the window server's test
//!   input is older than version 5.
//! - `mouse DX DY [REPORTS]`: moves a mouse by DX counts right and DY down
//!   in each of that many reports, one if none is given, 8,000 a second as
//!   the fastest mice for games do, and says `mouse DX DY REPORTS in N ms`.
//!   The pointer goes as the person's speed for mice has it, and a program
//!   that holds the pointer hears the counts. Ends with status 1 if the
//!   window server's test input is older than version 7.
//! - `tell NAME LINE...`: writes the words, joined with single spaces, to
//!   the socket of the `dukui-test` window called NAME. It does not
//!   connect to the desktop.
//!
//! It ends with status 0 when the command was done; 1 when it could not
//! be, with the reason on the standard error (no window server, no test
//! input, a window that did not show in time, a character that cannot be
//! typed, a window that does not listen); and 2 for a mistake in the
//! command line.

#![forbid(unsafe_code)]

use std::io::stdout;
use std::process::ExitCode;

use dukui_driver::{Command, run};

const USAGE: &str = "\
usage: dukui-driver windows
       dukui-driver wait APP_ID [SECONDS]
       dukui-driver find ROLE NAME
       dukui-driver focus
       dukui-driver click [left|right|middle] ROLE NAME
       dukui-driver keys KEY...
       dukui-driver type TEXT
       dukui-driver compose TEXT
       dukui-driver commit TEXT
       dukui-driver delete-around BEFORE AFTER
       dukui-driver power mains|battery [saving]
       dukui-driver text-input [wait SECONDS]
       dukui-driver pointer X Y
       dukui-driver click [left|right|middle]
       dukui-driver press [left|right|middle]
       dukui-driver release [left|right|middle]
       dukui-driver drag ROLE NAME to ROLE NAME
       dukui-driver scroll up|down|left|right [CLICKS]
       dukui-driver fingers DX DY|up
       dukui-driver mouse DX DY [REPORTS]
       dukui-driver tell NAME LINE";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if matches!(words.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let command = match Command::parse(&words) {
        Ok(command) => command,
        Err(why) => {
            eprintln!("dukui-driver: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let done = run(command, &mut stdout().lock());
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("dukui-driver: {why}");
            ExitCode::FAILURE
        }
    }
}
