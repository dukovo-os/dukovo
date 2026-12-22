// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test apps`: the program's part of the boot test of who a
//! program is to the desktop (ADRs 0840 to 0844).
//!
//! A person signed in at a console starts the desktop with this program
//! in it, as a person does, having unlocked elevate in that console
//! and installed two bundles whose program is this one: `shows`, with
//! the permission `display`, and `hidden`, with none. The program is
//! the person's own. It shows a window, copies a text and watches the
//! clipboard, and then runs itself in other ways:
//!
//! - `bundle run org.example.shows app`: a bundle's program in its
//!   sandbox shows a window, pastes what the person's program copied,
//!   and is not offered the watching of the clipboard, which it was
//!   not given;
//! - `bundle run org.example.hidden no-display`: without `display`
//!   the program's environment names no desktop, and nothing of one is
//!   in its sandbox;
//! - `bundle run org.example.shows --restarts a-file`, with an
//!   activation token in the environment: the program ends with the
//!   status that asks to be started again, as an app that was updated
//!   while it ran does (ADR 1093). `bundle run` starts it again with
//!   its options and without the file and the token, and ends with the
//!   status of the second. For `hidden`, which has no desktop, the
//!   status is a program's own, and `bundle run` ends with it;
//! - `bundle run org.example.shows app-again`: once the bundle's
//!   program shows its window and has pasted, the person's program has
//!   the window server started again, as after an update (SIGUSR2 to
//!   `desktop`).
//!   Both lose it, and both show their windows anew, under their
//!   names, in the one `desktop` started in its place: the bundle's
//!   program through the socket its runner brought there (ADR 0866).
//!   It is the same app to the new window server: it pastes what the
//!   person's program copied again, and is offered no more than
//!   before;
//! - `elevate window-test as-root`: root's program shows a window in
//!   the person's desktop, in an elevated program's frame. It pastes
//!   what the person's program copied, and copies a text of its own,
//!   which the person's program, watching, is told nothing of.
//!
//! | Step | The screen shows |
//! |---|---|
//! | `own` | the person's window |
//! | `app` | the bundle's window in front of it |
//! | `again` | the same two from the window server started again |
//! | `elevated` | root's window in front of the person's, in its own frame |
//! | `copied` | the same, once root's program has copied |
//!
//! At a step the program whose window has the keyboard waits for the
//! space bar: the one that said the step. Before `again` each of the
//! two programs says that its window is back, the person's by
//! `returned` and the bundle's by `shown`, and waits for no key: the
//! two come back in no fixed order, and the last to show has the
//! keyboard. The host presses the pointer's button in the bundle's
//! window once both are back, which puts that window in front
//! whichever it was.
//!
//! The person's program's output is the console's terminal, which no
//! screen shows while the desktop does. So the programs say their
//! lines in the system's log, where the host reads them as it reads a
//! program's that Spark started ([`say_in_log`]).

use std::process::{ExitCode, ExitStatus};
use std::time::Instant;

use display_pattern::said::{Rect, Said};
use window_frame::{Bar, Layout, Shape, Theme};
use window_test::{Client, DESKTOP, Heard, Open, Outcome, Screen};

use crate::{
    KEY_SPACE, PATIENCE, STEP_PATIENCE, TURN, does, ended, ensure, name_thread, say, say_in_log,
    start,
};

/// What the kernel starts each of the programs' lines in the log with:
/// the name of the thread that wrote it. It is not the program's own
/// name, which the lines start with already and the host looks for
/// once in a line.
const THREAD: &str = "desktop-apps";

/// The sizes of the windows' own pixels: the person's, and the two in
/// front of it.
const OWN: (u32, u32) = (320, 240);
const FRONT: (u32, u32) = (240, 160);

/// The windows' titles and the seeds of their pictures, in the order
/// the desktop shows them: the person's, the bundle's, root's.
const TITLES: [&str; 3] = ["window-test", "window-test app", "window-test as root"];
const SEEDS: [u32; 3] = [7, 9, 12];

/// How far down and to the right of the one before it each window of a
/// desktop first shows (windowd(1)).
const PLACE_STEP: i32 = 32;

/// The names the window server knows two of the windows again by: the
/// person's, and the one a bundle's program shows through a restart.
const PERSON_NAME: &str = "person";
const APP_NAME: &str = "app";

