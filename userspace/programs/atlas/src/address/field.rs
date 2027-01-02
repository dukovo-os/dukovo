// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The address as a field: what is typed there, the folders that could be
//! meant, and where it leads once Enter is pressed.
//!
//! [`complete`] and [`look`] ask the drive, so they run on the blocking
//! pool. What they found comes back with the text it was found for, and is
//! dropped when something else was typed since.

use std::fs;
use std::io;
use std::path::Path;

use dukui::format;
use dukui::{Text, t};
use file_kit::Language;
use file_kit::places::{self, Places, Where};
use file_work::{join, split};

use super::path::{Elsewhere, Here, Reading, read};
use crate::commands::Arrived;
use crate::common::Common;

/// The most folders that are offered.
const OFFERED: usize = 12;
/// The most names of a folder that are read to find them, or a name that is
/// near the one typed.
const READ: usize = 20_000;

/// The field, while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    /// What was typed.
    pub text: String,
    /// Whether it was begun with a character of the path, which the next
    /// ones follow.
    pub is_begun: bool,
    /// What could be meant, as it would be typed.
    pub found: Vec<String>,
    /// Why what was entered leads nowhere.
    pub wrong: Option<Astray>,
    /// How often it was opened again without being left. Each opening is a
    /// widget of its own, since only a new one starts with its text chosen.
    pub again: u32,
}

/// Why a path that was typed leads nowhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Astray {
    /// The words for under the field.
    pub why: Text,
    /// A folder that may have been meant.
    pub near: Option<Box<Near>>,
    /// Whether it is on another computer, which is to be connected to.
    pub is_elsewhere: bool,
}

impl Astray {
    /// What the screen reader says.
    #[must_use]
    pub fn said(&self) -> &Text {
        self.near.as_ref().map_or(&self.why, |near| &near.said)
    }
}

impl From<Text> for Astray {
    fn from(why: Text) -> Astray {
        Astray { why, near: None, is_elsewhere: false }
    }
}

/// A folder whose name is near the one typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    /// Asks whether it was meant, which is a link to it.
    pub question: Text,
    /// All of it in one, for the screen reader.
    pub said: Text,
    /// Where it is.
    pub at: Where,
}

impl Field {
    /// A field with the path `path`, in the place of `before` where one is
    /// open.
    #[must_use]
    pub fn opened(path: String, before: Option<&Field>) -> Field {
        let again = before.map_or(0, |before| before.again.wrapping_add(1));
        Field { text: path, again, ..Field::default() }
    }

    /// Something else was typed.
    pub fn typed(&mut self, text: String) {
        self.text = text;
        self.wrong = None;
        // Those that no longer fit go at once, before the new ones are here.
        let text = &self.text;
        self.found.retain(|found| found.starts_with(text.as_str()));
    }
}

/// What the typed text is read against.
#[derive(Clone, Debug)]
pub struct Ground {
    /// The names of folders.
    pub places: Places,
    /// The path of the folder shown, or the home where the place has none.
    pub folder: String,
    /// The name of this computer.
    pub computer: String,
    /// What the places without a path are called.
    pub words: [(String, Where); 5],
    /// The person's language, for names without regard to capitals.
    pub language: Language,
    /// Whether hidden folders are offered.
    pub hidden: bool,
}

impl Ground {
    /// The ground of somebody who is in `folder`, and to whom `words` says a
    /// text.
    pub fn of(
        common: &Common,
        folder: &str,
        hidden: bool,
        words: impl Fn(&Text) -> String,
    ) -> Ground {
        Ground {
            places: common.places().clone(),
            folder: folder.to_owned(),
            computer: common.computer().to_owned(),
            words: own_words(words),
            language: common.language().clone(),
            hidden,
        }
    }

