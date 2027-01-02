// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the search box finds, and the list by which the desktop's search
//! finds the pages.
//!
//! Every page, every row and every heading has words. A search finds what has
//! each of its own words in them; a heading leads to the first row under it,
//! and a row that the computer does not have is not found. What is called by
//! the words that were asked for comes first, then what has them all in one
//! of its sentences, and last what has them here and there. Of what is equal
//! in that the pages come first, and then all goes by the order of the tree.
//!
//! The list for the desktop is `search.json`: `settings --search-list`
//! prints it, a test holds the file to that, and it is installed as
//! `/system/resources/settings/search.json`. It is one JSON list, in the
//! order of the tree, of a page's `id`, which `settings` takes, its `title`
//! and `group` to show, the `words` that find it, and its `rows`. Each is a
//! setting, from the top of the page, with the `id` that `settings` takes after
//! the page's, its `title` and its own `words` ([`listed`]). The `words` are
//! sentences, none of which stands twice there.

use dukui::text::contains;
use dukui::{Text, t};
use launchers::adds::Adds;
use manifest::bundle::settings::SettingsRow;
use serde_json::json;

use crate::ai::{Can, Setting};
use crate::pages::{Group, PAGES, Page, installed};
use crate::rows::Single;
use crate::store::Store;
use crate::window::WindowCommand;

/// The most characters of a search that are looked at. A person types far
/// fewer; what is pasted may be longer.
const ASKED_MOST: usize = 200;

/// Something that a search found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    /// The ID of its page.
    pub(crate) page: &'static str,
    /// Its row there, for one.
    pub(crate) row: Option<&'static str>,
    /// What of an app's it is: the app's ID, its page and its row, with a
    /// `/` between them.
    pub(crate) its: Option<String>,
    /// What shows of it.
    pub(crate) title: String,
    /// The icon of the page's group.
    pub(crate) icon: &'static str,
}

/// `text` as a search reads it. The program has its words in American
/// English alone, which is what it shows.
fn read(text: &Text) -> String {
    text.in_english()
}

fn joined(words: impl IntoIterator<Item = Text>) -> String {
    words.into_iter().map(|words| read(&words)).collect::<Vec<_>>().join(" ")
}

/// How near something is to what was asked for, the nearest first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Near {
    /// It is called that.
    Name,
    /// One of its sentences has every word.
    Sentence,
    /// Its words are in several of them.
    Words,
}

/// How near what shows as `name` and is found by `words` is to `asked`, if it
/// has every word of that.
fn near(asked: &[&str], name: &Text, words: &[Text]) -> Option<Near> {
    let has = |words: &str| asked.iter().all(|word| contains(words, word));
    if has(&read(name)) {
        return Some(Near::Name);
    }
    if words.iter().any(|sentence| has(&read(sentence))) {
        return Some(Near::Sentence);
    }
    has(&joined(words.iter().cloned())).then_some(Near::Words)
}

/// What a search by a client reads of a setting, in small letters. It is put
/// together once with the settings, since they are some hundreds of sentences,
/// and small letters as English has them do for it: what is read is English in
/// every language of the person's.
#[derive(Clone, Debug, Default)]
pub(crate) struct Finds {
    name: String,
    /// Its name, its page, its heading, what it can be and what else finds it.
    all: String,
}

impl Finds {
    pub(crate) fn of(its: &Setting) -> Finds {
        let page = Page::named(its.page).map(|page| (page.title)());
        let can: Vec<Text> = match &its.can {
            Can::One { of, .. } => of.iter().map(|(_, words)| words.clone()).collect(),
            _ => Vec::new(),
        };
        let words = [its.title.clone()].into_iter().chain(page).chain(its.heading.clone());
        let all = joined(words.chain(can).chain(its.words.iter().cloned()));
        Finds { name: read(&its.title).to_lowercase(), all: all.to_lowercase() }
    }
}

