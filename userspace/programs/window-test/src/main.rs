// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! window-test: the program of the desktop's boot tests and lab test.
//!
//! `desktop` starts it (desktop(1)). It shows one window and says in the
//! log, in `display-test`'s lines ([`display_pattern::said`]), what
//! every screen then shows: the desktop's colour, the window's frame
//! and picture in the middle of the first screen, and the pointer's
//! picture where
//! the machine's card draws the pointer into what a test can see of the
//! screen (`pointer-drawn`). At each step it waits for the space bar,
//! which reaches it through the kernel, inputd and windowd as any key
//! does. Its last steps are after it has had Spark restart consoled,
//! which lent the desktop the screens, and then inputd, which handed it
//! the keyboards: the desktop goes on, stands in its console under the
//! new consoled and hears the keys the new inputd hands it (ADR 0849).
//! `alone` goes
//! through what needs nobody at the keyboard and leaves consoled be, for
//! a machine in the lab: it also asks for its window to be maximized,
//! which with its frame then fills the screen, and has it back.
//! `windows` is the boot test of window management ([`windows`]): the
//! host works two windows with the pointer and the keys, and the
//! program says what the screen shows after each. `looks` is the boot
//! test of the desktop's looks ([`looks`]): the program has the desktop
//! take one after another, and the host rests the pointer on the
//! frame's buttons for their names; `looks alone` is what of it needs
//! nobody at the pointer, for a machine in the lab. `seeing` is the boot
//! test of the color filters and the magnifier ([`seeing`]): the program
//! has the desktop take each filter, and the host works the keys.
//! `keys` is the boot test of sticky keys, mouse keys and the key that
//! closes the notifications ([`keys`]).
//! `screens` is the boot test of the desktop on two screens
//! ([`screens`]). `cost` does the
//! work `ob bench --desktop` measures ([`cost`]). `panes` shows three
//! windows that stay, for a person who tries the desktop by hand
//! ([`panes`]). `apps` is the boot test of who a program is to the
//! desktop, which a person signed in at a console starts ([`apps`]).
//! `session` is the boot test of a person's desktop from their sign-in
//! to its end, and `session alone` what of it needs nobody at the
//! keyboard ([`session`]). `access` is a window that says what it holds,
//! for the boot test of the desktop's screen reader, in version 2 of the
//! accessibility protocol with `access v2` ([`access`]). For the boot
//! test of the cards that ask the person the program stands in the places
//! of actionsd(8) and its command, and is an app as `notes`
//! ([`actions`]). `meeting` is an app that captures the screen
//! ([`meeting`]). As `library` it is an app that adds launchers to the
//! menus ([`library`]), and as `lines` one that puts lines at the prompt of a
//! shell ([`lines`]).
//!
//! `in-desktop` starts the desktop itself, with the program in it, once
//! consoled is there to lend the screens. A boot test's command starts
//! with the services, where a person's starts at a console that
//! consoled already shows.

#![forbid(unsafe_code)]

mod access;
mod actions;
mod apps;
mod cost;
mod files;
mod keys;
mod library;
mod lines;
mod looks;
mod mcp_client;
mod mcp_files;
mod mcp_games;
mod meeting;
mod panes;
mod screens;
mod seeing;
mod session;
mod windows;

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use display_pattern::said::{Rect, Said, WINDOW_START};
use window_frame::{Bar, Layout, Shape, Theme};
use window_test::{Client, DESKTOP, Heard, Outcome, Screen};

/// The width and height of the window's own pixels.
const WINDOW: (u32, u32) = (320, 240);

/// The window's title.
const TITLE: &str = "window-test";

/// The side of the pointer's picture.
const POINTER: u32 = 16;

/// The Linux code of the space bar.
const KEY_SPACE: u32 = 57;

/// The Linux code of the left button.
const BTN_LEFT: u32 = 0x110;

/// How long the window server may take to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long a step waits for its key: the host looks at every screen
/// first, and waits for what it looks for.
const STEP_PATIENCE: Duration = Duration::from_secs(180);

/// How long a program takes in what the window server sent before it
/// looks whether a command it runs has ended.
const TURN: Duration = Duration::from_millis(20);

/// The system's log, which takes a line from any program and says
/// whose it is (radix-kernel-log(2)).
const LOG_FILE: &str = "/devices/kmsg";

