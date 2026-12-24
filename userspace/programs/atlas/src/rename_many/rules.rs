// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which name each of several files gets, and which of those names cannot
//! be given. Nothing here draws or reads a file: the sheet gives it what was
//! typed and what the folder holds.

use std::collections::{HashMap, HashSet};

use dukui::CommandArg;
use file_work::names::{Names, Refused, stem_and_ending};

/// The way the new names are made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum RenameWay {
    /// Words in the name give way to others.
    Replace,
    /// Words come before or after the name.
    Add,
    /// A name with a number in it.
    #[default]
    Number,
}

/// Where added words go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum RenameSide {
    /// In front of the name.
    #[default]
    Before,
    /// Behind it, before its ending.
    After,
}

/// What stands in the pattern of a numbered name for the number.
pub const NUMBER: &str = "{n}";
/// What stands there for the day.
pub const DAY: &str = "{day}";
/// What stands there for the name the file had.
pub const OLD: &str = "{old}";

/// What the person typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// Which of the three ways is used.
    pub way: RenameWay,
    /// The words that give way.
    pub find: String,
    /// What comes in their place.
    pub with: String,
    /// The words that are added.
    pub added: String,
    /// Where they are added.
    pub side: RenameSide,
    /// The name that numbered files get, with `{n}`, `{day}` and `{old}`.
    pub pattern: String,
    /// The number of the first file.
    pub start: u32,
}

impl Default for Recipe {
    fn default() -> Recipe {
        Recipe {
            way: RenameWay::default(),
            find: String::new(),
            with: String::new(),
            added: String::new(),
            side: RenameSide::default(),
            pattern: String::new(),
            start: 1,
        }
    }
}

/// One of the files that get names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its name now.
    pub name: String,
    /// Whether it is a folder, whose name has no ending.
    pub folder: bool,
    /// The day it was changed, as `2026-08-14`, once that is known.
    pub day: Option<String>,
}

/// Why a file cannot have the name that was made for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// The drive takes no such name.
    Refused(Refused),
    /// Two of the files would get it.
    Twice,
    /// A file that keeps its name has it.
    Taken,
    /// The name holds the day, and the file's is not known.
    NoDay,
}

/// What one file is to be called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    /// The name, which is the old one where nothing changes.
    pub name: String,
    /// Why it cannot be given.
    pub wrong: Option<Wrong>,
}

/// The names that a recipe makes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// One for each entry, in the same order.
    pub given: Vec<Given>,
    /// How many of the files get another name.
    pub changed: usize,
    /// How many of those names cannot be given.
    pub wrong: usize,
}

/// The names `recipe` makes for `entries`, in a folder that holds `folder`
/// (the entries' own names among them) on a drive with these `rules`.
///
/// Names may go round among the files, as `a` to `b` and `b` to `a`: only a
/// name that stays where it is can be in the way.
#[must_use]
pub fn preview(
    recipe: &Recipe,
    entries: &[Entry],
    folder: &HashSet<String>,
    rules: Names,
) -> Preview {
    let mut given = Vec::with_capacity(entries.len());
    let mut leaving = HashSet::new();
    let mut coming: HashMap<String, usize> = HashMap::new();
    let mut number = recipe.start;
    for entry in entries {
        let made = made(recipe, entry, number);
        number = number.saturating_add(1);
        if made.name != entry.name {
            leaving.insert(entry.name.as_str());
            *coming.entry(folded(&made.name, rules)).or_default() += 1;
        }
        given.push(made);
    }
    let staying: HashSet<String> = folder
        .iter()
        .map(String::as_str)
        .chain(entries.iter().map(|entry| entry.name.as_str()))
        .filter(|name| !leaving.contains(name))
        .map(|name| folded(name, rules))
        .collect();
    let mut preview = Preview::default();
    for (entry, mut made) in entries.iter().zip(given) {
        if made.name != entry.name {
            preview.changed += 1;
            made.wrong = made.wrong.or_else(|| {
                let at = folded(&made.name, rules);
                if let Err(why) = rules.check(&made.name) {
                    Some(Wrong::Refused(why))
                } else if coming.get(&at).is_some_and(|&count| count > 1) {
                    Some(Wrong::Twice)
                } else {
                    staying.contains(&at).then_some(Wrong::Taken)
                }
            });
        }
        preview.wrong += usize::from(made.wrong.is_some());
        preview.given.push(made);
    }
    preview
}

