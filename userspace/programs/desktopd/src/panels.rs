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
mod captures;
mod center;
mod copies;
mod desktop;
mod dialog;
mod edit;
mod lay;
mod leave;
pub(crate) use leave::ask_from_client;
mod lines;
mod lists;
mod notice;
mod overview;
mod previews;
mod remove;
mod run;
mod shot_bar;
mod shot_taken;
mod spread;
mod super_menu;
mod switcher;
mod taskbar;
mod views;
mod which;

use dukui::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use dukui::prelude::*;
use dukui::shell::{Backdrop, Layer, Panel, PanelKeyboard, PanelPlace, ScreenId};
use dukui::{icon, image};
use file_kit::paste::paths_of;
use file_work::apps::With;

use crate::desk::{Desk, DeskCommand, WorkCommand};
use crate::desktop_files::{DesktopFiles, DesktopFilesCommand};
use crate::files::ATLAS;
use crate::for_clients::ForClients;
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
    let files = DesktopFiles::of_desk(&desk);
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
        .model(files)
        .model(notes)
        .model_with(ForClients::of_app)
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
        unshared: false,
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

/// What a button opens under. An app's button on its way to another place
/// opens none.
const FILES: [DataKind; 1] = [DataKind::Files];

/// What came onto the button of an app.
enum Landed {
    /// Another app's button, unless another panel took it meanwhile.
    App(Option<Dragged>),
    /// Files, by their paths.
    Files(Vec<String>),
}

/// `element` of the panel `T`, the button of the app `launcher` called
/// `name`: as [`takes`] has it, and files are dropped on it too if the app
/// opens some.
fn takes_files<T: Component>(
    element: Element<T::Command>,
    files: &DesktopFiles,
    (launcher, name): (&str, Text),
    make: impl Fn(Landed) -> T::Command + 'static,
) -> Element<T::Command> {
    let own = DataKind::own::<Dragged>();
    let Some(does) = files.drop_on_app(launcher, name) else {
        return takes(element, move |app| make(Landed::App(app)));
    };
    let is_app = move |offer: &DropOffer| offer.kinds().contains(&own);
    let element =
        element.drop(&[own, DataKind::Files], move |data: DropData| match data.own::<Dragged>() {
            None if data.files().is_some() => make(Landed::Files(paths_of(&data))),
            app => make(Landed::App(app)),
        });
    // The files stay where they are, whichever keys are held.
    let element = element.accepts(move |_: &T, offer: &DropOffer| {
        Some(if is_app(offer) { offer.proposed() } else { DropOperation::Copy })
    });
    element.drop_words(
        move |_: &T, offer: &DropOffer| {
            if is_app(offer) { Text::data("") } else { does.clone() }
        },
    )
}

/// Does what is said at the pointer over the button of the app `launcher`
/// with the files that were dropped on it.
fn dropped_on_app<T: Component>(launcher: &str, paths: Vec<String>, cx: &mut Cx<T>) {
    if launcher == ATLAS {
        cx.send(&Shared::<DesktopFiles>::of_app(), DesktopFilesCommand::Pin(paths));
    } else {
        let open = WorkCommand::Open(paths, Some(With::of(launcher)));
        cx.send(&Shared::<Desk>::of_app(), DeskCommand::Work(open));
    }
}

#[cfg(test)]
mod tests;
