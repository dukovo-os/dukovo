// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the place of a Terminal in the 12 variants, as the other
//! elements' are (see `controls::golden`): under a row of the app's with the
//! system's title bar over it, in a narrow room, and where words stand there
//! instead: beside a button of the app's, in two lines, and in one.

use super::super::{CannotOpen, TerminalPane, TerminalState, terminal_pane};
use crate::controls::golden::{sheets, sheets_after};
use crate::controls::tests::Cmd;
use crate::layout::{Align, Length, Size};
use crate::window_tree::WindowTree;
use crate::{Element, IntoElement, Text, button, col, row, text};

/// A pane that stands at `state`.
fn at(state: TerminalState) -> TerminalPane {
    let pane = TerminalPane::new();
    pane.kept().hold(state);
    pane
}

/// The app's own row over the place of its Terminal.
fn open() -> Element<Cmd> {
    let title = text(Text::verbatim("Notes")).width(Length::Fill);
    col![row![title, button(Cmd::Save)], terminal_pane(&at(TerminalState::Open))]
        .padding(8.0)
        .into_element()
}

/// Gives the element its Terminal, as the host does once it was told.
fn has_it(tree: &mut WindowTree) {
    for shown in tree.panes() {
        tree.pane_is_at(&shown, true);
    }
}

#[test]
fn a_terminal_in_a_window_in_its_variants() {
    sheets_after("terminal-pane", Size::new(420.0, 200.0), &open(), &has_it);
}

#[test]
fn a_terminal_in_a_narrow_room_in_its_variants() {
    sheets_after("terminal-pane-narrow", Size::new(200.0, 160.0), &open(), &has_it);
}

#[test]
fn what_stands_there_instead_in_its_variants() {
    // The other sentences stand there in the same way.
    let states = [TerminalState::NotAllowed, TerminalState::Cannot(CannotOpen::Folder)];
    let high = Length::Fixed(66.0);
    let own = terminal_pane::<Cmd>(&at(TerminalState::OwnWindow)).otherwise(|state| {
        col![state.reason().map(|why| text(why).muted()), button(Cmd::Save)].align(Align::Center)
    });
    let said = states.map(|state| terminal_pane(&at(state)).into_element().height(high));
    let view = col(std::iter::once(own.into_element().height(high)).chain(said));
    sheets("terminal-pane-words", Size::new(260.0, 220.0), &view.into_element());
}
