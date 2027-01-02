// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card that the person picks with what an app captures: the screens and
//! the windows, each with a live picture and its name (ADR 1274).
//!
//! It is a [card](crate::cards) as any other, with all that keeps a card from
//! being answered by anybody but the person, and with its time. **Nothing is
//! picked at first**, so that a yes is of what the person chose. The app
//! hears what they picked, or that they picked nothing: not what else there
//! was, nor that there was nothing.
//!
//! **What is offered** stays as it was when the card came up: nothing moves
//! under a press. A window that has closed since, or hides itself, cannot be
//! picked any more, and one that no picture for others has is not there at
//! all ([`crate::scene::leave_out`]).

use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::ToplevelSurface;
use window_frame::consent::Icon;
use window_protocols::capture::{How, Kind};

use super::{Picking, Source};
use crate::cards::{Answer, Button, Cards, Id, Owner, Part, Place, Sheet, Tile, Told, Words};
use crate::copies::Of;
use crate::look::Dress;
use crate::scene::Live;
use crate::scene::leave_out::{For, leaves, leaves_for};
use crate::shell_protocol::belongs::{Belongs, Owners};
use crate::windows::Windows;

/// How many windows are offered at the most, those that the person used last:
/// fewer than there may be small pictures. A program that opens hundreds is
/// not to have the card take long to draw.
const WINDOWS_MOST: usize = 200;

/// What a window is called that has no title.
const UNTITLED: &str = "Window";

/// Something that is offered.
#[derive(Clone, Debug)]
enum Offered {
    Screen(Output),
    Window(Window),
    /// A part of a screen, which the person marks next.
    Area,
}

impl Offered {
    /// Why it cannot be picked, if it cannot.
    fn off(&self, windows: &Windows) -> Option<&'static str> {
        match self {
            Offered::Screen(screen) => {
                let there = windows.space.outputs().any(|output| output == screen);
                (!there).then_some("Gone")
            }
            Offered::Window(window) if windows.framed(window).is_none() => Some("Closed"),
            Offered::Window(window) => {
                leaves(windows, window, For::Others).then_some("Hides its contents")
            }
            Offered::Area => None,
        }
    }

    fn picture(&self) -> Option<Of> {
        match self {
            Offered::Screen(screen) => Some(Of::Screen(screen.clone())),
            Offered::Window(window) => Some(Of::Window(window.clone())),
            Offered::Area => None,
        }
    }
}

/// What the person did with the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    /// They picked this.
    Source(Source),
    /// They are to mark a part of a screen.
    Area,
    /// They picked nothing.
    Nothing,
}

/// The card for a capture.
#[derive(Debug)]
pub struct Picker {
    /// The capture it is for.
    pub object: ObjectId,
    /// The card.
    pub card: Id,
    offered: Vec<Offered>,
    sheet: Sheet,
}

/// What there is of `windows` for the app `app` that wants `kinds`, and
/// whether any window is not among it as no picture of that app's has it.
fn offered(
    windows: &Windows,
    owners: &Owners,
    (app, kinds): (&str, &[Kind]),
) -> (Vec<(Offered, Tile)>, bool) {
    let mut all = Vec::new();
    let mut add = |offered, name: String, says: String| {
        all.push((offered, Tile { name, says, off: None }));
    };
    let screens: Vec<&Output> = windows.space.outputs().collect();
    for (at, screen) in screens.iter().enumerate().filter(|_| kinds.contains(&Kind::Screen)) {
        let name = match screens.len() {
            1 => "The whole screen".to_owned(),
            _ => format!("Screen {}", at + 1),
        };
        add(Offered::Screen((*screen).clone()), name, "All that shows on it".to_owned());
    }
    let mut hidden = false;
    if kinds.contains(&Kind::Window) {
        let (kept, shows): (Vec<_>, Vec<_>) = windows
            .by_use()
            .into_iter()
            .partition(|framed| leaves_for(windows, &framed.window, app));
        hidden = !kept.is_empty();
        for framed in shows.into_iter().take(WINDOWS_MOST) {
            let title = framed.title();
            let name = if title.is_empty() { UNTITLED } else { title };
            // A title is its program's to choose, and could be another's.
            let says = framed.window.toplevel().map_or_default(|top| whose(owners, top));
            add(Offered::Window(framed.window.clone()), name.to_owned(), says);
        }
    }
    if kinds.contains(&Kind::Area) {
        add(Offered::Area, "A part of the screen".to_owned(), "You mark it next".to_owned());
    }
    (all, hidden)
}

/// Whose the window `toplevel` is: what its app is called. Of a program that
/// is no app, what it calls itself proves nothing and says so.
pub fn whose(owners: &Owners, toplevel: &ToplevelSurface) -> String {
    match owners.of_window(toplevel.wl_surface()) {
        Belongs::Launcher(id) => {
            let bundle = || id.split_once('/').map_or(&*id, |(bundle, _)| bundle).to_owned();
            owners.launchers.told(&id).unwrap_or_else(bundle)
        }
        Belongs::Program { application, .. } if application.is_empty() => "A program".to_owned(),
        Belongs::Program { application, .. } => format!("A program: {application}"),
    }
}

