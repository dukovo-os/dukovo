// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! windowd: Dukovo's window server, and `desktop`, the command that
//! starts it (desktop(1), ADR 0712).
//!
//! Started as people start it, with a command or with nothing, the
//! program keeps a desktop's session (`keeper`, ADR 0847): it makes the
//! sockets, starts the person's command, and starts itself once more as
//! `windowd --serve`, the window server, which it starts again if that
//! one ends without the person having ended the desktop.
//!
//! Where sessiond runs, `desktop` only asks it to show the graphical
//! sign-in (`handoff`, ADR 1137); `desktop --here` keeps the session as
//! above.
//!
//! `desktop --at-sign-in` keeps the command a person's desktop starts
//! with when they sign in at a console, and `desktop --signed-in`,
//! which their sign-in shell runs there, starts it (ADR 0850).
//!
//! `windowd --keep-screen` is the same keeper for a screen session, which
//! authd starts as the person with the screens, the link to sessiond
//! and the sockets already open (`keeper::run_screen`); its window
//! server, `windowd --serve --screen`, is lent the screens by sessiond
//! and speaks to it on the link (`screen_link`).
//!
//! The window server borrows the screens from consoled, asks inputd for
//! the keyboards and pointers, and shows the windows of the programs
//! that connect to the desktop's socket, which speak Wayland. A
//! window's pixels are drawn in a picture of the display layer's
//! (radix-display(2)) by pixman, on the processor.

#![forbid(unsafe_code)]

mod access;
mod activation;
mod acts;
mod added_launchers;
mod answers;
mod app_list;
mod appearance;
mod apps;
mod banners;
mod by_time;
mod came_up;
mod capture;
mod cards;
mod clients;
mod clipboard;
mod consent;
mod constraints;
mod copies;
mod curve;
mod desktop;
mod desktop_program;
mod devices;
mod drag_edge;
mod drives;
mod find_window;
mod foreign;
mod frame_clock;
mod given_keys;
mod global_shortcuts;
mod handed;
mod handoff;
mod hints;
mod hot_corner;
mod keeper;
mod key_aids;
mod keys;
mod link;
mod locator;
mod log;
mod look;
mod magnify;
mod manager;
mod motion;
mod mouse_keys;
mod near;
mod notices;
mod numbers;
mod offers;
mod osd;
mod outlines;
mod panel;
mod permissions;
mod picker;
mod picture;
mod places;
mod plates;
mod pointer;
mod power;
mod presses;
mod reader;
mod scene;
mod scenes;
mod screen_link;
mod screen_picture;
mod screens;
mod session;
mod session_protocol;
mod settings;
mod shake;
mod shell;
mod shell_protocol;
mod shm;
mod sign_out;
mod slides;
mod snap_bar;
mod socket;
mod stamps;
mod starts;
mod stuck;
mod tabs;
mod tabs_protocol;
mod taskbar_protocol;
mod tearing;
mod terminal;
mod terminal_pane;
#[cfg(feature = "test-input")]
mod test_input;
mod text_input;
mod tips;
mod titlebar;
#[cfg(feature = "test-input")]
mod tree_kept;
mod typed;
mod window_menu;
mod windows;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd, RawFd};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use display::Holder;
use sysapi::{fd, process, signal, time};

use by_time::{ByTime, ClockSet};
use consent::service::{self, Service};
use desktop::Desktop;
use desktop_program::Program;
use devices::Devices;
use keeper::SCREEN_HANDED;
use link::Card;
use look::Places;
use notices::Notices;
use reader::child::Child;
use screen_link::ScreenLink;
use screen_loan::{Borrowed, Unlent};
use session::{AGAIN, CHILD, END, Ended, RELOAD, Screen, Session, Up};
use socket::Listening;

const USAGE: &str = "\
usage: desktop [COMMAND [ARGUMENT]...]
       desktop --here [COMMAND [ARGUMENT]...]
       desktop --at-sign-in [COMMAND [ARGUMENT]... | off]
       desktop --signed-in
