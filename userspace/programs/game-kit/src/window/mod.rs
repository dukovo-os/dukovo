// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One window on Dukovo's desktop for a game: what the game says, in
//! one small trait, and what the desktop says back, as [`Heard`].
//!
//! A game is a bundle with the `display` permission, and
//! `WAYLAND_DISPLAY` names the desktop's socket (ADR 0841). [`run()`]
//! opens the game's window there, waits in `poll` for the window server,
//! for a signal and for the next time the game has something due, and
//! gives the game what happened. The game keeps its rules and its
//! drawing; this module keeps everything that is the desktop's.
//!
//! - **The window.** An `xdg_toplevel` of the game's app id and title,
//!   opening at [`Setup::size`] and never smaller than [`Setup::least`],
//!   in window units, with a frame the window server draws as it does
//!   for any program. The window is named to the session, so that it
//!   comes back where it was after a restart (ADR 0729).
//! - **Drawing.** The game paints into a `window_frame::Canvas` over the
//!   picture's pixels, at the size the screen has and the scale the
//!   [`View`] tells, and says which rectangles it changed. Only those are
//!   copied into a free buffer, attached and told to the window server
//!   (ADR 0851). There are a few buffers, so the game never waits for
//!   one. While [`Game::animating`] says something moves, the game is
//!   asked to paint on each frame the window server is ready for; while
//!   nothing moves, nothing is asked and the window costs nothing.
//! - **Keys** are the keyboard's places, the evdev codes of
//!   [`crate::keys::Key`], with no keymap read and no key repeat: a held
//!   key is the game's to handle. When the keyboard goes to another
//!   window the game hears every key that was down go up, and then
//!   [`Heard::Keyboard`].
//! - **The pointer** is told in window units while it is free
//!   ([`Heard::Moved`], [`Heard::Button`]). [`Window::hold_pointer`] has
//!   the window server lock it to the window and hide it, and the game
//!   hears the mouse's own motion ([`Heard::Mouse`]) until it lets go or
//!   the person goes to another window ([`Heard::Held`]).
//! - **The scheme** is the desktop's: dark, light or high contrast
//!   ([`Scheme`]), told by the window's title bar, of which the game
//!   draws no part.
//! - **The screen reader** is told what the window holds, as a [`Tree`]
//!   the game builds in [`Game::describe`], and words that are no item's
//!   ([`Window::say`]). Nothing is built or sent while no reader listens.
//! - **The window server going away** is [`Heard::Gone`]: the game
//!   pauses, and [`run()`] connects again every 250 ms for up to 30
//!   seconds, shows the window again with its last picture, size and
//!   scheme, and tells the game it is [`Heard::Back`]. When none
//!   answers, the game hears [`Heard::Lost`], saves, and [`run()`] returns
//!   [`Failed::Lost`].
//! - **Closing**: the close button, Alt+F4, SIGINT and SIGTERM all come
//!   as [`Heard::Close`].
//!
//! When a game is not where it should be on the screen, look at the lines
//! the program writes on standard error, and at the games' boot test,
//! `desktop-games`.
//!
//! # Example
//!
//! A game that shows a square the arrow keys move, pauses when the
//! keyboard goes elsewhere, and says what it does to a screen reader:
//!
//! ```no_run
//! use std::time::Instant;
//!
//! use game_kit::keys::Key;
//! use game_kit::window::{
//!     self, Failed, Game, Heard, Item, Role, Scheme, Setup, Tree, View, Window,
//! };
//! use window_frame::{Canvas, Colour, Rect};
//!
//! struct Square {
//!     at: (i32, i32),
//!     paused: bool,
//!     done: bool,
//! }
//!
//! impl Square {
//!     fn square(&self, view: &View) -> Rect {
//!         let side = view.scale.px(24);
//!         Rect::new(view.scale.px(self.at.0), view.scale.px(self.at.1), side, side)
//!     }
//! }
//!
//! impl Game for Square {
//!     fn heard(&mut self, heard: Heard, window: &mut Window) {
//!         match heard {
//!             Heard::Key { key: Key::LEFT, down: true } => self.at.0 -= 8,
//!             Heard::Key { key: Key::RIGHT, down: true } => self.at.0 += 8,
//!             Heard::Key { key: Key::F11, down: true } => {
//!                 window.full_screen(!window.view().full);
//!             }
//!             Heard::Keyboard(false) | Heard::Gone => self.paused = true,
//!             Heard::Keyboard(true) | Heard::Back => self.paused = false,
//!             Heard::Close | Heard::Lost => self.done = true,
//!             _ => return,
//!         }
//!         if window.listens() {
//!             window.say(if self.paused { "Paused" } else { "Moved" }, false);
//!         }
//!         window.redraw();
//!     }
//!
//!     fn due(&self) -> Option<Instant> {
//!         None
//!     }
//!
//!     fn run_due(&mut self, _now: Instant, _window: &mut Window) {}
//!
//!     fn animating(&self) -> bool {
//!         false
//!     }
//!
//!     fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect> {
//!         let ground = if view.scheme == Scheme::Light { Colour::WHITE } else { Colour::BLACK };
//!         let whole = canvas.rect();
//!         canvas.fill(whole, ground);
//!         canvas.fill(self.square(view), Colour::rgb(0x8F_D0FF));
//!         vec![whole]
//!     }
//!
//!     fn describe(&self) -> Tree {
//!         let board = Item::new(2, Role::Image, "Square").value(&format!("{}", self.at.0));
//!         Tree { root: Item::new(1, Role::Window, "Square").with(board), focus: Some(2) }
//!     }
//!
//!     fn done(&self) -> bool {
//!         self.done
//!     }
//! }
//!
//! fn main() -> std::process::ExitCode {
//!     let setup = Setup {
//!         app_id: "org.dukovo.square",
//!         title: "Square",
//!         size: (400, 300),
//!         least: (200, 150),
//!     };
//!     let mut game = Square { at: (16, 16), paused: false, done: false };
//!     match window::run(setup, &mut game) {
//!         Ok(()) => std::process::ExitCode::SUCCESS,
//!         Err(Failed::NoDesktop(why)) => {
//!             eprintln!("Square needs the desktop: {why}");
//!             std::process::ExitCode::FAILURE
//!         }
//!         Err(failed) => {
//!             eprintln!("Square: {failed}");
//!             std::process::ExitCode::FAILURE
//!         }
//!     }
//! }
//! ```
//!
//! What the game drew can be logged by the game itself, in `paint`,
//! where it knows each rectangle and its colors: a boot test that
//! compares the screen pixel for pixel reads those lines, as it reads
//! the window-test program's (`display_pattern::said`).

