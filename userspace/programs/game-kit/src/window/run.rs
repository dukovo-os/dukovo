// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game's one thread: it waits for the window server, for a signal,
//! and for the next time the game has something due, and does what
//! came.
//!
//! Each turn: have the screen reader told what changed, draw what the
//! game says moved or changed, and send what is to be sent; wait; take
//! what the window server said and give it to the game, then do what is
//! due. Nothing waits on a clock while nothing is due: a game that is
//! paused, in a menu, or hidden sleeps in `poll` until a key comes.
//!
//! The window server may go and another be started in its place. The
//! game is then told ([`Heard::Gone`]) and keeps its window, its size
//! and its picture, and connects again to the socket the environment
//! names, which the desktop keeps through the restart (ADRs 0847 and
//! 0865), every [`search::EVERY`] for up to [`search::WITHIN`]. Its window
//! is made anew under its name, so that it shows where it was, and the
//! game is told it is back ([`Heard::Back`]). If none answers, the game
//! is told so ([`Heard::Lost`]) and [`run()`] returns.
//!
//! A game ends on SIGINT and SIGTERM as on the close button: sysapi's
//! one handler records the signal and writes to a pipe this loop waits
//! on, and the game hears a wish to close ([`Heard::Close`]).

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Instant;

use sysapi::fd;
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};

use super::desktop::{Came, Desktop};
use super::search::{self, Next, Search};
use super::toplevel::Window;
use super::{Failed, Game, Heard, Setup, fonts};

/// A signal that asks the game to end arrived.
static STOP: Caught = Caught::new();

/// The numbers of the signals that ask a game to end, which Linux and
/// Radix number alike.
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

/// The events of `poll` the loop waits for and is woken by, which Linux
/// and Radix number alike.
const POLLIN: i16 = 1;
const POLLOUT: i16 = 4;
const POLL_GONE: i16 = 8 | 16 | 32;

/// The window and the connection it is shown through.
struct Run {
    setup: Setup,
    window: Window,
    desktop: Option<Desktop>,
    /// Whether the window server said what it offers: the window shows.
    ready: bool,
    /// Whether the window has been shown: what gives up is then a loss.
    shown_before: bool,
    /// Whether the connection took less than was to be sent.
    full: bool,
    /// Why the window server was last lost.
    why: Option<io::Error>,
    /// While there is no window server, or none has said what it
    /// offers: when it is tried for and given up.
    search: Option<Search>,
    /// Where a signal says that the game is to end.
    stop: OwnedFd,
}

/// The earlier of two times that may not be.
fn sooner(one: Option<Instant>, other: Option<Instant>) -> Option<Instant> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (one, other) => one.or(other),
    }
}

/// Has `STOP` set by the signals that end a game, and wake a pipe: its
/// read end.
fn catch_signals() -> io::Result<OwnedFd> {
    let (read, write) = fd::pipe()?;
    fd::set_nonblocking(&read, true)?;
    fd::set_nonblocking(&write, true)?;
    STOP.wake_through(write)?;
    // A wait that a signal ends is not started again: the loop looks at
    // the pipe, and so is woken at once.
    signal::catch(SIGINT, &STOP, 0)?;
    signal::catch(SIGTERM, &STOP, 0)?;
    Ok(read)
}

/// Runs `game` in a window of the desktop until it is done. A program
/// calls it once: the signals that end a game are caught for good.
///
/// The window is shown when the window server says what it offers, and
/// the game is told what happens to it ([`Heard`]). The game is done
/// when [`Game::done`] says so: it saves and quits when it hears
/// [`Heard::Close`] or [`Heard::Lost`].
///
/// # Errors
///
/// [`Failed::NoDesktop`] when `WAYLAND_DISPLAY` names no window server
/// or the one it names offers no windows, [`Failed::Lost`] when the
/// window server was gone and none came back in time, and
/// [`Failed::Io`] when waiting fails.
pub fn run(setup: Setup, game: &mut impl Game) -> Result<(), Failed> {
    let stop = catch_signals().map_err(Failed::Io)?;
    let desktop = Desktop::connect().map_err(|why| Failed::NoDesktop(why.to_string()))?;
    let mut run = Run {
        setup,
        window: Window::new(setup, fonts::letters()),
        desktop: Some(desktop),
        ready: false,
        shown_before: false,
        full: false,
        why: None,
        search: Some(Search::waiting(Instant::now())),
        stop,
    };
    while !game.done() {
        run.show(game);
        run.deliver(game);
        run.wait(game.due())?;
        run.act(game);
        run.keep_time(game)?;
    }
    Ok(())
}

impl Run {
    /// Tells the screen reader what changed, draws what the game says
    /// moved or changed, and sends what is to be sent.
    fn show(&mut self, game: &mut impl Game) {
        let Some(desktop) = &mut self.desktop else { return };
        if self.ready {
            self.window.describe(|| game.describe());
            if let Err(error) = self.window.draw(game, game.animating(), desktop) {
                eprintln!("{}: the window: {error}", self.setup.title);
            }
        }
        match desktop.flush() {
            Ok(all) => self.full = !all,
            Err(error) => self.lost(error),
        }
    }

