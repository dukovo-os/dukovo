// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's app in a test (section 7.11 of the design): its screens,
//! what the window server tells it, and what it asks for.
//!
//! An app with `App::shell` starts with one [`screen`], and its panels are
//! the windows [`TestApp::window`] drives, in the order they opened. What it
//! asks for is kept and nothing comes of it, so the test tells it what the
//! window server would.

use dukui_platform::Size;
use dukui_platform::shell::{Screen, ScreenId};
#[cfg(any(test, feature = "shell"))]
use dukui_platform::{
    Claim, Platform as _, Role,
    shell::{Panel, PanelManner, PanelPlace, Pictured, ShellEvent, ShellRequest},
};

#[cfg(any(test, feature = "shell"))]
use super::TestApp;
#[cfg(any(test, feature = "shell"))]
use crate::layout::{Point, Rect, Size as Extent};

/// The size of a test's screen.
const SIZE: Size = Size { width: 1280, height: 800 };

/// The screen `number` of a test, counting from 1: 1280 by 800 points of a
/// pixel each, to the right of those before it.
#[must_use]
pub fn screen(number: u32) -> Screen {
    let before = i32::try_from(number.saturating_sub(1)).unwrap_or(i32::MAX);
    let across = i32::try_from(SIZE.width).unwrap_or(i32::MAX);
    Screen {
        id: ScreenId(number),
        name: format!("DP-{number}"),
        place: (before.saturating_mul(across), 0),
        size: SIZE,
        pixels: SIZE,
    }
}

#[cfg(any(test, feature = "shell"))]
impl TestApp {
    /// Has the machine's screens be `screens`, from the start or in place of
    /// those there are: a panel of one that is gone closes.
    pub fn set_screens(&mut self, screens: Vec<Screen>) {
        if self.waiting.is_some() {
            self.screens = screens;
            return;
        }
        self.engine_mut().host.platform_mut().set_screens(screens);
        self.settle_work();
    }

    /// Has the window server tell the desktop `event`, and settles.
    pub fn tell_shell(&mut self, event: ShellEvent) {
        self.start();
        self.engine_mut().host.platform_mut().tell_desktop(event);
        self.settle_work();
    }

    /// Has the program that copied something last write it as each of
    /// `parts` when the app reads that copy, by the bits of
    /// [`copied`](crate::shell::copied): a read is answered, and is not
    /// among what [`TestApp::shell_asked`] gives.
    pub fn set_copied(&mut self, parts: impl IntoIterator<Item = (u32, Vec<u8>)>) {
        self.start();
        let parts = parts.into_iter().map(|(kind, bytes)| (kind, bytes.into())).collect();
        self.engine_mut().host.platform_mut().set_copied(parts);
    }

    /// What the app asked of the window server since the test last looked,
    /// in order, and whether each was for the person. What only the person
    /// may ask for is not there when it was for no one: it was refused.
    pub fn shell_asked(&mut self) -> Vec<(ShellRequest, bool)> {
        self.settle_work();
        self.engine_mut().host.platform_mut().take_asked()
    }

    /// Where the panel that the test drives lies among the screens, in
    /// their points.
    ///
    /// # Panics
    ///
    /// When it is no panel.
    pub fn panel_area(&mut self) -> Rect {
        self.show();
        let engine = self.engine();
        let area = engine.host.platform().place(engine.window()).expect("a panel is driven");
        let size = Extent::new(f64::from(area.width), f64::from(area.height));
        Rect::new(Point::new(f64::from(area.x), f64::from(area.y)), size)
    }

    /// Where the panel that the test drives asked to lie, and how it asked
    /// to be.
    ///
    /// # Panics
    ///
    /// When it is no panel.
    pub fn panel(&mut self) -> (PanelPlace, PanelManner) {
        self.show();
        let engine = self.engine();
        engine.host.platform().panel(engine.window()).expect("a panel is driven")
    }

    /// Whether the panel that the test drives is left out of what apps
    /// capture ([`shell::Panel::unshared`](crate::shell::Panel::unshared)).
    pub fn panel_is_unshared(&mut self) -> bool {
        self.show();
        let engine = self.engine();
        let role = engine.host.platform().role(engine.window());
        matches!(role, Some(Role::Panel(Panel { unshared: true, .. })))
    }

    /// The name of the panel that the test drives, by which the window
    /// server's log and its rules for single panels know it
    /// ([`Panel::name`]); empty for a window.
    pub fn panel_name(&mut self) -> &'static str {
        self.show();
        let engine = self.engine();
        match engine.host.platform().role(engine.window()) {
            Some(Role::Panel(panel)) => panel.name,
            _ => "",
        }
    }

    /// What the screen reader calls the panel that the test drives as the
    /// keyboard comes to it: its `.window_title`, or nothing where its view
    /// has none.
    pub fn panel_title(&mut self) -> String {
        self.show();
        let engine = self.engine();
        engine.host.platform().title(engine.window()).unwrap_or_default().to_owned()
    }

    /// Gives the panel that the test drives the keyboard, as a press on one
    /// that takes it does.
    ///
    /// # Panics
    ///
    /// When it takes none.
    pub fn give_panel_keyboard(&mut self) {
        self.show();
        let window = self.engine().window();
        let given = self.engine_mut().host.platform_mut().activate(window, Claim::Person);
        given.expect("a panel that takes the keyboard is driven");
        self.settle_work();
    }

    /// The small pictures of windows and desktops that the panel the test
    /// drives shows: of windows that the app was told are there.
    pub fn window_pictures(&mut self) -> Vec<Pictured> {
        self.show();
        let engine = self.engine();
        engine.host.platform().pictures(engine.window()).to_vec()
    }

    /// Has the person be done with the panel that the test drives, as when
    /// they press elsewhere. Returns whether it is one that is told so.
    pub fn dismiss_panel(&mut self) -> bool {
        self.show();
        let window = self.engine().window();
        let told = self.engine_mut().host.platform_mut().dismiss_panel(window);
        self.settle_work();
        told
    }
}
