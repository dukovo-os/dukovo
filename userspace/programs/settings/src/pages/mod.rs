// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages. Each is one file with one [`Page`], and is in [`PAGES`], the
//! one table from which come the tree, the path, what a search finds,
//! `settings --list` and what "Put this page back" puts back.
//!
//! To write a page: a file here with `pub(super) const PAGE: Page`, whose
//! rows are made by the functions of [`rows`](crate::rows); its words in
//! `i18n/en-US/settings.ftl`; `mod` and its place in [`PAGES`] below; its
//! line in settings(1); and the list for the desktop's search, which
//! `settings --search-list` prints for `search.json`. The tests of this
//! module hold it to all of that.

use std::fmt;
use std::sync::Arc;

use dukui::{Text, t};
use serde_json::Value;

use crate::ai::Setting;
use crate::key::{Files, Key};
use crate::rows::Row;
use crate::store::Store;

pub(crate) mod accessibility;
mod added;
pub(crate) mod ai_assistants;
mod atlas;
mod clipboard;
mod colors;
mod date_time;
mod defaults;
mod desktop;
mod developers;
mod display;
mod documents;
mod drives;
mod folders;
pub(crate) mod home;
pub(crate) mod installed;
mod keyboard;
mod layouts;
mod lock;
mod mouse;
mod notifications;
mod overview;
mod permissions;
mod power;
mod screen_capture;
mod search;
mod security_check;
pub(crate) mod services;
mod shared;
mod shortcuts;
mod startup;
mod storage;
mod super_menu;
mod taskbar;
mod wallpaper;

/// Every page, in the order of the tree: those of a group together.
pub const PAGES: &[Page] = &[
    home::PAGE,
    display::PAGE,
    notifications::PAGE,
    clipboard::PAGE,
    power::PAGE,
    storage::PAGE,
    developers::PAGE,
    wallpaper::PAGE,
    colors::PAGE,
    desktop::PAGE,
    taskbar::PAGE,
    super_menu::PAGE,
    layouts::PAGE,
    mouse::PAGE,
    keyboard::PAGE,
    shortcuts::PAGE,
    drives::PAGE,
    shared::PAGE,
    atlas::PAGE,
    installed::PAGE,
    defaults::PAGE,
    documents::PAGE,
    startup::PAGE,
    added::PAGE,
    screen_capture::PAGE,
    search::PAGE,
    date_time::PAGE,
    overview::PAGE,
    permissions::PAGE,
    ai_assistants::PAGE,
    security_check::PAGE,
    accessibility::PAGE,
];

/// What the pages are grouped by in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// What needs the person and what was changed, a page of its own.
    Home,
    /// The screens, what the system says, and when it rests.
    System,
    /// What the desktop looks like.
    Personalize,
    /// What the person moves and types with.
    Devices,
    /// Other computers.
    Network,
    /// The programs.
    Apps,
    /// Finding files, a page of its own.
    Search,
    /// The clock and the calendar, a page of its own.
    DateAndTime,
    /// What may see and do what.
    Privacy,
    /// Seeing, hearing and moving with less, a page of its own.
    Accessibility,
}

impl Group {
    /// The groups, in the order of the tree. One without a page does not
    /// show.
    pub const ALL: [Group; 10] = [
        Group::Home,
        Group::System,
        Group::Personalize,
        Group::Devices,
        Group::Network,
        Group::Apps,
        Group::Search,
        Group::DateAndTime,
        Group::Privacy,
        Group::Accessibility,
    ];

    /// Its name in the tree and the path.
    #[must_use]
    pub fn title(self) -> Text {
        match self {
            Group::Home => t!("page-home"),
            Group::System => t!("group-system"),
            Group::Personalize => t!("group-personalize"),
            Group::Devices => t!("group-devices"),
            Group::Network => t!("group-network"),
            Group::Apps => t!("group-apps"),
            Group::Search => t!("group-search"),
            Group::DateAndTime => t!("group-date-and-time"),
            Group::Privacy => t!("group-privacy"),
            Group::Accessibility => t!("group-accessibility"),
        }
    }

    /// The name of its icon.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Group::Home => "go-home",
            Group::System => "computer",
            Group::Personalize => "image-x-generic",
            Group::Devices => "input-mouse",
            Group::Network => "network-workgroup",
            Group::Apps => "software-store",
            Group::Search => "edit-find",
            Group::DateAndTime => "clock",
            Group::Privacy => "shield",
            Group::Accessibility => "accessibility",
        }
    }

    /// Whether it is one page, which stands in the tree by itself.
    #[must_use]
    pub fn is_page(self) -> bool {
        matches!(self, Group::Home | Group::Search | Group::DateAndTime | Group::Accessibility)
    }
}

