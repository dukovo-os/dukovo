// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop, desktopd(8), has beside other apps: a panel of each
//! kind it names on each screen, what the window server tells it, and what
//! it asks for (section 7.11).
//!
//! The panels of a screen open as the window server first tells of it, once
//! the app's models have heard, and each closes when its screen goes. When a
//! screen has no taskbar, look for why its window could not open in the
//! app's log.

use dukui_platform::Platform;
use dukui_platform::shell::{
    LENGTH_MOST, Panel, PanelPlace, Screen, ScreenId, ShellEvent, ShellLook, ShellRequest, edge,
};

use super::opening::MadeWindow;
use super::windows::or_logged;
use super::{AppHost, Common, WindowHost};
use crate::access::Politeness;
use crate::log;

/// Makes a panel of one kind for a screen.
pub(crate) type MakePanel = Box<dyn Fn(&Screen) -> MadeWindow>;

/// What the desktop has beside other apps.
pub(super) struct Desktop {
    /// Makes the panels that each screen has.
    panels: Vec<MakePanel>,
    /// The screens that have theirs.
    screens: Vec<ScreenId>,
    /// The look the app was last told.
    look: Option<ShellLook>,
}

/// A panel, as a window of the app's.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    /// What it opened as.
    pub(super) panel: Panel,
    /// Where it was last told to lie.
    told: PanelPlace,
}

impl Placed {
    /// `panel`, which opens. The height that it leaves to its view is a
    /// point until the view is there.
    pub(super) fn opening(panel: Panel) -> Placed {
        let told = if leaves_its_height(panel.place) {
            PanelPlace { size: (panel.place.size.0, 1), ..panel.place }
        } else {
            panel.place
        };
        Placed { panel, told }
    }

    /// The panel, where it lies first.
    pub(super) fn first(self) -> Panel {
        Panel { place: self.told, ..self.panel }
    }
}

/// Whether a panel at `place` is as high as its view.
fn leaves_its_height(place: PanelPlace) -> bool {
    const BOTH: u32 = edge::TOP | edge::BOTTOM;
    place.size.0 > 0 && place.size.1 == 0 && place.edges & BOTH != BOTH
}

impl<P: Platform> AppHost<P> {
    /// Makes the app the desktop, with a panel of each of `panels` on each
    /// screen. It then runs for as long as the window server does.
    pub(crate) fn be_desktop(&mut self, panels: Vec<MakePanel>) {
        self.desktop = Some(Desktop { panels, screens: Vec::new(), look: None });
    }

    /// Whether the app is the desktop.
    pub(crate) fn is_desktop(&self) -> bool {
        self.desktop.is_some()
    }

    /// Tells the app's models the look, if it is the desktop and has not
    /// heard of the one it has.
    pub(super) fn tell_look(&mut self) {
        let Some(desktop) = &mut self.desktop else { return };
        let look = &self.app.look;
        // A look the window server has yet to give has no text size, and is
        // nothing to draw by.
        if look.text_size == 0 {
            return;
        }
        let look = ShellLook { scheme: look.scheme, text_size: look.text_size };
        if desktop.look.replace(look) != Some(look) {
            self.app.runtime.tell_of_shell(ShellEvent::Look(look));
        }
    }

    /// The window server told the desktop `event`.
    pub(super) fn shell_told(&mut self, event: ShellEvent) {
        self.tell_look();
        let screens = match &event {
            ShellEvent::Screens(screens) => Some(screens.clone()),
            ShellEvent::Key(_) => {
                self.app.runtime.person_input();
                None
            }
            _ => None,
        };
        self.app.runtime.tell_of_shell(event);
        if let Some(screens) = screens {
            self.screens_are(&screens);
        }
    }

    /// Opens the panels of those of `screens` that are new. The window
    /// server closes those of the screens that went.
    fn screens_are(&mut self, screens: &[Screen]) {
        // A panel's first view reads models that have heard of its screen.
        self.run_batch();
        let Some(desktop) = &mut self.desktop else { return };
        let had = std::mem::take(&mut desktop.screens);
        desktop.screens = screens.iter().map(|screen| screen.id).collect();
        let new = screens.iter().filter(|screen| !had.contains(&screen.id));
        let made: Vec<MadeWindow> =
            new.flat_map(|screen| desktop.panels.iter().map(|make| make(screen))).collect();
        for panel in made {
            or_logged(self.open_made(panel, None));
        }
    }

    /// Asks the window server for what the app asked of it.
    pub(super) fn ask_shell(&mut self) {
        for (request, by_person) in self.app.runtime.shell_asked() {
            if let Err(error) = self.app.platform.ask_shell(&request, by_person) {
                log::info(format_args!("{request:?} was refused: {error}"));
            }
        }
    }
}

impl WindowHost {
    /// Has the window, a panel, give the keyboard back to the window the
    /// person works in.
    pub(super) fn leave_keyboard<P: Platform>(&mut self, app: &mut Common<P>) {
        if let Err(error) = app.platform.leave_keyboard(self.id) {
            log::info(format_args!("a panel keeps the keyboard: {error}"));
        }
    }

    /// Whether the screen reader hears what the window says: it reads the
    /// window with the keyboard, which a panel may not be.
    fn is_heard(&self) -> bool {
        self.panel.is_none() || self.surfaces.has_keyboard()
    }

    /// Has the screen reader say `words`, which the app announced in the
    /// window.
    pub(super) fn say_for_app<P: Platform>(&mut self, app: &mut Common<P>, words: String) {
        if self.is_heard() {
            self.tree.say(words, Politeness::Polite);
            return;
        }
        #[cfg(feature = "testing")]
        self.tree.note_said(words.clone(), Politeness::Polite);
        if let Err(error) = app.platform.ask_shell(&ShellRequest::Say(words), false) {
            log::info(format_args!("the screen reader does not hear a panel: {error}"));
        }
    }

    /// Has the window, if it is a panel, lie where its view says.
    pub(super) fn tell_place<P: Platform>(&mut self, app: &mut Common<P>) {
        let Some(placed) = &mut self.panel else { return };
        let mut place = self.mods.place.unwrap_or(placed.panel.place);
        if leaves_its_height(place) {
            let Some(view) = &self.view else { return };
            let text_size = self.tree.env().text_size;
            let high = self.tree.height_of(view, f64::from(place.size.0) / text_size);
            // The window server ends the desktop for a longer one.
            place.size.1 = (high * text_size).ceil().clamp(1.0, f64::from(LENGTH_MOST)) as u32;
        }
        if placed.told == place {
            return;
        }
        match app.platform.place_panel(self.id, place) {
            Ok(()) => placed.told = place,
            Err(error) => {
                log::info(format_args!("{} could not be placed: {error}", placed.panel.name));
            }
        }
    }
}