/// What the card says of the app `name` with the ID `bundle` that wants one
/// of `kinds`, with `tiles` to pick from.
fn sheet((name, bundle): (&str, &str), (kinds, how): (&[Kind], How), tiles: Vec<Tile>) -> Sheet {
    let what = match (kinds.contains(&Kind::Window), kinds.contains(&Kind::Screen)) {
        (true, false) => "a window",
        (false, true) => "a screen",
        (false, false) => "a part of the screen",
        (true, true) => "a window or a screen",
    };
    let (wants, means, buttons) = match how {
        How::Stream => (
            format!(" wants to show {what}."),
            "It sees what you pick and nothing else. A sign shows while it goes on.",
            [Button::yes("Share it"), Button::no("Do not share")],
        ),
        How::Picture => (
            format!(" wants a picture of {what}."),
            "It gets one picture of what you pick, and nothing else.",
            [Button::yes("Give the picture"), Button::no("Do not give it")],
        ),
    };
    let none = tiles.is_empty();
    let means = if none { "There is nothing here that it may see." } else { means };
    let mut parts = vec![
        Part::Sentence(Words::new().name(name).say(wants)),
        Part::Text(Words::new().say(means)),
        Part::Line { label: "App".into(), value: bundle.to_owned() },
    ];
    // Without anything to pick there is no yes.
    parts.extend((!none).then_some(Part::Tiles(tiles)));
    let buttons: Vec<Button> = buttons.into_iter().filter(|it| !(none && it.gives)).collect();
    Sheet {
        about: "Screen capture",
        locked: false,
        icon: Icon::Note,
        parts,
        default: buttons.len() - 1,
        buttons,
        takes_key: false,
    }
}

impl Picker {
    /// Has the person asked at `now_ns` what of `windows` the app called
    /// `name` gets that captures, as `picking` says.
    pub fn ask(
        now_ns: u64,
        cards: &mut Cards,
        (windows, owners): (&Windows, &Owners),
        (picking, name): (Picking<'_>, &str),
    ) -> Picker {
        let Picking { object, bundle, asks, .. } = picking;
        let (all, hidden) = offered(windows, owners, (bundle, &asks.sources));
        let (offered, tiles) = all.into_iter().unzip();
        let mut sheet = sheet((name, bundle), (&asks.sources, asks.how), tiles);
        if hidden {
            let words = Words::new().say("Windows that hide their contents are not here.");
            sheet.parts.insert(2, Part::Quiet(words));
        }
        let owner = Owner::App(bundle.to_owned());
        let card = cards.ask(now_ns, owner, Place::InLine, sheet.clone());
        Picker { object: object.clone(), card, offered, sheet }
    }

    /// Has the card say what cannot be picked any more.
    pub fn renew(&mut self, windows: &Windows, dress: &Dress, cards: &mut Cards) {
        let tiles = self.sheet.parts.iter_mut().find_map(|part| match part {
            Part::Tiles(tiles) => Some(tiles),
            _ => None,
        });
        let mut changed = false;
        for (offered, tile) in self.offered.iter().zip(tiles.into_iter().flatten()) {
            let off = offered.off(windows);
            changed |= std::mem::replace(&mut tile.off, off) != off;
        }
        if changed {
            cards.count(dress, self.card, self.sheet.clone(), false);
        }
    }

    /// The live pictures on the card, while it shows. What cannot be picked
    /// has none.
    pub fn live(&self, windows: &Windows, cards: &Cards) -> Option<Live> {
        let on = cards.pictures(self.card)?;
        let of = |offered: &Offered| offered.picture().filter(|_| offered.off(windows).is_none());
        Some(Live { on, of: self.offered.iter().map(of).collect() })
    }

    /// What the person did, as `told` of the card: none as it shows.
    pub fn told(&self, windows: &Windows, told: Told) -> Option<Picked> {
        let answer = match told {
            Told::Shown => return None,
            Told::Answered(answer) => answer,
            Told::Unanswered | Told::Waited | Told::Away => return Some(Picked::Nothing),
        };
        let Answer { button, picked, .. } = answer;
        let gives = self.sheet.buttons.get(button).is_some_and(|button| button.gives);
        // It may have closed in this very turn.
        let picked = self.offered.get(picked).filter(|it| gives && it.off(windows).is_none());
        Some(match picked {
            None => Picked::Nothing,
            Some(Offered::Area) => Picked::Area,
            Some(Offered::Screen(screen)) => Picked::Source(Source::Screen(screen.name())),
            Some(Offered::Window(window)) => window
                .wl_surface()
                .map_or(Picked::Nothing, |own| Picked::Source(Source::Window(own.id()))),
        })
    }
}

#[cfg(test)]
mod pictures;
