// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu's search: over the apps and their tasks, the open
//! windows, the pages of Settings, the session's actions and sums. The files
//! come from elsewhere, a moment later
//! ([`found`](crate::files::found)), and join what is found here
//! ([`Results::with_files`]).
//!
//! Every word typed must match, in any order: at the start of a word of the
//! name, of a keyword or as initials; failing that anywhere in a word; and
//! failing that, for a word of four letters or more, with one letter missing
//! or swapped with its neighbor, or from five on wrong. Results come by the kind of match,
//! then by how often the person opened them after typing that text, what is
//! called just that before the rest, by how often and how lately at all, apps
//! before windows before actions, by name and by ID, so that the order is the
//! same each time. A page of Settings is
//! never the best match while an app matches as well as it does, and one that
//! has the words in its title comes before one that has them on it.
//!
//! [`Index`] folds each app's words once, when the list of apps changes, so
//! that a typed letter costs little.

mod sum;

use std::cmp::Ordering;
use std::ops::Range;

use crate::apps::Apps;
use crate::files::{self, ATLAS};
use crate::settings_pages::Page;
use crate::text::Language;
use crate::usage::{Score, Usage};

pub use sum::sum;

/// The most characters of a query and of a window's title that are read.
const QUERY_MOST: usize = 200;
const TITLE_MOST: usize = 200;

/// The most words of a query that are matched: nobody types more, and each
/// is looked for in every app.
const WORDS_MOST: usize = 16;

/// The most open windows that are searched, far more than a taskbar holds.
const WINDOWS_MOST: usize = 256;

/// The shortest word that may have a letter missing or swapped; one that is
/// longer may also have a letter wrong.
const NEAR_LEAST: usize = 4;

/// What the session can be asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Lock the screen.
    Lock,
    /// Lock, and let another person sign in.
    SwitchUser,
    /// End the session.
    SignOut,
    /// Put the machine to sleep.
    Sleep,
    /// Start the machine again.
    Restart,
    /// Turn the machine off.
    ShutDown,
    /// Turn the dark theme on or off.
    DarkTheme,
    /// Turn do not disturb on or off.
    DoNotDisturb,
    /// Open the Run box.
    Run,
}

impl Action {
    /// Every action.
    pub const ALL: [Action; 9] = [
        Action::Lock,
        Action::SwitchUser,
        Action::SignOut,
        Action::Sleep,
        Action::Restart,
        Action::ShutDown,
        Action::DarkTheme,
        Action::DoNotDisturb,
        Action::Run,
    ];

    /// The ID that [`Usage`] counts it by.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Action::Lock => "action:lock",
            Action::SwitchUser => "action:switch-user",
            Action::SignOut => "action:sign-out",
            Action::Sleep => "action:sleep",
            Action::Restart => "action:restart",
            Action::ShutDown => "action:shut-down",
            Action::DarkTheme => "action:dark-theme",
            Action::DoNotDisturb => "action:do-not-disturb",
            Action::Run => "action:run",
        }
    }

    /// What it is called.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Action::Lock => "Lock",
            Action::SwitchUser => "Switch user",
            Action::SignOut => "Sign out",
            Action::Sleep => "Sleep",
            Action::Restart => "Restart",
            Action::ShutDown => "Shut down",
            Action::DarkTheme => "Dark theme",
            Action::DoNotDisturb => "Do not disturb",
            Action::Run => "Run",
        }
    }

    /// The words it is found by besides its name.
    #[must_use]
    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Action::Lock => &["screen"],
            Action::SwitchUser => &["account", "change person"],
            Action::SignOut => &["log out", "logoff"],
            Action::Sleep => &["suspend", "standby"],
            Action::Restart => &["reboot"],
            Action::ShutDown => &["power off", "turn off"],
            Action::DarkTheme => &["light", "night", "appearance", "colors"],
            Action::DoNotDisturb => &["quiet", "mute notifications", "focus"],
            Action::Run => &["command", "execute", "program"],
        }
    }
}

/// An open window, as far as a search needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The number the caller knows it by.
    pub id: u64,
    /// Its title.
    pub title: String,
    /// The name of its app.
    pub app: String,
}