/// The system's log, for a program whose output is not put there: one
/// a person started in a desktop of their own ([`apps`], [`session`]).
static LOG: OnceLock<File> = OnceLock::new();

/// Names the calling thread `thread` for the log, which starts each
/// line with the name of the thread that wrote it. A program whose
/// output is the log already says its lines there from then on.
fn name_thread(thread: &str) -> Outcome {
    sysapi::process::set_thread_name(thread).map_err(|err| format!("naming the thread: {err}"))
}

/// Has the program say its lines in the system's log from now on, as
/// the thread `thread`.
fn say_in_log(thread: &str) -> Outcome {
    name_thread(thread)?;
    let log = OpenOptions::new().write(true).open(LOG_FILE);
    say_in(log.map_err(|err| format!("{LOG_FILE}: {err}"))?)
}

/// Has the program say its lines in `file` from now on.
fn say_in(file: File) -> Outcome {
    LOG.set(file).map_err(|_| "the log was opened twice".to_owned())
}

/// Starts `command` with the log for its output, for a program that
/// says its own lines there.
fn start(command: &[&str]) -> Outcome<Child> {
    let log = || {
        let log = LOG.get().ok_or("the log is not open")?;
        log.try_clone().map(Stdio::from).map_err(|err| format!("{LOG_FILE}: {err}"))
    };
    Command::new(command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .stdout(log()?)
        .stderr(log()?)
        .spawn()
        .map_err(|err| format!("{}: {err}", command.join(" ")))
}

/// Waits for `running`, which `command` started, to end, taking in what
/// the window server sends `client` meanwhile.
fn ended(command: &[&str], running: &mut Child, client: &mut Client) -> Outcome<ExitStatus> {
    let line = command.join(" ");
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
        client.listen(TURN)?;
    }
}

/// Runs `command` to its end, with the program's own output, and fails
/// unless it ended well.
fn does(command: &[&str]) -> Outcome {
    let line = command.join(" ");
    let ended = Command::new(command[0]).args(&command[1..]).status();
    let ended = ended.map_err(|err| format!("{line}: {err}"))?;
    ensure(ended.success(), || format!("{line}: {ended}"))
}

/// Says `line` in the log: on the program's output, which Spark puts
/// there for a program it started, or in the log itself.
fn say(line: &Said) {
    write(&line.said_by(WINDOW_START));
}

/// Writes `line` where the program's lines go, as [`say`] does.
fn write(line: &str) {
    match LOG.get() {
        // One write is one line of the log.
        Some(mut log) => {
            let _ = log.write_all(format!("{line}\n").as_bytes());
        }
        None => println!("{line}"),
    }
}

/// Fails with `why` unless `holds`.
fn ensure(holds: bool, why: impl FnOnce() -> String) -> Outcome {
    if holds { Ok(()) } else { Err(why()) }
}

/// The window on the desktop, as the program works it out from what
/// the window server told it.
struct Shown {
    client: Client,
    screens: Vec<Screen>,
    /// Which of the screens the window is on.
    on: usize,
    /// The top left corner of the window's own pixels on that screen.
    at: (u32, u32),
    /// The seed of the window's picture.
    seed: u32,
    /// Where in the window the pointer came onto it.
    entered: (f64, f64),
    /// Where the pointer is in the window, if its picture is said.
    pointer: Option<(f64, f64)>,
}

