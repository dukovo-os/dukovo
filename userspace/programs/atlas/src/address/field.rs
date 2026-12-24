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

use dukui::{Text, t};
use file_kit::Language;
use file_kit::places::{self, Places, Where};
use file_work::split;

use super::path::{Elsewhere, Here, Reading, read};
use crate::commands::{Arrived, Astray};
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
    /// What could be meant, as it would be typed.
    pub found: Vec<String>,
    /// Why what was entered leads nowhere.
    pub wrong: Option<Text>,
}

impl Field {
    /// A field with the path `path`.
    #[must_use]
    pub fn of(path: String) -> Field {
        Field { text: path, ..Field::default() }
    }

    /// Something else was typed.
    pub fn typed(&mut self, text: String) {
        *self = Field { found: std::mem::take(&mut self.found), ..Field::of(text) };
        // Those that no longer fit go at once, before the new ones are here.
        let text = &self.text;
        self.found.retain(|found| found.starts_with(text.as_str()));
    }

    /// The path leads nowhere: the one that was most likely meant is
    /// offered in its place.
    pub fn led_astray(&mut self, Astray { why, instead }: Astray) {
        self.wrong = Some(why);
        self.found = instead.into_iter().collect();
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
    pub words: [(String, Where); 2],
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
        let [computer, trash] = &self.words;
        let own = [
            (&*computer.0, Where::Computer),
            (&*trash.0, Where::Trash),
            // Whatever the language, for one who learned it elsewhere.
            ("computer", Where::Computer),
            ("trash", Where::Trash),
        ];
        read(typed, here, &own)
    }
}

/// What the places without a path are called, by how `words` says a text.
pub fn own_words(words: impl Fn(&Text) -> String) -> [(String, Where); 2] {
    [(words(&places::computer()), Where::Computer), (words(&places::trash()), Where::Trash)]
}

/// What the field holds at first for `place`: its path, or its words where
/// it has none.
pub fn written(place: &Where, words: impl Fn(&Text) -> String) -> String {
    match place {
        Where::Folder(path) | Where::Administrator(path) => path.clone(),
        Where::Computer => words(&places::computer()),
        Where::Trash => words(&places::trash()),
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
        Reading::NoFolder(kind) => return Err(t!("atlas-address-no-folder", kind = kind).into()),
    };
    match fs::metadata(&path) {
        Ok(status) if status.is_dir() => Ok(Arrived { at: Where::Folder(path), chosen: None }),
        // A file opens its folder, with it chosen.
        Ok(_) => Ok(in_its_folder(&path)),
        Err(why) if why.kind() == io::ErrorKind::PermissionDenied => {
            // The folder says it, with what can be done about it.
            Ok(Arrived { at: Where::Folder(path), chosen: None })
        }
        Err(_) => Err(missing(typed, &path, ground)),
    }
}

fn in_its_folder(path: &str) -> Arrived {
    let (folder, name) = split(path).unwrap_or((path, ""));
    Arrived { at: Where::Folder(folder.to_owned()), chosen: Some(name.into()) }
}

/// The folder at which the one of another computer is attached here.
fn attached(elsewhere: &Elsewhere) -> Result<String, Text> {
    let mounts = sysapi::mounts::mounts().unwrap_or_default();
    super::path::attached(elsewhere, &mounts)
        .ok_or_else(|| t!("atlas-address-not-connected", computer = elsewhere.computer.clone()))
}

/// What to say of the `path` that `typed` means and that is not there: the
/// first folder on the way that is missing, where it is missing, and one
/// whose name is near.
fn missing(typed: &str, path: &str, ground: &Ground) -> Astray {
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
    match near(name, folders(above), ground) {
        Some(near) => {
            let words = Text::data(&file_kit::names::shown(&near));
            Astray {
                why: t!("atlas-address-near", name = name, folder = folder, near = words),
                instead: Some(instead(typed, (above, name), &near, ground)),
            }
        }
        None => t!("atlas-address-missing", name = name, folder = folder).into(),
    }
}

/// `typed` up to the `name` that is not in the folder `above`, with `near` in
/// its place; the whole path where it was typed another way.
fn instead(typed: &str, (above, name): (&str, &str), near: &str, ground: &Ground) -> String {
    let before = typed
        .match_indices(name)
        .map(|(at, _)| &typed[..at])
        .find(|before| matches!(ground.read(before), Reading::Path(folder) if folder == above));
    match before {
        Some(before) => format!("{before}{near}/"),
        None => format!("{}/{near}/", above.trim_end_matches('/')),
    }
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
/// `b`.
fn changes(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (at, letter) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], at + 1);
        for (place, other) in b.iter().enumerate() {
            let changed = diagonal + usize::from(letter != *other);
            diagonal = row[place + 1];
            row[place + 1] = changed.min(diagonal + 1).min(row[place] + 1);
        }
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
        let wrong = |typed: &str| said(&look(typed, &ground).unwrap_err().why);
        assert_eq!(
            wrong("~/documents/taxs/2026"),
            "There is no folder “taxs” in Documents. Did you mean Taxes 2025?"
        );
        let instead = |typed: &str| look(typed, &ground).unwrap_err().instead;
        assert_eq!(instead("~/documents/taxs/2026").as_deref(), Some("~/documents/Taxes 2025/"));
        let whole = scratch.path("documents/Taxes 2025/");
        assert_eq!(instead("taxs"), Some(whole), "typed as a name in the folder shown");
        assert_eq!(instead("~/documents/zzz"), None);
        assert_eq!(wrong("~/documents/zzz"), "There is no “zzz” in Documents");
        assert_eq!(wrong("smb://nas/media"), "The folders of nas are not attached here");
        assert_eq!(
            wrong("https://example.org"),
            "Atlas cannot open addresses that begin with “https”"
        );
    }

    #[test]
    fn what_was_found_before_goes_as_more_is_typed() {
        let mut field = Field::of("/a".into());
        field.found = vec!["/apps/".into(), "/art/".into()];
        field.wrong = Some(Text::verbatim("no"));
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
}
