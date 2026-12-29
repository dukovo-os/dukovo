// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window looks for, where, and how far that is.
//!
//! A [`Search`] is what the field over a window and the buttons under it
//! say together. What the buttons say can be typed as well, `kind:picture`,
//! and what is typed shows on them: a press on one takes what was typed of
//! it out of the field, so that the two never say different things.
//!
//! The files themselves are rows of a
//! [`Folder`](crate::list::Folder::search), which asks findd(8) for them.

use std::path::PathBuf;
use std::time::Duration;

use dukui::time::Date;
use dukui::{Text, format, t};
use finding::ask::{Find, Inside, MOST};
use finding::class::Class;
use finding::question::{Field, Kind, Question};
use finding::sizes::Sizes;
use finding::walk::is_far;
use finding::when::{Date as Named, When};
use settings_file::files::Kept;

use crate::names::{self, Units};
use crate::order::{Band, Group};
use crate::places::{Places, Where};

/// The kinds that the button for them offers.
pub const KINDS: [Class; 8] = [
    Class::Folder,
    Class::Document,
    Class::Picture,
    Class::Song,
    Class::Video,
    Class::Text,
    Class::Archive,
    Class::Program,
];

/// The sizes that the button for them offers.
pub const SIZES: [Band; 6] =
    [Band::Empty, Band::Tiny, Band::Small, Band::Medium, Band::Large, Band::Huge];

/// The days that the button for them offers on the day `today`.
#[must_use]
pub fn changes(today: Date) -> [When; 6] {
    let year = |ago: i32| When::read(&(today.year() - ago).to_string());
    let [this, last] = [0, 1].map(|ago| year(ago).unwrap_or(When::Year));
    [When::Today, When::Yesterday, When::Week, When::Month, this, last]
}

/// Where findd(8) is asked, and what an index of all holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finder {
    pub(crate) socket: PathBuf,
    pub(crate) home: String,
}

impl Finder {
    /// The findd of the person with the number `uid`, whose home is `home`.
    #[must_use]
    pub fn of(uid: u32, home: impl Into<String>) -> Finder {
        Finder::at(finding::client::socket(uid), home)
    }

    /// The one that answers at `socket`, for the person whose home is
    /// `home`.
    #[must_use]
    pub fn at(socket: impl Into<PathBuf>, home: impl Into<String>) -> Finder {
        Finder { socket: socket.into(), home: home.into() }
    }
}

/// How far from the folder it began in a search looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Within {
    /// From that folder down.
    #[default]
    Folder,
    /// In the home.
    Home,
    /// On this computer and the drives in it.
    Everywhere,
}

impl Within {
    /// The words of its button.
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Within::Folder => t!("file-kit-search-this-folder"),
            Within::Home => t!("file-kit-search-home"),
            Within::Everywhere => t!("file-kit-search-everywhere"),
        }
    }
}

/// What a window looks for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Search {
    /// What is typed.
    pub typed: String,
    /// The folder the window was at.
    pub folder: String,
    /// How far it looks.
    pub within: Within,
    pub(crate) kind: Option<Class>,
    pub(crate) changed: Option<When>,
    pub(crate) size: Option<Sizes>,
    /// Whether to look for the words inside files.
    pub inside: bool,
    /// Whether to do that where every file has to be read for it, since no
    /// index has them.
    pub reads: bool,
    /// Whether to look at hidden files and folders, too.
    pub hidden: bool,
    /// Drives and other places to look through beside.
    pub also: Vec<String>,
}

impl Search {
    /// A search from the folder `folder` down, in which nothing is typed
    /// yet.
    #[must_use]
    pub fn from(folder: impl Into<String>) -> Search {
        Search {
            typed: String::new(),
            folder: folder.into(),
            within: Within::Folder,
            kind: None,
            changed: None,
            size: None,
            inside: true,
            reads: false,
            hidden: false,
            also: Vec::new(),
        }
    }

    /// The search for the largest files in the folder `folder` and below.
    /// What is under a megabyte takes room only together with others, and
    /// that is seen by the folders.
    #[must_use]
    pub fn for_largest(folder: impl Into<String>) -> Search {
        Search { typed: "size:>1mb".to_owned(), ..Search::from(folder) }
    }

