// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Overview of Privacy and security: what Dukovo keeps to, what the security
//! check found, and what this computer remembers of the person.
//!
//! What it says is measured: [`promises`] reads the record of how often the
//! system went to the internet, the accounts and what actionsd(8) tells, and
//! the points are those of [`security_check`](super::security_check). A line
//! whose measure does not answer says so and is not marked as kept.
//! [`remembers`] has the settings of what is kept, whose home is on the pages
//! of the clipboard, the Super menu and the search. No AI client is offered
//! any of it.

mod promises;
mod remembers;

use dukui::prelude::*;

use super::security_check::Points;
use super::{Group, Page};
use crate::ai::Ai;
use crate::look::title;
use crate::rows::{Row, note, own_placed, own_that_leaves};
use promises::Promises;
use remembers::Remembers;

/// The page's ID.
pub(crate) const ID: &str = "overview";

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Privacy,
    title: || t!("overview"),
    words: || t!("overview-words"),
    rows,
    footed: false,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        note(t!("overview-says")),
        own_placed("promises", Promises::new)
            .leaving::<Promises>()
            .words(t!("promise-sent"))
            .words(t!("promise-search"))
            .words(t!("promise-account"))
            .words(t!("promise-ai"))
            .ai(Ai::Never),
        own_placed("open-points", Points::<false>::new)
            .leaving::<Points<false>>()
            .words(t!("security-check"))
            .ai(Ai::Never),
        own_that_leaves("remembers", [], Remembers::new)
            .words(t!("remembers"))
            .words(t!("remembers-files"))
            .words(t!("remembers-copies"))
            .words(t!("remembers-searches"))
            .ai(Ai::Never),
    ]
}

/// A heading of a part of the page.
pub(super) fn heading<C: Commands>(words: Text) -> Element<C> {
    title(words, TextStyle::body().weight(dukui::Weight::Semibold), 2).into_element()
}