Shows the desktop on the screens, and in it the windows of COMMAND and
of the programs it starts. The desktop ends when COMMAND does, and with
Ctrl+Alt+Backspace. Ctrl+Alt+F1 to F12 show a console; the desktop's own
shows the desktop again.
Where sessiond runs (the graphical sign-in), desktop asks it to show the
sign-in on the screen and ends; with --here, it stands in this console
as it does where sessiond does not run.
With --at-sign-in, has the desktop start with COMMAND whenever you sign
in at a console, or not start (off), or says which of the two is set.
With --signed-in, starts it as you set it, as your shell does when you
sign in at a console, and starts nothing where sessiond runs.";

/// What `--at-sign-in` is given to keep no command.
const OFF: &str = "off";

/// The variable that names the console a person signed in at, which
/// consoled sets in the session it starts there (consoled(8)).
const CONSOLE: &str = "XDG_VTNR";

/// What the program was started to do.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// To keep a desktop that starts this command, if it names one;
    /// where sessiond runs, to have it show the graphical sign-in
    /// instead, unless `here` says to stand in this console
    /// (`--here`, ADR 1137).
    Desktop { command: Vec<OsString>, here: bool },
    /// To serve a desktop that `desktop` keeps, with the descriptors of
    /// these numbers: its socket, the runners' socket, and the pipe to
    /// say on that it is up and that it shows. `again` if it is not the
    /// desktop's first window server.
    Serve { handed: [RawFd; 3], again: bool },
    /// To serve a screen session that `windowd --keep-screen` keeps,
    /// with the descriptors of these numbers: the holder of the screens,
    /// the link to sessiond, the desktop's socket and the runners'
    /// socket. `again` as for `Serve`.
    ServeScreen { handed: [RawFd; SCREEN_HANDED], again: bool },
    /// To keep a screen session, whose descriptors authd opened.
    KeepScreen,
    /// To keep this command as the one the person's desktop starts
    /// with when they sign in at a console, or to keep none if it has
    /// no word; with no command at all, to say what is kept.
    AtSignIn(Option<Vec<String>>),
    /// To start the desktop as the person set it to start when they
    /// sign in, if they did and this is a sign-in at a console.
    SignedIn,
    /// To say this and end.
    Say(String),
}

/// What `--at-sign-in` asks for with `words` after it.
fn at_sign_in_asked(words: Vec<OsString>) -> Result<Asked, String> {
    let text = |word: OsString| {
        word.into_string().map_err(|word| {
            format!(
                "`{}` is not text, and the settings file keeps a command as text",
                word.to_string_lossy()
            )
        })
    };
    let words = words.into_iter().map(text).collect::<Result<Vec<String>, String>>()?;
    match words.as_slice() {
        [] => Ok(Asked::AtSignIn(None)),
        [off] if off == OFF => Ok(Asked::AtSignIn(Some(Vec::new()))),
        [off, ..] if off == OFF => Err(format!("`{OFF}` takes nothing after it\n{USAGE}")),
        [program, ..] if program.is_empty() => {
            Err(format!("the command names no program\n{USAGE}"))
        }
        _ => Ok(Asked::AtSignIn(Some(words))),
    }
}

/// The `N` numbers `--serve` was given, with commas between.
fn handed<const N: usize>(numbers: &str) -> Option<[RawFd; N]> {
    let numbers = numbers.split(',').map(str::parse).collect::<Result<Vec<_>, _>>();
    numbers.ok()?.try_into().ok()
}

