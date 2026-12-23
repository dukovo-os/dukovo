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
use crate::list::{Facts, Item};
use crate::names::{self, Name};

/// A column of the view "Details", and what a list can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    /// The name.
    Name,
    /// When its content was changed.
    Changed,
    /// The kind of file.
    Kind,
    /// The size, of folders what they hold once that was counted.
    Size,
    /// When it was made.
    Made,
    /// When it was opened last.
    Opened,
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
}

impl Column {
    /// The words of its header.
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Column::Name => t!("file-kit-column-name"),
            Column::Changed => t!("file-kit-column-changed"),
            Column::Kind => t!("file-kit-column-kind"),
            Column::Size => t!("file-kit-column-size"),
            Column::Made => t!("file-kit-column-made"),
            Column::Opened => t!("file-kit-column-opened"),
            Column::Owner => t!("file-kit-column-owner"),
            Column::Rights => t!("file-kit-column-rights"),
            Column::Ending => t!("file-kit-column-ending"),
            Column::Deleted => t!("file-kit-column-deleted"),
            Column::From => t!("file-kit-column-from"),
            Column::Goes => t!("file-kit-column-goes"),
        }
    }

    /// Whether what one looks for in it is at its end: the newest and the
    /// largest.
    fn from_the_end(self) -> bool {
        matches!(
            self,
            Column::Changed | Column::Made | Column::Opened | Column::Size | Column::Deleted
        )
    }

    /// Whether it says something that takes a call for each file.
    fn needs_facts(self) -> bool {
        matches!(
            self,
            Column::Changed
                | Column::Size
                | Column::Made
                | Column::Opened
                | Column::Owner
                | Column::Rights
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
    /// The same by `column`, the way around that one mostly wants: names
    /// from A, dates from the newest, sizes from the largest.
    #[must_use]
    pub fn sorted_by(self, column: Column) -> Order {
        Order { by: column, down: column.from_the_end(), ..self }
    }

    /// Whether the order can only be made once the facts of every file are
    /// there. Until then the rows that have none stand last.
    #[must_use]
    pub fn needs_facts(&self) -> bool {
        self.by.needs_facts() || matches!(self.groups, Groups::Day | Groups::Size)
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
    fn of(bytes: u64) -> Band {
        match bytes {
            0 => Band::Empty,
            1..=100_000 => Band::Tiny,
            100_001..=1_000_000 => Band::Small,
            1_000_001..=100_000_000 => Band::Medium,
            100_000_001..=1_000_000_000 => Band::Large,
            _ => Band::Huge,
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
    /// Nothing is known.
    Missing,
}

/// What a row is sorted by. No two rows of a list have the same, since the
/// last part of it is the row's key.
#[derive(Clone, Debug)]
pub(crate) struct Rank {
    pub(crate) group: Group,
    group_at: GroupAt,
    /// Whether the groups run the other way.
    groups_down: bool,
    /// Whether it stands behind the folders.
    behind: bool,
    value: Value,
    down: bool,
    name: Arc<[u8]>,
    key: Name,
}

impl Rank {
    fn cmp_groups(&self, other: &Rank) -> Ordering {
        let order = self.group_at.cmp(&other.group_at);
        let ends = |rank: &Rank| matches!(rank.group_at, GroupAt::First | GroupAt::Last);
        if self.groups_down && !ends(self) && !ends(other) { order.reverse() } else { order }
    }

    /// By the column. A row of which nothing is known stands last, whichever
    /// way the list runs.
    fn cmp_values(&self, other: &Rank) -> Ordering {
        let known = |rank: &Rank| rank.value != Value::Missing;
        if !known(self) || !known(other) {
            return self.value.cmp(&other.value);
        }
        if self.down { other.value.cmp(&self.value) } else { self.value.cmp(&other.value) }
    }

    /// By name, from A but in a list by name that runs the other way.
    fn cmp_names(&self, other: &Rank) -> Ordering {
        if self.down && self.value == Value::Name {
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
        let (group, group_at) = self.group(item);
        Rank {
            group,
            group_at,
            groups_down: self.groups_down(),
            behind: self.order.folders_first && !item.is_folder(),
            value: value(item, self.order.by),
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
        Column::Changed | Column::Made | Column::Opened | Column::Deleted | Column::Goes
    )
}

/// The time that `item` has in `column`.
fn time(item: &Item, column: Column) -> Option<Moment> {
    let facts = item.facts.as_ref();
    let trashed = item.trashed.as_ref();
    match column {
        Column::Changed => facts.map(|facts| facts.modified),
        Column::Made => facts.and_then(|facts| facts.made),
        Column::Opened => facts.and_then(|facts| facts.opened),
        Column::Deleted => trashed.and_then(|trashed| trashed.deleted),
        Column::Goes => trashed.and_then(|trashed| trashed.goes),
        _ => None,
    }
}

/// What `item` has in `column`.
fn value(item: &Item, column: Column) -> Value {
    let of_facts = |value: fn(&Facts) -> Value| item.facts.as_ref().map(value);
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
        column => time(item, column).map(Value::Time),
    };
    known.unwrap_or(Value::Missing)
}