    /// The search that begins at `at`: in the whole home if that is where the
    /// person is, everywhere from a place that is no folder, and else in the
    /// folder alone.
    #[must_use]
    pub fn begun_at(at: &Where, places: &Places) -> Search {
        let home = places.home();
        match at {
            Where::Search(search) => Search::clone(search),
            Where::Folder(path) | Where::Administrator(path) => {
                let within = if path == home { Within::Home } else { Within::Folder };
                Search { within, ..Search::from(path) }
            }
            Where::Earlier(was) => Search::from(was.path()),
            Where::Photos(phone) => Search::from(phone),
            Where::Computer | Where::Trash | Where::Recent | Where::Shared | Where::Network => {
                Search { within: Within::Everywhere, ..Search::from(home) }
            }
        }
    }

    /// The search that is kept as `kept`.
    #[must_use]
    pub fn of_kept(kept: &Kept, home: &str) -> Search {
        let within = match kept.folder.as_deref() {
            None => Within::Everywhere,
            Some(folder) if folder == home => Within::Home,
            Some(_) => Within::Folder,
        };
        Search {
            typed: kept.looks_for.clone(),
            within,
            inside: !kept.names_alone,
            hidden: kept.hidden,
            ..Search::from(kept.folder.as_deref().unwrap_or(home))
        }
    }

    /// The search as it is kept with the name `name`. What the buttons say
    /// is written as it can be typed.
    #[must_use]
    pub fn kept(&self, name: impl Into<String>, home: &str) -> Kept {
        Kept {
            name: name.into(),
            looks_for: self.question().to_string(),
            folder: match self.within {
                Within::Folder => Some(self.folder.clone()),
                Within::Home => Some(home.to_owned()),
                Within::Everywhere => None,
            },
            names_alone: !self.inside,
            hidden: self.hidden,
        }
    }

    /// Whether it looks for anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.question().is_empty()
    }

    /// What is asked for: what is typed, and what the buttons say beside.
    #[must_use]
    pub fn question(&self) -> Question {
        let mut question = Question::read(&self.typed);
        if question.kinds.is_empty() && question.not_kinds.is_empty() {
            question.kinds.extend(self.kind.map(Kind::Class));
        }
        question.changed = question.changed.or(self.changed);
        question.size = question.size.or(self.size);
        question
    }

    /// Looks for files of this kind alone, or of any.
    pub fn set_kind(&mut self, kind: Option<Class>) {
        self.typed = Question::typed_without(&self.typed, Field::Kind);
        self.kind = kind;
    }

    /// Looks for files that were changed then, or at any time.
    pub fn set_changed(&mut self, changed: Option<When>) {
        self.typed = Question::typed_without(&self.typed, Field::Changed);
        self.changed = changed;
    }

    /// Looks for files of about this size, or of any.
    pub fn set_size(&mut self, size: Option<Band>) {
        self.typed = Question::typed_without(&self.typed, Field::Size);
        self.size = size.map(sizes);
    }

    /// What it is called: "tax, in Documents".
    #[must_use]
    pub fn title(&self, places: &Places) -> Text {
        let typed = self.typed.trim();
        match self.place(places) {
            _ if typed.is_empty() => self.address(places),
            Some(place) => t!("file-kit-search-title", typed = typed, place = place),
            None => t!("file-kit-search-title-everywhere", typed = typed),
        }
    }

    /// Where it looks, for the address: "Search in Documents".
    #[must_use]
    pub fn address(&self, places: &Places) -> Text {
        match self.place(places) {
            Some(place) => t!("file-kit-search-in", place = place),
            None => t!("file-kit-search-in-everything"),
        }
    }

    /// The words of the folder it looks in, unless it looks everywhere.
    fn place(&self, places: &Places) -> Option<Text> {
        match self.within {
            Within::Folder => Some(places.words(&self.folder)),
            Within::Home => Some(places.words(places.home())),
            Within::Everywhere => None,
        }
    }

    /// The folders it looks in, of the person whose home is `home`.
    #[must_use]
    pub fn folders(&self, home: &str) -> Vec<String> {
        let first = match self.within {
            Within::Folder => self.folder.as_str(),
            Within::Home => home,
            Within::Everywhere => "/",
        };
        // What is far is left out of the folders around it.
        let is_apart = |path: &&String| !file_work::is_in(path, first) || is_far(path);
        let also = self.also.iter().filter(is_apart).cloned();
        std::iter::once(first.to_owned()).chain(also).collect()
    }

    /// The question to findd for the first `most` files.
    pub(crate) fn find(&self, home: &str, most: u32) -> Find {
        let inside = match (self.inside, self.reads) {
            (false, _) => Inside::No,
            (true, false) => Inside::Index,
            (true, true) => Inside::All,
        };
        let (question, folders) = (self.question(), self.folders(home));
        Find { question, folders, inside, hidden: self.hidden, most }
    }
}

