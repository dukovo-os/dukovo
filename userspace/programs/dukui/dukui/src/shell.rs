// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's half of DukUI (section 7.11 of the design), for desktopd(8)
//! alone: the taskbar, the Super menu and the other panels are components of
//! an app that the window server starts as the desktop.
//!
//! The app names in `main` what each screen has with [`App::shell`], and
//! runs on the window server's connection with [`App::launch_as_desktop`]. A
//! panel is a [`Window`](crate::Window) with
//! [`.panel(..)`](crate::Window::panel); one that comes and goes, as the
//! Super menu does, a component opens as it opens any window. What the
//! window server tells of the screens, the windows and the desktop's own
//! keys comes as commands ([`events`]), most often to a model that the
//! panels read, and a `run` asks for what is to become of them with
//! `cx.ask_shell`.
//!
//! No other program is offered any of this: the window server refuses its
//! panels and passes over its requests. Beside it stands what the system's
//! other programs share with it, such as [`web_engine_at`].

use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use dukui_platform::WindowColor;
pub use dukui_platform::clipboard::Bytes;
pub use dukui_platform::shell::{
    Acted, BLUR_WHOLE, Backdrop, CopyState, EVERY_DESKTOP, Handed, How, Layer, Panel,
    PanelKeyboard, PanelManner, PanelPlace, Pasted, Picture, PictureOf, Pictured, Progress,
    SHOT_BAR, SHOT_DELAYS, SHOT_TAKEN, SceneKind, SceneStep, SceneTarget, SceneTold, Screen,
    ScreenId, ShellCapturing, ShellCaret, ShellCopy, ShellDesktops, ShellEvent, ShellKey,
    ShellKeyKind, ShellKeyPhase, ShellList, ShellLook, ShellRequest, ShellSees, ShellSession,
    ShellWindow, Shot, ShotChoice, ShotChoices, ShotTaken, WHOLE, WindowLayout, copied, edge,
    state,
};
pub use dukui_platform::{Content, Offer, Size};

pub use crate::subscription::shell_events as events;
pub use pictures::{WindowPicture, desktop_picture, window_picture};

use crate::component::Component;
use crate::controls::look::apart;
use crate::error::Result;
use crate::host::MadeWindow;
use crate::style::Color;
use crate::widget::PaintCx;
use crate::window::IntoWindow;
use crate::{App, app};

pub(crate) mod pictures;

/// The color the theme's token `name` has where `cx` draws: one of the
/// parts of the system's own that [`Token`](crate::style::Token) leaves out
/// (section 23 of the design), such as `command-bar.1`, which the desktop's
/// panels share with every window.
///
/// # Panics
///
/// In a debug build, when the theme has no such token.
#[must_use]
pub fn color(cx: &PaintCx<'_>, name: &str) -> Color {
    cx.color_named(name)
}

/// The window color the person chose, and how much of it a frame takes, from
/// 0 to 1: what the desktop's panels are tinted with, as the frames of the
/// windows are. In high contrast neither takes it.
#[must_use]
pub fn window_color(cx: &PaintCx<'_>) -> (Color, f64) {
    let WindowColor { rgb: [red, green, blue], intensity } = cx.window_color();
    (Color::rgb8(red, green, blue), f64::from(intensity) / 100.0)
}

/// `color` as a ground that white words are read on: as it is where white
/// has 4.5:1 contrast with it, and darker where the person chose too light
/// a window color for that.
#[must_use]
pub fn under_white(color: Color) -> Color {
    apart(color, Color::rgb8(255, 255, 255), 4.5)
}

/// Has the web pages of this program shown by the web engine at `socket`,
/// which it runs for itself, as a program outside a sandbox is given none.
/// Only the first call counts, before the first page opens.
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub fn web_engine_at(socket: PathBuf) {
    crate::web::engine::set_own(socket);
}

impl App {
    /// Has each screen show the panel that `make` makes for it, from the
    /// moment the screen is there until it goes:
    /// `.shell(|screen| Window::new(Taskbar::on(screen.id)).panel(..))`. It
    /// may be called again, for each kind of panel that is always there.
    #[must_use]
    pub fn shell<C: Component, W: IntoWindow<C>>(
        mut self,
        make: impl Fn(&Screen) -> W + 'static,
    ) -> App {
        self.panels.push(Box::new(move |screen| MadeWindow::of(make(screen).into_window())));
        self
    }

    /// Runs the app as the desktop on `connection`, which the window server
    /// that started it gave it, and returns once that window server has
    /// ended and the app's last writes with it: the next one starts a
    /// desktop of its own.
    ///
    /// The app has the panels of [`App::shell`] and what its components
    /// open. It is no app that a person launches: [`App::window`],
    /// [`App::preferences`] and [`App::opens_files`] do nothing, and no
    /// client reaches it.
    ///
    /// # Errors
    ///
    /// When what is on the other end of `connection` is no window server, or
    /// one that does not have the app as its desktop. The error's message and
    /// cause go to the system's log too.
    pub fn launch_as_desktop(self, connection: UnixStream) -> Result {
        let id = self.id.clone();
        app::reported(&id, self.run_as_desktop(connection))
    }
}