/// What a result opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The app with this ID.
    App(String),
    /// A task of an app.
    Task {
        /// The app's ID.
        app: String,
        /// The task's ID.
        task: String,
    },
    /// The window with this number.
    Window(u64),
    /// Something the session does.
    Action(Action),
    /// The page of Settings with this ID.
    Setting(String),
    /// The file or folder at this path.
    File(String),
    /// Every file that this finds, in Atlas.
    AllFiles(String),
    /// A sum, with what it comes to, which Enter copies.
    Sum(String),
    /// The typed text as a command, offered where nothing is found.
    Run(String),
}

/// How well a result matches, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Each word starts a word of it, or its initials.
    Start,
    /// Each word is somewhere in a word of it.
    Inside,
    /// A word has a letter wrong, missing or swapped.
    Near,
}

/// One result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// What it opens.
    pub target: Target,
    /// What it is called.
    pub name: String,
    /// How well it matches.
    pub kind: Kind,
    /// The bytes of `name` that matched, in order and apart.
    pub matched: Vec<Range<usize>>,
}

/// The results of a search, by group. The best is in none of the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// The best match.
    pub best: Option<Hit>,
    /// Apps and their tasks.
    pub apps: Vec<Hit>,
    /// Open windows.
    pub windows: Vec<Hit>,
    /// Session actions.
    pub actions: Vec<Hit>,
    /// Files and folders.
    pub files: Vec<Hit>,
    /// The way to all the files that were found.
    pub all_files: Option<Hit>,
    /// Pages of Settings.
    pub settings: Vec<Hit>,
    /// What the text comes to, when it is a sum: a view shows it first.
    pub sum: Option<Hit>,
}

impl Results {
    /// These with `files` among them, the best first. The first of them is
    /// the best match of all if its name matches better than whatever else is
    /// called: an app comes before a file that matches as well. `everywhere`
    /// is what Atlas is to look for to show every file.
    #[must_use]
    pub fn with_files(mut self, mut files: Vec<Hit>, everywhere: Option<&str>) -> Results {
        let leads = |file: &Hit| {
            let is_better = |best: &Hit| {
                // A page that only has the words on it is not what is typed.
                let is_on_a_page =
                    matches!(best.target, Target::Setting(_)) && best.matched.is_empty();
                file.kind < best.kind || is_on_a_page && file.kind == best.kind
            };
            file.kind != Kind::Near && self.best.as_ref().is_none_or(is_better)
        };
        if files.first().is_some_and(leads) {
            let file = files.remove(0);
            if let Some(before) = self.best.replace(file)
                && let Some(group) = self.group_of(&before.target)
            {
                group.insert(0, before);
            }
        }
        self.files = files;
        self.all_files = everywhere.map(|typed| Hit {
            target: Target::AllFiles(typed.to_owned()),
            name: typed.to_owned(),
            kind: Kind::Start,
            matched: Vec::new(),
        });
        self
    }

    /// The group that `target` is listed in.
    fn group_of(&mut self, target: &Target) -> Option<&mut Vec<Hit>> {
        match target {
            Target::App(_) | Target::Task { .. } => Some(&mut self.apps),
            Target::Window(_) => Some(&mut self.windows),
            Target::Action(_) => Some(&mut self.actions),
            Target::Setting(_) => Some(&mut self.settings),
            Target::File(_) => Some(&mut self.files),
            Target::Sum(_) | Target::AllFiles(_) | Target::Run(_) => None,
        }
    }
}

/// A text as it is searched.
#[derive(Debug, Default)]
struct Phrase {
    /// Its letters and digits, folded, and the spaces between as they are.
    letters: Vec<char>,
    /// For each letter, the bytes of the text it came from.
    from: Vec<Range<usize>>,
    /// The words, as ranges of `letters`.
    words: Vec<Range<usize>>,
}

