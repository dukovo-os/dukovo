// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu's search: over the apps and their tasks, the open
//! windows, the pages of Settings and the rows on them, the session's actions
//! and sums. The files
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
//! same each time.
//!
//! What is found of Settings is in the order that its own search has: first
//! what is called by the words, then what has all of them in one of its
//! sentences, and last what has them here and there; in each the pages before
//! the rows, and the rows from the first page to the last. A row is looked for
//! once a word of three letters is typed that does not begin "settings", which
//! asks for the app. None of it is the best match while an app matches as well
//! as it does.
//!
//! [`Index`] folds each app's words once, when the list of apps changes, so
//! that a typed letter costs little.

mod sum;

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Range;

use crate::apps::Apps;
use crate::files::{self, ATLAS};
use crate::settings_pages::{Page, Row, page_and_row, row_id};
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

/// The fewest letters of a word that finds a row of Settings: fewer begin a
/// word of nearly every row.
const ROW_LEAST: usize = 3;

/// The word that asks for the app of that name, on its way there too, and not
/// for the rows that have it on them.
const SETTINGS: &str = "settings";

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
    /// The page of Settings with this ID, or a row of one
    /// ([`row_id`]).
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

impl Kind {
    /// Every kind, the best first.
    const ALL: [Kind; 3] = [Kind::Start, Kind::Inside, Kind::Near];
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
    /// Pages of Settings and their rows.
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
                // A page that only has the words on it is not what is typed, nor
                // is a row.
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
    /// Whether the first letters of its words are found as initials.
    has_initials: bool,
}