impl Shown {
    /// Connects, checks what the window server offers, and shows the
    /// window: the first window is put with its frame in the middle of
    /// the screen the pointer is on, which is the first, and the
    /// pointer starts in that screen's middle (windowd(1)).
    fn open(pointer_drawn: bool) -> Outcome<Shown> {
        let mut client = Client::of_environment()?;
        let screens = client.screens();
        let on = screens.iter().position(|screen| (screen.x, screen.y) == (0, 0));
        let on = on.ok_or_else(|| format!("no screen is at the desktop's corner: {screens:?}"))?;
        let (width, height) = (screens[on].width, screens[on].height);
        let own = (WINDOW.0 as i32, WINDOW.1 as i32);
        let layout = Layout::of(&Theme::basic(), own, Shape::Normal, Bar::Full, None);
        let frame = (layout.frame.w as u32, layout.frame.h as u32);
        ensure(width >= frame.0 && height >= frame.1, || {
            format!("the first screen is {width}x{height}, too small for the window")
        })?;
        let at = (
            (width - frame.0) / 2 + layout.surface.x as u32,
            (height - frame.1) / 2 + layout.surface.y as u32,
        );
        ensure(client.has() == (true, true), || {
            format!("the seat's keyboard and pointer: {:?}", client.has())
        })?;
        ensure(client.layout_bytes().is_some_and(|bytes| bytes > 0), || {
            "the keyboard came with no layout".to_owned()
        })?;
        ensure(client.repeat().is_some_and(|(delay, rate)| delay > 0 && rate > 0), || {
            format!("the keyboard's repeat: {:?}", client.repeat())
        })?;
        let seed = 7;
        client.show(WINDOW, seed)?;
        client.wait(PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(()))?;
        client.wait(PATIENCE, |heard| (*heard == Heard::Active(true)).then_some(()))?;
        client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
        let entered = client.wait(PATIENCE, |heard| match heard {
            Heard::Enter(x, y) => Some((*x, *y)),
            _ => None,
        })?;
        let middle = (f64::from(width / 2 - at.0), f64::from(height / 2 - at.1));
        ensure(entered == middle, || {
            format!("the pointer came onto the window at {entered:?}, not at {middle:?}")
        })?;
        if pointer_drawn {
            client.point_with(POINTER, 9)?;
        }
        let pointer = pointer_drawn.then_some(entered);
        Ok(Shown { client, screens, on, at, seed, entered, pointer })
    }

    /// Draws the window anew with the picture of `seed`, and waits for
    /// the frame that shows it.
    fn draw(&mut self, seed: u32) -> Outcome {
        self.client.show(WINDOW, seed)?;
        self.client.wait(PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(()))?;
        self.seed = seed;
        Ok(())
    }

    /// Says what every screen shows.
    fn say_screens(&self) {
        for (place, screen) in self.screens.iter().enumerate() {
            let Screen { name, width, height, .. } = screen.clone();
            say(&Said::Fill { screen: name.clone(), width, height, colour: DESKTOP });
            if place != self.on {
                continue;
            }
            let (x, y) = self.at;
            let window = Rect { x, y, width: WINDOW.0, height: WINDOW.1 };
            say(&Said::Frame {
                screen: name.clone(),
                rect: window,
                maximized: false,
                active: true,
                elevated: false,
                hot: None,
                title: TITLE.to_owned(),
            });
            say(&Said::Pointer { screen: name.clone(), rect: window, seed: self.seed });
            if let Some((across, down)) = self.pointer {
                // The pointer's picture is put at the whole pixel its
                // place is in.
                let rect = Rect {
                    x: x + across as u32,
                    y: y + down as u32,
                    width: POINTER,
                    height: POINTER,
                };
                say(&Said::Pointer { screen: name, rect, seed: 9 });
            }
        }
    }

    /// Says what the screens show and that the program is at the step
    /// `name`, and waits for the space bar to go down and up.
    fn step(&mut self, name: &str) -> Outcome {
        self.say_screens();
        say(&Said::Step(name.to_owned()));
        for pressed in [true, false] {
            let key = Heard::Key { code: KEY_SPACE, pressed };
            self.client.wait(STEP_PATIENCE, |heard| (*heard == key).then_some(()))?;
        }
        Ok(())
    }

    /// Takes in what the mouse did during the step before: it moved
    /// right and down, and its left button went down and up, in that
    /// order.
    fn mouse_moved(&mut self) -> Outcome {
        let heard = self.client.take_heard();
        let mut places = heard.iter().filter_map(|heard| match heard {
            Heard::Motion(x, y) => Some((*x, *y)),
            _ => None,
        });
        let from = self.entered;
        let to =
            places.next_back().ok_or_else(|| format!("the pointer did not move: {heard:?}"))?;
        let within = to.0 < f64::from(WINDOW.0 - POINTER) && to.1 < f64::from(WINDOW.1 - POINTER);
        ensure(to.0 > from.0 && to.1 > from.1 && within, || {
            format!("the pointer moved from {from:?} to {to:?}, not right and down in the window")
        })?;
        let buttons: Vec<&Heard> =
            heard.iter().filter(|heard| matches!(heard, Heard::Button { .. })).collect();
        let click = [
            &Heard::Button { code: BTN_LEFT, pressed: true },
            &Heard::Button { code: BTN_LEFT, pressed: false },
        ];
        ensure(buttons == click, || format!("the buttons said {buttons:?}, not one left click"))?;
        let last_motion = heard.iter().rposition(|heard| matches!(heard, Heard::Motion(..)));
        let first_button = heard.iter().position(|heard| matches!(heard, Heard::Button { .. }));
        ensure(last_motion < first_button, || {
            format!("the click came before the move: {heard:?}")
        })?;
        if self.pointer.is_some() {
            self.pointer = Some(to);
        }
        Ok(())
    }