/// What `arguments`, the program's own without its name, ask for.
fn asked(arguments: impl IntoIterator<Item = OsString>) -> Result<Asked, String> {
    let mut arguments = arguments.into_iter().peekable();
    match arguments.peek().and_then(|first| first.to_str()) {
        Some("--help" | "-h") => return Ok(Asked::Say(USAGE.to_owned())),
        Some("--version") => {
            return Ok(Asked::Say(format!("desktop (Dukovo) {}", env!("CARGO_PKG_VERSION"))));
        }
        Some("--serve") => {
            let rest: Vec<OsString> = arguments.skip(1).collect();
            let rest: Vec<&str> = rest.iter().filter_map(|argument| argument.to_str()).collect();
            return match rest.as_slice() {
                [numbers] => handed(numbers).map(|handed| Asked::Serve { handed, again: false }),
                [numbers, "--again"] => {
                    handed(numbers).map(|handed| Asked::Serve { handed, again: true })
                }
                ["--screen", numbers] => {
                    handed(numbers).map(|handed| Asked::ServeScreen { handed, again: false })
                }
                ["--screen", numbers, "--again"] => {
                    handed(numbers).map(|handed| Asked::ServeScreen { handed, again: true })
                }
                _ => None,
            }
            .ok_or_else(|| {
                format!("`--serve` is how `desktop` starts its window server\n{USAGE}")
            });
        }
        Some("--keep-screen") => {
            return match arguments.nth(1) {
                None => Ok(Asked::KeepScreen),
                Some(_) => Err(format!("`--keep-screen` takes nothing after it\n{USAGE}")),
            };
        }
        Some("--here") => {
            drop(arguments.next());
            return Ok(Asked::Desktop { command: command_of(arguments)?, here: true });
        }
        Some("--at-sign-in") => return at_sign_in_asked(arguments.skip(1).collect()),
        Some("--signed-in") => {
            return match arguments.nth(1) {
                None => Ok(Asked::SignedIn),
                Some(_) => Err(format!("`--signed-in` takes nothing after it\n{USAGE}")),
            };
        }
        _ => {}
    }
    Ok(Asked::Desktop { command: command_of(arguments)?, here: false })
}

/// The command in `arguments`, which may be named after `--`, as one
/// that starts with a dash is.
fn command_of(arguments: impl IntoIterator<Item = OsString>) -> Result<Vec<OsString>, String> {
    let mut arguments = arguments.into_iter().peekable();
    match arguments.peek().and_then(|first| first.to_str()) {
        Some("--") => drop(arguments.next()),
        Some(option) if option.starts_with('-') => {
            return Err(format!("unknown option `{option}`\n{USAGE}"));
        }
        _ => {}
    }
    Ok(arguments.collect())
}

/// Has the signals that end the window server, the one that has it
/// read its settings again, the one that has it ask to be started
/// again, and the one that says its screen reader ended wake the wait.
/// Returns the read end of the pipe they wake it through.
fn catch_signals() -> io::Result<File> {
    let (woken, wakes) = fd::pipe()?;
    fd::set_nonblocking(&woken, true)?;
    fd::set_nonblocking(&wakes, true)?;
    END.wake_through(wakes.try_clone()?)?;
    RELOAD.wake_through(wakes.try_clone()?)?;
    CHILD.wake_through(wakes.try_clone()?)?;
    AGAIN.wake_through(wakes)?;
    for ends in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        signal::catch(ends, &END, libc::SA_RESTART)?;
    }
    signal::catch(libc::SIGUSR1, &RELOAD, libc::SA_RESTART)?;
    signal::catch(libc::SIGUSR2, &AGAIN, libc::SA_RESTART)?;
    signal::catch(libc::SIGCHLD, &CHILD, libc::SA_RESTART | libc::SA_NOCLDSTOP)?;
    Ok(File::from(woken))
}

/// What a window server is lent the screens through, and how it says
/// that it serves.
enum Lent {
    /// By consoled; `desktop` is told on the pipe.
    ByConsoled { says_up: OwnedFd },
    /// By sessiond: the holder, the link to it, and the socket AI clients
    /// connect to.
    BySessiond { holder: OwnedFd, link: OwnedFd, clients: OwnedFd },
}

/// Claims the descriptor `number`, which the keeper handed down.
fn taken(number: RawFd) -> Result<OwnedFd, String> {
    let why = |err| format!("the keeper starts the window server: descriptor {number}: {err}");
    fd::handed_down(number).map_err(why)
}

