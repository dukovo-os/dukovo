// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of kinds and what a file's name says.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;

use serde::Deserialize;

use crate::first_bytes::{self, Pattern};
use crate::{ANYTHING, SCRIPT, TEXT};

/// The most types that one is a kind of in turn, against a list that goes
/// around in a circle.
const PARENTS_MAX: usize = 8;

/// What files are for, one step above their [`Kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Folders.
    Folder,
    /// What a text editor opens.
    Text,
    /// What an office program or a reader opens.
    Document,
    /// Pictures.
    Picture,
    /// Songs and sounds.
    Song,
    /// Videos.
    Video,
    /// What holds other files.
    Archive,
    /// Programs and what they are installed from.
    Program,
    /// Anything else.
    Other,
}

impl Class {
    /// Every class, in the order of the column "Kind".
    pub const ALL: [Class; 9] = [
        Class::Folder,
        Class::Text,
        Class::Document,
        Class::Picture,
        Class::Song,
        Class::Video,
        Class::Archive,
        Class::Program,
        Class::Other,
    ];

    /// The class's word in what a person types and in the list's files:
    /// `picture`. It never changes.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Class::Folder => "folder",
            Class::Text => "text",
            Class::Document => "document",
            Class::Picture => "picture",
            Class::Song => "song",
            Class::Video => "video",
            Class::Archive => "archive",
            Class::Program => "program",
            Class::Other => "other",
        }
    }

    /// The class of `word`, in any case.
    #[must_use]
    pub fn of_word(word: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|class| class.word().eq_ignore_ascii_case(word))
    }
}

/// How a file of a kind can act, for one that is more than something to
/// look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Acts {
    /// A program that this computer runs.
    Program,
    /// Text that a program of the system's runs.
    Script,
    /// A program or an installer of another system's.
    ForeignProgram,
    /// Code that programs load.
    Library,
    /// An app or another bundle of Dukovo's.
    Bundle,
    /// What starts something on another system: a desktop file, a shortcut.
    Launcher,
    /// An address to open, written in a file.
    Link,
}

/// A kind of files.
///
/// Kinds are in the order of the list: a class after the other, and in
/// each what is alike together.
#[derive(Debug)]
pub struct Kind {
    place: usize,
    class: Class,
    row: Row,
    bytes: Vec<Pattern>,
}

impl Kind {
    /// Its name, a media type: `image/jpeg`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.row.name
    }

    /// The other names it goes by.
    #[must_use]
    pub fn also(&self) -> &[String] {
        &self.row.also
    }

    /// What a person calls it, in English: "JPEG picture".
    #[must_use]
    pub fn words(&self) -> &str {
        &self.row.words
    }

    /// Its icon's name in the system's set.
    #[must_use]
    pub fn icon(&self) -> &str {
        // `Kinds::of_files` gives every kind one.
        self.row.icon.as_deref().unwrap_or_default()
    }

    /// The endings of its files' names, without the dot, the usual one
    /// first.
    #[must_use]
    pub fn endings(&self) -> &[String] {
        &self.row.endings
    }

    /// What its files are for.
    #[must_use]
    pub fn class(&self) -> Class {
        self.class
    }

    /// How its files can act, if they can.
    #[must_use]
    pub fn acts(&self) -> Option<Acts> {
        self.row.acts
    }

    /// Whether apps may say that they open it. What runs, installs or
    /// starts something has no app. A script has, since it is text.
    #[must_use]
    pub fn has_apps(&self) -> bool {
        matches!(self.row.acts, None | Some(Acts::Script))
    }
}

impl PartialEq for Kind {
    fn eq(&self, other: &Kind) -> bool {
        self.place == other.place
    }
}

impl Eq for Kind {}

impl PartialOrd for Kind {
    fn partial_cmp(&self, other: &Kind) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Kind {
    fn cmp(&self, other: &Kind) -> Ordering {
        self.place.cmp(&other.place)
    }
}

impl Hash for Kind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.place.hash(state);
    }
}

/// A file of the list, `CLASS.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfClass {
    /// The icon of the kinds that name none.
    icon: String,
    /// The parent of the kinds that name none, but for itself.
    parent: Option<String>,
    #[serde(rename = "kind")]
    rows: Vec<Row>,
}

/// A kind as the list has it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    #[serde(rename = "type")]
    name: String,
    words: String,
    #[serde(default)]
    also: Vec<String>,
    icon: Option<String>,
    /// The type it is a kind of.
    parent: Option<String>,
    #[serde(default)]
    endings: Vec<String>,
    /// Whole names, for files that are known by them.
    #[serde(default)]
    names: Vec<String>,
    /// How its files begin, each a [`Pattern`].
    #[serde(default)]
    bytes: Vec<String>,
    /// What its files begin with if they are text, in any case.
    #[serde(default)]
    text: Vec<String>,
    /// The programs that run its files, by their names after `#!`.
    #[serde(default)]
    interpreters: Vec<String>,
    acts: Option<Acts>,
}

