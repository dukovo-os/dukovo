// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thin part that talks to the terminal: raw mode, the input, the time
//! between moves, the signals, and writing the cells that changed.

use std::ffi::c_int;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::style::{Attribute, Color, Print, SetAttribute, SetForegroundColor};
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use crossterm::{execute, queue};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP, SIGWINCH};
use signal_hook::iterator::Signals;

use super::SECOND;
use super::app::{App, Due};
use super::input::{self, Input};
use super::screen::{Paint, Screen};

/// How long the rest of a key's bytes is waited for, which a slow line can
/// send apart.
const REST: Duration = Duration::from_millis(50);

/// How late a move can be for the one after it to come at its own time.
const LATE: Duration = Duration::from_millis(40);

/// What the game waits for besides the time.
enum Heard {
    /// Bytes from the keyboard.
    Bytes(Vec<u8>),
    /// The input ended, as it does when the terminal goes.
    End,
    Signal(c_int),
}

/// Sends the bytes of the standard input as they come, from a thread that
/// waits in a read for as long as the program runs.
fn hear_input(sender: Sender<Heard>) {
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut bytes = [0; 64];
        loop {
            let heard = match stdin.read(&mut bytes) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(0) | Err(_) => Heard::End,
                Ok(length) => Heard::Bytes(bytes[..length].to_vec()),
            };
            let ends = matches!(heard, Heard::End);
            if sender.send(heard).is_err() || ends {
                break;
            }
        }
    });
}

/// Sends the signals that end, stop or resize the game, from a thread that
/// waits for them.
fn hear_signals(sender: Sender<Heard>) -> io::Result<()> {
    let mut signals = Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP, SIGWINCH])?;
    thread::spawn(move || {
        for signal in &mut signals {
            if sender.send(Heard::Signal(signal)).is_err() {
                break;
            }
        }
    });
    Ok(())
}

/// The terminal as the game holds it, which is put back when this goes,
/// also while a panic unwinds.
struct Held;

impl Held {
    fn take() -> io::Result<Held> {
        enable_raw_mode()?;
        // From here on a failure still puts the terminal back.
        let held = Held;
        execute!(io::stdout(), EnterAlternateScreen, Hide, Clear(ClearType::All))?;
        Ok(held)
    }
}

/// Puts the terminal back as it was.
fn give_back() {
    // A terminal that has gone takes nothing back, and nothing is left to
    // tell it.
    let _ = leave(&mut io::stdout());
    let _ = disable_raw_mode();
}

/// Leaves the game's screen, empty: a console has no other one to go back to,
/// and would keep the last page.
pub(super) fn leave(out: &mut impl Write) -> io::Result<()> {
    queue!(out, SetAttribute(Attribute::Reset), Clear(ClearType::All), MoveTo(0, 0))?;
    execute!(out, Show, LeaveAlternateScreen)
}

impl Drop for Held {
    fn drop(&mut self) {
        // The hook of the panic gave it back, and what it said would be
        // written over.
        if !thread::panicking() {
            give_back();
        }
    }
}

/// Plays until the person quits or the terminal goes. The game is kept
/// however it ends.
pub(super) fn run(app: &mut App, colored: bool) -> io::Result<()> {
    // The panic's words go to the terminal as it was, not to the screen that
    // is about to be left.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        give_back();
        hook(panic);
    }));
    let outcome = turns(app, colored);
    app.keep();
    outcome
}