impl Phrase {
    fn new(text: &str, language: &Language) -> Phrase {
        let mut phrase = Phrase::default();
        for (at, letter) in text.char_indices() {
            let source = at..at + letter.len_utf8();
            let before = phrase.letters.len();
            language.fold(letter, &mut |folded| {
                phrase.letters.push(folded);
                phrase.from.push(source.clone());
            });
            // A mark that folds away is shown with the letter it is on.
            if phrase.letters.len() == before
                && let Some(last) = phrase.from.last_mut()
                && last.end == at
            {
                last.end = source.end;
            }
        }
        let mut start = None;
        for (at, letter) in phrase.letters.iter().chain([&' ']).enumerate() {
            match (letter.is_alphanumeric(), start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    phrase.words.push(from..at);
                    start = None;
                }
                _ => {}
            }
        }
        phrase
    }

    fn word(&self, word: &Range<usize>) -> &[char] {
        &self.letters[word.clone()]
    }

    /// The letters that `typed` matches as `kind`, if it does.
    fn find(&self, typed: &[char], kind: Kind) -> Option<Vec<usize>> {
        let n = typed.len();
        match kind {
            Kind::Start => {
                if let Some(word) = self.words.iter().find(|w| self.word(w).starts_with(typed)) {
                    return Some((word.start..word.start + n).collect());
                }
                // As initials: "sm" is System monitor.
                if n < 2 {
                    return None;
                }
                let run = self.words.windows(n).find(|run| {
                    run.iter().zip(typed).all(|(word, &letter)| self.letters[word.start] == letter)
                })?;
                Some(run.iter().map(|word| word.start).collect())
            }
            Kind::Inside => self.words.iter().find_map(|word| {
                let at = self.word(word).windows(n).position(|part| part == typed)?;
                Some((word.start + at..word.start + at + n).collect())
            }),
            Kind::Near if n >= NEAR_LEAST => self.words.iter().find_map(|word| {
                let length = near(typed, self.word(word))?;
                Some((word.start..word.start + length).collect())
            }),
            Kind::Near => None,
        }
    }
}

/// How many letters at the start of `word` are `typed` with one letter
/// wrong, missing or swapped with the next.
fn near(typed: &[char], word: &[char]) -> Option<usize> {
    let n = typed.len();
    let differ = typed.iter().zip(word).position(|(a, b)| a != b);
    if let (Some(at), true) = (differ, word.len() >= n) {
        let rest = at + 1..n;
        // In a short word one other letter makes another word: "lake" is not
        // meant where "late" is found.
        let wrong = n > NEAR_LEAST && typed[rest.clone()] == word[rest];
        let swapped = at + 1 < n
            && typed[at] == word[at + 1]
            && typed[at + 1] == word[at]
            && typed[at + 2..] == word[at + 2..n];
        if wrong || swapped {
            return Some(n);
        }
    }
    // A letter of the word was left out.
    let at = differ.unwrap_or(n);
    (word.len() > n && typed[at..] == word[at + 1..=n]).then_some(n + 1)
}

/// Something that can be found, with its words.
#[derive(Debug)]
struct Entry {
    target: Target,
    /// The ID its use is counted by; a task counts as its app.
    id: String,
    name: String,
    sort_key: Vec<u8>,
    phrase: Phrase,
    /// Its keywords, and for a task or a window its app's name.
    more: Vec<Phrase>,
}