/// A list of kinds. [`system`](crate::system) has the system's.
#[derive(Debug, Default)]
pub struct Kinds {
    kinds: Vec<Kind>,
    /// The place of each type and of each other name of one.
    types: HashMap<String, usize>,
    endings: HashMap<String, usize>,
    /// The bytes of the longest ending.
    longest: usize,
    names: HashMap<String, usize>,
    interpreters: HashMap<String, usize>,
}

impl Kinds {
    /// Reads the list in `folder`, a file `CLASS.toml` for each class of
    /// files.
    ///
    /// # Errors
    ///
    /// When a file is not there or does not read, saying which and why.
    pub fn read(folder: &Path) -> Result<Kinds, String> {
        let mut texts = Vec::new();
        for class in Class::ALL.into_iter().filter(|class| *class != Class::Folder) {
            let path = folder.join(class.word()).with_extension("toml");
            let text = fs::read_to_string(&path);
            texts.push((class, text.map_err(|e| format!("{}: {e}", path.display()))?));
        }
        Kinds::of_files(texts.iter().map(|(class, text)| (*class, text.as_str())))
    }

    /// The list that `files` are, the text of each class's file.
    ///
    /// # Errors
    ///
    /// When one does not read, saying which and why.
    pub fn of_files<'a>(
        files: impl IntoIterator<Item = (Class, &'a str)>,
    ) -> Result<Kinds, String> {
        let mut list = Kinds::default();
        for (class, text) in files {
            let within = |why: String| format!("{}.toml: {why}", class.word());
            let file: OfClass = toml::from_str(text).map_err(|e| within(e.to_string()))?;
            for mut row in file.rows {
                row.icon.get_or_insert_with(|| file.icon.clone());
                if row.parent.is_none() && file.parent.as_ref() != Some(&row.name) {
                    row.parent.clone_from(&file.parent);
                }
                let bytes: Result<_, _> =
                    row.bytes.iter().map(|text| Pattern::read(text)).collect();
                let bytes = bytes.map_err(|why| within(format!("{}: {why}", row.name)))?;
                list.add(Kind { place: list.kinds.len(), class, row, bytes });
            }
        }
        Ok(list)
    }

    fn add(&mut self, kind: Kind) {
        let place = kind.place;
        let note = |places: &mut HashMap<String, usize>, names: &[String]| {
            for name in names {
                places.entry(name.to_ascii_lowercase()).or_insert(place);
            }
        };
        note(&mut self.types, std::slice::from_ref(&kind.row.name));
        note(&mut self.types, &kind.row.also);
        note(&mut self.endings, &kind.row.endings);
        note(&mut self.names, &kind.row.names);
        note(&mut self.interpreters, &kind.row.interpreters);
        let longest = kind.row.endings.iter().map(String::len).max().unwrap_or(0);
        self.longest = self.longest.max(longest);
        self.kinds.push(kind);
    }

    /// The kinds, in their order.
    pub fn iter(&self) -> impl Iterator<Item = &Kind> {
        self.kinds.iter()
    }

    /// The kind whose name is the media type `name`, or that goes by it as
    /// well.
    #[must_use]
    pub fn by_type(&self, name: &str) -> Option<&Kind> {
        self.at(&self.types, &name.to_ascii_lowercase())
    }

    /// The kind that the ending `ending`, without its dot, tells.
    #[must_use]
    pub fn by_ending(&self, ending: &str) -> Option<&Kind> {
        self.at(&self.endings, &ending.to_ascii_lowercase())
    }