/// `name` as the drive tells names apart: drives that Windows reads take no
/// notice of capitals.
fn folded(name: &str, rules: Names) -> String {
    match rules {
        Names::Any => name.to_owned(),
        Names::Windows => name.to_lowercase(),
    }
}

/// What `recipe` makes of one file, which is number `number`.
fn made(recipe: &Recipe, entry: &Entry, number: u32) -> Given {
    let (stem, ending) =
        if entry.folder { (entry.name.as_str(), "") } else { stem_and_ending(&entry.name) };
    let kept = || Given { name: entry.name.clone(), wrong: None };
    let new_stem = match recipe.way {
        RenameWay::Replace if recipe.find.is_empty() => return kept(),
        RenameWay::Replace => stem.replace(&recipe.find, &recipe.with),
        RenameWay::Add if recipe.added.is_empty() => return kept(),
        RenameWay::Add => match recipe.side {
            RenameSide::Before => format!("{}{stem}", recipe.added),
            RenameSide::After => format!("{stem}{}", recipe.added),
        },
        RenameWay::Number if recipe.pattern.is_empty() => return kept(),
        RenameWay::Number => match filled(&recipe.pattern, stem, entry.day.as_deref(), number) {
            Some(filled) => filled,
            None => return Given { wrong: Some(Wrong::NoDay), ..kept() },
        },
    };
    // An ending alone would be a hidden file that nobody asked for.
    let wrong =
        (new_stem.is_empty() && !ending.is_empty()).then_some(Wrong::Refused(Refused::Empty));
    Given { name: new_stem + ending, wrong }
}