/// How long a program that lost its window server takes to show its
/// window in the next: a runner looks for one for 30 seconds
/// (bundle(1)).
const BACK_PATIENCE: std::time::Duration = std::time::Duration::from_secs(40);

/// What the person's program copies, and what root's does.
const PERSON_S: &str = "the person's";
const ROOT_S: &str = "root's";

/// The commands that run the program as a bundle's with `display`, as
/// one's without, and as root's.
const AS_APP: [&str; 4] = ["/system/commands/bundle", "run", "org.example.shows", "app"];
const AS_HIDDEN: [&str; 4] = ["/system/commands/bundle", "run", "org.example.hidden", "no-display"];
const AS_APP_AGAIN: [&str; 4] =
    ["/system/commands/bundle", "run", "org.example.shows", "app-again"];

/// The commands that run the program as an app that asks to be started
/// again: a bundle's with `display`, and one's without.
const AS_RESTARTED: [&str; 7] = [
    "/system/commands/env",
    "XDG_ACTIVATION_TOKEN=a-token",
    "/system/commands/bundle",
    "run",
    "org.example.shows",
    "--restarts",
    A_FILE,
];
const AS_HIDDEN_RESTARTED: [&str; 5] =
    ["/system/commands/bundle", "run", "org.example.hidden", "--restarts", A_FILE];

/// What the command names after the options, as a person's file.
const A_FILE: &str = "a-file";

/// The status an app ends with to be started again (bundle(1)).
const RESTART: u8 = 213;

/// The command that has the window server started again, as after an
/// update (desktop(1)).
const START_AGAIN: [&str; 4] = ["/system/commands/pkill", "-USR2", "-x", "desktop"];
const AS_ROOT: [&str; 3] =
    ["/system/commands/elevate", "/system/tests/posix/window-test", "as-root"];

/// Which window a program shows, and where the desktop puts it.
#[derive(Clone, Copy)]
struct Which {
    /// Which of the scenario's windows it is, by its title and the seed
    /// of its picture.
    nth: usize,
    /// How many windows the window server placed before it: each new
    /// one goes a step further down and to the right. A window that is
    /// put back under its name is not placed.
    placed: usize,
    /// The size of its own pixels.
    size: (u32, u32),
    /// Whether its program is root's in a person's desktop.
    elevated: bool,
    /// The name the window server knows it again by.
    name: Option<&'static str>,
}

/// One program's window, as the program reckons the screen shows it.
struct Mine {
    client: Client,
    /// The screen it is on: the first.
    screen: Screen,
    which: Which,
    /// Where its own pixels are on the screen.
    at: (u32, u32),
}

impl Mine {
    /// Shows the window `which`, and waits until it is the one the
    /// person works in and has the keys.
    fn open(which: Which) -> Outcome<Mine> {
        let mut mine = Mine::show(which)?;
        let client = &mut mine.client;
        client.wait(PATIENCE, |heard| (*heard == Heard::Active(true)).then_some(()))?;
        client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
        Ok(mine)
    }

    /// Connects to the window server and shows the window `which`.
    fn show(which: Which) -> Outcome<Mine> {
        let Which { nth, placed, size, name, .. } = which;
        let mut client = Client::of_environment()?;
        let screens = client.screens();
        let first = screens.iter().find(|screen| (screen.x, screen.y) == (0, 0)).cloned();
        let screen = first.ok_or_else(|| format!("no screen is at the corner: {screens:?}"))?;
        client.open(Open { name, ..Open::default() })?;
        client.title(TITLES[nth])?;
        client.show(size, SEEDS[nth])?;
        client.wait(BACK_PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(()))?;
        // A new window's frame goes in the middle of the screen, a
        // step down and to the right for each window placed before it;
        // one that is put back goes where it was.
        let own = (size.0 as i32, size.1 as i32);
        let layout = Layout::of(&Theme::basic(), own, Shape::Normal, Bar::Full, None);
        let step = placed as i32 * PLACE_STEP;
        let place = |room: u32, taken: i32, within: i32| {
            u32::try_from((room as i32 - taken) / 2 + step + within)
                .map_err(|_| format!("the screen has no room for {}", TITLES[nth]))
        };
        let at = (
            place(screen.width, layout.frame.w, layout.surface.x)?,
            place(screen.height, layout.frame.h, layout.surface.y)?,
        );
        Ok(Mine { client, screen, which, at })
    }