/// What the button for the kind says of `question`; none where any will do.
#[must_use]
pub fn kind_words(question: &Question) -> Option<Text> {
    match (question.kinds.as_slice(), question.not_kinds.as_slice()) {
        ([], []) => None,
        ([Kind::Class(class)], []) => Some(class_words(*class)),
        ([Kind::Ending(ending)], []) => Some(Text::from(format!(".{ending}"))),
        // Several are typed, and are said where they were.
        _ => Some(t!("file-kit-search-kinds-typed")),
    }
}

/// The files of a class, in words.
#[must_use]
pub fn class_words(class: Class) -> Text {
    match class {
        Class::Folder => t!("file-kit-class-folders"),
        Class::Text => t!("file-kit-class-text"),
        Class::Document => t!("file-kit-class-documents"),
        Class::Picture => t!("file-kit-class-pictures"),
        Class::Song => t!("file-kit-class-music"),
        Class::Video => t!("file-kit-class-videos"),
        Class::Archive => t!("file-kit-class-archives"),
        Class::Program => t!("file-kit-class-programs"),
        Class::Other => t!("file-kit-class-other"),
    }
}

/// The days `when`, on the day `today`, in words.
#[must_use]
pub fn when_words(when: When, today: Date) -> Text {
    let day = |named: Named| named_words(named, today);
    match when {
        When::Today => t!("file-kit-today"),
        When::Yesterday => t!("file-kit-yesterday"),
        When::Week => t!("file-kit-search-last-days", days = 7),
        When::Month => t!("file-kit-search-last-days", days = 30),
        When::Year => t!("file-kit-search-last-days", days = 365),
        When::Between(Some(first), Some(last)) if first == last => match first.parts() {
            (year, None, _) if i32::from(year) == today.year() => t!("file-kit-search-this-year"),
            (year, None, _) if i32::from(year) == today.year() - 1 => {
                t!("file-kit-search-last-year")
            }
            _ => day(first),
        },
        When::Between(Some(first), Some(last)) => {
            t!("file-kit-search-from-to", first = day(first), last = day(last))
        }
        When::Between(Some(first), None) => t!("file-kit-search-since", day = day(first)),
        When::Between(None, Some(last)) => t!("file-kit-search-until", day = day(last)),
        // No text is read as this.
        When::Between(None, None) => t!("file-kit-group-all"),
        When::After(date) => t!("file-kit-search-after", day = day(date)),
        When::Before(date) => t!("file-kit-search-before", day = day(date)),
    }
}

/// A day, a month or a year in words that can stand within others.
fn named_words(named: Named, today: Date) -> Text {
    let (year, month, day) = named.parts();
    let first = |month, day| Date::new(year.into(), month, day);
    let words = match (month, day) {
        (None, _) => None,
        (Some(month), None) => first(month, 1).map(format::month_year),
        (Some(month), Some(day)) => first(month, day).map(|day| names::day_alone(day, today)),
    };
    words.unwrap_or_else(|| Text::from(year.to_string()))
}

/// The sizes `sizes` in words.
#[must_use]
pub fn size_words(sizes: Sizes, units: Units) -> Text {
    if let Some(band) = SIZES.into_iter().find(|band| self::sizes(*band) == sizes) {
        return Group::Size(band).words();
    }
    let size = |bytes| names::size(bytes, units);
    match (sizes.least, sizes.most) {
        // What is typed as ">10mb" begins one byte after that.
        (least, u64::MAX) => t!("file-kit-search-over", size = size(least.saturating_sub(1))),
        (0, most) => t!("file-kit-search-up-to", size = size(most)),
        (least, most) => t!("file-kit-search-from-to", first = size(least), last = size(most)),
    }
}

