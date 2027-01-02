// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop holds of its session, its panels and the windows, as
//! the window server last said it. It is plain data, so a program that
//! speaks to no window server has it too.

use std::sync::Arc;

use super::{CopyState, Layout, Progress, SHOT_DELAYS, ScreenId, Shot, area, shots, state};

/// How the session is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The screen is locked.
    pub locked: bool,
    /// The session has the machine's screens.
    pub front: bool,
    /// The person signed in, and the window server did not start again
    /// in a session that went on.
    pub new: bool,
    /// The session signs out: told before any window is asked to close,
    /// whoever asked for it, and taken back when the sign-out is canceled.
    pub signing_out: bool,
}

/// What the person has chosen for a picture of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotChoices {
    /// What it is of.
    pub of: Shot,
    /// The seconds until it is taken, one of [`SHOT_DELAYS`].
    pub delay: u32,
    /// Whether the pointer is in it.
    pub pointer: bool,
    /// Whether a window has its shadow in it.
    pub shadow: bool,
    /// Whether a part stays until Enter once it is drawn, which the person has
    /// set and the bar does not change.
    pub stays: bool,
}

impl Default for ShotChoices {
    /// A part of the screen at once, without the pointer and without a shadow.
    fn default() -> ShotChoices {
        ShotChoices { of: Shot::Part, delay: 0, pointer: false, shadow: false, stays: false }
    }
}

/// A picture of the screen that was taken, whose file is written later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotTaken {
    /// What tells it from the others.
    pub number: u32,
    /// The screen it shows on.
    pub screen: ScreenId,
    /// Its width and height in pixels.
    pub size: (u32, u32),
    /// A small one of it, as the bytes of a PNG.
    pub small: Arc<Vec<u8>>,
    /// The bytes that its file will hold, a PNG.
    pub png: Arc<Vec<u8>>,
    /// Where the file will be.
    pub path: String,
}

/// One of those choices, as the person makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotChoice {
    /// What the picture is of.
    Of(Shot),
    /// The seconds until it is taken.
    Delay(u32),
    /// Whether the pointer is in it.
    Pointer(bool),
    /// Whether a window has its shadow in it.
    Shadow(bool),
}

impl ShotChoice {
    /// The choice of the number `choice` with `value`, if there is such a
    /// one.
    pub fn read(choice: u32, value: u32) -> Option<ShotChoice> {
        let on = || (value <= 1).then_some(value == 1);
        match choice {
            shots::CHOICE_OF => Shot::of(value).map(ShotChoice::Of),
            shots::CHOICE_DELAY => SHOT_DELAYS.contains(&value).then_some(ShotChoice::Delay(value)),
            shots::CHOICE_POINTER => on().map(ShotChoice::Pointer),
            shots::CHOICE_SHADOW => on().map(ShotChoice::Shadow),
            _ => None,
        }
    }

    /// Its number, and that of its value.
    pub fn written(self) -> (u32, u32) {
        match self {
            ShotChoice::Of(of) => (shots::CHOICE_OF, of as u32),
            ShotChoice::Delay(seconds) => (shots::CHOICE_DELAY, seconds),
            ShotChoice::Pointer(on) => (shots::CHOICE_POINTER, on.into()),
            ShotChoice::Shadow(on) => (shots::CHOICE_SHADOW, on.into()),
        }
    }
}

/// What a program copied last, as the desktop is told of it: never what
/// is in it, and of a secret not even what it could be read as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copy {
    /// How it is.
    pub state: CopyState,
    /// Its number, which a request to read it names it by, or 0.
    pub number: u32,
    /// The ID of the launcher of the app that made it, or empty.
    pub app: String,
    /// What it can be read as, the bits of [`copied`](super::copied).
    pub kinds: u32,
}

/// An app that streams what is on the screen (ADR 1274).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capturing {
    /// The ID of the app, which a request to stop it names it by.
    pub app: String,
    /// Its name.
    pub name: String,
    /// What it sees.
    pub sees: Sees,
}

/// What an app that captures sees. The words for the person are whose who
/// shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sees {
    /// The window of this title, which is empty where it has none.
    Window(String),
    /// The only screen there is.
    WholeScreen,
    /// One of several screens, by its place among them from 1 on.
    Screen(u32),
    /// So many windows and screens.
    Things(u32),
}

impl Sees {
    /// Its kind and its number in the event `capture`, and its title.
    #[must_use]
    pub fn told(&self) -> (u32, u32, &str) {
        match self {
            Sees::Window(title) => (area::SEES_WINDOW, 0, title),
            Sees::WholeScreen => (area::SEES_SCREEN, 0, ""),
            Sees::Screen(place) => (area::SEES_SCREEN, *place, ""),
            Sees::Things(count) => (area::SEES_THINGS, *count, ""),
        }
    }

