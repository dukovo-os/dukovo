// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of kinds and what a file's name says.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use self::built::{BYTES, KINDS, OF, PATTERNS, WORDS};
use self::form::{EMPTY, slots};
use crate::{ANYTHING, SCRIPT, TEXT, first_bytes};

pub(crate) mod form;
#[cfg(test)]
mod source;

/// What the build script made of `userspace/types`: all words one after the
/// other, all patterns, the place of each, and the kinds, which say where
/// theirs are. The words that a kind is found by have a table each.
mod built {
    use super::{Acts, Class, Kind, Part, Place};

    include!(concat!(env!("OUT_DIR"), "/list.rs"));
}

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Where a word of the list is among all words, or a pattern among all
/// patterns, with how long it is in the last byte.
#[derive(Clone, Copy)]
struct Place(u32);

impl Place {
    fn range(self) -> Range<usize> {
        let begins = (self.0 >> 8) as usize;
        begins..begins + (self.0 & 0xff) as usize
    }

    /// The word that is there.
    fn word(self) -> &'static str {
        &built::TEXT[self.range()]
    }
}

/// Which of the places of words, or of patterns, are a kind's: from the first
/// number to before the second.
#[derive(Clone, Copy)]
struct Part(u16, u16);

impl Part {
    fn of(self, places: &'static [Place]) -> impl ExactSizeIterator<Item = Place> + Clone {
        places[usize::from(self.0)..usize::from(self.1)].iter().copied()
    }

    fn words(self) -> impl ExactSizeIterator<Item = &'static str> + Clone {
        self.of(WORDS).map(Place::word)
    }
}

/// A kind of files.
///
/// Kinds are in the order of the list: a class after the other, and in
/// each what is alike together.
pub struct Kind {
    place: u16,
    class: Class,
    acts: Option<Acts>,
    words: Place,
    icon: Place,
    /// The type it is a kind of.
    parent: Option<Place>,
    /// Its name and the others it goes by.
    types: Part,
    endings: Part,
    /// What its files begin with if they are text, in any case.
    starts: Part,
    /// How its files begin.
    patterns: Part,
}

impl Kind {
    /// Its name, a media type: `image/jpeg`.
    #[must_use]
    pub fn name(&self) -> &'static str {
        WORDS[usize::from(self.types.0)].word()
    }

    /// The other names it goes by.
    pub fn also(&self) -> impl ExactSizeIterator<Item = &'static str> + Clone {
        self.types.words().skip(1)
    }

    /// What a person calls it, in English: "JPEG picture".
    #[must_use]
    pub fn words(&self) -> &'static str {
        self.words.word()
    }

    /// Its icon's name in the system's set.
    #[must_use]
    pub fn icon(&self) -> &'static str {
        self.icon.word()
    }

    /// The endings of its files' names, without the dot, the usual one
    /// first.
    pub fn endings(&self) -> impl ExactSizeIterator<Item = &'static str> + Clone {
        self.endings.words()
    }

    /// What its files are for.
    #[must_use]
    pub fn class(&self) -> Class {
        self.class
    }

    /// How its files can act, if they can.
    #[must_use]
    pub fn acts(&self) -> Option<Acts> {
        self.acts
    }

    /// Whether apps may say that they open it. What runs, installs or
    /// starts something has no app. A script has, since it is text.
    #[must_use]
    pub fn has_apps(&self) -> bool {
        matches!(self.acts, None | Some(Acts::Script))
    }

    /// How its files begin, for [`first_bytes::weight`].
    fn patterns(&self) -> impl Iterator<Item = &'static [u8]> {
        self.patterns.of(PATTERNS).map(|place| &BYTES[place.range()])
    }
}

impl fmt::Debug for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Kind").field(&self.name()).finish()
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

/// The list of kinds. [`system`](crate::system) has it.
///
/// It is built into each program that asks for it: nothing is read or made
/// ready for it as a program starts.
#[derive(Debug)]
pub struct Kinds {
    kinds: &'static [Kind],
    /// The tables of the words that a kind is found by: in each slot the
    /// number of a word, or [`EMPTY`].
    types: &'static [u16],
    endings: &'static [u16],
    names: &'static [u16],
    interpreters: &'static [u16],
}

/// The system's.
pub(crate) static SYSTEM: Kinds = Kinds {
    kinds: KINDS,
    types: built::TYPES,
    endings: built::ENDINGS,
    names: built::NAMES,
    interpreters: built::INTERPRETERS,
};