/// The sizes of a group of a list.
fn sizes(band: Band) -> Sizes {
    let (least, most) = band.sizes();
    Sizes { least, most }
}

/// How far a search is, and what there is to say of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Whether that was all.
    pub is_done: bool,
    /// Whether the person ended it before.
    pub is_stopped: bool,
    /// The folder that is looked through file by file, since it is in no
    /// index, and how many files were looked at there.
    pub looking: Option<(String, u64)>,
    /// How many files fit, also those that are not listed.
    pub found: u64,
    /// How long it took.
    pub took: Duration,
    /// The folders that were looked through file by file.
    pub walked: Vec<String>,
    /// The folders of the index that it knows no more of than the names.
    pub by_name: Vec<String>,
    /// How many files of the index are not read yet, and were looked at by
    /// their names alone.
    pub unread: u64,
    /// Whether the index does not have all names yet.
    pub half: bool,
    /// How many folders could not be read, or not to their end.
    pub unlisted: u64,
    /// The path of the first of them.
    pub first_unlisted: Option<String>,
    /// How many files that may have the words in quotes were not read for
    /// them.
    pub unproved: u64,
}

impl Progress {
    /// How far it is, for the foot of the window, which lists `listed`
    /// files. `place` is what a folder is called.
    #[must_use]
    pub fn words(&self, listed: usize, place: impl Fn(&str) -> Text) -> Text {
        if let Some((folder, seen)) = self.looking.as_ref().filter(|_| !self.is_done) {
            return t!("file-kit-search-looking", place = place(folder), seen = *seen);
        }
        if !self.is_done {
            return t!("file-kit-search-begins");
        }
        if self.is_stopped {
            return t!("file-kit-search-stopped", found = listed);
        }
        let took = self.took.as_millis() as u64;
        match listed {
            0 => t!("file-kit-search-nothing"),
            // Fewer may be listed since some were deleted.
            _ if self.found > u64::from(MOST) => {
                t!("file-kit-search-first", listed = listed, found = self.found)
            }
            // What took so long that somebody noticed is no matter of
            // milliseconds.
            _ if took >= 1000 => {
                t!("file-kit-search-found-seconds", found = listed, took = took as f64 / 1000.0)
            }
            _ => t!("file-kit-search-found", found = listed, took = took.max(1)),
        }
    }

    /// What `search` could not know of the files, if there is something.
    #[must_use]
    pub fn note(&self, search: &Search) -> Option<Text> {
        let unread = (self.unread > 0 && search.inside)
            .then(|| t!("file-kit-search-unread", count = self.unread));
        let collected = if self.half { Some(t!("file-kit-search-half")) } else { unread };
        let unlisted = self.first_unlisted.as_deref().map(|folder| {
            let first = Text::data(&names::shown(folder));
            t!("file-kit-search-unlisted", count = self.unlisted, first = first)
        });
        let unproved =
            (self.unproved > 0).then(|| t!("file-kit-search-unproved", count = self.unproved));
        let notes = [collected, unlisted, unproved].into_iter().flatten();
        notes.reduce(|these, next| t!("file-kit-search-and-note", these = these, next = next))
    }