impl Entry {
    fn new<'a>(
        target: Target,
        id: &str,
        name: &str,
        more: impl IntoIterator<Item = &'a str>,
        language: &Language,
    ) -> Entry {
        let name: String = name.chars().take(TITLE_MOST).collect();
        Entry {
            target,
            id: id.to_owned(),
            sort_key: language.sort_key(&name),
            phrase: Phrase::new(&name, language),
            more: more.into_iter().map(|text| Phrase::new(text, language)).collect(),
            name,
        }
    }

    /// The place of its group: apps, then windows, then actions.
    fn group(&self) -> u8 {
        match self.target {
            Target::App(_) | Target::Task { .. } | Target::Sum(_) | Target::Run(_) => 0,
            Target::Window(_) => 1,
            Target::Action(_) => 2,
            Target::Setting(_) => 3,
            // Files are found and put in order elsewhere.
            Target::File(_) | Target::AllFiles(_) => 4,
        }
    }

    /// Whether its name is `typed` and no more.
    fn is_called(&self, typed: &[Vec<char>]) -> bool {
        self.phrase.words.iter().map(|word| self.phrase.word(word)).eq(typed.iter())
    }

    /// How well every word of `typed` matches, and which letters of the
    /// name.
    fn matched(&self, typed: &[Vec<char>]) -> Option<(Kind, Vec<usize>)> {
        let mut worst = Kind::Start;
        let mut letters = Vec::new();
        let mut named = false;
        for word in typed {
            let (kind, found) =
                [Kind::Start, Kind::Inside, Kind::Near].into_iter().find_map(|kind| {
                    if let Some(found) = self.phrase.find(word, kind) {
                        return Some((kind, Some(found)));
                    }
                    self.more.iter().any(|p| p.find(word, kind).is_some()).then_some((kind, None))
                })?;
            worst = worst.max(kind);
            named |= found.is_some();
            letters.extend(found.into_iter().flatten());
        }
        // A task that matches by its app's words alone is the app.
        if matches!(self.target, Target::Task { .. }) && !named {
            return None;
        }
        Some((worst, letters))
    }

    /// The bytes of the name that `letters` came from.
    fn bytes_of(&self, letters: &[usize]) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> =
            letters.iter().map(|&at| self.phrase.from[at].clone()).collect();
        ranges.sort_by_key(|range| range.start);
        let mut joined: Vec<Range<usize>> = Vec::new();
        for range in ranges {
            match joined.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => joined.push(range),
            }
        }
        joined
    }
}

/// A match on its way into the order.
struct Found<'a> {
    kind: Kind,
    score: Score,
    /// Whether its name is what was typed and no more.
    whole: bool,
    entry: &'a Entry,
    letters: Vec<usize>,
}

impl Found<'_> {
    /// Whether it is a page of Settings that has the words on it and not in
    /// its title. A page that names what others are for has many of theirs.
    fn is_on_a_page(&self) -> bool {
        matches!(self.entry.target, Target::Setting(_)) && self.letters.is_empty()
    }

    fn order(&self, other: &Self) -> Ordering {
        self.kind
            .cmp(&other.kind)
            .then_with(|| other.score.typed.cmp(&self.score.typed))
            .then_with(|| other.whole.cmp(&self.whole))
            .then_with(|| self.is_on_a_page().cmp(&other.is_on_a_page()))
            .then_with(|| other.score.weight.total_cmp(&self.score.weight))
            // A window is often found by its app's name alone, where the
            // app is what was asked for.
            .then_with(|| self.entry.group().cmp(&other.entry.group()))
            .then_with(|| self.entry.sort_key.cmp(&other.entry.sort_key))
            .then_with(|| self.entry.id.cmp(&other.entry.id))
            .then_with(|| self.entry.name.cmp(&other.entry.name))
    }

    fn hit(&self) -> Hit {
        Hit {
            target: self.entry.target.clone(),
            name: self.entry.name.clone(),
            kind: self.kind,
            matched: self.entry.bytes_of(&self.letters),
        }
    }
}

/// What can be found, prepared for searching.
#[derive(Debug)]
pub struct Index {
    language: Language,
    apps: Vec<Entry>,
    actions: Vec<Entry>,
    pages: Vec<Entry>,
}

impl Index {
    /// The listed apps of `apps`, their tasks and the session's actions.
    #[must_use]
    pub fn new(apps: &Apps, language: &Language) -> Index {
        let actions = Action::ALL
            .into_iter()
            .map(|a| {
                let keywords = a.keywords().iter().copied();
                Entry::new(Target::Action(a), a.id(), a.name(), keywords, language)
            })
            .collect();
        let language = language.clone();
        let mut index = Index { language, apps: Vec::new(), actions, pages: Vec::new() };
        index.set_apps(apps);
        index
    }