    /// The kind that a file's name tells, in any case: by the whole name,
    /// and else by the longest ending that the list has.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<&Kind> {
        let name = name.to_ascii_lowercase();
        if let Some(kind) = self.at(&self.names, &name) {
            return Some(kind);
        }
        // What stands before the first dot is no ending, nor is what
        // follows the dot of a hidden file.
        let endings = name.match_indices('.').filter(|(at, _)| *at > 0);
        let ending = |(at, _): (usize, &str)| {
            let ending = &name[at + 1..];
            if ending.len() > self.longest { None } else { self.at(&self.endings, ending) }
        };
        endings.map(ending).find(Option::is_some).flatten().or_else(|| self.library(&name))
    }

    /// The kind of a library whose name goes on with its version, as
    /// `libz.so.1.3` does.
    fn library(&self, name: &str) -> Option<&Kind> {
        let (stem, version) = name.split_once(".so.")?;
        let is_version = !version.is_empty()
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        if stem.is_empty() || !is_version { None } else { self.at(&self.endings, "so") }
    }

    /// The kind that a file's first bytes tell. `head` has [`HEAD`] of them,
    /// or all of a shorter file.
    ///
    /// Text that begins as no kind of the list does is [`TEXT`], and so is
    /// a file with nothing in it.
    ///
    /// [`HEAD`]: crate::HEAD
    #[must_use]
    pub fn by_head(&self, head: &[u8]) -> Option<&Kind> {
        if let Some(interpreter) = first_bytes::interpreter(head) {
            return self.by_interpreter(&interpreter).or_else(|| self.by_type(SCRIPT));
        }
        let text = first_bytes::text(head);
        let told = |kind: &Kind| {
            let fit = kind.bytes.iter().filter(|bytes| text.is_none() || bytes.tells_of_text());
            fit.filter_map(|bytes| bytes.weight(head)).max()
        };
        if let Some(kind) = self.first_of_most(told) {
            return Some(kind);
        }
        let text = text?;
        let told = |kind: &Kind| kind.row.text.iter().filter_map(|start| text.weight(start)).max();
        self.first_of_most(told).or_else(|| self.by_type(TEXT))
    }

    /// The first of the kinds that `weight` gives the most.
    fn first_of_most(&self, weight: impl Fn(&Kind) -> Option<usize>) -> Option<&Kind> {
        let mut most: Option<(usize, &Kind)> = None;
        for kind in &self.kinds {
            if let Some(weight) = weight(kind)
                && most.is_none_or(|(most, _)| weight > most)
            {
                most = Some((weight, kind));
            }
        }
        most.map(|(_, kind)| kind)
    }

    /// The kind of the scripts that the program `name` runs, whichever
    /// version of it its name goes on with: `python3.14`.
    fn by_interpreter(&self, name: &str) -> Option<&Kind> {
        let name = name.to_ascii_lowercase();
        let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-'));
        self.at(&self.interpreters, &name).or_else(|| self.at(&self.interpreters, bare))
    }

    /// The kind of the file `name` that begins with `head`.
    ///
    /// The name decides, and the first bytes where it says nothing. A
    /// file whose name is a script's and that begins as a program does is
    /// that program, since running it would start it.
    #[must_use]
    pub fn of(&self, name: &str, head: &[u8]) -> Option<&Kind> {
        let Some(named) = self.by_name(name) else { return self.by_head(head) };
        if named.acts() != Some(Acts::Script) {
            return Some(named);
        }
        let begins = self.by_head(head).filter(|kind| {
            matches!(kind.acts(), Some(Acts::Program | Acts::ForeignProgram | Acts::Library))
        });
        begins.or(Some(named))
    }

    /// What the file `name` is for, by its name alone.
    #[must_use]
    pub fn class_of(&self, name: &str) -> Class {
        self.by_name(name).map_or(Class::Other, Kind::class)
    }

    /// The types that `name` is a kind of in turn, itself first: whoever
    /// opens one of them opens it, and the first who does is asked first.
    ///
    /// After the types come their groups, such as `image/*`, and
    /// [`ANYTHING`]. `application/*` is no group, since nothing is alike in
    /// it. A type that the list has not is a kind of its group.
    #[must_use]
    pub fn opened_as(&self, name: &str) -> Vec<String> {
        self.opened_as_brought(name, |_| None)
    }

    /// [`opened_as`](Kinds::opened_as) where apps bring types of their own:
    /// `parent` gives what a type that the list has not is a kind of.
    #[must_use]
    pub fn opened_as_brought<'a>(
        &'a self,
        name: &'a str,
        parent: impl Fn(&str) -> Option<&'a str>,
    ) -> Vec<String> {
        let mut types: Vec<String> = Vec::new();
        let mut next = Some(name);
        while let Some(name) = next.filter(|_| types.len() < PARENTS_MAX) {
            let kind = self.by_type(name);
            let name = kind.map_or(name, Kind::name);
            if types.iter().any(|before| before == name) {
                break;
            }
            types.push(name.to_owned());
            next = match kind {
                Some(kind) => kind.row.parent.as_deref(),
                None => parent(name),
            };
        }
        for i in 0..types.len() {
            let group = types[i].split('/').next().filter(|group| *group != "application");
            let group = group.map(|group| format!("{group}/*"));
            types.extend(group.filter(|group| !types.contains(group)));
        }
        if types[0] != ANYTHING {
            types.retain(|name| name != ANYTHING);
            types.push(ANYTHING.to_owned());
        }
        types
    }

    fn at(&self, places: &HashMap<String, usize>, name: &str) -> Option<&Kind> {
        places.get(name).map(|place| &self.kinds[*place])
    }
}

#[cfg(test)]
mod tests;