/// `pattern` with what stands for the number, the day and the old name put
/// in, each once: a `{n}` in an old name stays as it is. None when the
/// pattern asks for a day that is not known.
fn filled(pattern: &str, old: &str, day: Option<&str>, number: u32) -> Option<String> {
    let mut filled = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find('{') {
        filled.push_str(&rest[..at]);
        rest = &rest[at..];
        let token = if rest.starts_with(NUMBER) {
            filled.push_str(&number.to_string());
            NUMBER
        } else if rest.starts_with(DAY) {
            filled.push_str(day?);
            DAY
        } else if rest.starts_with(OLD) {
            filled.push_str(old);
            OLD
        } else {
            filled.push('{');
            "{"
        };
        rest = &rest[token.len()..];
    }
    filled.push_str(rest);
    Some(filled)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use file_work::names::{Names, Refused};

    use super::{Entry, Preview, Recipe, RenameSide, RenameWay, Wrong, preview};

    fn file(name: &str) -> Entry {
        Entry { name: name.to_owned(), folder: false, day: Some("2026-08-14".to_owned()) }
    }

    fn numbered(pattern: &str) -> Recipe {
        Recipe { pattern: pattern.to_owned(), ..Recipe::default() }
    }

    fn replace(find: &str, with: &str) -> Recipe {
        let (find, with) = (find.to_owned(), with.to_owned());
        Recipe { way: RenameWay::Replace, find, with, ..Recipe::default() }
    }

    fn made(recipe: &Recipe, names: &[&str], others: &[&str], rules: Names) -> Preview {
        let entries: Vec<Entry> = names.iter().map(|name| file(name)).collect();
        let folder: HashSet<String> =
            names.iter().chain(others).map(|name| (*name).to_owned()).collect();
        preview(recipe, &entries, &folder, rules)
    }

    fn names(preview: &Preview) -> Vec<&str> {
        preview.given.iter().map(|given| given.name.as_str()).collect()
    }

    fn wrongs(preview: &Preview) -> Vec<Option<Wrong>> {
        preview.given.iter().map(|given| given.wrong).collect()
    }

    #[test]
    fn numbered_names_take_the_day_and_the_old_name_and_keep_the_ending() {
        let got = made(&numbered("Lake {day} {n}"), &["a.jpg", "b.tar.gz"], &[], Names::Any);
        assert_eq!(names(&got), ["Lake 2026-08-14 1.jpg", "Lake 2026-08-14 2.tar.gz"]);
        assert_eq!((got.changed, got.wrong), (2, 0));
        let recipe = Recipe { start: 9, ..numbered("{old} ({n}) {x}") };
        let got = made(&recipe, &["{n}.txt"], &[], Names::Any);
        assert_eq!(names(&got), ["{n} (9) {x}.txt"]);
    }

    #[test]
    fn words_are_replaced_in_the_name_and_not_in_the_ending() {
        let got = made(&replace("jp", "x"), &["jp jp.jp", "other"], &[], Names::Any);
        assert_eq!(names(&got), ["x x.jp", "other"]);
        assert_eq!(got.changed, 1);
    }

    #[test]
    fn words_are_added_before_the_name_or_before_its_ending() {
        let mut recipe =
            Recipe { way: RenameWay::Add, added: "old ".to_owned(), ..Recipe::default() };
        assert_eq!(names(&made(&recipe, &["a.txt"], &[], Names::Any)), ["old a.txt"]);
        recipe.side = RenameSide::After;
        assert_eq!(names(&made(&recipe, &["a.txt"], &[], Names::Any)), ["aold .txt"]);
    }

    #[test]
    fn a_folder_has_no_ending() {
        let entry = Entry { name: "v1.2".to_owned(), folder: true, day: None };
        let recipe = Recipe {
            way: RenameWay::Add,
            added: "x".to_owned(),
            side: RenameSide::After,
            ..Recipe::default()
        };
        let got = preview(&recipe, &[entry], &HashSet::new(), Names::Any);
        assert_eq!(names(&got), ["v1.2x"]);
    }

    #[test]
    fn nothing_typed_changes_nothing() {
        for recipe in
            [numbered(""), replace("", "x"), Recipe { way: RenameWay::Add, ..Recipe::default() }]
        {
            let got = made(&recipe, &["a", "b"], &[], Names::Any);
            assert_eq!((got.changed, got.wrong), (0, 0));
        }
    }

    #[test]
    fn two_files_with_one_new_name_are_both_wrong() {
        let got = made(&numbered("same"), &["a.txt", "b.txt"], &[], Names::Any);
        assert_eq!(wrongs(&got), [Some(Wrong::Twice); 2]);
        assert_eq!(got.wrong, 2);
    }

    #[test]
    fn a_name_that_stays_in_the_folder_is_in_the_way() {
        let got = made(&replace("a", "b"), &["a.txt"], &["b.txt"], Names::Any);
        assert_eq!(wrongs(&got), [Some(Wrong::Taken)]);
        // A chosen file that does not change stays too.
        let got = made(&replace("a", "b"), &["a", "b"], &[], Names::Any);
        assert_eq!(wrongs(&got), [Some(Wrong::Taken), None]);
    }

    #[test]
    fn names_that_go_round_among_the_files_are_no_clash() {
        // 1 gets the name of 2, which gets the name of 3.
        let recipe = Recipe { start: 2, ..numbered("{n}") };
        let got = made(&recipe, &["1", "2"], &[], Names::Any);
        assert_eq!(names(&got), ["2", "3"]);
        assert_eq!(wrongs(&got), [None, None]);
        let got = made(&numbered("{n}"), &["2", "1"], &[], Names::Any);
        assert_eq!(names(&got), ["1", "2"]);
        assert_eq!(got.wrong, 0);
    }

    #[test]
    fn a_drive_that_windows_reads_takes_no_notice_of_capitals() {
        let got = made(&replace("a", "B"), &["a"], &["b"], Names::Any);
        assert_eq!(got.wrong, 0);
        let got = made(&replace("a", "B"), &["a"], &["b"], Names::Windows);
        assert_eq!(wrongs(&got), [Some(Wrong::Taken)]);
        // Only the capitals of its own name change.
        let got = made(&replace("a", "A"), &["a"], &[], Names::Windows);
        assert_eq!((got.changed, got.wrong), (1, 0));
    }

    #[test]
    fn what_a_drive_refuses_is_said_of_each_name() {
        let got = made(&replace("a", "x:"), &["a.txt"], &[], Names::Windows);
        assert_eq!(wrongs(&got), [Some(Wrong::Refused(Refused::Character(':')))]);
        let got = made(&replace("a", ""), &["a.txt"], &[], Names::Any);
        assert_eq!(wrongs(&got), [Some(Wrong::Refused(Refused::Empty))]);
        let got = made(&replace("a", "x/y"), &["a"], &[], Names::Any);
        assert_eq!(wrongs(&got), [Some(Wrong::Refused(Refused::Character('/')))]);
    }

    #[test]
    fn a_name_with_the_day_waits_for_the_day() {
        let entry = Entry { name: "a".to_owned(), folder: false, day: None };
        let got = preview(&numbered("{day}"), &[entry], &HashSet::new(), Names::Any);
        assert_eq!(wrongs(&got), [Some(Wrong::NoDay)]);
    }
}
