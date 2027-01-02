// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo docs`: the pages of developer.dukovo.org from the SDK's package
//! `dev`, in the terminal or in the browser. Nothing here asks a network.

mod markdown;
pub(crate) mod open;
pub mod pages;
mod terminal;

use std::collections::BTreeMap;

use app_build::{Error, Result};
use dev_pages::Page;
use serde_json::{Value, json};

use self::pages::{Chosen, FRONT, Pages};
use self::terminal::Layout;
use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::say::{Tone, printable};

/// `dukovo docs`.
pub const DOCS: Command = Command {
    name: "docs",
    group: Some(Group::TheKit),
    operands: "[WORDS...]",
    brief: "the developer pages, also without a network",
    help: "Finds WORDS in the developer pages that came with the SDK. One page is\n\
           shown, several are listed; the address of a page, such as\n\
           reference/button, shows that one. Without words it says what there is.\n\
           In an app's folder the pages are those of the app's SDK.",
    flags: &[flag("open", None, "open the page in the browser, from the disk")],
    words: &[],
    run: Some(docs),
};

/// The most of a line that the index says of a page.
const SAID_MOST: usize = 400;

/// How many pages of a part its line names.
const NAMED: usize = 40;

fn docs(env: &Env, given: &Given) -> Result<()> {
    let pages = Pages::at_hand(env)?;
    let words = [&given.operands[..], &given.rest].concat().join(" ");
    let opens = given.has("open");
    if words.trim().is_empty() {
        return if opens {
            open_in_browser(env, &pages, front(&pages)?)
        } else {
            overview(env, &pages)
        };
    }
    match pages.find(&words) {
        Chosen::Nothing(near) => Err(nothing(&near)),
        Chosen::One(page, _) if opens => open_in_browser(env, &pages, page),
        Chosen::Several(found) if opens => open_in_browser(env, &pages, found[0]),
        Chosen::One(page, others) => show(env, &pages, page, &others),
        Chosen::Several(found) => {
            list(env, &pages, &found);
            Ok(())
        }
    }
}

/// The page that the others are reached from.
fn front(pages: &Pages) -> Result<&Page> {
    let front = pages.page_at(FRONT).or_else(|| pages.all().first());
    front.ok_or_else(|| Error::new(format!("SDK {} has no developer pages", pages.sdk)))
}

/// That no page has the words, with those named most like them.
fn nothing(near: &[&Page]) -> Error {
    let mut hint = String::new();
    if !near.is_empty() {
        hint.push_str("The nearest:\n");
        let near = near.iter().map(|page| (printable(&page.title, SAID_MOST), page));
        for (title, page) in near {
            hint.push_str(&format!("{title}  {}\n", printable(&page.path, SAID_MOST)));
        }
    }
    hint.push_str("`dukovo docs` alone says what there is.");
    Error::new("Nothing by that name").hint(hint)
}

/// What a program reads of `page`.
fn about(page: &Page) -> serde_json::Map<String, Value> {
    let about = json!({
        "title": page.title, "what": page.kind, "page": page.path, "summary": page.summary,
    });
    about.as_object().cloned().unwrap_or_default()
}

fn open_in_browser(env: &Env, pages: &Pages, page: &Page) -> Result<()> {
    let address = open::address(&pages.file(page, "html")?);
    // First, since a computer may have no browser, or show it elsewhere.
    env.say.news(
        Tone::Good,
        "opening",
        &address,
        &[("title", page.title.clone().into()), ("page", page.path.clone().into())],
    );
    open::open(&address)
}

/// Shows `page`; `others` are named as it is.
fn show(env: &Env, pages: &Pages, page: &Page, others: &[&Page]) -> Result<()> {
    let text = pages.text(page)?;
    if env.say.is_json() {
        let mut object = about(page);
        object.insert("kind".into(), "page".into());
        object.insert("sdk".into(), pages.sdk.clone().into());
        object.insert("text".into(), text.into());
        let others: Vec<&str> = others.iter().map(|page| page.path.as_str()).collect();
        object.insert("others".into(), others.into());
        env.say.object(&Value::Object(object));
        return Ok(());
    }
    let names = |address: &str, words: &str| leads_to(pages, page, address, words);
    let layout = Layout { say: env.say, names: &names };
    let columns = env.say.columns();
    let mut lines = layout.lines(&markdown::read(&text), columns);
    if !others.is_empty() {
        let others: Vec<&str> = others.iter().map(|page| page.path.as_str()).collect();
        let also = format!("Also by that name: {}", printable(&others.join(", "), SAID_MOST));
        lines.push(String::new());
        lines.extend(crate::say::wrap(&also, columns));
    }
    env.say.lines(&lines.join("\n"));
    Ok(())
}