/// Those of `all` that have the most of the words `asked` in their names, their
/// pages and what else finds them, the nearest first. An AI client asks in
/// words of its own, so what has most of them is found where nothing has all.
pub(crate) fn nearest<'a>(
    asked: &[&str],
    all: impl Iterator<Item = &'a Setting>,
) -> Vec<&'a Setting> {
    let asked: Vec<String> = asked.iter().map(|word| word.to_lowercase()).collect();
    let count = |text: &str| asked.iter().filter(|word| text.contains(&**word)).count();
    let in_all = |its: &'a Setting| Some((count(&its.finds.all), its)).filter(|(has, _)| *has > 0);
    let mut found: Vec<(usize, &Setting)> = all.filter_map(in_all).collect();
    let most = found.iter().map(|(has, _)| *has).max().unwrap_or(0);
    found.retain(|(has, _)| *has == most);
    found.sort_by_key(|(_, its)| std::cmp::Reverse(count(&its.finds.name)));
    found.into_iter().map(|(_, its)| its).collect()
}

/// What `asked` finds, the nearest first.
pub(crate) fn found(asked: &str, store: &Store) -> Vec<Found> {
    let asked: String = asked.chars().take(ASKED_MOST).collect();
    let asked: Vec<&str> = asked.split_whitespace().collect();
    if asked.is_empty() {
        return Vec::new();
    }
    let mut all: Vec<(Near, Found)> = Vec::new();
    for page in PAGES {
        let title = (page.title)();
        let words = [title.clone(), page.group.title(), (page.words)()];
        if let Some(near) = near(&asked, &title, &words) {
            all.push((near, found_in(page, &title)));
        }
    }
    for page in PAGES {
        let rows = (page.rows)();
        let mut heading: Option<Text> = None;
        for row in rows.iter().filter(|row| row.is_there(store)) {
            if let Some(words) = row.heading() {
                heading = Some(words.clone());
                continue;
            }
            // A heading is a way to the row under it, once.
            let over = heading.take().filter(|_| row.name().is_some());
            let its =
                row.title().and_then(|title| Some((near(&asked, &title, &row.found_by())?, title)));
            let over = over.and_then(|over| Some((near(&asked, &over, &[])?, over)));
            // One line for the row, by the nearer of the two.
            let nearer = [its, over].into_iter().flatten().min_by_key(|(near, _)| *near);
            if let Some((near, title)) = nearer {
                let title = t!("found-row", row = title, page = (page.title)());
                all.push((near, Found { row: row.name(), ..found_in(page, &title) }));
            }
        }
    }
    all.extend(store.adds().iter().flat_map(|app| found_of(app, &asked)));
    all.sort_by_key(|(near, _)| *near);
    all.into_iter().map(|(_, found)| found).collect()
}

/// What `asked` finds of the settings of `app`: its pages and their rows, each
/// with the app's name beside it, so that none is taken for one of the
/// system's.
fn found_of(app: &Adds, asked: &[&str]) -> Vec<(Near, Found)> {
    let name = Text::data(&app.name);
    let mut all = Vec::new();
    let mut add = |what: &str, words: &[&str], its: String| {
        let what = Text::data(what);
        let words: Vec<Text> = words.iter().map(|word| Text::data(word)).collect();
        // The app's name counts too: "notes font" finds the font of Notes.
        let words: Vec<Text> = words.into_iter().chain([name.clone()]).collect();
        let Some(near) = near(asked, &what, &words) else { return };
        let title = read(&t!("found-of-app", what = what, app = name.clone()));
        let (page, icon) = (installed::ID, Group::Apps.icon());
        all.push((near, Found { page, row: None, its: Some(its), title, icon }));
    };
    for page in installed::pages_of(app) {
        let title = installed::title_of(&page, &app.name);
        let words: Vec<&str> = page.search.iter().map(|word| &*word.0).collect();
        let at = format!("{}/{}", app.id, page.id);
        add(&title, &[&[title.as_str()], &words[..]].concat(), at.clone());
        for row in &page.rows {
            let (label, detail) = match row {
                SettingsRow::Heading { .. } => continue,
                SettingsRow::Switch { label, detail, .. }
                | SettingsRow::Number { label, detail, .. }
                | SettingsRow::Choice { label, detail, .. }
                | SettingsRow::Text { label, detail, .. }
                | SettingsRow::Button { label, detail, .. } => (label, detail),
            };
            let detail = detail.as_ref().map_or("", |detail| &*detail.0);
            add(&label.0, &[&*label.0, detail], format!("{at}/{}", row.id()));
        }
    }
    all
}

