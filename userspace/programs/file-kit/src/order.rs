// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The order of a folder's rows, and the groups they fall in.
//!
//! Names stand in the order of the person's language, with numbers by their
//! value. Whatever a list is sorted by, rows that are alike in it stand by
//! name, so an order never changes by itself, and folders come first if the
//! person wants them so. A group is a run of rows under one heading: rows
//! are sorted by their group first, and in it by the column that was
//! chosen.

use std::cmp::Ordering;
use std::sync::Arc;

use dukui::format::Width;
use dukui::time::{Date, Weekday};
use dukui::{DateTime, Sorts, Text, format, t};
use file_work::plan::Moment;

use crate::Language;
use crate::kinds::Kind;
use crate::list::{Facts, FoundIn, Item};
use crate::names::{self, Name};

/// A column of the view "Details", and what a list can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    /// The name.
    Name,
    /// When its content was changed.
    Changed,
    /// When it was made.
    Made,
    /// The kind of file.
    Kind,
    /// The size, of folders what they hold once that was counted.
    Size,
    /// Whose it is.
    Owner,
    /// Who may do what with it.
    Rights,
    /// The name's ending.
    Ending,
    /// When it was deleted, in the Trash.
    Deleted,
    /// Where it was, in the Trash.
    From,
    /// When it goes for good, in the Trash.
    Goes,
    /// How well it fits what is looked for, in a search.
    Best,
    /// The folder it is in, in a search and among the recent files.
    Folder,
    /// When it was opened or saved last, among the recent files.
    Opened,
}

impl Column {
    /// The words of its header.
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Column::Name => t!("file-kit-column-name"),
            Column::Changed => t!("file-kit-column-changed"),
            Column::Made => t!("file-kit-column-made"),
            Column::Kind => t!("file-kit-column-kind"),
            Column::Size => t!("file-kit-column-size"),
            Column::Owner => t!("file-kit-column-owner"),
            Column::Rights => t!("file-kit-column-rights"),
            Column::Ending => t!("file-kit-column-ending"),
            Column::Deleted => t!("file-kit-column-deleted"),
            Column::From => t!("file-kit-column-from"),
            Column::Goes => t!("file-kit-column-goes"),
            Column::Best => t!("file-kit-column-best"),
            Column::Folder => t!("file-kit-column-folder"),
            Column::Opened => t!("file-kit-column-opened"),
        }
    }

    /// Whether what one looks for in it is at its end: the newest and the
    /// largest.
    fn is_from_the_end(self) -> bool {
        matches!(
            self,
            Column::Changed | Column::Made | Column::Size | Column::Deleted | Column::Opened
        )
    }

    /// Whether it says something that takes a call for each file.
    fn needs_facts(self) -> bool {
        matches!(
            self,
            Column::Changed | Column::Made | Column::Size | Column::Owner | Column::Rights
        )
    }
}

/// What the groups of a list are made by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Groups {
    /// There are none.
    #[default]
    No,
    /// The first letter of the name.
    Name,
    /// The kind of file.
    Kind,
    /// The day: that of the column the list is sorted by if it has one, and
    /// else that of the last change.
    Day,
    /// The size.
    Size,
    /// Why a search found it: by its name or by what is inside.
    Found,
}

/// How a list is sorted and grouped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Order {
    /// The column.
    pub by: Column,
    /// Whether the last comes first: the newest, the largest, Z.
    pub down: bool,
    /// The groups.
    pub groups: Groups,
    /// Whether folders stand before files.
    pub folders_first: bool,
}

impl Default for Order {
    /// By name, folders first.
    fn default() -> Order {
        Order { by: Column::Name, down: false, groups: Groups::No, folders_first: true }
    }
}

impl Order {
    /// What was opened last first, as the recent files are listed.
    pub const LAST_OPENED: Order =
        Order { by: Column::Opened, down: true, groups: Groups::Day, folders_first: false };

    /// What fits best first, as a search lists what it finds.
    pub const BEST: Order =
        Order { by: Column::Best, down: false, groups: Groups::Found, folders_first: false };

    /// The same by `column`, the way around that one mostly wants: names
    /// from A, dates from the newest, sizes from the largest.
    #[must_use]
    pub fn sorted_by(self, column: Column) -> Order {
        Order { by: column, down: column.is_from_the_end(), ..self }
    }