/// What is said after the words of a link of `page`: the title of the page
/// it leads to, to look that up by, or the address of another site; and
/// nothing where the words are that already.
fn leads_to(pages: &Pages, page: &Page, address: &str, words: &str) -> Option<String> {
    if address.contains("://") {
        let shown = printable(address, SAID_MOST);
        return (shown != words).then_some(shown);
    }
    let other = pages.page_from(address, page)?;
    let says_more = other != page && !other.is_named(words);
    says_more.then(|| printable(&other.title, SAID_MOST))
}

/// Lists `found`: each page's title, where it is and a line of what it says.
fn list(env: &Env, pages: &Pages, found: &[&Page]) {
    let columns = env.say.columns();
    for page in found {
        let mut object = about(page);
        object.insert("kind".into(), "found".into());
        object.insert("sdk".into(), pages.sdk.clone().into());
        env.say.object(&Value::Object(object));
        let title = env.say.tone(Tone::Strong, &printable(&page.title, SAID_MOST));
        let place = env.say.tone(Tone::Faint, &printable(&page.path, SAID_MOST));
        env.say.lines(&format!("{title}  {place}"));
        if !page.summary.is_empty() {
            env.say.lines(&format!("  {}", cut(&page.summary, columns.saturating_sub(2))));
        }
    }
    if let Some(first) = found.first() {
        let path = printable(&first.path, SAID_MOST);
        env.say.lines(&format!("\nTo see one, type where it is: dukovo docs {path}"));
    }
}

/// `text` on one line of `columns`, with its end left out if it is longer.
fn cut(text: &str, columns: usize) -> String {
    if text.chars().count() <= columns {
        return printable(text, columns);
    }
    format!("{}...", printable(text, columns.saturating_sub(3)).trim_end())
}

/// Says what there is, by the parts of the site, and how to search it.
fn overview(env: &Env, pages: &Pages) -> Result<()> {
    front(pages)?;
    let count = pages.all().len();
    env.say.lines(&format!("The developer pages of SDK {}: {count} pages\n", pages.sdk));
    let parts = parts(pages.all());
    let wide = parts.iter().map(|part| part.name.chars().count()).max().unwrap_or_default() + 2;
    let columns = env.say.columns();
    for part in &parts {
        let titles: Vec<&str> = part.pages.iter().map(|page| page.title.as_str()).collect();
        env.say.object(&json!({
            "kind": "part", "text": part.name, "sdk": pages.sdk, "pages": titles.len(),
        }));
        let name = env.say.tone(Tone::Strong, &part.name);
        let space = " ".repeat(wide - part.name.chars().count());
        let shown = titles.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
        let says = format!("{:>4}  {shown}", titles.len());
        env.say.lines(&format!("{name}{space}{}", cut(&says, columns.saturating_sub(wide))));
    }
    env.say.lines(
        "\n`dukovo docs WORDS` searches them, such as: dukovo docs save a file\n\
         `dukovo docs --open` opens them in the browser.",
    );
    Ok(())
}

/// A part of the site: the pages of one folder.
struct PartOfSite<'a> {
    name: String,
    pages: Vec<&'a Page>,
}

/// The parts of `pages`, in the site's order. A page above them all is a
/// part by itself, but for the front page.
fn parts(pages: &[Page]) -> Vec<PartOfSite<'_>> {
    let mut parts: Vec<PartOfSite> = Vec::new();
    let mut at: BTreeMap<&str, usize> = BTreeMap::new();
    for page in pages.iter().filter(|page| page.path != FRONT) {
        let folder = page.path.split('/').next().unwrap_or_default();
        let part = *at.entry(folder).or_insert_with(|| {
            parts.push(PartOfSite { name: name_of(folder), pages: Vec::new() });
            parts.len() - 1
        });
        parts[part].pages.push(page);
    }
    parts
}

/// `coming-from` as a heading: `Coming from`.
fn name_of(folder: &str) -> String {
    let words = printable(&folder.replace('-', " "), 30);
    let mut letters = words.chars();
    letters.next().map_or_default(|first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests;
