// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's half of the platform (ADR 1202): what desktopd(8) is
//! given and asks beside what every app is and does.
//!
//! The window server offers it to the one program it starts as the
//! desktop. That program puts its panels on the screens
//! ([`Role::Panel`](crate::Role::Panel)), hears of the screens, the
//! windows and the keys that are its own ([`Event::Shell`](crate::Event)),
//! and asks for what [`ShellRequest`] names
//! ([`Platform::ask_shell`](crate::Platform::ask_shell)).

use std::io;
use std::os::fd::OwnedFd;
use std::sync::Arc;

pub use window_protocols::client::{
    Lies as PanelPlace, ShellCaret, ShellCopy, ShellDesktops, ShellList, ShellSession, ShellWindow,
};
pub use window_protocols::shell::{
    BLUR_WHOLE, Backdrop, CopyState, EVERY_DESKTOP, How, Key as ShellKeyKind,
    Keyboard as PanelKeyboard, LENGTH_MOST, Layer, Pasted, ScreenId, copied, edge, state,
};

use crate::{Offer, PlatformError, Scheme, Size};

/// A screen of the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Names it while it stays plugged in.
    pub id: ScreenId,
    /// The name of the socket it is plugged into, such as `eDP-1`.
    pub name: String,
    /// Its corner among the screens, in points.
    pub place: (i32, i32),
    /// Its size in points.
    pub size: Size,
    /// Its size in the pixels it is drawn in.
    pub pixels: Size,
}

impl Screen {
    /// Pixels to a point, in the steps of a 120th that scales have: the
    /// size in points is rounded.
    #[must_use]
    pub fn scale(&self) -> f64 {
        let scale = f64::from(self.pixels.width) / f64::from(self.size.width.max(1));
        (scale * 120.0).round() / 120.0
    }
}

/// A surface of the desktop's own, fixed to a screen, of
/// [`Role::Panel`](crate::Role::Panel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    /// The screen it is on.
    pub screen: ScreenId,
    /// What it lies over.
    pub layer: Layer,
    /// What it is, for the window server's log.
    pub name: &'static str,
    /// Where on the screen it lies.
    pub place: PanelPlace,
    /// Whether it can have the keyboard.
    pub keyboard: PanelKeyboard,
    /// How what lies behind it shows.
    pub backdrop: Backdrop,
    /// Whether the app is told ([`Event::Dismissed`](crate::Event)) when the
    /// person presses elsewhere, presses Alt+F4, or goes on in a window.
    pub dismiss: bool,
}

/// What a panel can change of itself while it shows, beside its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelManner {
    /// How much of the blur there is behind a panel of glass, up to
    /// [`BLUR_WHOLE`].
    pub blur: u32,
    /// Whether it slides off the edge it lies along while nobody needs it,
    /// and comes back when the pointer rests there.
    pub hides: bool,
}

impl Default for PanelManner {
    fn default() -> PanelManner {
        PanelManner { blur: BLUR_WHOLE, hides: false }
    }
}

/// What of the person's look the pictures that the desktop makes itself
/// follow; its panels follow the whole look as every window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellLook {
    /// The scheme that shows.
    pub scheme: Scheme,
    /// The text size, in percent, which everything in a panel is sized by.
    pub text_size: u32,
}

/// What the window server tells the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// The look, before anything else and at each change.
    Look(ShellLook),
    /// The screens there are, when the app starts and at each change.
    Screens(Vec<Screen>),
    /// How the session is, when the app starts and at each change.
    Session(ShellSession),
    /// The windows and the desktops, at each change of one.
    Windows(Arc<ShellList>),
    /// A key that is the desktop's own was pressed.
    Key(ShellKey),
    /// What became of a [`ShellRequest::Launch`] or a [`ShellRequest::Run`].
    Launched {
        /// The request's token.
        token: u32,
        /// Why it was not started, for the person, if it was not.
        refused: Option<String>,
    },
    /// What a program copied last, when the app starts and at each change.
    Copy(ShellCopy),
    /// What became of a [`ShellRequest::Paste`].
    Pasted(Pasted),
    /// Where the person types, before the key [`ShellKeyKind::Clipboard`]:
    /// none when the window does not say.
    Caret(Option<ShellCaret>),
}