    /// Whether the order can only be made once the facts of every file are
    /// there. Until then the rows that have none stand last.
    #[must_use]
    pub fn needs_facts(&self) -> bool {
        self.by.needs_facts() || matches!(self.groups, Groups::Day | Groups::Size)
    }

    /// Whether when each file was made is one of those facts.
    pub(crate) fn needs_made(self) -> bool {
        self.by == Column::Made
    }

    /// The order as a table's header shows it.
    #[must_use]
    pub fn sorts(&self) -> Sorts<Column> {
        let sorts = Sorts::by(self.by);
        if self.down { sorts.descending() } else { sorts }
    }

    /// The same as the table's header has it after a press.
    #[must_use]
    pub fn with_sorts(self, sorts: &Sorts<Column>) -> Order {
        let first = sorts.first();
        if first.key != self.by {
            return self.sorted_by(first.key);
        }
        Order { down: first.descending, ..self }
    }
}

/// How large the files of a group are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Band {
    /// Nothing is in them.
    Empty,
    /// Up to 100 KB.
    Tiny,
    /// Up to 1 MB.
    Small,
    /// Up to 100 MB.
    Medium,
    /// Up to 1 GB.
    Large,
    /// More.
    Huge,
}

impl Band {
    const ALL: [Band; 6] =
        [Band::Empty, Band::Tiny, Band::Small, Band::Medium, Band::Large, Band::Huge];

    fn of(bytes: u64) -> Band {
        let holds = |band: &Band| bytes <= band.sizes().1;
        Band::ALL.into_iter().find(holds).unwrap_or(Band::Huge)
    }

    /// The least and the most bytes that a file of the group has.
    pub(crate) fn sizes(self) -> (u64, u64) {
        match self {
            Band::Empty => (0, 0),
            Band::Tiny => (1, 100_000),
            Band::Small => (100_001, 1_000_000),
            Band::Medium => (1_000_001, 100_000_000),
            Band::Large => (100_000_001, 1_000_000_000),
            Band::Huge => (1_000_000_001, u64::MAX),
        }
    }
}

/// A group of rows, by which its heading is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Every row, in a list without groups.
    All,
    /// Names that begin with this letter; `0` holds those with a digit, and
    /// `#` the rest.
    Letter(char),
    /// Files of this kind.
    Kind(Kind),
    /// A day to come, by a clock that was wrong.
    Later,
    /// Today.
    Today,
    /// Yesterday.
    Yesterday,
    /// A day of the week before today.
    On(Weekday),
    /// The days of this month before those.
    ThisMonth,
    /// The month that begins on this day.
    Month(Date),
    /// Files of about this size.
    Size(Band),
    /// Folders, among sizes.
    Folders,
    /// What a search found in this way.
    Found(FoundIn),
    /// What the list is grouped by is not known of them.
    Unknown,
}

impl Group {
    /// The words of its heading.
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Group::All => t!("file-kit-group-all"),
            Group::Letter('0') => t!("file-kit-group-digits"),
            Group::Letter('#') => t!("file-kit-group-signs"),
            Group::Letter(letter) => Text::from(letter.to_string()),
            Group::Kind(kind) => kind.words(),
            Group::Later => t!("file-kit-group-later"),
            Group::Today => t!("file-kit-today"),
            Group::Yesterday => t!("file-kit-yesterday"),
            Group::On(day) => format::weekday(day, Width::Long),
            Group::ThisMonth => t!("file-kit-group-this-month"),
            Group::Month(first) => format::month_year(first),
            Group::Size(Band::Empty) => t!("file-kit-group-size-empty"),
            Group::Size(Band::Tiny) => t!("file-kit-group-size-tiny"),
            Group::Size(Band::Small) => t!("file-kit-group-size-small"),
            Group::Size(Band::Medium) => t!("file-kit-group-size-medium"),
            Group::Size(Band::Large) => t!("file-kit-group-size-large"),
            Group::Size(Band::Huge) => t!("file-kit-group-size-huge"),
            Group::Folders => t!("file-kit-group-folders"),
            Group::Found(FoundIn::Here) => t!("file-kit-group-here"),
            Group::Found(FoundIn::Below) => t!("file-kit-group-below"),
            Group::Found(FoundIn::Names) => t!("file-kit-group-names"),
            Group::Found(FoundIn::Inside) => t!("file-kit-group-inside"),
            Group::Found(FoundIn::Near) => t!("file-kit-group-near"),
            Group::Unknown => t!("file-kit-group-unknown"),
        }
    }
}