    /// What `typed` means.
    #[must_use]
    pub fn read(&self, typed: &str) -> Reading {
        let here =
            Here { home: self.places.home(), folder: &self.folder, computer: &self.computer };
        let words = self.words.iter().map(|(words, place)| (&**words, place.clone()));
        // Whatever the language, for one who learned it elsewhere.
        let plain = [
            ("computer", Where::Computer),
            ("trash", Where::Trash),
            ("recent", Where::Recent),
            ("network", Where::Network),
        ];
        let own: Vec<_> = words.chain(plain).collect();
        read(typed, here, &own)
    }
}

/// What the places without a path are called, by how `words` says a text.
pub fn own_words(words: impl Fn(&Text) -> String) -> [(String, Where); 5] {
    [
        (words(&places::computer()), Where::Computer),
        (words(&places::trash()), Where::Trash),
        (words(&places::recent()), Where::Recent),
        (words(&places::shared()), Where::Shared),
        (words(&places::network()), Where::Network),
    ]
}

/// What the field holds at first for `place`: its path, or its words where
/// it has none.
pub fn written(place: &Where, words: impl Fn(&Text) -> String) -> String {
    match place {
        Where::Folder(path) | Where::Administrator(path) => path.clone(),
        Where::Computer => words(&places::computer()),
        Where::Trash => words(&places::trash()),
        Where::Recent => words(&places::recent()),
        Where::Shared => words(&places::shared()),
        Where::Network => words(&places::network()),
        Where::Search(search) => search.folder.clone(),
        Where::Earlier(was) => was.now(),
        // The phone's folder is the nearest that has a path.
        Where::Photos(path) => path.clone(),
    }
}

/// The folders that `typed` could be the beginning of, each as it would be
/// typed, in order.
#[must_use]
pub fn complete(typed: &str, ground: &Ground) -> Vec<String> {
    // What is behind the last slash is the beginning of a name.
    let Some(slash) = typed.rfind('/') else { return Vec::new() };
    let (above, begun) = typed.split_at(slash + 1);
    let Reading::Path(folder) = ground.read(above) else { return Vec::new() };
    let begun = ground.language.fold(begun);
    let hidden = ground.hidden || begun.starts_with('.');
    let mut names = folders(&folder);
    names.retain(|name| {
        ground.language.fold(name).starts_with(&begun) && (hidden || !name.starts_with('.'))
    });
    names.sort_by_cached_key(|name| ground.language.sort_key(name));
    names.truncate(OFFERED);
    names.into_iter().map(|name| format!("{above}{name}/")).collect()
}

/// The names of the folders in `folder`, links to folders among them.
pub(super) fn folders(folder: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let is_folder = |entry: &fs::DirEntry| match entry.file_type() {
        Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
        Ok(kind) => kind.is_dir(),
        Err(_) => false,
    };
    let entries = entries.take(READ).filter_map(Result::ok).filter(is_folder);
    entries.filter_map(|entry| entry.file_name().into_string().ok()).collect()
}

/// Where `typed` leads.
///
/// # Errors
///
/// Why it leads nowhere, in words for under the field.
pub fn look(typed: &str, ground: &Ground) -> Result<Arrived, Astray> {
    let path = match ground.read(typed) {
        Reading::Nothing => return Err(t!("atlas-address-nothing").into()),
        Reading::Place(at) => return Ok(Arrived { at, chosen: None }),
        Reading::Path(path) => path,
        Reading::Elsewhere(elsewhere) => attached(&elsewhere)?,
        Reading::NoFolder(kind) => {
            return Err(t!("atlas-address-no-folder", kind = kind).into());
        }
    };
    match fs::metadata(&path) {
        Ok(status) if status.is_dir() => Ok(Arrived { at: Where::Folder(path), chosen: None }),
        // A file opens its folder, with it chosen.
        Ok(_) => Ok(in_its_folder(&path)),
        Err(why) if why.kind() == io::ErrorKind::PermissionDenied => {
            // The folder says it, with what can be done about it.
            Ok(Arrived { at: Where::Folder(path), chosen: None })
        }
        Err(_) => Err(missing(&path, ground)),
    }
}

