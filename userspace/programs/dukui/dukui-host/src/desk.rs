// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The side of a stage that whoever shows it holds: what the person does
//! goes in, and what changed comes out.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dukui_platform::{
    Area, CursorShape, KeyEvent, Limits, Look, Modifiers, Offer, PointerKind, Size, TextInputEvent,
    TextInputState, WindowId,
};
use serde::{Deserialize, Serialize};

use crate::server::Server;
use crate::stage::Copies;

/// What the windows of a stage are shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dress {
    /// Dukovo's desktop: the wallpaper, and a frame around each window.
    #[default]
    Dukovo,
    /// Nothing: the app's first window fills the picture, as the frame
    /// around it is the developer's own system's. Its other windows are
    /// framed as on Dukovo, inside.
    Bare,
}

/// The picture a stage is composed into.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Room {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Pixels to a point, which counts as the nearest quarter from 1 to 4,
    /// as Dukovo's screens have it.
    pub scale: f64,
}

/// What the person does, or their system says. Places are in the picture's
/// pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    /// The picture is this large now.
    Room(Room),
    /// The picture is made as large as the app's windows need
    /// ([`News::Main`]'s `room`), up to this size in points. Until this is
    /// said the app's first window alone makes it, and what opens after it
    /// keeps to that. It counts with [`Dress::Dukovo`] alone.
    Most(Size),
    /// The app's first window is to be this large, now or once it opens, as
    /// a preview shown in another size is; with none it is as large as the
    /// app opens it.
    Size(Option<Size>),
    /// The pointer did something at (`x`, `y`). [`PointerKind::Enter`] and
    /// [`PointerKind::Leave`] are the picture's own edges.
    Pointer {
        /// What.
        kind: PointerKind,
        /// Where, across.
        x: f64,
        /// Where, down.
        y: f64,
        /// The modifiers held.
        modifiers: Modifiers,
    },
    /// A key, for whichever window has the keyboard: the event's own window
    /// and time are not read.
    Key(KeyEvent),
    /// The person's input method typed.
    Text(TextInputEvent),
    /// The picture has the keyboard, or lost it.
    Focus(bool),
    /// The picture can be seen, or no longer.
    Seen(bool),
    /// How long the screen that shows the picture takes between two frames.
    Refresh(Duration),
    /// The look the app is told, and its frames are drawn in.
    Look(Box<Look>),
    /// What another program copied.
    Clipboard(Offer),
    /// The windows' trees are wanted ([`News::Tree`]), or no longer.
    Read(bool),
    /// The person's screen reader asks something of a node.
    Act {
        /// The window it is in.
        window: WindowId,
        /// What is asked.
        request: accesskit::ActionRequest,
    },
    /// The person closes the picture: the app's first window is asked to.
    Close,
}

impl Input {
    /// Whether nothing is lost when this is told in the place of `before`,
    /// which was not told yet: of moves of the pointer that follow each
    /// other the last alone counts, and so it is with sizes.
    #[must_use]
    pub fn replaces(&self, before: &Input) -> bool {
        let moves = |input: &Input| matches!(input, Input::Pointer { kind: PointerKind::Move, .. });
        let sizes = |input: &Input| matches!(input, Input::Room(_));
        (moves(self) && moves(before)) || (sizes(self) && sizes(before))
    }
}

/// What the pointer looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cursor {
    /// As the app or the desktop has it.
    Shape(CursorShape),
    /// Over an edge or a corner a window is made larger by.
    Side(Side),
}

/// An edge or a corner of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// The left or the right edge.
    Across,
    /// The top or the bottom edge.
    Down,
    /// The top left or the bottom right corner.
    Falling,
    /// The top right or the bottom left corner.
    Rising,
}

/// The field that takes what the person types.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// What the app says of it.
    pub state: TextInputState,
    /// Its text cursor, in the picture's pixels.
    pub caret: Area,
}

/// A window that shows, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// The window.
    pub window: WindowId,
    /// The window it is a menu or a dialog of.
    pub parent: Option<WindowId>,
    /// Its title, which a menu has none of.
    pub title: String,
    /// What the app draws of it, in the picture's pixels.
    pub area: Area,
    /// Whether it has the keyboard, which one window has at most, and none
    /// while the picture has not.
    pub keyboard: bool,
}

/// What changed since it was last asked ([`Desk::news`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum News {
    /// The app's first window opened, or is another.
    Main {
        /// Its title.
        title: String,
        /// The size it asks for in points, its frame and all: the one it
        /// opened with, or was last told to be ([`Input::Size`]) or made
        /// itself. What the person or the picture made of it is not told.
        size: Size,
        /// The size of a room, in points, in which all of the app's windows
        /// stand side by side in their frames, and which is no larger than
        /// [`Input::Most`]. It is `size` until that is said.
        room: Size,
        /// The sizes it can have, without its frame.
        limits: Limits,
        /// Whether it has changes not saved.
        edited: bool,
    },
    /// The app has no window open.
    Empty,
    /// The person minimized a window, or it shows again: a press on the
    /// wallpaper brings it back. With [`Dress::Bare`], which has none, the
    /// window that shows the picture is to be minimized, and nothing says
    /// when it is back.
    Minimized(bool),
    /// The pointer looks like this now.
    Cursor(Cursor),
    /// This field takes what is typed now, or none does.
    Field(Option<Field>),
    /// These windows show, the front one last.
    Windows(Vec<Placed>),
    /// An update of a window's tree, while the trees are wanted
    /// ([`Input::Read`]). The first of a window holds all of it.
    Tree {
        /// The window.
        window: WindowId,
        /// The update.
        update: accesskit::TreeUpdate,
    },
    /// The person copied this in the app.
    Copied(Offer),
    /// The app has this address opened.
    Link(String),
}

