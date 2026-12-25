// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two lists at the foot of the page, side by side where there is room:
//! what the sidebar has, and what the menus have.

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;

use super::lines::{self, Lines};
use super::sidebar::{self, Sidebar};
use crate::key::Key;
use crate::store::Store;

/// Everything that the two change.
pub(super) const KEYS: [Key; 5] =
    [sidebar::JOIN, sidebar::FAVORITES, sidebar::ORDER, sidebar::HIDDEN, lines::HIDDEN];

/// How wide each list is, and the room between them.
const LIST: f64 = 376.0;
const BETWEEN: f64 = 16.0;

/// How high a row of theirs is, and what is left free at both its ends.
pub(super) const ROW: f64 = 24.0;
pub(super) const SIDE: f64 = 10.0;

/// The room of a row's icon, also where it has none.
const ICON: f64 = 16.0;

/// The room of a row's box, for a row without one among some with one.
const BOX: f64 = 18.0;

/// Nothing where other rows of the list have a box.
pub(super) fn no_box<C: Commands>() -> Element<C> {
    Element::empty().width(Length::Fixed(BOX))
}

/// A row of one of the lists: what stands `first` in it, the icon and the
/// name, which is pale if the row `shows` nothing.
pub(super) fn line<C: Commands>(
    first: impl IntoIterator<Item = Element<C>>,
    icon: Option<&'static str>,
    name: Text,
    shows: bool,
) -> Element<C> {
    let icon = match icon {
        Some(icon) => decorative(icon).into_element(),
        None => Element::empty().width(Length::Fixed(ICON)),
    };
    let words = text(name).single_line().width(Length::Fill);
    let words = if shows { words } else { words.opacity(0.65) };
    let side = || Element::empty().width(Length::Fixed(SIDE));
    let first = first.into_iter().enumerate().map(|(at, its)| its.key(at));
    let its = row![row(first).spacing(12.0).align(Align::Center), icon, words]
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::Fill);
    row![side(), its, side()].spacing(0.0).align(Align::Center).min_height(ROW)
}

/// The two, each a component of its own.
pub(super) struct Lists {
    sidebar: Part<Sidebar>,
    lines: Part<Lines>,
}

impl Lists {
    pub(super) fn new(store: Shared<Store>) -> Lists {
        Lists {
            sidebar: Part::new(Sidebar::new(store.clone())),
            lines: Part::new(Lines::new(store)),
        }
    }
}

/// The two lists do everything themselves.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ListsCommand {}

impl Commands for ListsCommand {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

impl Component for Lists {
    type Command = ListsCommand;

    fn view(&self) -> Element<ListsCommand> {
        wrap![
            part!(self.sidebar).width(Length::Fixed(LIST)),
            part!(self.lines).width(Length::Fixed(LIST)),
        ]
        .spacing(BETWEEN)
        .align(Align::Start)
    }

    fn run(&mut self, command: ListsCommand, _: &mut Cx<Lists>) {
        match command {}
    }
}