    /// Waits until the window server is gone, and shows the window
    /// anew, under its name, in the one `desktop` starts in its place,
    /// which puts it back where it was.
    fn again(mut self) -> Outcome<Mine> {
        let until = Instant::now() + PATIENCE;
        while self.client.listen(TURN).is_ok() {
            ensure(Instant::now() < until, || "the window server did not end".to_owned())?;
        }
        let which = self.which;
        drop(self);
        Mine::show(which)
    }

    /// Whether the window has the keyboard, by what the program has
    /// heard and not yet been asked about.
    fn has_keys(&mut self) -> bool {
        let heard = self.client.take_heard();
        let last = heard.iter().rev().find_map(|heard| match heard {
            Heard::Keyboard(has) => Some(*has),
            _ => None,
        });
        last == Some(true)
    }

    /// Says the window as its screen shows it, in front and worked in
    /// or behind another.
    fn say(&self, active: bool) {
        let screen = self.screen.name.clone();
        let Which { nth, size, elevated, .. } = self.which;
        let rect = Rect { x: self.at.0, y: self.at.1, width: size.0, height: size.1 };
        say(&Said::Frame {
            screen: screen.clone(),
            rect,
            maximized: false,
            active,
            elevated,
            hot: None,
            title: TITLES[nth].to_owned(),
        });
        say(&Said::Pointer { screen, rect, seed: SEEDS[nth] });
    }

    /// Says that the program is at the step `name`, and waits for the
    /// space bar to go down and up.
    fn step(&mut self, name: &str) -> Outcome {
        say(&Said::Step(name.to_owned()));
        for pressed in [true, false] {
            let key = Heard::Key { code: KEY_SPACE, pressed };
            self.client.wait(STEP_PATIENCE, |heard| (*heard == key).then_some(()))?;
        }
        Ok(())
    }

    /// Waits until the program is told, as the one with the keyboard,
    /// what the clipboard holds, and returns whether it holds
    /// anything.
    fn told_of_clipboard(&mut self) -> Outcome<bool> {
        self.client.wait(PATIENCE, |heard| match heard {
            Heard::Clipboard(kinds) => Some(kinds.is_some()),
            _ => None,
        })
    }

    /// Fails unless the program pastes `text`.
    fn pastes(&mut self, text: &str) -> Outcome {
        let pasted = self.client.paste(PATIENCE)?;
        ensure(pasted.as_deref() == Some(text), || {
            format!("{} pasted {pasted:?}, not {text:?}", TITLES[self.which.nth])
        })
    }
}

/// The person's program: its window, behind whichever its commands
/// show.
struct Person {
    window: Mine,
}

impl Person {
    /// Says the whole screen: the desktop and the person's window,
    /// worked in or behind the window a command is about to show.
    fn say(&self, active: bool) {
        let Screen { name, width, height, .. } = self.window.screen.clone();
        say(&Said::Fill { screen: name, width, height, colour: DESKTOP });
        self.window.say(active);
    }

    /// Runs `command` with the log for its output, and waits for it to
    /// end, taking in what the window server sends meanwhile: the
    /// command's program pastes what this one copied.
    fn run(&mut self, command: &[&str]) -> Outcome<ExitStatus> {
        ended(command, &mut start(command)?, &mut self.window.client)
    }

    /// Runs `command`, which says itself what it found wrong, and
    /// fails unless it ended well.
    fn passes(&mut self, command: &[&str]) -> Outcome {
        let ended = self.run(command)?;
        ensure(ended.success(), || format!("{}: {ended}", command.join(" ")))
    }

    /// Runs the bundle's program once more, and has the window server
    /// started again once that program has pasted the person's text:
    /// its window shows then, and it waits for nothing more of the
    /// window server. The
    /// person's window is shown anew in the next window server, which
    /// puts it back; the person's text is copied again, as the
    /// clipboard went with the old one, and the clipboard watched.
    /// The bundle's program does the rest, and says what it found
    /// wrong.
    fn through_restart(mut self) -> Outcome<Person> {
        self.say(false);
        let mut running = start(&AS_APP_AGAIN)?;
        self.window.client.serve(STEP_PATIENCE)?;
        does(&START_AGAIN)?;
        let mut person = Person { window: self.window.again()? };
        // Without the keyboard, which the bundle's window may have: as
        // a program that watches the clipboard copies.
        let own = &mut person.window.client;
        own.use_clipboard()?;
        own.watch()?;
        own.wait(PATIENCE, |heard| matches!(heard, Heard::Watched(_)).then_some(()))?;
        own.copy_watching(PERSON_S)?;
        person.say(false);
        say(&Said::Step("returned".to_owned()));
        let ended = ended(&AS_APP_AGAIN, &mut running, &mut person.window.client)?;
        ensure(ended.success(), || format!("{}: {ended}", AS_APP_AGAIN.join(" ")))?;
        Ok(person)
    }
}