/// The place of a group among the groups.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GroupAt {
    /// Before every other, whichever way the groups run.
    First,
    /// By a day or a size.
    Number(i64),
    /// By a letter, in the person's language.
    Letter(Vec<u8>),
    Kind(Kind),
    /// After every other, whichever way the groups run.
    Last,
}

/// What a row has in the column it is sorted by.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Value {
    /// The name, which each row has in its [`Rank::name`].
    Name,
    Number(u64),
    Time(Moment),
    Kind(Kind),
    Words(Arc<str>),
    /// How well it fits, the best first.
    Fits(finding::order::Rank),
    /// Nothing is known.
    Missing,
}

/// What a row is sorted by. No two rows of a list have the same, since the
/// last part of it is the row's key.
#[derive(Clone, Debug)]
pub(crate) struct Rank {
    /// None in a list by name without groups. The list keeps a rank for each
    /// row, and that is how a folder of 100,000 files mostly is.
    by: Option<Box<By>>,
    /// Whether the groups run the other way.
    groups_down: bool,
    /// Whether it stands behind the folders.
    behind: bool,
    down: bool,
    name: Arc<[u8]>,
    key: Name,
}

/// What a row is sorted by before its name.
#[derive(Clone, Debug)]
struct By {
    group: Group,
    group_at: GroupAt,
    value: Value,
}

/// In a list by name without groups.
static BY_NAME: By = By { group: Group::All, group_at: GroupAt::First, value: Value::Name };

impl Rank {
    fn by(&self) -> &By {
        self.by.as_deref().unwrap_or(&BY_NAME)
    }

    /// The group the row stands in.
    pub(crate) fn group(&self) -> Group {
        self.by().group
    }

    /// The row's key.
    pub(crate) fn into_key(self) -> Name {
        self.key
    }

    fn cmp_groups(&self, other: &Rank) -> Ordering {
        let (at, other_at) = (&self.by().group_at, &other.by().group_at);
        let is_end = |at: &GroupAt| matches!(at, GroupAt::First | GroupAt::Last);
        let order = at.cmp(other_at);
        if self.groups_down && !is_end(at) && !is_end(other_at) { order.reverse() } else { order }
    }

    /// By the column. A row of which nothing is known stands last, whichever
    /// way the list runs.
    fn cmp_values(&self, other: &Rank) -> Ordering {
        let (value, other) = (&self.by().value, &other.by().value);
        let is_known = |value: &Value| *value != Value::Missing;
        if self.down && is_known(value) && is_known(other) {
            other.cmp(value)
        } else {
            value.cmp(other)
        }
    }

    /// By name, from A but in a list by name that runs the other way.
    fn cmp_names(&self, other: &Rank) -> Ordering {
        if self.down && self.by().value == Value::Name {
            other.name.cmp(&self.name)
        } else {
            self.name.cmp(&other.name)
        }
    }
}

impl Ord for Rank {
    fn cmp(&self, other: &Rank) -> Ordering {
        self.cmp_groups(other)
            .then_with(|| self.behind.cmp(&other.behind))
            .then_with(|| self.cmp_values(other))
            .then_with(|| self.cmp_names(other))
            .then_with(|| self.key.cmp(&other.key))
    }
}

