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
//! clipboard, and then runs itself three times more:
//!
//! - `bundle run org.example.shows app`: a bundle's program in its
//!   sandbox shows a window, pastes what the person's program copied,
//!   and is not offered the watching of the clipboard, which it was
//!   not given;
//! - `bundle run org.example.hidden no-display`: without `display`
//!   the program's environment names no desktop, and nothing of one is
//!   in its sandbox;
//! - `elevate window-test as-root`: root's program shows a window in
//!   the person's desktop, in an elevated program's frame. It pastes
//!   what the person's program copied, and copies a text of its own,
//!   which the person's program, watching, is told nothing of.
//!
//! | Step | The screen shows |
//! |---|---|
//! | `own` | the person's window |
//! | `app` | the bundle's window in front of it |
//! | `elevated` | root's window in front of it, in its own frame |
//! | `copied` | the same, once root's program has copied |
//!
//! At a step the program whose window has the keyboard waits for the
//! space bar: the one that said the step.
//!
//! The person's program's output is the console's terminal, which no
//! screen shows while the desktop does. So the programs say their
//! lines in the system's log, where the host reads them as it reads a
//! program's that Spark started ([`say_in_log`]).

use std::fs::OpenOptions;
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use display_pattern::said::{Rect, Said};
use window_frame::{Bar, Layout, Shape, Theme};
use window_test::{Client, DESKTOP, Heard, Open, Outcome, Screen};

use crate::{KEY_SPACE, LOG, PATIENCE, STEP_PATIENCE, ensure, say};

/// The system's log, which takes a line from any program and says
/// whose it is (radix-kernel-log(2)).
const LOG_FILE: &str = "/devices/kmsg";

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

/// What the person's program copies, and what root's does.
const PERSON_S: &str = "the person's";
const ROOT_S: &str = "root's";

/// The commands that run the program as a bundle's with `display`, as
/// one's without, and as root's.
const AS_APP: [&str; 4] = ["/system/commands/bundle", "run", "org.example.shows", "app"];
const AS_HIDDEN: [&str; 4] = ["/system/commands/bundle", "run", "org.example.hidden", "no-display"];
const AS_ROOT: [&str; 3] =
    ["/system/commands/elevate", "/system/tests/posix/window-test", "as-root"];

/// How long the person's program takes in what the window server sent
/// before it looks whether the program it runs has ended.
const TURN: Duration = Duration::from_millis(20);

/// Names the thread for the log. A program whose output is the log
/// already, as the three the person's program runs, says its lines
/// there from then on.
fn name_thread() -> Outcome {
    sysapi::process::set_thread_name(THREAD).map_err(|err| format!("naming the thread: {err}"))
}

/// Has the program say its lines in the system's log from now on.
fn say_in_log() -> Outcome {
    name_thread()?;
    let log = OpenOptions::new().write(true).open(LOG_FILE);
    let log = log.map_err(|err| format!("{LOG_FILE}: {err}"))?;
    LOG.set(log).map_err(|_| "the log was opened twice".to_owned())
}

/// One program's window, as the program reckons the screen shows it.
struct Mine {
    client: Client,
    /// The screen it is on: the first.
    screen: Screen,
    /// Which of the desktop's windows it is, from 0.
    nth: usize,
    /// The size of its own pixels.
    size: (u32, u32),
    /// Where they are on the screen.
    at: (u32, u32),
    /// Whether its program is root's in a person's desktop.
    elevated: bool,
}

impl Mine {
    /// Shows a window as the `nth` the desktop has shown, and waits
    /// until it is the one the person works in and has the keys.
    fn open(nth: usize, size: (u32, u32), elevated: bool) -> Outcome<Mine> {
        let mut client = Client::of_environment()?;
        let screens = client.screens();
        let first = screens.iter().find(|screen| (screen.x, screen.y) == (0, 0)).cloned();
        let screen = first.ok_or_else(|| format!("no screen is at the corner: {screens:?}"))?;
        client.open(Open::default())?;
        client.title(TITLES[nth])?;
        client.show(size, SEEDS[nth])?;
        client.wait(PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(()))?;
        client.wait(PATIENCE, |heard| (*heard == Heard::Active(true)).then_some(()))?;
        client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
        // A new window's frame goes in the middle of the screen, a
        // step down and to the right for each window before it.
        let own = (size.0 as i32, size.1 as i32);
        let layout = Layout::of(&Theme::basic(), own, Shape::Normal, Bar::Full, None);
        let step = nth as i32 * PLACE_STEP;
        let place = |room: u32, taken: i32, within: i32| {
            u32::try_from((room as i32 - taken) / 2 + step + within)
                .map_err(|_| format!("the screen has no room for {}", TITLES[nth]))
        };
        let at = (
            place(screen.width, layout.frame.w, layout.surface.x)?,
            place(screen.height, layout.frame.h, layout.surface.y)?,
        );
        Ok(Mine { client, screen, nth, size, at, elevated })
    }