fn in_its_folder(path: &str) -> Arrived {
    let (folder, name) = split(path).unwrap_or((path, ""));
    Arrived { at: Where::Folder(folder.to_owned()), chosen: Some(name.into()) }
}

/// The folder at which an administrator attached the one of another
/// computer here, or else the word that it is to be connected to.
fn attached(elsewhere: &Elsewhere) -> Result<String, Astray> {
    let mounts = sysapi::mounts::mounts().unwrap_or_default();
    super::path::attached(elsewhere, &mounts).ok_or_else(|| {
        let why = t!("atlas-address-not-connected", computer = elsewhere.computer.clone());
        Astray { is_elsewhere: true, ..why.into() }
    })
}

/// What to say of a path that is not there: the first folder on the way that
/// is missing, where it is missing, and a name that is near.
fn missing(path: &str, ground: &Ground) -> Astray {
    let mut path = path;
    let (above, name) = loop {
        let Some((above, name)) = split(path) else {
            return t!("atlas-address-nothing-there", name = path).into();
        };
        if Path::new(above).is_dir() {
            break (above, name);
        }
        path = above;
    };
    let folder = ground.places.words(above);
    let Some(near) = near(name, folders(above), ground) else {
        return t!("atlas-address-missing", name = name, folder = folder).into();
    };
    let called = Text::data(&format::file_name(&near));
    let why = t!("atlas-address-missing-near", name = name, folder = folder.clone());
    let question = t!("atlas-address-near", near = called.clone());
    let said = t!("atlas-address-near-said", name = name, folder = folder, near = called);
    let at = Where::Folder(join(above, &near));
    Astray { why, near: Some(Box::new(Near { question, said, at })), is_elsewhere: false }
}

/// The one of `names` that `typed` was most likely meant to be: one it is a
/// part of, or one with a letter or two changed.
fn near(typed: &str, names: Vec<String>, ground: &Ground) -> Option<String> {
    let fold = |name: &str| ground.language.fold(name);
    let typed = fold(typed);
    let most = match typed.chars().count() {
        0..=2 => return None,
        3..=5 => 1,
        _ => 2,
    };
    let far = |name: &String| {
        let name = fold(name);
        // The first word of a name counts alone: "taxs" for "Taxes 2026".
        let first = name.split_whitespace().next().unwrap_or(&name);
        let begins = name.starts_with(typed.as_str());
        if begins { 0 } else { changes(&typed, &name).min(changes(&typed, first)) }
    };
    let best = names.into_iter().map(|name| (far(&name), name)).min()?;
    (best.0 <= most).then_some(best.1)
}

