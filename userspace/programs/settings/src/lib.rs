// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Settings (settings(1)): the window in which a person changes what the
//! desktop, the window server and Atlas do, which desktop.json(5),
//! windowd.json(5) and files.json(5) hold.
//!
//! - [`pages`] is the one table of the pages. A page is a file there: a
//!   list of rows, each bound to a key.
//! - [`rows`] are the rows: a switch, boxes to tick, a choice, a slider,
//!   or an element of the page's own.
//! - [`ai`] is what an AI client may do with each of them.
//! - [`clients`] are the commands with which one finds, changes and shows
//!   them, and [`changed`] is what was changed lately, and by whom.
//! - `checked` is what the security check found, and what the person keeps.
//! - [`store`] has the settings, shows a change at once and writes it, and
//!   follows the files.
//! - [`key`] names the settings and the files they are in.
//! - [`window`] is the frame around the pages: the tree, the path, the
//!   search and the line at the foot.
//! - [`search`] is what finds a page or a row.
//! - [`machine`] says what the computer has to point with.
//! - [`start`] starts Atlas and other programs for a page.

#![forbid(unsafe_code)]

pub mod ai;
pub mod answers;
mod arrange;
pub mod change;
pub mod changed;
mod checked;
pub mod clients;
pub mod computer;
mod followed;
pub mod host;
pub mod key;
pub mod last;
mod look;
pub mod machine;
mod numbers;
pub mod pages;
mod place;
mod results;
pub mod rows;
pub mod search;
pub mod start;
pub mod store;
pub mod whole;
pub mod window;

use dukui::App;
use dukui::prelude::{Opened, Shared};

use checked::KeptPoints;
use clients::Clients;
use key::Files;
use last::Last;
use pages::{PAGES, Page};
use store::Store;
use window::{Frame, WindowCommand};

/// The app's ID.
pub const ID: &str = "org.dukovo.settings";

/// The app, on the settings of `files`, which it follows if `follows`. Its
/// windows share one store, so a change in one shows in the others; started
/// again with a page, or with a setting of one, a window of it goes there.
#[must_use]
pub fn app(files: Files, follows: bool) -> App {
    App::new(ID)
        .stored::<Last>()
        .stored::<KeptPoints>()
        .model_with(move || Store::new(files, follows))
        .model_with(|| Clients::new(Shared::of_app()))
        .window(|| Frame::window(Shared::of_app(), Shared::of_app()))
        .on_open(|opened| {
            // Of an app's settings a page may be named after the app.
            let its = opened.files().iter().skip(1).take(2).map(dukui::prelude::FileRef::name);
            let its = Some(its.collect::<Vec<_>>().join("/")).filter(|its| !its.is_empty());
            let page = page_of(&opened);
            match opened.files().first() {
                Some(named) if page.is_none() => WindowCommand::NoPage(named.name()),
                _ => WindowCommand::Opened(page, its),
            }
        })
}

/// The page that a command line names, which DukUI gives as the file it
/// would be.
fn page_of(opened: &Opened) -> Option<&'static str> {
    let name = opened.files().first()?.name();
    Page::named(&name).map(|page| page.id)
}

/// Each page's ID with its title, a line each, for `settings --list`.
#[must_use]
pub fn listed() -> String {
    let wide = PAGES.iter().map(|page| page.id.len()).max().unwrap_or(0);
    let line = |page: &Page| format!("{:wide$}  {}\n", page.id, (page.title)().in_english());
    PAGES.iter().map(line).collect()
}

#[cfg(test)]
pub(crate) mod tests;