/// The person's window, the first the desktop shows.
const PERSON: Which =
    Which { nth: 0, placed: 0, size: OWN, elevated: false, name: Some(PERSON_NAME) };

/// The person's program.
pub fn run() -> Outcome {
    say_in_log(THREAD)?;
    let mut person = Person { window: Mine::open(PERSON)? };
    let own = &mut person.window;
    own.client.use_clipboard()?;
    ensure(!own.told_of_clipboard()?, || "a new desktop's clipboard holds something".to_owned())?;
    person.say(true);
    person.window.step("own")?;
    // The window server takes a copy only a moment after the program's
    // own input: here the space bar that ended the step.
    let own = &mut person.window;
    own.client.copy(PERSON_S)?;
    ensure(own.told_of_clipboard()?, || "the program was not told of its own copy".to_owned())?;
    own.client.watch()?;
    let watched = |heard: &Heard| match heard {
        Heard::Watched(kinds) => Some(kinds.is_some()),
        _ => None,
    };
    ensure(own.client.wait(PATIENCE, watched)?, || "watching, it was not told of it".to_owned())?;

    // Each command's window shows in front of the person's.
    person.say(false);
    person.passes(&AS_APP)?;
    person.passes(&AS_HIDDEN)?;
    person.passes(&AS_RESTARTED)?;
    let ended = person.run(&AS_HIDDEN_RESTARTED)?;
    ensure(ended.code() == Some(i32::from(RESTART)), || {
        format!("{}: {ended}, not {RESTART}", AS_HIDDEN_RESTARTED.join(" "))
    })?;
    let mut person = person.through_restart()?;

    person.window.client.take_heard();
    person.say(false);
    person.passes(&AS_ROOT)?;
    // While root's program ran, its copy took the place of the
    // person's, and the person's program, watching, was told that the
    // clipboard is empty: never of a copy.
    let heard = person.window.client.take_heard();
    ensure(heard.contains(&Heard::CopyOver), || {
        format!("root's copy did not take the place of the person's: {heard:?}")
    })?;
    ensure(heard.contains(&Heard::Watched(None)), || {
        format!("the person's program was not told the clipboard is empty: {heard:?}")
    })?;
    ensure(!heard.iter().any(|heard| matches!(heard, Heard::Watched(Some(_)))), || {
        format!("the person's program was told of what root's copied: {heard:?}")
    })
}

/// The program as a bundle's with `display`: its window shows, it
/// pastes what the person's program copied, and it is not offered what
/// it was not given.
fn app() -> Outcome {
    let which = Which { nth: 1, placed: 1, size: FRONT, elevated: false, name: None };
    let mut window = Mine::open(which)?;
    window.client.use_clipboard()?;
    ensure(window.told_of_clipboard()?, || {
        "with the keyboard, the bundle's program was not told of the person's copy".to_owned()
    })?;
    window.say(true);
    window.step("app")?;
    window.pastes(PERSON_S)?;
    ensure(!window.client.may_watch(), || {
        "a bundle without clipboard.read is offered the watching of the clipboard".to_owned()
    })
}

/// The program as a bundle's with `display`, through a restart of the
/// window server: its window shows, under a name; the person's program
/// has the window server started again; the window shows anew in the
/// next one, where the runner brought the app's socket, and the
/// program is the same app there, with the same grants.
fn app_again() -> Outcome {
    // The third window the first window server places.
    let which = Which { nth: 1, placed: 2, size: FRONT, elevated: false, name: Some(APP_NAME) };
    let mut window = Mine::open(which)?;
    window.client.use_clipboard()?;
    ensure(window.told_of_clipboard()?, || {
        "with the keyboard, the bundle's program was not told of the person's copy".to_owned()
    })?;
    // The window server serves a paste only a moment after the
    // program's own input: the space bar that ends the step. Its paste
    // is what the person's program waits for.
    window.say(true);
    window.step("app-again")?;
    window.pastes(PERSON_S)?;
    let mut window = window.again()?;
    say(&Said::Step("shown".to_owned()));
    // The host presses in the window once the person's is back too:
    // from then on this one has the keys, whichever showed last.
    let pressed =
        |heard: &Heard| matches!(heard, Heard::Button { pressed: false, .. }).then_some(());
    window.client.wait(STEP_PATIENCE, pressed)?;
    if !window.has_keys() {
        window.client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
    }
    window.client.use_clipboard()?;
    let holds = |heard: &Heard| matches!(heard, Heard::Clipboard(Some(_))).then_some(());
    window.client.wait(PATIENCE, holds).map_err(|why| {
        format!("back, the bundle's program was not told of the person's copy: {why}")
    })?;
    window.say(true);
    window.step("again")?;
    window.pastes(PERSON_S)?;
    ensure(!window.client.may_watch(), || {
        "back, a bundle without clipboard.read is offered the watching of the clipboard".to_owned()
    })
}