    /// A second program shows a window and cuts its pixels' file short:
    /// the window server lets that program go and draws on, and the
    /// window that stays has the keyboard.
    fn outlive_cut_pixels(&mut self) -> Outcome {
        self.client.take_heard();
        Client::of_environment()?.cut_short(WINDOW)?;
        self.draw(7)?;
        let heard = self.client.take_heard();
        let keyboard = heard.iter().rev().find_map(|heard| match heard {
            Heard::Keyboard(has) => Some(*has),
            _ => None,
        });
        ensure(keyboard != Some(false), || {
            format!("the window that stays did not get the keyboard back: {heard:?}")
        })
    }
}

impl Shown {
    /// Asks for the window to be maximized, as a program may, draws it
    /// at the size the window server then asks for, which with its
    /// frame is the screen's, and has it back as it was.
    fn maximize_and_back(&mut self) -> Outcome {
        let size = |maximized: bool| {
            move |heard: &Heard| match *heard {
                Heard::Size { width, height, maximized: asked } if asked == maximized => {
                    Some((width, height))
                }
                _ => None,
            }
        };
        self.client.take_heard();
        self.client.maximize(true)?;
        let (width, height) = self.client.wait(PATIENCE, size(true))?;
        let layout =
            Layout::of(&Theme::basic(), (width, height), Shape::Maximized, Bar::Full, None);
        let screen = &self.screens[self.on];
        let fills = (layout.frame.w, layout.frame.h) == (screen.width as i32, screen.height as i32);
        ensure(width > 0 && height > 0 && fills, || {
            format!(
                "maximized, the window is asked to be {width}x{height}, which with its frame \
                 is not the screen's {}x{}",
                screen.width, screen.height
            )
        })?;
        self.client.show((width as u32, height as u32), self.seed)?;
        self.client.wait(PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(()))?;
        self.client.maximize(false)?;
        let (width, height) = self.client.wait(PATIENCE, size(false))?;
        // A side of 0 is the program's to choose.
        let own = (WINDOW.0 as i32, WINDOW.1 as i32);
        ensure([0, own.0].contains(&width) && [0, own.1].contains(&height), || {
            format!("restored, the window is asked to be {width}x{height}, not {own:?}")
        })?;
        self.draw(self.seed)
    }
}

/// The commands that have Spark restart consoled, and inputd
/// (service(8)). Each returns once Spark has taken the request, and
/// the host waits for the new service in the log.
const RESTART_CONSOLED: [&str; 3] = ["/system/commands/service", "consoled", "restart"];
const RESTART_INPUTD: [&str; 3] = ["/system/commands/service", "inputd", "restart"];

/// The steps a boot test goes through with the program.
fn steps(pointer_drawn: bool) -> Outcome {
    let mut shown = Shown::open(pointer_drawn)?;
    shown.step("shown")?;
    shown.draw(8)?;
    shown.step("redrawn")?;
    // The host moves the mouse and clicks before it presses the key.
    shown.client.take_heard();
    shown.step("mouse")?;
    shown.mouse_moved()?;
    shown.step("moved")?;
    shown.outlive_cut_pixels()?;
    shown.step("outlived")?;
    // The host switches consoles and comes back at the step before, while
    // the consoled that lent the screens is there to switch them.
    does(&RESTART_CONSOLED)?;
    shown.step("restarted")?;
    shown.draw(8)?;
    // And again at this one, once the desktop stands in its console
    // under the consoled that Spark started.
    shown.step("stayed")?;
    // The host presses this step's key once the desktop has asked the
    // inputd that Spark starts for the keyboards again.
    does(&RESTART_INPUTD)?;
    shown.step("heard")
}