    /// Says the window as its screen shows it, in front and worked in
    /// or behind another.
    fn say(&self, active: bool) {
        let screen = self.screen.name.clone();
        let rect = Rect { x: self.at.0, y: self.at.1, width: self.size.0, height: self.size.1 };
        say(&Said::Frame {
            screen: screen.clone(),
            rect,
            maximized: false,
            active,
            elevated: self.elevated,
            hot: None,
            title: TITLES[self.nth].to_owned(),
        });
        say(&Said::Pointer { screen, rect, seed: SEEDS[self.nth] });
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
            format!("{} pasted {pasted:?}, not {text:?}", TITLES[self.nth])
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
        let line = command.join(" ");
        let log = || {
            let log = LOG.get().ok_or("the log is not open")?;
            log.try_clone().map(Stdio::from).map_err(|err| format!("{LOG_FILE}: {err}"))
        };
        let mut running = Command::new(command[0])
            .args(&command[1..])
            .stdin(Stdio::null())
            .stdout(log()?)
            .stderr(log()?)
            .spawn()
            .map_err(|err| format!("{line}: {err}"))?;
        let until = Instant::now() + STEP_PATIENCE * 3;
        loop {
            if let Some(ended) = running.try_wait().map_err(|err| format!("{line}: {err}"))? {
                return Ok(ended);
            }
            if Instant::now() >= until {
                let _ = running.kill();
                let _ = running.wait();
                return Err(format!("{line} did not end"));
            }
            self.window.client.listen(TURN)?;
        }
    }

    /// Runs `command`, which says itself what it found wrong, and
    /// fails unless it ended well.
    fn passes(&mut self, command: &[&str]) -> Outcome {
        let ended = self.run(command)?;
        ensure(ended.success(), || format!("{}: {ended}", command.join(" ")))
    }
}

/// The person's program.
pub fn run() -> Outcome {
    say_in_log()?;
    let mut person = Person { window: Mine::open(0, OWN, false)? };
    let own = &mut person.window;
    own.client.use_clipboard()?;
    ensure(!own.told_of_clipboard()?, || "a new desktop's clipboard holds something".to_owned())?;
    own.client.copy(PERSON_S)?;
    ensure(own.told_of_clipboard()?, || "the program was not told of its own copy".to_owned())?;
    own.client.watch()?;
    let watched = |heard: &Heard| match heard {
        Heard::Watched(kinds) => Some(kinds.is_some()),
        _ => None,
    };
    ensure(own.client.wait(PATIENCE, watched)?, || "watching, it was not told of it".to_owned())?;
    person.say(true);
    person.window.step("own")?;

    // Each command's window shows in front of the person's.
    person.say(false);
    person.passes(&AS_APP)?;
    person.passes(&AS_HIDDEN)?;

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
    let mut window = Mine::open(1, FRONT, false)?;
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

/// The program as a bundle's without `display`: no desktop is named,
/// none is reached, and nothing of one is in the sandbox.
fn no_display() -> Outcome {
    let named = std::env::var_os("WAYLAND_DISPLAY");
    ensure(named.is_none(), || format!("WAYLAND_DISPLAY is {named:?} without `display`"))?;
    ensure(Client::of_environment().is_err(), || "a window server was reached".to_owned())?;
    let folder = std::path::Path::new("/system/live/desktop");
    ensure(!folder.exists(), || format!("{} is in the sandbox", folder.display()))
}

/// The program as root's in the person's desktop: its window shows in
/// an elevated program's frame, it pastes what the person's program
/// copied, and copies a text of its own.
fn as_root() -> Outcome {
    let mut window = Mine::open(2, FRONT, true)?;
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
    window.say(true);
    window.step("copied")
}

/// Runs the program as one the person's program runs: `app`,
/// `no-display` or `as-root`. It says what it finds wrong and nothing
/// else, as the person's program says how the test ended.
pub fn child(mode: &str) -> ExitCode {
    let outcome = name_thread().and_then(|()| match mode {
        "app" => app(),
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