impl Kinds {
    /// The kinds, in their order.
    pub fn iter(&self) -> impl Iterator<Item = &'static Kind> {
        self.kinds.iter()
    }

    /// The kind whose name is the media type `name`, or that goes by it as
    /// well.
    #[must_use]
    pub fn by_type(&self, name: &str) -> Option<&'static Kind> {
        found(self.types, name)
    }

    /// The kind that the ending `ending`, without its dot, tells.
    #[must_use]
    pub fn by_ending(&self, ending: &str) -> Option<&'static Kind> {
        found(self.endings, ending)
    }

    /// The kind that a file's name tells, in any case: by the whole name,
    /// and else by the longest ending that the list has.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<&'static Kind> {
        if let Some(kind) = found(self.names, name) {
            return Some(kind);
        }
        // What stands before the first dot is no ending, nor is what
        // follows the dot of a hidden file.
        let endings = name.match_indices('.').filter(|(at, _)| *at > 0);
        let mut endings = endings.map(|(at, _)| &name[at + 1..]);
        endings
            .find_map(|ending| {
                (ending.len() <= built::LONGEST).then(|| self.by_ending(ending)).flatten()
            })
            .or_else(|| self.library(&name.to_ascii_lowercase()))
    }

    /// The kind of a library whose name, in lowercase, goes on with its
    /// version, as `libz.so.1.3` does.
    fn library(&self, name: &str) -> Option<&'static Kind> {
        let (stem, version) = name.split_once(".so.")?;
        let is_version = !version.is_empty()
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        if stem.is_empty() || !is_version { None } else { self.by_ending("so") }
    }

    /// The kind that a file's first bytes tell. `head` has [`HEAD`] of them,
    /// or all of a shorter file.
    ///
    /// Text that begins as no kind of the list does is [`TEXT`], and so is
    /// a file with nothing in it.
    ///
    /// [`HEAD`]: crate::HEAD
    #[must_use]
    pub fn by_head(&self, head: &[u8]) -> Option<&'static Kind> {
        if let Some(interpreter) = first_bytes::interpreter(head) {
            return self.by_interpreter(&interpreter).or_else(|| self.by_type(SCRIPT));
        }
        let text = first_bytes::text(head);
        let told = |kind: &Kind| {
            let weights = kind.patterns().filter_map(|pattern| first_bytes::weight(pattern, head));
            weights.filter(|weight| text.is_none() || first_bytes::tells_of_text(*weight)).max()
        };
        if let Some(kind) = self.first_of_most(told) {
            return Some(kind);
        }
        let text = text?;
        let told = |kind: &Kind| kind.starts.words().filter_map(|start| text.weight(start)).max();
        self.first_of_most(told).or_else(|| self.by_type(TEXT))
    }

    /// The first of the kinds that `weight` gives the most.
    fn first_of_most(&self, weight: impl Fn(&Kind) -> Option<usize>) -> Option<&'static Kind> {
        let mut most: Option<(usize, &Kind)> = None;
        for kind in self.kinds {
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
    fn by_interpreter(&self, name: &str) -> Option<&'static Kind> {
        let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-'));
        found(self.interpreters, name).or_else(|| found(self.interpreters, bare))
    }

    /// The kind of the file `name` that begins with `head`.
    ///
    /// The name decides, and the first bytes where it says nothing. A
    /// file whose name is a script's and that begins as a program does is
    /// that program, since running it would start it.
    #[must_use]
    pub fn of(&self, name: &str, head: &[u8]) -> Option<&'static Kind> {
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
    pub fn opened_as<'a>(&self, name: &'a str) -> Vec<Cow<'a, str>> {
        self.opened_as_brought(name, |_| None)
    }

    /// [`opened_as`](Kinds::opened_as) where apps bring types of their own:
    /// `parent` gives what a type that the list has not is a kind of.
    #[must_use]
    pub fn opened_as_brought<'a>(
        &self,
        name: &'a str,
        parent: impl Fn(&str) -> Option<&'a str>,
    ) -> Vec<Cow<'a, str>> {
        let mut types: Vec<Cow<'a, str>> = Vec::new();
        let mut next = Some(name);
        while let Some(name) = next.filter(|_| types.len() < PARENTS_MAX) {
            let kind = self.by_type(name);
            let name = if let Some(kind) = kind { kind.name() } else { name };
            if types.iter().any(|before| before == name) {
                break;
            }
            types.push(Cow::Borrowed(name));
            next = match kind {
                Some(kind) => kind.parent.map(Place::word),
                None => parent(name),
            };
        }
        for i in 0..types.len() {
            let group = types[i].split('/').next().filter(|group| *group != "application");
            let group = group.map(|group| Cow::Owned(format!("{group}/*")));
            types.extend(group.filter(|group| !types.contains(group)));
        }
        if types[0] != ANYTHING {
            types.retain(|name| name != ANYTHING);
            types.push(Cow::Borrowed(ANYTHING));
        }
        types
    }
}

/// The kind that `table` has for `word`, in any case.
fn found(table: &[u16], word: &str) -> Option<&'static Kind> {
    let taken = slots(word, table.len()).map(|slot| table[slot]).take_while(|slot| *slot != EMPTY);
    let mut numbers = taken.map(usize::from);
    let number = numbers.find(|number| WORDS[*number].word().eq_ignore_ascii_case(word))?;
    KINDS.get(usize::from(OF[number]))
}

#[cfg(test)]
mod tests;
