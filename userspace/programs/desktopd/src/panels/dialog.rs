// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialogs: panels in the middle of a screen that ask the person
//! something, in a frame like a window's. Each is as high as what it says,
//! which scrolls on a screen too low for it, over buttons that stay.

use dukui::Commands;

use super::*;
use crate::look::{Face, Ground, cross, ground, plate, words};

/// How wide a dialog is where the screen has the room.
const WIDE: f64 = 430.0;

/// How high the title is.
const TITLE: f64 = 34.0;

/// The room around what it says, and between its parts.
const AROUND: f64 = 14.0;
const BETWEEN: f64 = 8.0;

/// How large its picture is.
const PICTURE: f64 = 40.0;

/// What a dialog shows.
pub(super) struct Dialog<C> {
    /// What its frame calls it.
    pub title: Text,
    /// The picture beside its heading.
    pub picture: Element<C>,
    /// What it asks.
    pub heading: Text,
    /// What it says under that.
    pub says: Vec<Element<C>>,
    /// Its buttons, the one that does it last.
    pub buttons: Vec<Element<C>>,
    /// What closes it with nothing done.
    pub close: C,
}

/// The panel of a dialog on `screen`. One that has `dismiss` closes when
/// the person presses elsewhere.
pub(super) fn panel(desk: &Desk, screen: ScreenId, name: &'static str, dismiss: bool) -> Panel {
    Panel { dismiss, ..over(screen, name, place(desk, screen)) }
}

/// In the middle of its screen, as high as its view.
fn place(desk: &Desk, screen: ScreenId) -> PanelPlace {
    let widest = desk.screen(screen).map_or(u32::MAX, |screen| screen.size.width);
    let width = points(WIDE).min(widest.saturating_sub(2 * EDGE as u32));
    PanelPlace { size: (width.max(1), 0), edges: 0, margin: [0; 4], reserve: 0 }
}

/// The view of `dialog`, a panel that [`panel`] made.
pub(super) fn dialog<C: Commands>(desk: &Desk, dialog: Dialog<C>) -> Element<C> {
    let called = dialog.title;
    let title = row![beside(4.0), words(called.clone()).halo()].spacing(0.0);
    let bar = title_bar(desk, title, TITLE, dialog.close);
    let says = dialog.says.into_iter().enumerate().map(|(at, part)| part.key(at));
    let says = dukui::col(says).spacing(BETWEEN).width(Length::Fill);
    let says = col![text(dialog.heading).heading(), says].spacing(BETWEEN).width(Length::Fill);
    let body = row![dialog.picture, says]
        .spacing(AROUND)
        .padding(AROUND)
        .align(Align::Start)
        .width(Length::Fill);
    let buttons = dialog.buttons.into_iter().enumerate().map(|(at, button)| button.key(at));
    let foot = row![spacer().width(Length::Fill), dukui::row(buttons).spacing(BETWEEN)]
        .padding(BETWEEN + 2.0)
        .width(Length::Fill);
    let sheet = col![
        scroll(body).into_element().width(Length::Fill).height(Length::Fill),
        ground(Ground::Foot, foot).width(Length::Fill),
    ];
    let sheet = ground(Ground::Sheet, sheet.spacing(0.0)).width(Length::Fill);
    framed(bar, sheet).window_title(called)
}

/// The strip over the sheet of a panel in a window's frame, `high`, with
/// what it is `called` and the button that sends `close`, which begins at
/// the frame's edge as a window's does.
pub(super) fn title_bar<C: Commands>(
    desk: &Desk,
    called: Element<C>,
    high: f64,
    close: C,
) -> Element<C> {
    let close = plate(Face::Close, t!("close"), close)
        .holds([cross()])
        .width(Length::Fixed(44.0))
        .height(Length::Fixed(18.0))
        .align_self(Align::Start);
    row![beside(EDGE), called.width(Length::Fill), close, beside(EDGE)]
        .spacing(0.0)
        .align(Align::Center)
        .width(Length::Fill)
        .height(Length::Fixed(high))
        .scheme(desk.on_frame())
}

/// A window's frame around `sheet`, with `bar` over it: as high as the two
/// where the panel is as high as its view, and else `sheet` has the rest.
pub(super) fn framed<C: Commands>(bar: Element<C>, sheet: Element<C>) -> Element<C> {
    let sheet = sheet.align_self(Align::Stretch);
    let across = row![beside(EDGE), sheet, beside(EDGE)].spacing(0.0);
    let inside = col![
        bar,
        across.width(Length::Fill).height(Length::Fill),
        spacer().height(Length::Fixed(EDGE)),
    ];
    let inside = inside.spacing(0.0).width(Length::Fill).height(Length::Fill);
    ground(Ground::Frame, inside).width(Length::Fill).height(Length::Fill)
}

/// `icon` as the picture of a dialog.
pub(super) fn picture<C>(icon: &'static str) -> Element<C> {
    dukui::icon::decorative(icon).width(Length::Fixed(PICTURE)).height(Length::Fixed(PICTURE))
}

/// The icon of the app `id` as the picture of a dialog.
pub(super) fn picture_of<C: Commands>(desk: &Desk, id: &str) -> Element<C> {
    app_icon(desk, Some(id), Side::Tile, PICTURE)
}