/// How many letters are to be added, taken away or changed to make `a` of
/// `b`. Two neighbors that changed places count as one: "wrok" for "work".
fn changes(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    // What it takes from the letters of `a` so far to each beginning of `b`,
    // and what it took with one letter less.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    let mut before = Vec::new();
    for (at, letter) in a.iter().enumerate() {
        let mut next = vec![at + 1];
        for (place, other) in b.iter().enumerate() {
            let changed = row[place] + usize::from(letter != other);
            let mut least = changed.min(row[place + 1] + 1).min(next[place] + 1);
            if at > 0 && place > 0 && *letter == b[place - 1] && a[at - 1] == *other {
                least = least.min(before[place - 1] + 1);
            }
            next.push(least);
        }
        before = std::mem::replace(&mut row, next);
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use std::fs;

    use dukui::Text;
    use file_kit::Language;
    use file_kit::places::{Places, Where};

    use super::{Field, Ground, changes, complete, look, own_words};
    use crate::scratch::{Scratch, said};

    fn ground(scratch: &Scratch) -> Ground {
        Ground {
            places: Places::new(scratch.path("")),
            folder: scratch.path("documents"),
            computer: "larch".into(),
            words: own_words(Text::in_english),
            language: Language::new("en-US"),
            hidden: false,
        }
    }

    fn some() -> Scratch {
        let scratch = Scratch::new();
        for folder in ["documents/Taxes 2025", "documents/Taxes 2026", "documents/.kept", "music"] {
            fs::create_dir_all(scratch.path(folder)).unwrap();
        }
        fs::write(scratch.path("documents/taxes.txt"), "").unwrap();
        scratch
    }

    #[test]
    fn folders_that_begin_as_typed_are_offered_as_they_are_typed() {
        let scratch = some();
        let ground = ground(&scratch);
        assert_eq!(
            complete("~/documents/tax", &ground),
            ["~/documents/Taxes 2025/", "~/documents/Taxes 2026/"]
        );
        assert_eq!(complete("../m", &ground), ["../music/"]);
        assert_eq!(complete("~/documents/", &ground).len(), 2, "no hidden one");
        assert_eq!(complete("~/documents/.", &ground), ["~/documents/.kept/"]);
        assert!(complete("tax", &ground).is_empty(), "a word may be a place's");
        assert!(complete("~/nowhere/x", &ground).is_empty());
    }

    #[test]
    fn a_path_leads_to_a_folder_and_a_file_to_its_own() {
        let scratch = some();
        let ground = ground(&scratch);
        let there = look("Taxes 2026", &ground).unwrap();
        assert_eq!(there.at, Where::Folder(scratch.path("documents/Taxes 2026")));
        let there = look("taxes.txt", &ground).unwrap();
        assert_eq!(there.at, Where::Folder(scratch.path("documents")));
        assert_eq!(there.chosen.as_deref(), Some("taxes.txt"));
        assert_eq!(look("trash", &ground).unwrap().at, Where::Trash);
    }

    #[test]
    fn a_path_that_leads_nowhere_says_where_it_breaks_off_and_what_is_near() {
        let scratch = some();
        let ground = ground(&scratch);
        let astray = look("~/documents/taxs/2026", &ground).unwrap_err();
        assert_eq!(said(&astray.why), "There is no “taxs” in Documents.");
        let near = astray.near.expect("a folder with a name that is near");
        assert_eq!(said(&near.question), "Did you mean Taxes 2025?");
        assert_eq!(near.at, Where::Folder(scratch.path("documents/Taxes 2025")));
        let swapped = look("~/documents/txaes", &ground).unwrap_err();
        assert_eq!(swapped.near.map(|near| near.at), Some(near.at));
        let wrong = |typed: &str| {
            let astray = look(typed, &ground).unwrap_err();
            assert_eq!(astray.near, None, "{typed}");
            said(astray.said())
        };
        assert_eq!(wrong("~/documents/zzz"), "There is no “zzz” in Documents");
        assert_eq!(wrong("smb://nas/media"), "The folders of nas are not attached here");
        assert_eq!(
            wrong("https://example.org"),
            "Atlas cannot open addresses that begin with “https”"
        );
    }

    #[test]
    fn what_was_found_before_goes_as_more_is_typed() {
        let mut field = Field::opened("/a".into(), None);
        field.found = vec!["/apps/".into(), "/art/".into()];
        field.wrong = Some(Text::verbatim("no").into());
        field.typed("/ap".into());
        assert_eq!(field.found, ["/apps/"]);
        assert_eq!(field.wrong, None);
    }

    #[test]
    fn changes_are_counted_by_letters() {
        assert_eq!(changes("taxs", "taxes"), 1);
        assert_eq!(changes("", "abc"), 3);
        assert_eq!(changes("kitten", "sitting"), 3);
    }

    #[test]
    fn two_letters_that_changed_places_count_as_one_change() {
        assert_eq!(changes("wrok", "work"), 1);
        assert_eq!(changes("owrk", "work"), 1);
        assert_eq!(changes("form", "morf"), 2, "two that are no neighbors are two");
    }
}