/// Serves a desktop to the window server's end, with the descriptors
/// `desktop` handed down as the numbers `handed`. `again` if the
/// desktop had a window server before this one, whose session this one
/// puts back (ADR 0848).
fn serve(handed: [RawFd; 3], again: bool) -> Result<ExitCode, String> {
    let [listener, runners, says_up]: [OwnedFd; 3] =
        [taken(handed[0])?, taken(handed[1])?, taken(handed[2])?];
    serve_on(listener, runners, Lent::ByConsoled { says_up }, again)
}

/// Serves a screen session, with the descriptors `windowd --keep-screen`
/// handed down as the numbers `handed`: the holder, the link to
/// sessiond, the desktop's socket, the runners' socket and the AI
/// clients' socket.
fn serve_screen(handed: [RawFd; SCREEN_HANDED], again: bool) -> Result<ExitCode, String> {
    let taken = handed.into_iter().map(taken).collect::<Result<Vec<OwnedFd>, String>>()?;
    let Ok([holder, link, listener, runners, clients]) =
        <[OwnedFd; SCREEN_HANDED]>::try_from(taken)
    else {
        return Err("a screen session has five descriptors".to_owned());
    };
    serve_on(listener, runners, Lent::BySessiond { holder, link, clients }, again)
}

/// Serves the programs that connect to `listener` and `runners`, on
/// the screens `lent` says how to get.
fn serve_on(
    listener: OwnedFd,
    runners: OwnedFd,
    lent: Lent,
    again: bool,
) -> Result<ExitCode, String> {
    let listening = Listening::new(UnixListener::from(listener), UnixListener::from(runners))
        .map_err(|err| format!("the socket for the programs: {err}"))?;
    let layout = keymap::chosen().unwrap_or_else(|why| {
        eprintln!("desktop: {why}; the keys type in English (US)");
        keymap::DEFAULT.to_owned()
    });
    let woken = catch_signals().map_err(|err| format!("the signals could not be caught: {err}"))?;
    let (borrowed, holder, says_up, screen, service) = match lent {
        Lent::ByConsoled { says_up } => {
            let ask = if again { Borrowed::ask_after_another } else { Borrowed::ask };
            let (borrowed, holder) = ask("desktop").map_err(|unlent| match unlent {
                Unlent::Refused => "the desktop is started by root, or from the console that \
                                    shows on the screens"
                    .to_owned(),
                unlent => unlent.words(),
            })?;
            (borrowed, holder, Some(says_up), None, None)
        }
        Lent::BySessiond { holder, link, clients } => {
            let link =
                ScreenLink::new(link).map_err(|err| format!("the link to sessiond: {err}"))?;
            let mut screen = Screen::new(link, !again);
            if again {
                screen.ask_launchers(time::monotonic_ns());
            }
            let service = Service::new(clients, service::PROGRAM.into());
            (Borrowed::none(), holder, None, Some(screen), Some(service))
        }
    };
    let card = Card::new(holder).map_err(|err| format!("the display layer: {err}"))?;
    let devices = Devices::ask(card.as_fd()).map_err(|err| format!("inputd: {err}"))?;
    let mut desktop = Desktop::new(Holder::new(card), &layout).map_err(|err| err.to_string())?;
    if let Some([places, trial]) = places::personal() {
        // The desktops are there before anything shows, and so before the
        // rest of the settings is laid, whose mistakes are said then.
        let (system, own) = (Path::new(settings::SYSTEM), settings::personal());
        let (set, _) = settings::Settings::read(system, own.as_deref());
        desktop.keep_places(places, again.then(time::monotonic_ns), set.keep_desktops);
        desktop.keep_trial(trial);
    }
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        desktop.keep_changes(home.into());
    }
    if screen.is_some() {
        desktop.serve_a_screen_session();
        desktop.await_makers();
        desktop.session_is_new(!again);
        match session::login() {
            Ok(login) => desktop.set_login(login),
            // No client is then taken for one of this session's.
            Err(err) => eprintln!("desktop: the kernel does not say its login session: {err}"),
        }
    }
    let up = screen.as_ref().map(|_| {
        let file = settings::personal();
        Up::new(file.is_none_or(|file| settings::at_sign_in::is_the_terminal(&file)))
    });
    let mut session = Session {
        desktop,
        devices,
        borrowed,
        listening,
        woken,
        files: settings::Files::new(settings::personal()),
        places: Places::installed(),
        theme: ByTime::default(),
        clock: ClockSet::new()
            .inspect_err(|err| eprintln!("desktop: the clock's setting is not heard of: {err}"))
            .ok(),
        notices: Notices::new(process::euid(), time::monotonic_ns()),
        reading: Child::new(reader::child::PROGRAM.into()),
        service,
        desktopd: screen
            .is_some()
            .then(|| desktop_program::PROGRAM.into())
            .or_else(test_desktopd)
            .map(Program::new),
        app_list: None,
        // bundled takes the link of a screen session's window server alone.
        permissions: screen.is_some().then(permissions::link::Link::new),
        // authd too.
        presses: screen.is_some().then(presses::Link::new),
        says_shown: None,
        up,
        screen,
        saver: None,
    };
    // The desktop is up: `desktop` starts the person's command in it, and
    // sessiond lends the screens, which it is told once desktopd has drawn
    // its own ([`Session::up`]). A `desktop` that is gone is not there to
    // be told. The pipe is kept for the word that the first frame shows.
    if let Some(says_up) = says_up {
        let _ = fd::write(&says_up, keeper::UP);
        session.says_shown = Some(says_up);
    }
    let ended = session.run();
    session.end(ended.as_ref().ok().copied());
    ended.map(|ended| match ended {
        Ended::ByPerson => ExitCode::SUCCESS,
        Ended::ToStartAgain => ExitCode::from(keeper::AGAIN),
    })
}