/// What is called when there is news or something to paint.
type Tell = Box<dyn Fn() + Send + Sync>;

/// What the threads of a stage share.
pub(crate) struct Shared {
    server: Mutex<Server>,
    tell: Mutex<Option<Arc<Tell>>>,
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared").finish_non_exhaustive()
    }
}

impl Shared {
    pub(crate) fn new(server: Server) -> Arc<Shared> {
        Arc::new(Shared { server: Mutex::new(server), tell: Mutex::new(None) })
    }

    /// Does `work` with the server, and then tells whoever it left
    /// something for, once the lock is free again.
    pub(crate) fn with<T>(&self, work: impl FnOnce(&mut Server) -> T) -> T {
        let (done, rings) = {
            // Each change to the server is whole before anything that may
            // panic: what a thread that panicked left is read on.
            let mut server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
            let done = work(&mut server);
            (done, server.rings())
        };
        for waker in rings.wakers.into_iter().flatten() {
            waker.wake();
        }
        if rings.desk {
            let tell = self.tell.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(tell) = tell {
                tell();
            }
        }
        done
    }
}

/// The handle on a stage that whoever shows it holds. Every clone is the
/// same stage's.
#[derive(Clone)]
pub struct Desk {
    pub(crate) shared: Arc<Shared>,
    pub(crate) clipboard: Arc<Copies>,
}

impl fmt::Debug for Desk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Desk").finish_non_exhaustive()
    }
}

impl Desk {
    /// Has `tell` called, on any thread, when there is news or the picture
    /// is another: once for news, until [`Desk::news`] is called, and once
    /// for the picture, until [`Painter::paint`](crate::Painter::paint) is.
    pub fn on_change(&self, tell: impl Fn() + Send + Sync + 'static) {
        let tell: Arc<Tell> = Arc::new(Box::new(tell));
        *self.shared.tell.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&tell));
        // What came before is not lost.
        tell();
    }

    /// Says what the person did.
    pub fn input(&self, input: Input) {
        if let Input::Clipboard(offer) = input {
            self.copied_elsewhere(offer, self.copies());
        } else {
            self.shared.with(|server| server.input(input));
        }
    }

    /// The app's window at the place `at` of the picture, in its pixels, and
    /// where that is in the window, in its points. There is none on the
    /// wallpaper, on a frame, and on a window that waits for a dialog.
    #[must_use]
    pub fn window_at(&self, at: (f64, f64)) -> Option<(WindowId, (f64, f64))> {
        self.shared.with(|server| server.window_at(at))
    }

    /// How often the app has copied something, which whoever reads the
    /// system's clipboard asks before it does.
    #[must_use]
    pub fn copies(&self) -> u64 {
        *self.clipboard.copied()
    }

    /// Another program copied `offer`, as [`Input::Clipboard`] says too,
    /// read when the app had copied `since` times. What the app copied
    /// meanwhile is newer and stays. Returns whether the app has the offer.
    pub fn copied_elsewhere(&self, offer: Offer, since: u64) -> bool {
        self.clipboard.put(offer, since)
    }

    /// What changed since this was last asked, in its order.
    #[must_use]
    pub fn news(&self) -> Vec<News> {
        self.shared.with(Server::take_news)
    }
}

#[cfg(test)]
mod tests {
    use dukui_platform::{Button, Content, Event, Platform};

    use super::*;
    use crate::stage::Stage;

    #[test]
    fn what_was_read_before_the_app_copied_does_not_take_its_place() {
        let mut stage = Stage::new(Dress::Bare, Look::default());
        let desk = stage.desk();
        let offer = |mime: &str| Offer {
            contents: vec![Content { mime: mime.into(), bytes: [1].into() }],
            sensitive: false,
        };
        let before = desk.copies();
        stage.clipboard().set(offer("text/plain")).unwrap();
        stage.events();
        assert!(!desk.copied_elsewhere(offer("image/png"), before));
        assert_eq!(stage.clipboard().kinds(), ["text/plain"]);
        assert_eq!(stage.events(), [], "the app is not told of it");
        assert!(desk.copied_elsewhere(offer("image/png"), desk.copies()));
        assert_eq!(stage.clipboard().kinds(), ["image/png"]);
        assert_eq!(stage.events(), [Event::Clipboard(vec!["image/png".into()])]);
        desk.input(Input::Clipboard(offer("text/html")));
        assert_eq!(stage.clipboard().kinds(), ["text/html"]);

        // Nor does it bring back what the app took back meanwhile.
        stage.clipboard().set(offer("text/plain")).unwrap();
        let before = desk.copies();
        stage.clipboard().clear();
        assert!(!desk.copied_elsewhere(offer("text/plain"), before));
        assert!(stage.clipboard().kinds().is_empty());
    }

    #[test]
    fn a_move_and_a_size_take_the_place_of_one_that_waits_and_nothing_else_does() {
        let modifiers = Modifiers::default();
        let pointer = |kind| Input::Pointer { kind, x: 1.0, y: 1.0, modifiers };
        let (moves, enters) = (pointer(PointerKind::Move), pointer(PointerKind::Enter));
        let press = pointer(PointerKind::Button { button: Button::Primary, pressed: true });
        let room = Input::Room(Room { width: 1, height: 1, scale: 1.0 });
        let all = [moves, enters, press, room, Input::Close];
        for (first, before) in all.iter().enumerate() {
            for (second, input) in all.iter().enumerate() {
                let lost = first == second && matches!(first, 0 | 3);
                assert_eq!(input.replaces(before), lost, "{input:?} after {before:?}");
            }
        }
    }
}