/// The program as a bundle's without `display`: no desktop is named,
/// none is reached, and nothing of one is in the sandbox.
fn no_display() -> Outcome {
    let named = std::env::var_os("WAYLAND_DISPLAY");
    ensure(named.is_none(), || format!("WAYLAND_DISPLAY is {named:?} without `display`"))?;
    ensure(Client::of_environment().is_err(), || "a window server was reached".to_owned())?;
    let folder = std::path::Path::new("/system/live/desktop");
    ensure(!folder.exists(), || format!("{} is in the sandbox", folder.display()))
}

/// The program as an app that asks to be started again, given `args`
/// after that option: whether it asks, which it does the first time it
/// runs. A file in its home tells the second time.
fn asks_for_restart(args: &[&str]) -> Outcome<bool> {
    let home = std::env::var_os("HOME").ok_or("the sandbox names no home")?;
    let ran = std::path::Path::new(&home).join("ran-before");
    let shown = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    if ran.exists() {
        ensure(shown, || "a program without a desktop was started again".to_owned())?;
        ensure(args.is_empty(), || format!("started again, it was given {args:?}"))?;
        ensure(token.is_none(), || "started again, it was given the token again".to_owned())?;
        return Ok(false);
    }
    ensure(args == [A_FILE], || format!("it was given {args:?}, not {A_FILE:?}"))?;
    let expected = shown.then_some("a-token");
    ensure(token.as_deref() == expected, || {
        format!("its activation token is {token:?}, not {expected:?}")
    })?;
    std::fs::write(&ran, "").map_err(|err| format!("{}: {err}", ran.display()))?;
    Ok(true)
}

/// Runs the program as one that asks to be started again.
pub fn restarts(args: &[&str]) -> ExitCode {
    match name_thread(THREAD).and_then(|()| asks_for_restart(args)) {
        Ok(true) => ExitCode::from(RESTART),
        Ok(false) => ExitCode::SUCCESS,
        Err(why) => {
            say(&Said::Failed(format!("restarts: {why}")));
            ExitCode::FAILURE
        }
    }
}

/// The program as root's in the person's desktop: its window shows in
/// an elevated program's frame, it pastes what the person's program
/// copied, and copies a text of its own.
fn as_root() -> Outcome {
    // The first window the second window server places: the two before
    // it were put back.
    let which = Which { nth: 2, placed: 0, size: FRONT, elevated: true, name: None };
    let mut window = Mine::open(which)?;
    window.client.use_clipboard()?;
    ensure(window.told_of_clipboard()?, || {
        "root's program was not told of the person's copy".to_owned()
    })?;
    window.say(true);
    window.step("elevated")?;
    window.pastes(PERSON_S)?;
    window.client.copy(ROOT_S)?;
    ensure(window.told_of_clipboard()?, || "root's program was not told of its copy".to_owned())?;
    window.pastes(ROOT_S)?;
    // The screen is as it was at the last step, and the host holds
    // that picture: the frame said again would be laid over it again,
    // its shadow twice.
    window.step("copied")
}

/// Runs the program as one the person's program runs: `app`,
/// `app-again`, `no-display` or `as-root`. It says what it finds wrong and nothing
/// else, as the person's program says how the test ended.
pub fn child(mode: &str) -> ExitCode {
    let outcome = name_thread(THREAD).and_then(|()| match mode {
        "app" => app(),
        "app-again" => app_again(),
        "no-display" => no_display(),
        _ => as_root(),
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            say(&Said::Failed(format!("{mode}: {why}")));
            ExitCode::FAILURE
        }
    }
}
