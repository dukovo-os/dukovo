// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's own loop (section 22.10 of the design): what it is
//! ([`CanvasContent`]), what each frame gives it ([`RenderFrame`]), and how
//! the view and the loop talk.
//!
//! The view is an element of the window's, on the UI thread
//! (`controls/game_canvas.rs`). The loop runs on the render thread, which
//! makes it, gives it each frame and shows what it draws (section 36.5).
//! They share a [`Link`](link::Link), which takes the view's values and the
//! person's input to the loop and the loop's commands back, and a live
//! scene, which the window's own scene has in the place of the view. So the
//! render thread finds a loop in the scenes it is handed, runs it while they
//! show it ([`Loops`](loops::Loops)), and needs no word from the UI thread
//! for a frame of it.

#[cfg(feature = "preview")]
pub(crate) mod bar;
pub(crate) mod frame;
mod late;
pub(crate) mod link;
pub(crate) mod loops;
mod pointer_lock;
pub(crate) mod replay;
pub(crate) mod steps;
pub(crate) mod theme;

pub use frame::{FrameInput, InputEvent, RenderFrame};
pub use pointer_lock::PointerLock;
pub use steps::{FixedStep, Step, Steps};
pub use theme::GameTheme;

use crate::command::Commands;
use crate::render::Painter;
use crate::widget::{KeyCode, KeySet};

/// A 2D game's loop, which `game_canvas` shows: it owns the game's world,
/// steps it and draws it, once a frame, on the render thread.
///
/// The component and the loop talk in plain values. The view gives the loop
/// its `Input` (the round, the settings, whether it is played), and the loop
/// sends the component commands with [`RenderFrame::send`]. The loop is made
/// and dropped on the render thread, so nothing in it needs to be sent
/// anywhere.
///
/// ```
/// use dukui::gpu::*;
/// use dukui::prelude::*;
///
/// #[derive(Commands)]
/// enum Play {
///     #[command(internal)]
///     Landed,
/// }
///
/// /// A ball that falls until it lands.
/// struct Fall {
///     height: f64,
/// }
///
/// impl CanvasContent for Fall {
///     type Input = f64;
///     type Command = Play;
///
///     fn new(height: &f64) -> Fall {
///         Fall { height: *height }
///     }
///
///     fn update(&mut self, height: &f64) -> Redraw {
///         self.height = *height;
///         Redraw::Yes
///     }
///
///     fn render(&mut self, frame: &mut RenderFrame<Play>, painter: &mut Painter) -> Next {
///         self.height = (self.height - 90.0 * frame.since_last().as_secs_f64()).max(0.0);
///         let at = Point::new(frame.size().width / 2.0, frame.size().height - self.height);
///         painter.fill(&Circle::new(at, 8.0), Color::hex("#F2C14E"));
///         if self.height > 0.0 {
///             return Next::Frame;
///         }
///         frame.send(Play::Landed);
///         Next::Idle
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a game's loop",
    note = "implement `dukui::gpu::CanvasContent` for it"
)]
pub trait CanvasContent: 'static {
    /// What the view gives the loop: plain values, compared from one view to
    /// the next.
    type Input: Clone + PartialEq + Send + 'static;

    /// What the loop tells the component, which the component's commands are
    /// or `use`.
    type Command: Commands;

    /// The loop as it starts, before its first frame.
    fn new(input: &Self::Input) -> Self;

    /// Takes `input`, which another view gave, and says whether it looks
    /// different now. A loop that rests draws nothing for a no.
    fn update(&mut self, input: &Self::Input) -> Redraw;

    /// Steps the world to the time `frame` shows and draws it with `painter`,
    /// whose origin is the view's top left corner. What it draws is all there
    /// is of the frame, over what the window has under the view.
    fn render(&mut self, frame: &mut RenderFrame<Self::Command>, painter: &mut Painter<'_>)
    -> Next;
}

/// What a loop does after a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// It draws another, at the display's next refresh.
    Frame,
    /// It rests, at no cost, until input comes, the view gives it another
    /// value or the view's size changes.
    Idle,
}

/// Whether a loop looks different with the value it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redraw {
    /// It does, so it draws a frame.
    Yes,
    /// It does not, so a loop that rests goes on resting.
    No,
}

/// The keys a game's view takes while it has the focus, before any shortcut
/// of the app's.
///
/// Super and F11, which the desktop and the window answer, are never among
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyCapture {
    /// Every key, Escape and those with Ctrl or Alt too.
    #[default]
    All,
    /// These alone, by their places. The others go on to the app's
    /// shortcuts.
    Codes(KeySet),
}

impl KeyCapture {
    /// The keys at the places `codes` alone.
    #[must_use]
    pub fn codes(codes: impl IntoIterator<Item = KeyCode>) -> KeyCapture {
        let mut keys = KeySet::default();
        for code in codes {
            keys.press(code);
        }
        KeyCapture::Codes(keys)
    }

    /// Whether the key at `code` is one of them.
    pub(crate) fn takes(&self, code: KeyCode) -> bool {
        if matches!(code, KeyCode::MetaLeft | KeyCode::MetaRight | KeyCode::F11) {
            return false;
        }
        match self {
            KeyCapture::All => true,
            KeyCapture::Codes(keys) => keys.contains(code),
        }
    }
}
