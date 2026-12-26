// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `search_docs` and `read_doc` answer. The pages are looked for at
//! each call, so that an SDK that was brought up to date meanwhile gives its
//! new ones.

use app_build::{Error, Result};
use dev_pages::{Found, Page};

use super::job::ANSWER_KEPT;
use crate::Env;
use crate::docs::pages::Pages;
use crate::outside::add_line;
use crate::say::printable_code;

/// The pages that have `words`, or, where none has them, those named most
/// like them.
///
/// # Errors
///
/// If the pages are not on this computer.
pub fn search(env: &Env, words: &str) -> Result<String> {
    let pages = Pages::at_hand(env)?;
    let (begin, found) = match pages.search(words) {
        Found::Pages(found) if !found.is_empty() => ("Pages", found),
        Found::Pages(near) | Found::Nothing(near) => ("Nothing by that name. The nearest", near),
    };
    let mut said = format!("{begin} of SDK {}:\n", pages.sdk);
    found.iter().for_each(|page| add_line(&mut said, &row(page), ANSWER_KEPT));
    Ok(said)
}

/// A page in a list: its title, what it is, its address and what it says.
fn row(page: &Page) -> String {
    let Page { title, kind, path, summary, .. } = page;
    printable_code(&format!("- {title} ({kind}), `{path}`: {summary}"))
}

/// The Markdown of the page at `address`.
///
/// # Errors
///
/// If there is none, or the pages are not on this computer.
pub fn read(env: &Env, address: &str) -> Result<String> {
    let pages = Pages::at_hand(env)?;
    let page = pages.page_at(address).ok_or_else(|| {
        Error::new(format!("there is no page `{address}`"))
            .hint("`search_docs` gives the addresses of pages.")
    })?;
    let mut said = String::new();
    for line in pages.text(page)?.lines() {
        add_line(&mut said, &printable_code(line), ANSWER_KEPT);
    }
    Ok(said)
}