mod access;
mod damage;
mod desktop;
mod fonts;
mod pixels;
mod pointer;
mod run;
mod scale;
mod search;
mod toplevel;

use std::fmt;
use std::io;
use std::rc::Rc;
use std::time::Instant;

use window_frame::letters::Letters;
use window_frame::{Canvas, Rect};

pub use self::access::{Item, Role, State, Tree};
pub use self::fonts::letters;
pub use self::run::run;
pub use self::scale::Scale;
pub use self::toplevel::Window;
pub use window_protocols::accessibility::Action;
pub use window_protocols::title_bar::Scheme;

use crate::keys::Key;

/// What a game asks of its window.
#[derive(Clone, Copy, Debug)]
pub struct Setup {
    /// The name the window server knows the game's windows by:
    /// `org.dukovo.meander`.
    pub app_id: &'static str,
    /// The window's title, which the title bar shows.
    pub title: &'static str,
    /// How wide and high the window opens, in window units, when the
    /// window server has no place for it from before.
    pub size: (i32, i32),
    /// The least width and height the window may be made, in window
    /// units.
    pub least: (i32, i32),
}

/// How the window looks: what the game paints for.
#[derive(Clone, Debug)]
pub struct View {
    /// How many pixels a window unit is.
    pub scale: Scale,
    /// How wide and high the picture is, in pixels: the size the game
    /// paints at.
    pub pixels: (i32, i32),
    /// How wide and high the window is, in window units: the size the
    /// pointer's places are in.
    pub units: (i32, i32),
    /// The desktop's scheme.
    pub scheme: Scheme,
    /// Whether the window fills its screen.
    pub full: bool,
    /// Whether all of the picture is to be painted, as it is empty or
    /// for another scheme: what [`Game::paint`] returns is then all of
    /// it, whatever it says.
    pub whole: bool,
    /// The desktop's letters, or the consoles' when its fonts are not
    /// installed ([`letters`]).
    pub letters: Rc<dyn Letters>,
}

/// A pointer's button, by its Linux evdev code
/// (`linux/input-event-codes.h`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Button(pub u32);