impl Phrase {
    fn new(text: &str, language: &Language) -> Phrase {
        let mut phrase = Phrase { has_initials: true, ..Phrase::default() };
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

    /// A sentence that finds a page or a row of Settings: words that happen to
    /// stand in a row there are no initials.
    fn sentence(text: &str, language: &Language) -> Phrase {
        Phrase { has_initials: false, ..Phrase::new(text, language) }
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
                if n < 2 || !self.has_initials {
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

/// Where the words are of what was found of Settings, the nearest first.
/// Everything else is as near as can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Where {
    /// It is called by them.
    Name,
    /// One of its sentences has all of them.
    Sentence,
    /// They are here and there, or on the rows of a page.
    Apart,
}

/// Something that can be found, with its words.
#[derive(Debug)]
struct Entry {
    target: Target,
    /// The ID its use is counted by; a task counts as its app.
    id: String,
    name: String,
    /// Its place among those of its group that match alike.
    sort_key: Vec<u8>,
    phrase: Phrase,
    /// Its keywords, for a task or a window its app's name, and for what is of
    /// Settings its sentences.
    more: Vec<Phrase>,
    /// For a page of Settings, every word of its rows.
    on_rows: Phrase,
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
            on_rows: Phrase::default(),
            name,
        }
    }

    /// The page of Settings `page`, or its row `row`, which stands as number
    /// `at` of all.
    fn of_settings(page: &Page, row: Option<(usize, &Row)>, language: &Language) -> Entry {
        let sentences = |words: &[String]| -> Vec<Phrase> {
            words.iter().map(|words| Phrase::sentence(words, language)).collect()
        };
        let (id, name, words) = match row {
            Some((_, row)) => (row_id(&page.id, &row.id), &row.title, &row.words),
            None => (page.id.clone(), &page.title, &page.words),
        };
        let counted_by = format!("setting:{id}");
        let mut entry = Entry::new(Target::Setting(id), &counted_by, name, [], language);
        entry.more = sentences(words);
        match row {
            Some((at, _)) => entry.sort_key = at.to_be_bytes().to_vec(),
            None => entry.on_rows = words_on(page, language),
        }
        entry
    }

    /// The place of its group: apps, then windows, then actions, then the
    /// pages of Settings and their rows.
    fn group(&self) -> u8 {
        match self.target {
            Target::App(_) | Target::Task { .. } | Target::Sum(_) | Target::Run(_) => 0,
            Target::Window(_) => 1,
            Target::Action(_) => 2,
            Target::Setting(_) if self.is_a_row() => 4,
            Target::Setting(_) => 3,
            // Files are found and put in order elsewhere.
            Target::File(_) | Target::AllFiles(_) => 5,
        }
    }

    /// Whether it is a row of a page of Settings.
    fn is_a_row(&self) -> bool {
        matches!(&self.target, Target::Setting(id) if page_and_row(id).1.is_some())
    }

    /// Whether its name is `typed` and no more.
    fn is_called(&self, typed: &[Vec<char>]) -> bool {
        self.phrase.words.iter().map(|word| self.phrase.word(word)).eq(typed.iter())
    }

    /// How well every word of `typed` matches, and which letters of the
    /// name.
    fn matched(&self, typed: &[Vec<char>]) -> Option<(Kind, Vec<usize>)> {
        let more = || self.more.iter().chain([&self.on_rows]);
        let mut worst = Kind::Start;
        let mut letters = Vec::new();
        let mut named = false;
        for word in typed {
            let (kind, found) = Kind::ALL.into_iter().find_map(|kind| {
                if let Some(found) = self.phrase.find(word, kind) {
                    return Some((kind, Some(found)));
                }
                more().any(|p| p.find(word, kind).is_some()).then_some((kind, None))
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

    /// Where every word of `typed` is, which match as `kind` or better.
    fn place(&self, typed: &[Vec<char>], kind: Kind) -> Where {
        let has = |phrase: &Phrase| {
            let kinds = || Kind::ALL.into_iter().filter(|its| *its <= kind);
            typed.iter().all(|word| kinds().any(|its| phrase.find(word, its).is_some()))
        };
        if !matches!(self.target, Target::Setting(_)) || has(&self.phrase) {
            Where::Name
        } else if self.more.iter().any(has) {
            Where::Sentence
        } else {
            Where::Apart
        }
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
    place: Where,
    entry: &'a Entry,
    letters: Vec<usize>,
}

impl Found<'_> {
    fn order(&self, other: &Self) -> Ordering {
        self.kind
            .cmp(&other.kind)
            .then_with(|| other.score.typed.cmp(&self.score.typed))
            .then_with(|| other.whole.cmp(&self.whole))
            // A page that names what others are for has many of their words.
            .then_with(|| self.place.cmp(&other.place))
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
    rows: Vec<Entry>,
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
        let (pages, rows) = (Vec::new(), Vec::new());
        let mut index = Index { language, apps: Vec::new(), actions, pages, rows };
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

    /// The pages of Settings are `pages`, each with its rows.
    pub fn set_pages(&mut self, pages: &[Page]) {
        let language = &self.language;
        self.pages = pages.iter().map(|page| Entry::of_settings(page, None, language)).collect();
        let rows = pages.iter().flat_map(|page| page.rows.iter().map(move |row| (page, row)));
        self.rows = rows
            .enumerate()
            .map(|(at, (page, row))| Entry::of_settings(page, Some((at, row)), language))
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
        let found = |entries, more| Self::found(entries, more, &typed, &text, usage, now);
        let (apps, windows) = (found(&self.apps, &[]), found(&windows, &[]));
        let actions = found(&self.actions, &[]);
        let rows = if finds_rows(&typed) { &self.rows[..] } else { &[] };
        let settings = found(&self.pages, rows);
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
        let setting = settings.first().filter(|setting| {
            apps.first().is_none_or(|app| app.kind > setting.kind)
                && best.is_none_or(|best| setting.order(best).is_lt())
        });
        let best = setting.or(best);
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
        results.settings = rest(&settings);
        results
    }

    /// Those of `entries` and `more` that match, in order.
    fn found<'a>(
        entries: &'a [Entry],
        more: &'a [Entry],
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
            .chain(more)
            .filter_map(|entry| {
                let (kind, letters) = entry.matched(typed)?;
                let score = usage.score(&entry.id, text, now);
                let (whole, place) = (entry.is_called(typed), entry.place(typed, kind));
                Some(Found { kind, score, whole, place, entry, letters })
            })
            .collect();
        found.sort_by(Found::order);
        found
    }
}

/// Whether rows of Settings are looked for by the words `typed`: by those of
/// which one has [`ROW_LEAST`] letters and does not begin [`SETTINGS`].
fn finds_rows(typed: &[Vec<char>]) -> bool {
    let asks_for_the_app = |word: &[char]| {
        word.len() <= SETTINGS.len() && SETTINGS.chars().zip(word).all(|(a, b)| a == *b)
    };
    typed.iter().any(|word| word.len() >= ROW_LEAST && !asks_for_the_app(word))
}

/// The words of the rows of `page`, each once, since what is said there has
/// many in common.
fn words_on(page: &Page, language: &Language) -> Phrase {
    let said = page.rows.iter().flat_map(|row| [&row.title].into_iter().chain(&row.words));
    let mut had = HashSet::new();
    let words = said.flat_map(|said| said.split_whitespace());
    let words: Vec<&str> = words.filter(|word| had.insert(word.to_lowercase())).collect();
    Phrase::sentence(&words.join(" "), language)
}

#[cfg(test)]
mod tests;
