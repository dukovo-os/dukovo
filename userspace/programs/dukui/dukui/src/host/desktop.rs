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

use dukui_platform::shell::{
    LENGTH_MOST, Panel, PanelManner, PanelPlace, Screen, ScreenId, ShellEvent, ShellLook,
    ShellRequest, edge,
};
use dukui_platform::{Area, Edge, Placement, Platform, Size};

use super::input::Lent;
use super::opening::MadeWindow;
use super::windows::{Opening, or_logged};
use super::{AppHost, Common, WindowHost};
use crate::access::Politeness;
use crate::clipboard::with_ticket;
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

/// How far a popup of a bar is from the bar and from the ends of its
/// screen, in points.
const BESIDE_BAR: i32 = 2;

/// The longest a panel that goes to another edge waits to hear its size
/// there before it is drawn, in nanoseconds: the window server says none
/// where the panel is as large as before.
const TURN_MOST: u64 = 100_000_000;

/// A panel, as a window of the app's.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    /// What it opened as.
    pub(super) panel: Panel,
    /// Where it was last told to lie.
    told: PanelPlace,
    /// How it was last told to be.
    manner: PanelManner,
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
        Placed { panel, told, manner: PanelManner::default() }
    }

    /// The panel, where it lies first.
    pub(super) fn first(self) -> Panel {
        Panel { place: self.told, ..self.panel }
    }

    /// Where the popup asked for as `asked` goes, which `opener` of the
    /// panel opens: a menu, a tip.
    ///
    /// A panel that keeps a whole side of its screen from the windows is a
    /// bar, and what it opens lies beside it, over none of its buttons.
    /// Along the bar it is where it was asked for: at its opener, or at
    /// the point that was pressed if the opener is the bar itself. `bar`
    /// is the panel's size, and all of these are in its points.
    pub(super) fn beside(self, bar: Size, opener: Area, asked: Placement) -> Placement {
        const ACROSS: u32 = edge::LEFT | edge::RIGHT;
        const DOWN: u32 = edge::TOP | edge::BOTTOM;
        let place = self.told;
        let toward = match place.edges ^ ACROSS {
            edge::BOTTOM => Edge::Top,
            edge::TOP => Edge::Bottom,
            _ => match place.edges ^ DOWN {
                edge::LEFT => Edge::Right,
                edge::RIGHT => Edge::Left,
                _ => return asked,
            },
        };
        if place.reserve == 0 {
            return asked;
        }
        let level = toward.x() == 0;
        let all = if level { opener.width >= bar.width } else { opener.height >= bar.height };
        let anchor = if all { asked.anchor } else { opener };
        let near = Placement { anchor, ..asked }.unconstrained();
        let within = |start: i32, length: u32, room: u32| {
            let last = i64::from(room) - i64::from(length) - i64::from(BESIDE_BAR);
            start.min(i32::try_from(last).unwrap_or(i32::MIN)).max(BESIDE_BAR)
        };
        let past = |thickness: u32| thickness + 2 * BESIDE_BAR.unsigned_abs();
        let anchor = if level {
            let x = within(near.x, asked.size.width, bar.width);
            Area { x, y: -BESIDE_BAR, width: asked.size.width, height: past(bar.height) }
        } else {
            let y = within(near.y, asked.size.height, bar.height);
            Area { x: -BESIDE_BAR, y, width: past(bar.width), height: asked.size.height }
        };
        Placement { anchor, anchor_edge: toward, gravity: toward, offset: (0, 0), ..asked }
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
        // The desktop is called by the service for AI clients over a
        // connection that the window server made, not one it listens for.
        if let ShellEvent::Calls(handed) = &event {
            if let Some(connection) = handed.take() {
                self.meet_handed(connection);
            }
            return;
        }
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
            or_logged(self.open_made(panel, Opening::default(), None).map(drop));
        }
    }

    /// Asks the window server for what the app asked of it.
    pub(super) fn ask_shell(&mut self) {
        for (request, by_person) in self.app.runtime.shell_asked() {
            let ticket = |offer| with_ticket(offer, self.app.runtime.service());
            let request = match request {
                ShellRequest::OfferCopy { offer, instead } => {
                    ShellRequest::OfferCopy { offer: ticket(offer), instead }
                }
                ShellRequest::Paste(offer) => ShellRequest::Paste(ticket(offer)),
                other => other,
            };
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

    /// Has a panel that a press lent the keyboard give it back, once the
    /// buttons are up and nothing that the press opened takes input. After a
    /// press in a field the person types in it, and may go on in the panel
    /// with the keys: it goes back when what they are at goes, as an answer
    /// that was sent does.
    pub(super) fn return_lent_keyboard<P: Platform>(&mut self, app: &mut Common<P>) {
        let busy = self.pointer.is_down()
            || self.surfaces.takes_input()
            || self.focus_back.is_some()
            || self.tree.needs_layout();
        if busy {
            return;
        }
        let focused = self.tree.focused_ref();
        let kept = match std::mem::take(&mut self.pointer.lent) {
            Lent::No => return,
            Lent::Pressed => focused.filter(|_| self.tree.focused_text_input().is_some()),
            Lent::Used(before) => {
                let shows = self.tree.find(&before).is_some();
                shows.then(|| focused.unwrap_or(before))
            }
        };
        match kept {
            Some(at) => self.pointer.lent = Lent::Used(at),
            None => self.leave_keyboard(app),
        }
    }

    /// Whether the keys that are pressed may go to the window: a panel may
    /// show without the keyboard, and has it only when it was given it.
    pub(super) fn may_have_keyboard(&self) -> bool {
        self.panel.is_none() || self.surfaces.has_keyboard()
    }

    /// Has the screen reader say `words`, which the app announced in the
    /// window.
    pub(super) fn say_for_app<P: Platform>(&mut self, app: &mut Common<P>, words: String) {
        // The screen reader reads the window with the keyboard.
        if self.may_have_keyboard() {
            self.tree.say(words, Politeness::Polite);
            return;
        }
        #[cfg(feature = "testing")]
        self.tree.note_said(words.clone(), Politeness::Polite);
        if let Err(error) = app.platform.ask_shell(&ShellRequest::Say(words), false) {
            log::info(format_args!("the screen reader does not hear a panel: {error}"));
        }
    }

    /// Has the window, if it is a panel, be how its view says.
    pub(super) fn tell_manner<P: Platform>(&mut self, app: &mut Common<P>) {
        let Some(placed) = &mut self.panel else { return };
        let manner = self.mods.manner.unwrap_or_default();
        if placed.manner == manner {
            return;
        }
        match app.platform.set_manner(self.id, manner) {
            Ok(()) => placed.manner = manner,
            Err(error) => {
                log::info(format_args!("{} is not as it is to be: {error}", placed.panel.name));
            }
        }
    }

    /// Has the window, if it is a panel, lie where its view says.
    pub(super) fn tell_place<P: Platform>(&mut self, app: &mut Common<P>) {
        // Its own view alone: a menu open over it is no part of it.
        let view = self.app_view();
        let Some(placed) = &mut self.panel else { return };
        let mut place = self.mods.place.unwrap_or(placed.panel.place);
        if leaves_its_height(place) {
            let Some(view) = view else { return };
            let text_size = self.tree.env().text_size;
            let high = self.tree.height_of(&view, f64::from(place.size.0) / text_size);
            // The window server ends the desktop for a longer one.
            place.size.1 = (high * text_size).ceil().clamp(1.0, f64::from(LENGTH_MOST)) as u32;
        }
        if placed.told == place {
            return;
        }
        let turns = placed.told.edges != place.edges && placed.told.size != place.size;
        match app.platform.place_panel(self.id, place) {
            Ok(()) => {
                placed.told = place;
                if turns {
                    self.turns_until = Some((app.clock)().saturating_add(TURN_MOST));
                    self.due = None;
                }
            }
            Err(error) => {
                log::info(format_args!("{} could not be placed: {error}", placed.panel.name));
            }
        }
    }
}

#[cfg(test)]
mod tests;