impl Button {
    /// The left button, `BTN_LEFT`.
    pub const LEFT: Button = Button(0x110);
    /// The right button, `BTN_RIGHT`, which a touchpad gives for a tap
    /// of two fingers.
    pub const RIGHT: Button = Button(0x111);
    /// The middle button, `BTN_MIDDLE`: on most mice a press of the
    /// wheel.
    pub const MIDDLE: Button = Button(0x112);
}

/// What the window and the desktop tell the game.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// A key went down or up. There is no repeat: a key held down is
    /// one `down` and, later, one `up`.
    Key {
        /// The key's place on the keyboard.
        key: Key,
        /// Whether it went down.
        down: bool,
    },
    /// The window has the keyboard, or has not any more: every key that
    /// was down has already been told to go up.
    Keyboard(bool),
    /// The pointer moved, to this place of the window in window units.
    /// Not told while the pointer is held.
    Moved {
        /// Where the pointer is.
        at: (f64, f64),
    },
    /// The pointer left the window.
    PointerLeft,
    /// A button went down or up, with the pointer where it was last
    /// told to be.
    Button {
        /// Which button.
        button: Button,
        /// Where the pointer is, in window units.
        at: (f64, f64),
        /// Whether it went down.
        down: bool,
    },
    /// The window server holds the pointer to the window and shows
    /// none, or lets it go ([`Window::hold_pointer`]): the person went
    /// to another window, or the game let go.
    Held(bool),
    /// The mouse moved by this much, as the mouse made it, in window
    /// units. Only told while the pointer is held.
    Mouse {
        /// How far right and down.
        by: (f64, f64),
    },
    /// The view changed: its size, its scale, its scheme, or whether it
    /// is full screen. [`Window::view`] has it as it is.
    Changed,
    /// The window is minimized, as the window server says a window is
    /// that it shows no more, or is not any more.
    Minimized(bool),
    /// The person asked for the window to close, with its button or
    /// Alt+F4, or the game was sent SIGINT or SIGTERM: the game saves
    /// and quits.
    Close,
    /// The window server is gone. The window stays, empty of frames
    /// but with its picture, and the game pauses.
    Gone,
    /// A window server answered and the window is shown again.
    Back,
    /// No window server came back in time: the game saves and quits,
    /// and [`run()`] returns [`Failed::Lost`].
    Lost,
    /// The screen reader asked something of the item of this number,
    /// which the game gave in its tree: to press it, to give it the
    /// keyboard.
    Asked {
        /// The item's number.
        node: u32,
        /// What is asked.
        action: Action,
    },
}

/// A game that [`run()`] shows in a window.
pub trait Game {
    /// What happened: a key, the pointer, the window, the reader.
    fn heard(&mut self, heard: Heard, window: &mut Window);

    /// The next time the game must run without input, if any. A game
    /// waiting for a key has none, and the window sleeps.
    fn due(&self) -> Option<Instant>;

    /// Runs what is due by `now`.
    fn run_due(&mut self, now: Instant, window: &mut Window);

    /// Whether something on the screen moves: the game is then asked to
    /// paint on each frame the window server is ready for. When
    /// something changes that does not move, the game says so with
    /// [`Window::redraw`].
    fn animating(&self) -> bool;

    /// Paints the window's content over `canvas`, whose rectangle is
    /// the whole picture at the size `view` has, and returns the
    /// rectangles it changed. The picture keeps what was painted
    /// before, so a game paints only what changed, except when
    /// [`View::whole`] says all of it is to be painted.
    fn paint(&mut self, canvas: &mut Canvas<'_>, view: &View) -> Vec<Rect>;

    /// What the window holds, for a screen reader. It is asked for only
    /// while one listens.
    fn describe(&self) -> Tree;

    /// Whether the game has quit.
    fn done(&self) -> bool;
}

/// Why [`run()`] ended without the game being done.
#[derive(Debug)]
pub enum Failed {
    /// There is no desktop to open a window on: `WAYLAND_DISPLAY` is
    /// not set, the socket it names refuses, or the window server
    /// offers no windows. The words say which, for the game to put
    /// after "needs the desktop".
    NoDesktop(String),
    /// The window server went away and none came back in time. The game
    /// was told ([`Heard::Lost`]) and saved.
    Lost(String),
    /// Waiting for the window server, or setting up the signals,
    /// failed.
    Io(io::Error),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::NoDesktop(words) | Failed::Lost(words) => f.write_str(words),
            Failed::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Failed {}