/// What [`Page::stays`] is.
pub type Stays = fn(Key, &Value, &Value, Option<&[String]>) -> Option<Value>;

/// A page.
#[derive(Clone, Copy)]
pub struct Page {
    /// What `settings PAGE` names it by.
    pub id: &'static str,
    /// Its group in the tree.
    pub group: Group,
    /// Its name.
    pub title: fn() -> Text,
    /// What else finds it, with spaces between: what others call it, and
    /// what is on it.
    pub words: fn() -> Text,
    /// Its rows, from the top.
    pub rows: fn() -> Vec<Row>,
    /// Keys that the person made something with on the desktop, such as
    /// pins. Putting the page back leaves them, unless a box is ticked.
    pub pins: &'static [Key],
    /// What a key is to have where the person's value holds something they
    /// made themselves, which putting the page back leaves: given the key
    /// as built and the person's value, in that order, and the names of the
    /// screens that are plugged in, if they are known. None where nothing of
    /// theirs is in it.
    pub stays: Stays,
    /// What of the page no settings file holds, which putting it back puts
    /// back too.
    pub elsewhere: Option<Elsewhere>,
    /// Which place of its own some words name, as the window goes back to it:
    /// an app of Installed apps. None for words that name none.
    pub spot: fn(&str) -> Option<String>,
    /// What the steps to one of these places are called, below the page.
    pub steps: fn(&Store, &str) -> Vec<Text>,
    /// Whether its first row is the whole page, from edge to edge, with its
    /// title and what scrolls in it.
    pub whole: bool,
    /// Whether a line under it says that changes show at once.
    pub footed: bool,
}

/// What undoes what another program put back, and why it did not do all.
pub type PutBack = (Option<Undoes>, Option<Text>);

/// What of a page another program keeps.
#[derive(Clone, Copy)]
pub struct Elsewhere {
    /// Whether some of it is what the person made, which stays unless they
    /// tick a box: whether that is put back too is asked first.
    pub asks: bool,
    /// Puts it back at the programs of `Files`, with what the person made if
    /// the box is ticked, and gives what undoes it.
    pub put_back: fn(&Files, bool) -> PutBack,
}

/// What undoes a change that was made at another program.
#[derive(Clone)]
pub struct Undoes(Arc<dyn Fn() -> Result<(), Text> + Send + Sync>);

impl Undoes {
    /// What `undo` does, which waits for the other program.
    #[must_use]
    pub fn by(undo: impl Fn() -> Result<(), Text> + Send + Sync + 'static) -> Undoes {
        Undoes(Arc::new(undo))
    }

    /// Undoes it.
    ///
    /// # Errors
    ///
    /// Why the other program did not.
    pub fn undo(&self) -> Result<(), Text> {
        (self.0)()
    }
}

impl PartialEq for Undoes {
    fn eq(&self, other: &Undoes) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Undoes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Undoes")
    }
}

impl Page {
    /// What a page has that says nothing else of it: for
    /// `Page { id: .., .., ..Page::PLAIN }`.
    pub const PLAIN: Page = Page {
        id: "",
        group: Group::System,
        title: || Text::verbatim(""),
        words: || Text::verbatim(""),
        rows: Vec::new,
        pins: &[],
        stays: |_, _, _, _| None,
        elsewhere: None,
        spot: |_| None,
        steps: |_, _| Vec::new(),
        whole: false,
        footed: true,
    };

    /// The page that `settings id` opens.
    #[must_use]
    pub fn named(id: &str) -> Option<&'static Page> {
        PAGES.iter().find(|page| page.id == id)
    }

    /// The keys whose home this page is: those of its rows that no page
    /// before it has. Putting the page back puts these back.
    #[must_use]
    pub fn home_keys(&self) -> Vec<Key> {
        let before = PAGES.iter().take_while(|page| page.id != self.id);
        let theirs: Vec<Key> = before.flat_map(Page::keys).collect();
        self.keys().into_iter().filter(|key| !theirs.contains(key)).collect()
    }

    /// The settings of its rows, each with the heading over it.
    #[must_use]
    pub fn settings(&self) -> Vec<Setting> {
        let (mut heading, mut all) = (None, Vec::new());
        for row in (self.rows)() {
            heading = row.heading().cloned().or(heading);
            let its = row.settings(self.id).into_iter();
            all.extend(its.map(|its| Setting { heading: heading.clone(), ..its }));
        }
        all
    }

    /// The keys that its rows change.
    #[must_use]
    pub fn keys(&self) -> Vec<Key> {
        (self.rows)().iter().flat_map(Row::keys).collect()
    }
}

#[cfg(test)]
mod tests;