/// What needs nobody at the keyboard.
fn alone() -> Outcome {
    let mut shown = Shown::open(false)?;
    shown.draw(8)?;
    shown.outlive_cut_pixels()?;
    shown.maximize_and_back()?;
    shown.say_screens();
    Ok(())
}

/// The command that shows the desktop (desktop(1)).
const DESKTOP_COMMAND: &str = "/system/commands/desktop";

/// How long consoled may take to start.
const LENDER_PATIENCE: Duration = Duration::from_secs(60);

/// Runs the desktop with this program in it, which goes through `inside`,
/// once consoled listens for a program that asks for the screens: it
/// does from when it has them to lend (consoled(8)). The program in the
/// desktop says whether it passed, and the desktop ends as it did.
fn in_desktop(inside: &[&str]) -> Outcome {
    let until = Instant::now() + LENDER_PATIENCE;
    while !Path::new(display::loan::SOCKET).exists() {
        ensure(Instant::now() < until, || {
            format!("consoled did not listen at {} in {LENDER_PATIENCE:?}", display::loan::SOCKET)
        })?;
        std::thread::sleep(Duration::from_millis(100));
    }
    let itself = std::env::current_exe().map_err(|err| format!("the program's own path: {err}"))?;
    let mut desktop = Command::new(DESKTOP_COMMAND);
    // `looks` writes a theme of a person's own, and in `seeing` and
    // `keys` the desktop keeps what a key chose in the person's file;
    // spark runs this program as nobody's: the desktop is given a home
    // folder.
    if matches!(inside.first(), Some(&("looks" | "seeing" | "keys")))
        && std::env::var_os("HOME").is_none()
    {
        desktop.env("HOME", looks::HOME);
    }
    let ended = desktop.arg(itself).args(inside).status();
    let ended = ended.map_err(|err| format!("{DESKTOP_COMMAND}: {err}"))?;
    ensure(ended.success(), || format!("{DESKTOP_COMMAND}: {ended}"))
}

/// How a program ends that says it failed, and nothing when it did not.
fn quietly(outcome: Outcome) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            say(&Said::Failed(why));
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // As the window server starts actionsd, whose place this may have.
    let handed = words.first().and_then(|word| actions::handed(word));
    let outcome = match words[..] {
        [_] if let Some(handed) = handed => return quietly(actions::serve(handed)),
        ["call", ref asks @ ..] => return quietly(actions::call(asks)),
        ["poses"] => return quietly(actions::poses()),
        ["notes"] => return quietly(actions::app(false)),
        ["notes", "propose"] => return quietly(actions::app(true)),
        ["library", ref asked @ ..] => return quietly(library::run(asked)),
        ["lines", pipe] => return quietly(lines::run(pipe)),
        ["meeting"] => return quietly(meeting::app()),
        ["relays", name, file] => return quietly(actions::relays(name, Path::new(file))),
        ["locks", file] => return quietly(files::locks(Path::new(file))),
        ["takes-back", app, folder] => return quietly(files::takes_back(app, folder)),
        ["mcp", ref script @ ..] => return quietly(mcp_client::run(script)),
        ["steps"] => steps(false),
        ["steps", "pointer-drawn"] => steps(true),
        ["alone"] => alone(),
        ["cost"] => cost::run(),
        ["windows"] => windows::run(),
        ["looks"] => looks::run(),
        ["looks", "alone"] => looks::alone(),
        ["seeing"] => seeing::run(),
        ["keys"] => keys::run(),
        ["screens"] => screens::run(),
        ["panes"] => panes::run(),
        ["apps"] => apps::run(),
        [mode @ ("app" | "app-again" | "no-display" | "as-root")] => return apps::child(mode),
        ["--restarts", ref args @ ..] => return apps::restarts(args),
        ["session"] => session::run(),
        ["session", "alone"] => session::alone(),
        ["access"] => access::run(false),
        ["access", "v2"] => access::run(true),
        // The program in the desktop has said whether it passed.
        ["in-desktop", ref inside @ ..] => match in_desktop(inside) {
            Ok(()) => return ExitCode::SUCCESS,
            failed => failed,
        },
        _ => {
            Err("usage: window-test [in-desktop] steps [pointer-drawn] | windows | looks [alone] | seeing | keys | screens | panes | apps | session [alone] | access [v2] | alone | cost"
                .into())
        }
    };
    if outcome.is_ok() {
        say(&Said::Passed);
    }
    quietly(outcome)
}