impl PartialOrd for Rank {
    fn partial_cmp(&self, other: &Rank) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Rank {
    fn eq(&self, other: &Rank) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Rank {}

/// Brings the ranks of the `most` rows that stand at the top to the front of
/// `ranks`, in their order, and leaves the others behind them in none.
pub(crate) fn sort_top(ranks: &mut [Rank], most: usize) {
    let top = ranks.len().min(most);
    if top < ranks.len() {
        ranks.select_nth_unstable(top);
    }
    ranks[..top].sort_unstable();
}

/// An order as it is on a day, which gives each row its [`Rank`].
#[derive(Clone, Debug)]
pub(crate) struct Ranking {
    pub(crate) order: Order,
    pub(crate) language: Language,
    today: Date,
}

impl Ranking {
    pub(crate) fn new(order: Order, language: Language, now: DateTime) -> Ranking {
        Ranking { order, language, today: now.date() }
    }

    /// Moves on to the day `now` is in, and says whether that is another
    /// one than before.
    pub(crate) fn turn_to(&mut self, now: DateTime) -> bool {
        let today = now.date();
        std::mem::replace(&mut self.today, today) != today
    }

    /// What `item` is sorted by.
    pub(crate) fn rank(&self, item: &Item) -> Rank {
        let Order { by, groups, .. } = self.order;
        let is_plain = by == Column::Name && groups == Groups::No;
        let by = (!is_plain).then(|| {
            let (group, group_at) = self.group(item);
            Box::new(By { group, group_at, value: value(item, by) })
        });
        Rank {
            by,
            groups_down: self.groups_down(),
            behind: self.order.folders_first && !item.is_folder(),
            down: self.order.down,
            name: Arc::clone(&item.sort_key),
            key: Arc::clone(&item.key),
        }
    }

    /// Whether the groups run backwards: as the list does where they are of
    /// the column it is sorted by, and else with the newest and the largest
    /// first.
    fn groups_down(&self) -> bool {
        let Order { by, down, groups, .. } = self.order;
        match groups {
            Groups::No => false,
            Groups::Name => by == Column::Name && down,
            Groups::Kind => by == Column::Kind && down,
            Groups::Day => !is_time(by) || down,
            Groups::Size => by != Column::Size || down,
            Groups::Found => false,
        }
    }

    /// The group of `item`, and its place among the groups.
    fn group(&self, item: &Item) -> (Group, GroupAt) {
        let unknown = (Group::Unknown, GroupAt::Last);
        match self.order.groups {
            Groups::No => (Group::All, GroupAt::First),
            Groups::Name => {
                let letter = self.language.heading(&item.name);
                let at = match letter {
                    '#' => Vec::new(),
                    letter => self.language.sort_key(letter.encode_utf8(&mut [0; 4])),
                };
                (Group::Letter(letter), GroupAt::Letter(at))
            }
            Groups::Kind => (Group::Kind(item.kind), GroupAt::Kind(item.kind)),
            Groups::Day => {
                let by = match self.order.by {
                    by if is_time(by) => by,
                    _ if item.trashed.is_some() => Column::Deleted,
                    _ if item.opened.is_some() => Column::Opened,
                    _ => Column::Changed,
                };
                let Some(moment) = time(item, by) else { return unknown };
                let (group, until) = self.day(names::instant(moment).date());
                (group, GroupAt::Number(until))
            }
            Groups::Size if item.is_folder() => (Group::Folders, GroupAt::First),
            Groups::Size => {
                let Some(size) = item.size() else { return unknown };
                let band = Band::of(size);
                (Group::Size(band), GroupAt::Number(band as i64))
            }
            Groups::Found => {
                let Some(found) = &item.found else { return unknown };
                (Group::Found(found.at), GroupAt::Number(found.at as i64))
            }
        }
    }

    /// The group of what was on `day`, and a number that grows with its
    /// days.
    fn day(&self, day: Date) -> (Group, i64) {
        let ago = day.days_until(self.today);
        let month = day.first_of_month();
        match ago {
            ..0 => (Group::Later, 1),
            0 => (Group::Today, 0),
            1 => (Group::Yesterday, -1),
            2..=6 => (Group::On(day.weekday()), -ago),
            _ if month == self.today.first_of_month() => (Group::ThisMonth, -7),
            // The first day of a month before is at least a week ago when
            // the last of it is.
            _ => (Group::Month(month), -7 - month.days_until(self.today)),
        }
    }
}

/// Whether `column` holds a time.
fn is_time(column: Column) -> bool {
    matches!(
        column,
        Column::Changed | Column::Made | Column::Deleted | Column::Goes | Column::Opened
    )
}

/// The time that `item` has in `column`.
fn time(item: &Item, column: Column) -> Option<Moment> {
    let facts = item.facts.as_ref();
    let trashed = item.trashed.as_ref();
    match column {
        Column::Changed => facts.map(|facts| facts.modified),
        Column::Made => facts.and_then(|facts| facts.made),
        Column::Deleted => trashed.and_then(|trashed| trashed.deleted),
        Column::Goes => trashed.and_then(|trashed| trashed.goes),
        Column::Opened => item.opened.as_deref().copied(),
        _ => None,
    }
}

/// What `item` has in `column`.
fn value(item: &Item, column: Column) -> Value {
    let of_facts = |value: fn(&Facts) -> Value| item.facts.as_deref().map(value);
    let known = match column {
        Column::Name => Some(Value::Name),
        Column::Kind => Some(Value::Kind(item.kind)),
        Column::Size => item.size().map(Value::Number),
        Column::Owner => of_facts(|facts| Value::Words(Arc::clone(&facts.owner_name))),
        Column::Rights => of_facts(|facts| Value::Number(u64::from(facts.mode & 0o7777))),
        Column::Ending => {
            let ending = file_work::names::stem_and_ending(&item.name).1;
            Some(Value::Words(ending.to_ascii_lowercase().into()))
        }
        Column::From => {
            let from = item.trashed.as_ref().and_then(|trashed| trashed.from.as_deref());
            from.map(|from| Value::Words(from.into()))
        }
        Column::Folder => {
            let folder = item.is_gathered().then(|| file_work::split(&item.key)).flatten();
            folder.map(|(folder, _)| Value::Words(folder.into()))
        }
        Column::Best => item.found.as_ref().map(|found| Value::Fits(found.rank)),
        column => time(item, column).map(Value::Time),
    };
    known.unwrap_or(Value::Missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::{Inside, What};
    use crate::scratch::{facts, item, said};

    fn at(day: &str) -> DateTime {
        day.parse::<Date>().unwrap().at(dukui::time::Time::new(12, 0))
    }

    /// The names in `items` as `order` has them on December 23, 2026, a
    /// Wednesday.
    fn sorted(order: Order, items: &[Item]) -> Vec<&str> {
        let ranking = Ranking::new(order, Language::new("en-US"), at("2026-12-23"));
        let mut items: Vec<&Item> = items.iter().collect();
        items.sort_by_key(|item| ranking.rank(item));
        items.into_iter().map(|item| &*item.name).collect()
    }

    fn file(name: &str, size: u64, day: &str) -> Item {
        item(name, What::File).with_facts(facts(size, names::moment(at(day)).0))
    }

    /// The list keeps a rank beside each name in a table, which a folder of
    /// 100,000 files makes 131,072 places long.
    #[test]
    fn a_rank_takes_six_words() {
        assert!(size_of::<Rank>() <= 6 * size_of::<usize>());
    }

    #[test]
    fn a_column_begins_with_what_one_looks_for_in_it() {
        let by = |column| Order::default().sorted_by(column).down;
        let down = [Column::Changed, Column::Made, Column::Size, Column::Deleted, Column::Opened];
        assert!(down.into_iter().all(by));
        assert!(![Column::Name, Column::Kind, Column::Owner, Column::Goes].into_iter().any(by));
        let order = Order::default().sorted_by(Column::Size);
        // A press on the same header turns the list around.
        let turned = order.with_sorts(&Sorts::by(Column::Size));
        assert!(!turned.down);
        assert_eq!(order.with_sorts(&order.sorts()), order);
        assert!(order.with_sorts(&Sorts::by(Column::Changed)).down);
    }

    #[test]
    fn folders_come_first_whichever_way_the_list_runs() {
        let folder = Item {
            inside: Some(Box::new(Inside { bytes: 5, whole: true, ..Inside::default() })),
            ..item("m", What::Folder)
        };
        let items = [file("a", 9, "2026-12-01"), folder, file("z", 1, "2026-12-02")];
        let largest = Order::default().sorted_by(Column::Size);
        assert_eq!(sorted(largest, &items), ["m", "a", "z"]);
        assert_eq!(sorted(Order { down: false, ..largest }, &items), ["m", "z", "a"]);
        let mixed = Order { folders_first: false, ..largest };
        assert_eq!(
            sorted(mixed, &items),
            ["a", "m", "z"],
            "a folder has the size of what it holds"
        );
        let from_z = Order { down: true, ..Order::default() };
        assert_eq!(sorted(from_z, &items), ["m", "z", "a"]);
    }

    #[test]
    fn rows_that_are_the_same_in_a_column_stand_by_name() {
        let items = ["c", "a", "b"].map(|name| file(name, 5, "2026-12-01"));
        let largest = Order::default().sorted_by(Column::Size);
        assert_eq!(sorted(largest, &items), ["a", "b", "c"]);
        // Two names that the language makes no difference between.
        let twins = [item("e\u{301}", What::File), item("é", What::File)];
        assert_eq!(sorted(Order::default(), &twins).len(), 2);
        let ranking = Ranking::new(Order::default(), Language::new("en-US"), at("2026-12-23"));
        assert_ne!(ranking.rank(&twins[0]), ranking.rank(&twins[1]), "each has its place");
    }

    #[test]
    fn the_rows_at_the_top_are_sorted_and_no_other_stands_before_them() {
        let ranking = Ranking::new(Order::default(), Language::new("en-US"), at("2026-12-23"));
        let items = (0..10).map(|n| item(&(n * 7 % 10).to_string(), What::File));
        let ranks: Vec<Rank> = items.map(|item| ranking.rank(&item)).collect();
        for most in [0, 1, 4, 9, 10, 11] {
            let (mut top, mut all) = (ranks.clone(), ranks.clone());
            sort_top(&mut top, most);
            all.sort();
            let sorted = most.min(ranks.len());
            assert_eq!(top[..sorted], all[..sorted], "of {most}");
        }
    }

    #[test]
    fn groups_have_headings_and_an_order_of_their_own() {
        let ranking = |groups, by| {
            let order = Order { groups, ..Order::default().sorted_by(by) };
            Ranking::new(order, Language::new("en-US"), at("2026-12-23"))
        };
        let heading = |ranking: &Ranking, item: &Item| said(&ranking.rank(item).group().words());
        let by_day = ranking(Groups::Day, Column::Changed);
        for (day, words) in [
            ("2026-12-25", "Later than today"),
            ("2026-12-23", "Today"),
            ("2026-12-22", "Yesterday"),
            ("2026-12-18", "Friday"),
            ("2026-12-02", "Earlier this month"),
            ("2026-11-30", "November 2026"),
            ("2025-12-23", "December 2025"),
        ] {
            assert_eq!(heading(&by_day, &file("a", 1, day)), words, "{day}");
        }
        let by_size = ranking(Groups::Size, Column::Name);
        assert_eq!(heading(&by_size, &item("a", What::Folder)), "Folders");
        assert_eq!(heading(&by_size, &file("a", 0, "2026-12-01")), "Empty");
        assert_eq!(heading(&by_size, &item("a", What::File)), "Not known");
        let by_name = ranking(Groups::Name, Column::Name);
        let names =
            ["école", "Egg", "7", "_"].map(|name| heading(&by_name, &item(name, What::File)));
        assert_eq!(names, ["E", "E", "0 to 9", "Other signs"]);
    }

    #[test]
    fn groups_run_with_the_column_they_are_of() {
        let items = [
            file("new", 1, "2026-12-23"),
            file("old", 200_000, "2025-01-01"),
            file("older", 5, "2024-01-01"),
            item("unknown", What::File),
        ];
        let by =
            |column, groups, down| Order { groups, down, ..Order::default().sorted_by(column) };
        let newest = by(Column::Changed, Groups::Day, true);
        assert_eq!(sorted(newest, &items), ["new", "old", "older", "unknown"]);
        let oldest = by(Column::Changed, Groups::Day, false);
        assert_eq!(sorted(oldest, &items), ["older", "old", "new", "unknown"]);
        // Of another column, the newest day and the largest size come first.
        let by_name = by(Column::Name, Groups::Day, false);
        assert_eq!(sorted(by_name, &items), ["new", "old", "older", "unknown"]);
        let by_size = by(Column::Name, Groups::Size, false);
        assert_eq!(sorted(by_size, &items), ["old", "new", "older", "unknown"]);
    }

    #[test]
    fn recent_files_run_by_the_day_they_were_opened_on() {
        let used = |name: &str, changed: &str, opened: &str| Item {
            opened: Some(Box::new(names::moment(at(opened)))),
            ..file(name, 1, changed)
        };
        let items = [
            used("new", "2026-12-23", "2026-12-01"),
            used("old", "2019-01-01", "2026-12-22"),
            used("read", "2020-01-01", "2026-12-23"),
        ];
        let order = Order::LAST_OPENED;
        assert_eq!(sorted(order, &items), ["read", "old", "new"]);
        let by_name = Order { groups: Groups::Day, ..order.sorted_by(Column::Name) };
        assert_eq!(sorted(by_name, &items), ["read", "old", "new"], "the days are those too");
    }
}