fn turns(app: &mut App, colored: bool) -> io::Result<()> {
    let (sender, heard) = mpsc::channel();
    hear_signals(sender.clone())?;
    let mut held = Some(Held::take()?);
    hear_input(sender);
    let mut bytes = Vec::new();
    let mut came = Instant::now();
    let mut shown: Option<Screen> = None;
    // What is waited for, and since when.
    let mut waits: Option<(Due, Instant)> = None;
    let mut second = Instant::now() + SECOND;
    'turns: loop {
        let (columns, rows) = crossterm::terminal::size()?;
        app.resize(columns, rows);
        let screen = app.draw();
        if shown.as_ref() != Some(&screen) {
            write(&mut io::stdout().lock(), shown.as_ref(), &screen, colored)?;
            shown = Some(screen);
        }
        // A wait that began goes on while keys come.
        let wait = app.wait();
        waits = wait.map(|(what, _)| {
            waits.filter(|begun| begun.0 == what).unwrap_or_else(|| (what, Instant::now()))
        });
        let due = waits.zip(wait).map(|((_, since), (_, long))| since + long);
        let rest = (!bytes.is_empty()).then(|| came + REST);
        let until = [due, rest].into_iter().flatten().fold(second, Instant::min);
        let mut stops = false;
        match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Heard::Bytes(new)) => {
                bytes.extend(new);
                came = Instant::now();
            }
            Ok(Heard::Signal(SIGTSTP)) => stops = true,
            // The next turn asks how large the terminal is.
            Ok(Heard::Signal(SIGWINCH)) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Heard::Signal(_) | Heard::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
        for one in input::keys(&mut bytes, came.elapsed() < REST) {
            match one {
                Input::Key(key) if app.key(key) => {}
                Input::Suspend => stops = true,
                Input::Key(_) | Input::Quit => break 'turns,
            }
        }
        if stops {
            app.pause();
            held = None;
            // Stops here until the shell brings the game back.
            signal_hook::low_level::emulate_default_handler(SIGTSTP)?;
            held.replace(Held::take()?);
            app.resume();
            shown = None;
        }
        let now = Instant::now();
        if let Some(due) = due.filter(|&due| now >= due) {
            app.tick();
            // The next wait counts from when this one was over, so that the
            // moves keep their pace. After a longer halt none is caught up.
            let late = now.duration_since(due) > LATE;
            waits = waits.map(|(what, _)| (what, if late { now } else { due }));
        }
        if now >= second {
            app.set_today(dukui::system::today());
            app.second();
            second = now + SECOND;
        }
    }
    drop(held);
    Ok(())
}

/// Writes to `out` the cells of `screen` that differ from `shown`, all of
/// them when nothing is shown or the size is another.
pub(super) fn write(
    out: &mut impl Write,
    shown: Option<&Screen>,
    screen: &Screen,
    colored: bool,
) -> io::Result<()> {
    let shown = shown.filter(|shown| shown.size() == screen.size());
    if shown.is_none() {
        queue!(out, SetAttribute(Attribute::Reset), Clear(ClearType::All))?;
    }
    let (columns, rows) = screen.size();
    let blank = Screen::new(columns, rows);
    let before = shown.unwrap_or(&blank);
    let mut paint = None;
    let mut cursor = None;
    for y in 0..rows {
        for x in 0..columns {
            let glyph = screen.glyph(x, y);
            if glyph == before.glyph(x, y) {
                continue;
            }
            if cursor != Some((x, y)) {
                queue!(out, MoveTo(x, y))?;
            }
            if paint != Some(glyph.paint) {
                dress(out, glyph.paint, colored)?;
                paint = Some(glyph.paint);
            }
            queue!(out, Print(glyph.letter))?;
            cursor = Some((x + 1, y));
        }
    }
    queue!(out, SetAttribute(Attribute::Reset))?;
    out.flush()
}

/// Sets how the next cells look. Without color, the shapes and the weight of
/// the letters say it all.
fn dress(out: &mut impl Write, paint: Paint, colored: bool) -> io::Result<()> {
    queue!(out, SetAttribute(Attribute::Reset))?;
    let attribute = match paint {
        Paint::Bold | Paint::Head => Some(Attribute::Bold),
        Paint::Dim => Some(Attribute::Dim),
        Paint::Button => Some(Attribute::Reverse),
        Paint::Plain | Paint::Leaf | Paint::River | Paint::Berry | Paint::Gold => None,
    };
    if let Some(attribute) = attribute {
        queue!(out, SetAttribute(attribute))?;
    }
    let color = match paint {
        Paint::Leaf => Some(Color::DarkGreen),
        Paint::River => Some(Color::DarkBlue),
        Paint::Berry => Some(Color::DarkRed),
        Paint::Gold | Paint::Button => Some(Color::DarkYellow),
        Paint::Plain | Paint::Bold | Paint::Dim | Paint::Head => None,
    };
    if let Some(color) = color.filter(|_| colored) {
        queue!(out, SetForegroundColor(color))?;
    }
    Ok(())
}