/// The desktopd that a desktop started at a console has all the same, which
/// a test image's window server is told by `WINDOWD_TEST_DESKTOPD`: the
/// installed one for `1`, or else the program at that path. The
/// desktop-restart test ends desktopd, and nothing outside a screen session
/// can send a signal into it; dukui-speed brings one of its own.
fn test_desktopd() -> Option<PathBuf> {
    let said = std::env::var_os("WINDOWD_TEST_DESKTOPD");
    let said = said.filter(|_| cfg!(feature = "test-input"))?;
    Some(if said == "1" { desktop_program::PROGRAM.into() } else { said.into() })
}

/// A command's words on one line, for the person to read.
fn line_of(command: &[String]) -> String {
    command.join(" ")
}

/// Keeps `command` in the person's settings as what their desktop
/// starts with at sign-in, or none if it has no word, and says what is
/// so now. With no command at all, only says it.
fn at_sign_in(command: Option<Vec<String>>) -> Result<ExitCode, String> {
    let file = settings::personal().ok_or("HOME is not set, so no settings file is yours")?;
    let kept = match command {
        Some(command) => {
            settings::at_sign_in::keep(&file, &command)?;
            command
        }
        None => settings::at_sign_in::kept(&file)?,
    };
    if kept.is_empty() {
        println!("The desktop does not start when you sign in.");
    } else {
        println!("When you sign in at a console, the desktop starts with: {}", line_of(&kept));
    }
    Ok(ExitCode::SUCCESS)
}