/// A key of the desktop's own that was pressed, in whatever program has
/// the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellKey {
    /// Which it is.
    pub kind: ShellKeyKind,
    /// The number of the taskbar's button, from 1, for a kind that has one.
    pub number: u32,
    /// The screen the person works on.
    pub screen: ScreenId,
}

/// What the desktop asks of the window server. A window is named by its
/// [`ShellWindow::id`].
#[derive(Clone, Debug)]
pub enum ShellRequest {
    /// Shows a window, and gives it the keyboard.
    Activate(u64),
    /// Minimizes a window.
    Minimize(u64),
    /// Maximizes a window, or with `false` puts it back.
    Maximize(u64, bool),
    /// Asks a window to close.
    Close(u64),
    /// Moves a window to a desktop of a screen.
    MoveTo(u64, ScreenId, u32),
    /// Has a window on every desktop of its screen, or on its own again.
    ShowEverywhere(u64, bool),
    /// Minimizes every window that shows, or brings them back.
    Clear,
    /// Goes to a desktop of a screen.
    ShowDesktop(ScreenId, u32),
    /// Starts an app.
    Launch {
        /// What [`ShellEvent::Launched`] names it by.
        token: u32,
        /// The launcher's ID.
        launcher: String,
        /// The ID of the launcher's task, or none for the app itself.
        task: Option<String>,
        /// As whom.
        how: How,
    },
    /// Starts a command of the person's own.
    Run {
        /// What [`ShellEvent::Launched`] names it by.
        token: u32,
        /// The command, in a memory file sealed against every change.
        command: Arc<OwnedFd>,
        /// The ID of the person's own launcher it is started for, or empty.
        launcher: String,
        /// Whether it runs in a terminal that stays once it ended.
        terminal: bool,
        /// As whom.
        how: How,
    },
    /// Has what a program copied written into a pipe, whose end is the end
    /// of the bytes. The program takes as long as it likes.
    ReadCopy {
        /// The copy, by its [`ShellCopy::number`].
        number: u32,
        /// What to read it as, one bit of [`copied`].
        kind: u32,
        /// The pipe's end to write to.
        into: Arc<OwnedFd>,
    },
    /// Holds a copy, as a program does that copied something.
    OfferCopy {
        /// The copy.
        offer: Arc<Offer>,
        /// The copy whose program ended, which this is in the place of, or
        /// none for one that the person chose.
        instead: Option<u32>,
    },
    /// Holds a copy as [`ShellRequest::OfferCopy`] does for the person, and
    /// presses Paste once in the window they work in, when the panel that
    /// has the keyboard gave it back. [`ShellEvent::Pasted`] answers it.
    Paste(Arc<Offer>),
    /// Lets go of the copy that the app holds, which leaves none. One that
    /// a program made since stays.
    DropCopy,
    /// Has the screen reader say this, whatever has the keyboard: the
    /// reader reads the window that does, which a panel may not.
    Say(String),
    /// Gives the picture behind the windows.
    Wallpaper {
        /// The screen.
        screen: ScreenId,
        /// The desktop's number, or [`EVERY_DESKTOP`].
        desktop: u32,
        /// The picture.
        picture: Picture,
        /// How long it takes to come, in milliseconds, at most 1000.
        fade_ms: u32,
    },
}