impl Found {
    /// What goes there.
    pub(crate) fn command(&self) -> WindowCommand {
        match &self.its {
            Some(its) => WindowCommand::FindIts(its.clone()),
            None => WindowCommand::Find(self.page, self.row),
        }
    }
}

/// What shows as `title` of `page`.
fn found_in(page: &Page, title: &Text) -> Found {
    Found { page: page.id, row: None, its: None, title: read(title), icon: page.group.icon() }
}

/// A setting of a page, as the desktop's search lists it.
pub(crate) struct Listed {
    /// What `settings PAGE` takes after the page to go to it: the name of its
    /// key, or that of the element that has it, in the letters that the name
    /// of a launcher's task has (launchers(5)).
    pub(crate) id: String,
    /// The row that it is on.
    pub(crate) row: &'static str,
    /// The name of its box there, if it is one.
    pub(crate) in_box: Option<&'static str>,
    /// What it is called.
    pub(crate) title: Text,
    /// What else finds it.
    words: Vec<Text>,
    /// Whether it is there, if the computer or another setting says so.
    there: Option<fn(&Store) -> bool>,
}

impl Listed {
    /// Whether it shows.
    pub(crate) fn is_there(&self, store: &Store) -> bool {
        self.there.is_none_or(|there| there(store))
    }
}

/// The settings of `page`, from the top, and what else finds the page.
///
/// The words of a heading go to the first setting under it, to which it leads
/// here too. What is called what the page is called is the page, and its
/// words are the page's. Of two that are called the same the first is listed,
/// with the words of both: the second is the same thing with more to set.
pub(crate) fn listed(page: &Page) -> (Vec<Listed>, Vec<Text>) {
    let (mut all, mut of_page) = (Vec::<Listed>::new(), vec![(page.words)()]);
    let called = read(&(page.title)());
    let mut heading: Option<Text> = None;
    for row in (page.rows)() {
        if let Some(words) = row.heading() {
            of_page.extend(heading.replace(words.clone()));
            continue;
        }
        let Some(its_row) = row.name() else { continue };
        for Single { name, title, mut words, there, is_box } in row.singles() {
            words.extend(heading.take());
            let its = read(&title);
            if its == called {
                of_page.append(&mut words);
            } else if let Some(had) = all.iter_mut().find(|had| read(&had.title) == its) {
                had.words.append(&mut words);
            } else {
                let id = name.replace(['.', '_'], "-");
                let in_box = is_box.then_some(name);
                all.push(Listed { id, row: its_row, in_box, title, words, there });
            }
        }
    }
    of_page.extend(heading);
    (all, of_page)
}

/// `text` as the list has it: without the marks around what is filled in.
fn plain(text: &Text) -> String {
    read(text).replace(['\u{2068}', '\u{2069}'], "")
}

/// The list for the desktop's search, as `search.json` has it.
#[must_use]
pub fn list() -> String {
    // What is called `title` is found by that already.
    let said = |title: &str, words: &[Text]| {
        let mut had: Vec<String> = Vec::new();
        for words in words.iter().map(plain) {
            if words != title && !had.contains(&words) {
                had.push(words);
            }
        }
        had
    };
    let row = |its: &Listed| {
        let title = plain(&its.title);
        json!({ "id": its.id, "words": said(&title, &its.words), "title": title })
    };
    let page = |page: &Page| {
        let (rows, words) = listed(page);
        let (title, group) = (plain(&(page.title)()), plain(&page.group.title()));
        // A page that is a group by itself is one of Settings'.
        let group = if group == title { plain(&t!("app-name")) } else { group };
        json!({
            "id": page.id,
            "words": said(&title, &words),
            "title": title,
            "group": group,
            "rows": rows.iter().map(row).collect::<Vec<_>>(),
        })
    };
    format!("{:#}\n", serde_json::Value::from_iter(PAGES.iter().map(page)))
}
