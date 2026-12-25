// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list of folders with what is said of each and what can be done with it,
//! as the pages of the search, of the drives and of the shared folders have
//! it.

use dukui::Weight;
use dukui::icon::decorative;
use dukui::prelude::*;

use crate::look::{Face, Ground, press, title};

/// How wide a list is at the most.
pub(super) const LIST: f64 = 768.0;

/// The room around what is in a row.
const AROUND: f64 = 6.0;

/// The icon of a folder, across.
const ICON: f64 = 18.0;

/// The room for what is said of a folder, and for each thing that can be
/// done with it.
const SAID: f64 = 217.0;
const ACT: f64 = 70.0;

/// One row of a list.
pub(super) struct Folder<C> {
    /// What tells it from the others.
    pub(super) key: String,
    /// The name of its icon.
    pub(super) icon: &'static str,
    /// What it is called.
    pub(super) name: Text,
    /// What is said of it, each on a line of its own.
    pub(super) said: Vec<Text>,
    /// What can be done with it: the words and the command.
    pub(super) acts: Vec<(Text, C)>,
    /// Why nothing can be done with it now, if so.
    pub(super) why: Option<Text>,
}

/// The heading of a list.
pub(super) fn section<C: Commands>(words: Text) -> Element<C> {
    title(words, TextStyle::body().weight(Weight::Semibold), 2).into_element()
}

/// `folders` as a list, each with an edge under it but the last, which has
/// that of the list. There is room for `most` things that a row can do,
/// which the lists of a page have in common, to stand in line.
pub(super) fn listed<C: Commands>(folders: Vec<Folder<C>>, most: u32) -> Element<C> {
    let last = folders.len().saturating_sub(1);
    let rows = folders.into_iter().enumerate().map(|(at, folder)| {
        let Folder { key: of, icon, name, said, acts, why } = folder;
        let act = |(at, (words, command)): (usize, _)| {
            let act = press(Face::Word, words, command).dimmed(why.clone());
            act.into_element().description(name.clone()).id((of.clone(), at))
        };
        let acts: Vec<_> = acts.into_iter().enumerate().map(act).collect();
        let said = (0_u64..)
            .zip(said)
            .map(|(key, said)| text(said).caption().single_line().into_element().key(key));
        let row = row![
            decorative(icon).width(Length::Fixed(ICON)).height(Length::Fixed(ICON)),
            text(name).single_line().width(Length::Fill),
            dukui::col(said).spacing(0.0).width(Length::Fixed(SAID)),
            dukui::row(acts).spacing(Space::Related).width(Length::Fixed(ACT * f64::from(most))),
        ];
        let row = row.spacing(12.0).align(Align::Center).padding(AROUND);
        if at == last { row.key(of) } else { Ground::Line.under(row).key(of) }
    });
    Ground::Edge.under(dukui::col(rows).spacing(0.0)).max_width(LIST)
}