    /// Whether files were looked at by their names alone, which can be read
    /// too if the person wants to wait for it.
    #[must_use]
    pub fn may_read(&self, search: &Search) -> bool {
        let has_words = search.question().wanted().next().is_some();
        let by_name = !self.walked.is_empty() || !self.by_name.is_empty() || search.hidden;
        self.is_done && has_words && by_name && search.inside && !search.reads
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::said;

    fn today() -> Date {
        Date::new(2026, 12, 24).unwrap()
    }

    #[test]
    fn what_is_typed_and_what_the_buttons_say_is_one_question() {
        let mut search = Search::from("/users/dana/documents");
        assert!(search.question().is_empty());
        search.typed = "tax changed:week".into();
        search.set_kind(Some(Class::Picture));
        assert_eq!(search.question(), Question::read("tax changed:week kind:picture"));
        // What is typed is said by the button, which takes it out.
        search.typed = "tax changed:week kind:pdf".into();
        assert_eq!(search.question(), Question::read(&search.typed));
        search.set_changed(None);
        assert_eq!(search.typed, "tax kind:pdf");
        search.set_kind(None);
        search.set_size(Some(Band::Huge));
        assert_eq!(search.question(), Question::read("tax size:>1gb"));
        search.set_size(None);
        assert_eq!(search.question(), Question::read("tax"));
    }

    #[test]
    fn where_it_begins_says_how_far_it_looks() {
        let places = Places::new("/users/dana");
        let begun = |at: Where| {
            let search = Search::begun_at(&at, &places);
            (search.within, search.folder)
        };
        let folder = |path: &str| Where::Folder(path.into());
        assert_eq!(begun(folder("/users/dana")), (Within::Home, "/users/dana".into()));
        assert_eq!(begun(folder("/volumes/A")), (Within::Folder, "/volumes/A".into()));
        assert_eq!(begun(Where::Computer), (Within::Everywhere, "/users/dana".into()));
    }

    #[test]
    fn a_search_that_is_kept_finds_the_same_again() {
        let home = "/users/dana";
        let mut search = Search::from("/users/dana/documents");
        search.typed = "tax \"last year\" -old".into();
        search.set_kind(Some(Class::Picture));
        search.set_size(Some(Band::Huge));
        search.inside = false;
        for within in [Within::Folder, Within::Home, Within::Everywhere] {
            search.within = within;
            let again = Search::of_kept(&search.kept("Mine", home), home);
            assert_eq!(again.question(), search.question());
            assert_eq!(again.folders(home), search.folders(home));
            assert_eq!((again.within, again.inside), (within, false));
        }
    }

    #[test]
    fn it_is_called_by_what_is_typed_and_where_it_looks() {
        let places = Places::new("/users/dana");
        let mut search = Search::from("/users/dana/documents");
        let words = |search: &Search| [search.title(&places), search.address(&places)];
        let words = |search: &Search| words(search).map(|text| said(&text));
        assert_eq!(words(&search), ["Search in Documents", "Search in Documents"]);
        search.typed = " tax".into();
        assert_eq!(words(&search), ["tax, in Documents", "Search in Documents"]);
        search.within = Within::Home;
        assert_eq!(words(&search), ["tax, in dana", "Search in dana"]);
        search.within = Within::Everywhere;
        assert_eq!(words(&search), ["tax, everywhere", "Search everywhere"]);
    }

    #[test]
    fn it_looks_where_the_buttons_say() {
        let mut search = Search::from("/users/dana/documents");
        let home = "/users/dana";
        search.also = vec!["/volumes/STICK".into(), "/network/nas/media".into()];
        let also = || search.also.clone();
        assert_eq!(search.folders(home)[1..], also());
        assert_eq!(search.folders(home)[0], "/users/dana/documents");
        // The stick is on this computer, and the other computer is not.
        let all = Search { within: Within::Everywhere, ..search.clone() };
        assert_eq!(all.folders(home), ["/", "/network/nas/media"]);
        let home_only = Search { within: Within::Home, also: Vec::new(), ..search };
        assert_eq!(home_only.folders(home), [home]);
        let find = Search { inside: false, hidden: true, ..home_only.clone() }.find(home, 5);
        assert_eq!((find.inside, find.hidden, find.most), (Inside::No, true, 5));
        assert_eq!(Search { reads: true, ..home_only }.find(home, 5).inside, Inside::All);
    }

    #[test]
    fn each_size_that_is_offered_is_a_group_of_the_lists() {
        for (band, next) in SIZES.into_iter().zip(SIZES.into_iter().skip(1)) {
            assert_eq!(sizes(band).most + 1, sizes(next).least);
        }
        assert_eq!((sizes(Band::Empty).least, sizes(Band::Huge).most), (0, u64::MAX));
    }

    #[test]
    fn the_buttons_say_what_is_asked_for() {
        let words = |typed: &str| {
            let question = Question::read(typed);
            let changed = question.changed.map(|when| when_words(when, today()));
            let size = question.size.map(|size| size_words(size, Units::Thousand));
            let all = [kind_words(&question), changed, size];
            all.iter().flatten().map(said).collect::<Vec<_>>().join(", ")
        };
        for (typed, expected) in [
            ("tax", ""),
            ("kind:photos", "Pictures"),
            ("kind:pdf", ".pdf"),
            ("kind:pdf,odt", "Kinds as typed"),
            ("-kind:pdf", "Kinds as typed"),
            ("changed:week", "Last 7 days"),
            ("changed:2026", "This year"),
            ("changed:2025", "Last year"),
            ("changed:2019", "2019"),
            ("changed:2026-11", "November 2026"),
            ("changed:>2026-12-02", "After December 2"),
            ("changed:<2025-03", "Before March 2025"),
            ("changed:2024..2025", "2024 to 2025"),
            ("size:empty", "Empty"),
            ("size:>1gb", "More than 1 GB"),
            ("size:>10mb", "Over 10 MB"),
            ("size:<=2mb", "Up to 2 MB"),
            ("size:2mb..5mb", "2 MB to 5 MB"),
        ] {
            assert_eq!(words(typed), expected, "{typed}");
        }
        let changes = changes(today()).map(|when| said(&when_words(when, today())));
        let expected =
            ["Today", "Yesterday", "Last 7 days", "Last 30 days", "This year", "Last year"];
        assert_eq!(changes, expected);
    }

    #[test]
    fn the_foot_says_how_far_it_is_and_what_was_left_out() {
        let words = |progress: &Progress, listed| {
            said(&progress.words(listed, |folder| Text::from(folder.to_owned())))
        };
        let looking = Progress { looking: Some(("SANDISK".into(), 3120)), ..Progress::default() };
        assert_eq!(words(&looking, 2), "Looking through SANDISK, 3,120 so far");
        assert_eq!(words(&Progress::default(), 0), "Looking…");
        let took = Duration::from_millis(24);
        let done = Progress { is_done: true, found: 31, took, ..Progress::default() };
        assert_eq!(words(&done, 31), "31 found in 24 ms.");
        // One of them was deleted since.
        assert_eq!(words(&done, 30), "30 found in 24 ms.");
        let many = Progress { found: 81_000, ..done.clone() };
        assert_eq!(words(&many, 10_000), "The first 10,000 of 81,000. More words find fewer.");
        let slow = Progress { took: Duration::from_millis(1_240), ..done.clone() };
        assert_eq!(words(&slow, 31), "31 found in 1.2 s.");
        assert_eq!(words(&done, 0), "Nothing found");
        let stopped = Progress { is_stopped: true, ..done.clone() };
        assert_eq!(words(&stopped, 4), "Stopped. 4 found so far.");

        let search = Search { typed: "tax".into(), ..Search::from("/volumes/STICK") };
        assert_eq!(done.note(&search), None);
        let unread = Progress { unread: 1200, ..done.clone() };
        let note = said(&unread.note(&search).unwrap());
        assert_eq!(note, "1,200 files are not read yet and were looked at by name alone.");
        assert_eq!(unread.note(&Search { inside: false, ..search.clone() }), None);
        assert!(!done.may_read(&search));
        let closed = Some("/volumes/STICK/old".to_owned());
        let note = |progress: &Progress| progress.note(&search).map(|note| said(&note));
        let one = Progress { unlisted: 1, first_unlisted: closed, ..done.clone() };
        assert_eq!(note(&one).unwrap(), "/volumes/STICK/old could not be read.");
        let more = Progress { unlisted: 3, unproved: 100, ..one.clone() };
        assert_eq!(
            note(&more).unwrap(),
            "3 folders could not be read, the first of them /volumes/STICK/old. \
             100 files were not read for the words in quotes."
        );
        let all = Progress { half: true, unproved: 1, ..done.clone() };
        assert_eq!(
            note(&all).unwrap(),
            "The names of your files are still being collected, so this may not be all. \
             1 file was not read for the words in quotes."
        );
        let walked = Progress { walked: vec!["/volumes/STICK".into()], ..done };
        assert!(walked.may_read(&search));
        assert!(!walked.may_read(&Search { reads: true, ..search }));
    }
}