    /// The window server is gone, because of `why`: the window is
    /// nobody's, and one is looked for.
    fn lost(&mut self, why: io::Error) {
        self.desktop = None;
        self.full = false;
        self.why = Some(why);
        // A window that was never shown has nothing to lose.
        if std::mem::take(&mut self.ready) {
            self.window.hide();
        }
        let now = Instant::now();
        // A window server that never said what it offers is looked for
        // within the time the game began waiting in.
        match &mut self.search {
            Some(search) => search.refused(now),
            None => self.search = Some(Search::lost(now)),
        }
    }

    /// Waits for something to come or to be due, and takes what came:
    /// what the window server sent and the signals that ask the game to
    /// end. `due` is when the game next has something to do.
    fn wait(&mut self, due: Option<Instant>) -> Result<(), Failed> {
        let next = sooner(due, self.search.as_ref().map(Search::due));
        let timeout = next.map(|next| next.saturating_duration_since(Instant::now()));
        let sends = if self.full { POLLIN | POLLOUT } else { POLLIN };
        let ready = {
            let mut waited = [
                PollFd::new(self.stop.as_fd(), POLLIN),
                PollFd::optional(self.desktop.as_ref().map(Desktop::waited), sends),
            ];
            match poll::poll(&mut waited, timeout) {
                Ok(_) => [waited[0].revents(), waited[1].revents()],
                // A signal: what it says is in its pipe, for the next wait.
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(()),
                Err(error) => return Err(Failed::Io(error)),
            }
        };
        if ready[0] != 0 {
            self.stopped();
        }
        if ready[1] & (POLLIN | POLL_GONE) != 0
            && let Some(desktop) = &mut self.desktop
            && let Err(error) = desktop.read(true)
        {
            self.lost(error);
        }
        Ok(())
    }

    /// A signal came: the game is to end.
    fn stopped(&mut self) {
        while fd::read(&self.stop, &mut [0; 64]).is_ok_and(|count| count > 0) {}
        if STOP.take() {
            self.window.wish_close();
        }
    }

    /// Gives the game what the window server said and what its window
    /// came to hear of it.
    fn act(&mut self, game: &mut impl Game) {
        while let Some(came) =
            self.desktop.as_mut().and_then(|desktop| desktop.told.heard.pop_front())
        {
            match came {
                Came::Ready => self.make_window(),
                came => {
                    if let Some(desktop) = &mut self.desktop {
                        self.window.came(came, desktop);
                    }
                }
            }
        }
        if let Some(desktop) = &mut self.desktop {
            self.window.sync(desktop);
        }
        self.deliver(game);
    }

    /// Gives the game what its window came to hear, in order.
    fn deliver(&mut self, game: &mut impl Game) {
        while let Some(heard) = self.window.next_heard() {
            game.heard(heard, &mut self.window);
        }
    }

    /// The window server said what it offers: the window is made at it.
    fn make_window(&mut self) {
        let Some(desktop) = &self.desktop else { return };
        match desktop.ready().and_then(|()| self.window.show(desktop)) {
            Ok(()) => {
                self.ready = true;
                self.shown_before = true;
                self.search = None;
            }
            Err(error) => self.lost(error),
        }
    }

    /// Does what is due at the time it is now, and looks for a window
    /// server while there is none.
    ///
    /// # Errors
    ///
    /// When no window server was found in the time the game looks for
    /// one.
    fn keep_time(&mut self, game: &mut impl Game) -> Result<(), Failed> {
        let now = Instant::now();
        if game.due().is_some_and(|due| due <= now) {
            game.run_due(now, &mut self.window);
            self.deliver(game);
        }
        self.find(game, now)
    }

    /// Looks for a window server while there is none.
    fn find(&mut self, game: &mut impl Game, now: Instant) -> Result<(), Failed> {
        let Some(search) = &mut self.search else { return Ok(()) };
        match search.at(now) {
            Next::Wait => {}
            Next::Connect => match Desktop::connect() {
                Ok(desktop) => {
                    self.desktop = Some(desktop);
                    search.connected();
                }
                Err(error) => {
                    self.why = Some(error);
                    search.refused(now);
                }
            },
            Next::GiveUp => {
                let why = self.why.take().map_or_else(String::new, |why| format!(" ({why})"));
                let words = format!(
                    "no window server answered in {} seconds{why}",
                    search::WITHIN.as_secs()
                );
                if !self.shown_before {
                    return Err(Failed::NoDesktop(words));
                }
                game.heard(Heard::Lost, &mut self.window);
                return Err(Failed::Lost(words));
            }
        }
        Ok(())
    }
}
