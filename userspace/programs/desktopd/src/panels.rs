// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panels: the taskbar of each screen, what opens over it, and the
//! desktop under the windows. Each is a component that reads the one
//! [`Desk`], and sends it what was pressed.
//!
//! What opens another panel is [`acts::act`]'s to do, and the menus of a
//! right press are drawn from their lines by [`lines::menu`], so that a
//! thing has the same menu wherever it stands. Where one opens that belongs
//! to the taskbar is [`lay::place`]'s to say.

mod acts;
mod banners;
mod center;
mod copies;
mod desktop;
mod dialog;
mod edit;
mod lay;
mod leave;
mod lines;
mod lists;
mod notice;
mod overview;
mod previews;
mod remove;
mod run;
mod spread;
mod super_menu;
mod switcher;
mod taskbar;
mod views;

use dukui::drag::{DataKind, DragData};
use dukui::prelude::*;
use dukui::shell::{Backdrop, Layer, Panel, PanelKeyboard, PanelPlace, ScreenId};
use dukui::{icon, image};

use crate::desk::Desk;
use crate::icons::Side;
use crate::look::{self, Face, plate};
use crate::notes::Notes;
use crate::pictures::Own;
use crate::quick::Quick;

/// The room between a panel's frame and what is in it.
const EDGE: f64 = 8.0;

/// The ID of the desktop as an app.
const ID: &str = "org.dukovo.desktop";

/// The desktop whose state `desk` holds, for the window server that starts
/// it.
#[must_use]
pub fn desktop(desk: Desk) -> App {
    let quick = Quick::of_desk(&desk);
    let windows = vec![
        "/system/settings/windowd.json".into(),
        desk.places().home.join(".config/windowd.json"),
    ];
    let updates = desk.person().administrator;
    let notifyd = desk.places().notifyd.clone();
    let mut notes = Notes::new(windows, updates, notifyd);
    notes.steady = desk.steady();
    App::new(ID)
        .model(desk)
        .model(quick)
        .model(notes)
        .shell(|screen| taskbar::on(screen.id))
        .shell(|screen| desktop::on(screen.id))
}

/// `length` in the points of a screen, which the person's text size does
/// not change as it does what is in a panel.
fn points(length: f64) -> u32 {
    (length * system::accessibility().text_size()).ceil() as u32
}

/// A panel on `screen` that opens over the windows, at `place`, and stays
/// until it is closed.
fn over(screen: ScreenId, name: &'static str, place: PanelPlace) -> Panel {
    Panel {
        screen,
        layer: Layer::Top,
        name,
        place,
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::None,
        dismiss: false,
        lent: false,
    }
}

/// `width` of room beside what comes next.
fn beside<C>(width: f64) -> Element<C> {
    spacer().width(Length::Fixed(width))
}

/// A link that is pressed: `words`, which send `press`.
fn pressed_link<C: Commands>(words: Text, press: C) -> Element<C> {
    let inside = row![beside(3.0), look::link(words.clone()), beside(3.0)].spacing(0.0);
    plate(Face::Item, words, press).holds([inside])
}

/// The desktop's own picture `own`, at its size.
fn own_picture<C>(desk: &Desk, own: Own) -> Element<C> {
    let side = Length::Fixed(own.points());
    match desk.picture(own) {
        Some(picture) => image::decorative(picture.clone()).width(side).height(side),
        None => spacer().width(side).height(side),
    }
}

/// The person's own picture, or the one for who has none, round.
fn portrait<C>(desk: &Desk) -> Element<C> {
    let Some(portrait) = desk.portrait() else { return own_picture(desk, Own::Person) };
    let side = Length::Fixed(Own::Person.points());
    let picture = image::decorative(portrait.clone()).fit(Fit::Cover);
    stack![picture.width(side).height(side).clip(Outline::Circle), own_picture(desk, Own::Rim)]
}

/// The icon of a plain program, in the system's set.
const PLAIN: &str = "application-x-executable";

/// The icon of the app `id`, `size` across, or the plain program's, which
/// for a launcher of the person's own is the terminal's. One that runs from
/// its developer's folder has the wrench on it, whatever its icon is.
fn app_icon<C: Commands>(desk: &Desk, id: Option<&str>, side: Side, size: f64) -> Element<C> {
    let square = Length::Fixed(size);
    let icon = match id.and_then(|id| desk.icons().get(id, side)) {
        Some(icon) => image::decorative(icon.image.clone()).width(square).height(square),
        None => {
            let own = id.is_some_and(|id| launchers::own::file_of(id).is_some());
            let plain = if own { "utilities-terminal" } else { PLAIN };
            icon::decorative(plain).width(square).height(square)
        }
    };
    if id.is_some_and(launchers::is_developed) { app_icon::developed(icon, size) } else { icon }
}

/// An app on its way to a place among the pins, from a button of the
/// taskbar or from the Super menu.
#[derive(Clone, Debug, PartialEq, CommandArg)]
struct Dragged {
    /// Its launcher's ID.
    launcher: String,
    /// Whether the button is that of its administrator's windows, which is
    /// not pinned.
    elevated: bool,
    /// Whether it comes from a taskbar.
    from_bar: bool,
}

/// `element` of the panel `T`, which the person drags as `dragged`.
fn drags<T: Component>(element: Element<T::Command>, dragged: Dragged) -> Element<T::Command> {
    element.drag(move |_: &T| DragData::own(dragged.clone()))
}

/// `element`, on which what [`drags`] is dropped, for `make` to make a
/// command of. It gets nothing when another panel took it meanwhile.
fn takes<C: Commands>(
    element: Element<C>,
    make: impl Fn(Option<Dragged>) -> C + 'static,
) -> Element<C> {
    element.drop(&[DataKind::own::<Dragged>()], move |data| make(data.own()))
}

#[cfg(test)]
mod tests;