impl ShellRequest {
    /// Why the request is refused without the person, if only they may ask
    /// for it: it takes the serial of something they did.
    pub(crate) fn only_theirs(&self) -> Option<&'static str> {
        match self {
            ShellRequest::Activate(_) | ShellRequest::Close(_) => {
                Some("only the person raises and closes windows")
            }
            ShellRequest::Clear | ShellRequest::ShowDesktop(..) => {
                Some("only the person clears the desk and goes to another desktop")
            }
            // What starts quietly takes no serial: the window server opens
            // it behind the windows.
            ShellRequest::Launch { how: How::Quiet, .. }
            | ShellRequest::Run { how: How::Quiet, .. } => None,
            ShellRequest::Launch { .. } | ShellRequest::Run { .. } => {
                Some("only the person starts apps from the desktop")
            }
            ShellRequest::Paste(_) | ShellRequest::OfferCopy { instead: None, .. } => {
                Some("only the person chooses what was copied last")
            }
            _ => None,
        }
    }

    /// Refuses, when it is not for the person, what only they may ask for:
    /// the window server passes it over without their serial, and one of
    /// theirs is not to be spent on what they did not ask for.
    pub(crate) fn check(&self, by_person: bool) -> Result<(), PlatformError> {
        match self.only_theirs().filter(|_| !by_person) {
            Some(only) => {
                Err(PlatformError::Io(io::Error::new(io::ErrorKind::PermissionDenied, only)))
            }
            None => Ok(()),
        }
    }
}

/// Refuses a place that the window server ends the desktop for: with a
/// length longer than a surface has, or with one from edge to edge where the
/// panel is not at both.
pub(crate) fn check_place(place: &PanelPlace) -> Result<(), PlatformError> {
    let at = |edges: u32| place.edges & edges == edges;
    let ((width, height), across, down) =
        (place.size, at(edge::LEFT | edge::RIGHT), at(edge::TOP | edge::BOTTOM));
    let why = if width.max(height) > LENGTH_MOST {
        "a panel is longer than a surface can be"
    } else if (width > 0 || across) && (height > 0 || down) {
        return Ok(());
    } else {
        "a panel with no size is not at both of its edges"
    };
    Err(PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why)))
}

/// A picture in a memory file sealed against every change, with rows of
/// 32-bit pixels, `0xXXRRGGBB`.
#[derive(Clone, Debug)]
pub struct Picture {
    /// The file.
    pub file: Arc<OwnedFd>,
    /// Its size, which is the screen's [`Screen::pixels`].
    pub size: Size,
    /// The bytes from a row to the next.
    pub stride: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_s_scale_is_in_steps_of_a_120th() {
        let screen = |points: u32, pixels: u32| Screen {
            id: ScreenId(1),
            name: "DP-1".into(),
            place: (0, 0),
            size: Size { width: points, height: 1 },
            pixels: Size { width: pixels, height: 1 },
        };
        assert_eq!(screen(1920, 1920).scale(), 1.0);
        // 1280 pixels at 1.5 are 853 points, rounded.
        assert_eq!(screen(853, 1280).scale(), 1.5);
        assert_eq!(screen(0, 2).scale(), 2.0);
    }

    #[test]
    fn only_what_is_for_the_person_raises_closes_and_starts() {
        let launch = ShellRequest::Launch {
            token: 1,
            launcher: "org.dukovo.notes".into(),
            task: None,
            how: How::Person,
        };
        let run = ShellRequest::Run {
            token: 2,
            command: Arc::new(std::fs::File::open(sysapi::fd::NULL_DEVICE).unwrap().into()),
            launcher: String::new(),
            terminal: false,
            how: How::Person,
        };
        let theirs = [
            ShellRequest::Activate(1),
            ShellRequest::Close(1),
            ShellRequest::Clear,
            ShellRequest::ShowDesktop(ScreenId(1), 0),
            launch,
            run,
            ShellRequest::Paste(Arc::default()),
            ShellRequest::OfferCopy { offer: Arc::default(), instead: None },
        ];
        for request in &theirs {
            assert!(request.check(true).is_ok(), "{request:?}");
            assert!(request.check(false).is_err(), "{request:?}");
        }
        let anyone = [
            ShellRequest::Minimize(1),
            ShellRequest::Maximize(1, true),
            ShellRequest::ShowEverywhere(1, true),
            ShellRequest::OfferCopy { offer: Arc::default(), instead: Some(1) },
            ShellRequest::DropCopy,
        ];
        for request in &anyone {
            assert!(request.check(false).is_ok(), "{request:?}");
        }
    }
}