/// Whether `console`, what the environment has for [`CONSOLE`], names
/// a console: this program was then started in a console's session.
fn at_a_console(console: Option<&str>) -> bool {
    console.is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Starts the desktop as the person set it to start at sign-in, and
/// keeps it to its end. Away from a console's session, in a desktop,
/// where sessiond runs, and for a person who set no command, nothing is
/// started and nothing said: every sign-in shell on a console runs this.
///
/// A person who set a command is told in a line when it is not
/// started, and has their prompt: on a start without the desktop, and
/// after a sign-in at which the desktop did not come up (ADR 0891).
fn signed_in() -> Result<ExitCode, String> {
    // The person's graphical session starts their command, where
    // sessiond runs (ADR 1137).
    if handoff::runs(Path::new(handoff::SOCKET)) {
        return Ok(ExitCode::SUCCESS);
    }
    let console = std::env::var(CONSOLE).ok();
    let in_a_desktop = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let starts = at_a_console(console.as_deref()) && !in_a_desktop;
    let Some(file) = settings::personal().filter(|_| starts) else {
        return Ok(ExitCode::SUCCESS);
    };
    let command = settings::at_sign_in::kept(&file)?;
    if command.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let not_started = if came_up::without_desktop() {
        Some(came_up::WITHOUT)
    } else if came_up::note().is_some_and(|note| note.exists()) {
        Some(came_up::NOT_STARTED)
    } else {
        None
    };
    if let Some(why) = not_started {
        println!("{why}");
        return Ok(ExitCode::SUCCESS);
    }
    keeper::run(command.into_iter().map(OsString::from).collect(), true)
}

fn main() -> ExitCode {
    log::keep_faults();
    let ran = asked(std::env::args_os().skip(1)).and_then(|asked| match asked {
        Asked::Desktop { command, here } => {
            let socket = Path::new(handoff::SOCKET);
            if !here && handoff::runs(socket) {
                handoff::run(socket)
            } else {
                keeper::run(command, false)
            }
        }
        // Why a window server cannot go on is kept, as why one ended is.
        Asked::Serve { handed, again } => serve(handed, again).inspect_err(|why| log::keep(why)),
        Asked::ServeScreen { handed, again } => {
            serve_screen(handed, again).inspect_err(|why| log::keep(why))
        }
        Asked::KeepScreen => keeper::run_screen().inspect_err(|why| log::keep(why)),
        Asked::AtSignIn(command) => at_sign_in(command),
        Asked::SignedIn => signed_in(),
        Asked::Say(text) => {
            println!("{text}");
            Ok(ExitCode::SUCCESS)
        }
    });
    ran.unwrap_or_else(|why| {
        eprintln!("desktop: {why}");
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod arguments {
    use super::*;

    fn asked_with(arguments: &[&str]) -> Result<Asked, String> {
        asked(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_command_is_every_argument_and_may_follow_two_dashes() {
        assert_eq!(asked_with(&[]), Ok(Asked::Desktop { command: vec![], here: false }));
        let command = |words: &[&str]| Asked::Desktop {
            command: words.iter().map(OsString::from).collect(),
            here: false,
        };
        assert_eq!(asked_with(&["sh", "-c", "exit 3"]), Ok(command(&["sh", "-c", "exit 3"])));
        assert_eq!(asked_with(&["--", "-odd", "--serve"]), Ok(command(&["-odd", "--serve"])));
        assert_eq!(asked_with(&["sh", "--help"]), Ok(command(&["sh", "--help"])));
        assert!(asked_with(&["--nothing"]).unwrap_err().starts_with("unknown option `--nothing`"));
        assert!(matches!(asked_with(&["--help"]), Ok(Asked::Say(text)) if text == USAGE));
        assert!(matches!(asked_with(&["--version"]), Ok(Asked::Say(text))
            if text.starts_with("desktop (Dukovo) ")));
    }

    #[test]
    fn here_keeps_the_desktop_in_this_console_with_the_command_after_it() {
        let here = |words: &[&str]| {
            Ok(Asked::Desktop { command: words.iter().map(OsString::from).collect(), here: true })
        };
        assert_eq!(asked_with(&["--here"]), here(&[]));
        assert_eq!(asked_with(&["--here", "sh", "-c", "exit 3"]), here(&["sh", "-c", "exit 3"]));
        assert_eq!(asked_with(&["--here", "--", "-odd"]), here(&["-odd"]));
        assert!(asked_with(&["--here", "--nothing"]).unwrap_err().starts_with("unknown option"));
        // Only the first word is the option: a command's own is its.
        assert_eq!(
            asked_with(&["sh", "--here"]),
            Ok(Asked::Desktop { command: vec!["sh".into(), "--here".into()], here: false })
        );
    }

    #[test]
    fn the_command_at_sign_in_is_kept_asked_after_or_turned_off() {
        let keeps = |words: &[&str]| {
            Ok(Asked::AtSignIn(Some(words.iter().map(|&word| word.to_owned()).collect())))
        };
        assert_eq!(asked_with(&["--at-sign-in"]), Ok(Asked::AtSignIn(None)));
        assert_eq!(asked_with(&["--at-sign-in", "off"]), keeps(&[]));
        assert_eq!(asked_with(&["--at-sign-in", "sh", "-c", "off"]), keeps(&["sh", "-c", "off"]));
        // A program named off is named by its path.
        assert_eq!(asked_with(&["--at-sign-in", "./off", "now"]), keeps(&["./off", "now"]));
        let wrong = asked_with(&["--at-sign-in", "off", "now"]).unwrap_err();
        assert!(wrong.starts_with("`off` takes nothing after it"), "{wrong}");
        let wrong = asked_with(&["--at-sign-in", "", "now"]).unwrap_err();
        assert!(wrong.starts_with("the command names no program"), "{wrong}");
        assert_eq!(asked_with(&["--signed-in"]), Ok(Asked::SignedIn));
        let wrong = asked_with(&["--signed-in", "sh"]).unwrap_err();
        assert!(wrong.starts_with("`--signed-in` takes nothing after it"), "{wrong}");
    }

    #[test]
    fn a_sign_in_is_at_a_console_where_consoled_named_one() {
        assert!(at_a_console(Some("1")) && at_a_console(Some("12")));
        // Over the network, on a serial port, in a terminal window.
        assert!(!at_a_console(None) && !at_a_console(Some("")) && !at_a_console(Some("tty1")));
    }

    #[test]
    fn a_screen_session_is_kept_or_served_with_five_numbers_and_perhaps_again() {
        assert_eq!(asked_with(&["--keep-screen"]), Ok(Asked::KeepScreen));
        let wrong = asked_with(&["--keep-screen", "sh"]).unwrap_err();
        assert!(wrong.starts_with("`--keep-screen` takes nothing after it"), "{wrong}");
        let serve = |again| Ok(Asked::ServeScreen { handed: [7, 8, 9, 10, 11], again });
        assert_eq!(asked_with(&["--serve", "--screen", "7,8,9,10,11"]), serve(false));
        assert_eq!(asked_with(&["--serve", "--screen", "7,8,9,10,11", "--again"]), serve(true));
        for wrong in [
            &["--serve", "--screen"][..],
            &["--serve", "--screen", "7,8,9,10"],
            &["--serve", "--screen", "7,8,9,10,11,12"],
            &["--serve", "--screen", "7,8,9,10,x"],
            &["--serve", "--screen", "7,8,9,10,11", "--once"],
            &["--serve", "7,8,9,10,11", "--screen"],
        ] {
            let why = asked_with(wrong).unwrap_err();
            assert!(why.starts_with("`--serve` is how `desktop` starts"), "{wrong:?}: {why}");
        }
    }

    #[test]
    fn the_window_server_is_started_with_three_numbers_and_perhaps_again() {
        let serve = |again| Ok(Asked::Serve { handed: [5, 6, 9], again });
        assert_eq!(asked_with(&["--serve", "5,6,9"]), serve(false));
        assert_eq!(asked_with(&["--serve", "5,6,9", "--again"]), serve(true));
        for wrong in [
            &["--serve"][..],
            &["--serve", "5,6"],
            &["--serve", "5,6,7,8"],
            &["--serve", "5,6,x"],
            &["--serve", "5,6,7", "--once"],
            &["--serve", "--again", "5,6,7"],
            &["--serve", "5,6,7", "--again", "sh"],
        ] {
            let why = asked_with(wrong).unwrap_err();
            assert!(why.starts_with("`--serve` is how `desktop` starts"), "{wrong:?}: {why}");
        }
    }
}