    /// What [`Sees::told`] says of, or none for a kind that the protocol does
    /// not name.
    #[must_use]
    pub fn of(kind: u32, number: u32, title: String) -> Option<Sees> {
        match (kind, number) {
            (area::SEES_WINDOW, _) => Some(Sees::Window(title)),
            (area::SEES_SCREEN, 0) => Some(Sees::WholeScreen),
            (area::SEES_SCREEN, place) => Some(Sees::Screen(place)),
            (area::SEES_THINGS, count) => Some(Sees::Things(count)),
            _ => None,
        }
    }
}

/// The place of the text cursor on a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    /// Its corner.
    pub at: (i32, i32),
    /// Its size.
    pub size: (u32, u32),
}

/// Where a surface lies, as its next commit has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lies {
    /// Its size, 0 for from one edge to the other.
    pub size: (u32, u32),
    /// The edges it lies at, the bits of [`edge`](super::edge).
    pub edges: u32,
    /// How far it keeps off them: top, right, bottom, left.
    pub margin: [i32; 4],
    /// How much of the screen it keeps free of windows.
    pub reserve: u32,
}

/// A window as the window server last said it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Its number, which no other window has while the list lasts.
    pub id: u64,
    /// The number the window server knows it by, by which an AI client names
    /// it: no other window of the session has it, before or after.
    pub number: u64,
    /// The app it belongs to: a launcher's ID, or none for a program with
    /// no launcher.
    pub launcher: Option<String>,
    /// For a program with no launcher, the application ID it gave itself,
    /// which proves nothing.
    pub program: String,
    /// It is a program's that runs as the administrator.
    pub elevated: bool,
    /// Its title.
    pub title: String,
    /// How it is, the bits of [`state`].
    pub state: u32,
    /// Its screen, once it was said.
    pub screen: Option<ScreenId>,
    /// The number of its desktop, from 0.
    pub desktop: u32,
    /// Its place on the screen: x, y, width, height.
    pub place: (i32, i32, u32, u32),
    /// A number that is larger the later it had the keyboard.
    pub used: u32,
    /// The number of the windows laid side by side with it, or 0.
    pub group: u32,
    /// How far something of the window's is, of [`WHOLE`](super::WHOLE).
    pub progress: (Progress, u32),
    /// How much waits in its app, or 0.
    pub badge: u32,
}

impl Window {
    /// Whether it has all of `bits` of [`state`].
    #[must_use]
    pub fn is(&self, bits: u32) -> bool {
        self.state & bits == bits
    }

    /// Whether it is the one the person works in: it has the keyboard.
    #[must_use]
    pub fn active(&self) -> bool {
        self.is(state::ACTIVE)
    }
}

/// The desktops of a screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktops {
    /// The screen.
    pub screen: ScreenId,
    /// The desktops in their order, each by the number that stays its own.
    pub row: Vec<u32>,
    /// The place in the row of the one that shows, from 0.
    pub shown: u32,
    /// Whether the screen's windows lie as the desktop last arranged them.
    pub arranged: bool,
    /// The layouts that suit the screen.
    pub layouts: Vec<Layout>,
}

impl Desktops {
    /// How many there are.
    #[must_use]
    pub fn count(&self) -> u32 {
        u32::try_from(self.row.len()).unwrap_or(u32::MAX)
    }
}

/// The windows and the desktops, as of the last `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// The windows, in the order they opened.
    pub windows: Vec<Window>,
    /// Each screen's desktops.
    pub desktops: Vec<Desktops>,
}

/// What a small picture on a surface is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureOf {
    /// A window, by its number ([`Window::id`]).
    Window(u64),
    /// A desktop of the surface's screen, by its place in the row.
    Desktop(u32),
}

/// A small picture that the window server draws on a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pictured {
    /// What it is of.
    pub of: PictureOf,
    /// The box it is fitted into, on the surface: x, y, width, height.
    pub place: (i32, i32, u32, u32),
    /// How much of it covers what is under it, of [`WHOLE`](super::WHOLE).
    pub strength: u32,
}

/// Where a window goes in a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The window's number.
    pub window: u64,
    /// The box it is fitted into, on the screen: x, y, width, height.
    pub place: (i32, i32, u32, u32),
    /// How much of it shows, of [`WHOLE`](super::WHOLE).
    pub strength: u32,
}

/// What the window server told of a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneTold {
    /// The windows are where the last commit had them.
    Arrived,
    /// The windows are back in their places.
    Left,
    /// The scene is over: its screen is gone, or the window server had to
    /// show the windows themselves.
    Closed,
}