    /// The apps are `apps`, each with its tasks that need no folder.
    pub fn set_apps(&mut self, apps: &Apps) {
        let language = &self.language;
        self.apps.clear();
        for app in apps.listed() {
            let l = &app.launcher;
            let keywords = || l.keywords.iter().map(String::as_str);
            let target = Target::App(l.id.clone());
            self.apps.push(Entry::new(target, &l.id, &l.name, keywords(), language));
            let is_whole = |task: &str| l.id != ATLAS || !files::is_about_a_folder(task);
            for task in l.tasks.iter().filter(|task| is_whole(&task.id)) {
                let target = Target::Task { app: l.id.clone(), task: task.id.clone() };
                let more = [l.name.as_str()].into_iter().chain(keywords());
                self.apps.push(Entry::new(target, &l.id, &task.name, more, language));
            }
        }
    }

    /// The pages of Settings are `pages`. Each word of a page stands alone,
    /// so that no run of them reads as initials.
    pub fn set_pages(&mut self, pages: &[Page]) {
        self.pages = pages
            .iter()
            .map(|page| {
                let id = format!("setting:{}", page.id);
                let words = page.words.iter().map(String::as_str);
                let target = Target::Setting(page.id.clone());
                Entry::new(target, &id, &page.title, words, &self.language)
            })
            .collect();
    }

    fn words(&self, query: &str) -> Vec<Vec<char>> {
        let query: String = query.chars().take(QUERY_MOST).collect();
        let phrase = Phrase::new(&query, &self.language);
        phrase.words.iter().take(WORDS_MOST).map(|w| phrase.word(w).to_vec()).collect()
    }

    /// `query` as [`Usage`] remembers it: its words, folded.
    #[must_use]
    pub fn typed(&self, query: &str) -> String {
        let words: Vec<String> = self.words(query).iter().map(|w| w.iter().collect()).collect();
        words.join(" ")
    }

    /// The results for `query` at `now`, in seconds since 1970. `decimal` is
    /// the point or comma of the person's numbers. An empty query finds
    /// nothing.
    #[must_use]
    pub fn search(
        &self,
        query: &str,
        windows: &[Window],
        usage: &Usage,
        now: u64,
        decimal: char,
    ) -> Results {
        let typed = self.words(query);
        let text = self.typed(query);
        let windows: Vec<Entry> = windows
            .iter()
            .take(if typed.is_empty() { 0 } else { WINDOWS_MOST })
            .map(|w| {
                let app = [w.app.as_str()];
                Entry::new(Target::Window(w.id), "", &w.title, app, &self.language)
            })
            .collect();
        let found = |entries| Self::found(entries, &typed, &text, usage, now);
        let (apps, windows, actions) = (found(&self.apps), found(&windows), found(&self.actions));
        let pages = found(&self.pages);
        let sum = sum(query, decimal).map(|value| Hit {
            target: Target::Sum(value.clone()),
            name: value,
            kind: Kind::Start,
            matched: Vec::new(),
        });
        // The first of the groups' firsts.
        let best = [&apps, &windows, &actions]
            .into_iter()
            .filter_map(|group| group.first())
            .min_by(|a, b| a.order(b));
        let page = pages.first().filter(|page| {
            apps.first().is_none_or(|app| app.kind > page.kind)
                && best.is_none_or(|best| page.order(best).is_lt())
        });
        let best = page.or(best);
        let rest = |group: &[Found<'_>]| {
            group
                .iter()
                .filter(|f| !best.is_some_and(|best| std::ptr::eq(best, *f)))
                .map(Found::hit)
                .collect()
        };
        let mut results = Results { best: best.map(Found::hit), sum, ..Results::default() };
        results.apps = rest(&apps);
        results.windows = rest(&windows);
        results.actions = rest(&actions);
        results.settings = rest(&pages);
        results
    }

    /// The entries that match, in order.
    fn found<'a>(
        entries: &'a [Entry],
        typed: &[Vec<char>],
        text: &str,
        usage: &Usage,
        now: u64,
    ) -> Vec<Found<'a>> {
        if typed.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<Found<'a>> = entries
            .iter()
            .filter_map(|entry| {
                let (kind, letters) = entry.matched(typed)?;
                let score = usage.score(&entry.id, text, now);
                Some(Found { kind, score, whole: entry.is_called(typed), entry, letters })
            })
            .collect();
        found.sort_by(Found::order);
        found
    }
}

#[cfg(test)]
mod tests;
