// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A box for an AI client that runs in a terminal (ADR 1311): what it is
//! made of, which folders it may be given, and where it is kept.
//!
//! A box is a name, the folders the person picked, the program it starts
//! and whether it has the internet ([`Boxed`]). `actions box` makes and
//! starts one, bundle(1) builds what the program sees, and actionsd(8)
//! keeps what the person allowed for the four of them together. All three
//! take the box from here, and each checks it anew with [`Boxed::check`],
//! as it reaches them from another process.
//!
//! [`usable`] says whether a folder can be given, and [`Boxes`] keeps the
//! boxes of one person. If a box that ran yesterday does not start, the
//! sentence says which folder has changed; `box.json` in the box's folder
//! has what it was made with.

mod store;

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use store::{Boxes, Held};

/// The longest name, in characters: it stands before each line of the
/// box's shell and on the cards.
pub const NAME_MOST: usize = 32;

/// The most folders of one box: a card and the first line name them all.
pub const FOLDERS_MOST: usize = 16;

/// The most words of the program and its arguments.
pub const WORDS_MOST: usize = 64;

/// The most bytes of a box as JSON. actionsd reads it as the first line of
/// a connection before it knows who asks, so it is bounded there.
pub const BOX_MOST: usize = 8 * 1024;

/// The file that a program in a box finds its box in. No program of the box
/// can write it, and outside of a box there is none.
pub const MARK: &str = "/system/live/box/box.json";

/// What `actions box` takes in the place of a name.
const COMMANDS: [&str; 2] = ["list", "remove"];

/// Places below the home that no box sees: keys, and the boxes themselves.
/// A box that could write another's record would choose the folders of its
/// next start.
pub const HIDDEN: [&str; 6] =
    [".ssh", ".gnupg", ".local/share/keyrings", ".config/age", ".local/state/actions", ".netrc"];

/// Files below the home that decide what starts outside of the box, beside
/// those the desktop runs (ADR 1214): what a shell reads as it starts, and
/// git's own settings, which name programs. A box reads them alone.
pub const STARTS: [&str; 14] = [
    ".nukesh_profile",
    ".nukesh_login",
    ".nukesh_logout",
    ".nukeshrc",
    ".config/nukesh",
    ".profile",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".bashrc",
    ".zshrc",
    ".zshenv",
    ".gitconfig",
    ".config/git",
];

/// Where the programs are that the person added, below the home: a session
/// finds commands there, so no box is given it.
pub const PROGRAMS: &str = "applications";

/// A folder of the person's in a box.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    /// Its real path, which is the same in the box.
    pub path: String,
    /// Whether programs in the box change it, or read it alone.
    pub write: bool,
}

/// A box. What the person allows an AI client in it is kept for all of this
/// together, so a box with another folder, another program or the internet
/// is asked about again.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boxed {
    /// One word, which [`name_ok`] takes.
    pub name: String,
    /// In the order the person gave them. The program starts in the first.
    pub folders: Vec<Folder>,
    /// The program and its arguments; none for a shell.
    pub program: Vec<String>,
    /// Whether it reaches the internet.
    pub internet: bool,
}

impl Boxed {
    /// Checks what another process gives as a box. Whether the folders are
    /// there is [`usable`]'s to say.
    ///
    /// # Errors
    ///
    /// What is wrong with it, in words for the person.
    pub fn check(&self) -> Result<(), String> {
        name_ok(&self.name)?;
        if self.folders.is_empty() || self.folders.len() > FOLDERS_MOST {
            return Err(format!("a box has 1 to {FOLDERS_MOST} folders"));
        }
        if self.program.len() > WORDS_MOST {
            return Err(format!("the program has more than {WORDS_MOST} arguments"));
        }
        let paths = self.folders.iter().map(|folder| &folder.path);
        if paths.chain(self.program.first()).any(|text| !shows(text)) {
            return Err("a path in it is empty or has a control character".into());
        }
        for (index, folder) in self.folders.iter().enumerate() {
            if !Path::new(&folder.path).is_absolute() {
                return Err(format!("{} is no whole path", folder.path));
            }
            for other in &self.folders[index + 1..] {
                apart(&folder.path, &other.path)?;
            }
        }
        if self.json()?.len() > BOX_MOST {
            return Err("its folders and its program's arguments are too long together".into());
        }
        Ok(())
    }

    /// The box as one line of JSON.
    ///
    /// # Errors
    ///
    /// None in practice.
    pub fn json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|err| err.to_string())
    }

    /// Reads a box and checks it.
    ///
    /// # Errors
    ///
    /// Why it is none.
    pub fn read(json: &[u8]) -> Result<Boxed, String> {
        if json.len() > BOX_MOST {
            return Err("it is too long".into());
        }
        let read: Boxed = serde_json::from_slice(json).map_err(|err| err.to_string())?;
        read.check()?;
        Ok(read)
    }

    /// What the program's name is: its file's, or the shell's.
    #[must_use]
    pub fn program_name(&self) -> &str {
        let word = self.program.first().map_or("nukesh", String::as_str);
        word.rsplit('/').next().unwrap_or(word)
    }

    /// The line that `actions box` begins with, for the home `home`.
    #[must_use]
    pub fn first_line(&self, home: &str) -> String {
        let folders = self.folders.iter().map(|folder| {
            let read = if folder.write { "" } else { " (to read)" };
            format!("{}{read}", shortened(&folder.path, home))
        });
        let folders = folders.collect::<Vec<_>>().join(", ");
        let internet = if self.internet { "with the internet" } else { "without the internet" };
        format!("Box “{}”: {folders}, {internet}.", self.name)
    }
}

/// `path` as a person writes it, `~` for the home.
#[must_use]
pub fn shortened(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some("") => "~".into(),
        Some(rest) if rest.starts_with('/') && home.len() > 1 => format!("~{rest}"),
        _ => path.into(),
    }
}

/// Whether `text` can be shown and passed on: not empty, with no control
/// character.
fn shows(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

/// Whether a box's name can have the character: a name is a folder's name,
/// a word on the command line and part of the shell's prompt.
fn in_names(letter: char) -> bool {
    letter.is_alphanumeric() || "-_.".contains(letter)
}

/// Checks a box's name.
///
/// # Errors
///
/// Why it can be none, in words for the person.
pub fn name_ok(name: &str) -> Result<(), String> {
    if COMMANDS.contains(&name) {
        return Err(format!("a box cannot be called {name}, which is a command of actions box"));
    }
    let begins = name.chars().next().is_some_and(char::is_alphanumeric);
    if !begins || name.chars().count() > NAME_MOST || !name.chars().all(in_names) {
        return Err(format!(
            "{name:?} cannot be a box's name: a name is 1 to {NAME_MOST} letters, digits, dots, \
             dashes and underscores, and begins with a letter or a digit"
        ));
    }
    Ok(())
}

/// The name of a box for the folder at `path`: the folder's, as far as a
/// box's name can have it.
#[must_use]
pub fn name_for(path: &str) -> String {
    let folder = path.rsplit('/').next().unwrap_or(path);
    let name: String = folder
        .chars()
        .skip_while(|letter| !letter.is_alphanumeric())
        .map(|letter| if in_names(letter) { letter } else { '-' })
        .take(NAME_MOST)
        .collect();
    let name = name.trim_end_matches('-');
    if name_ok(name).is_ok() { name.into() } else { "box".into() }
}

/// Whether `path` is the folder `folder` or in it.
#[must_use]
pub fn is_within(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Refuses two folders of one box when one holds the other: the inner one
/// is in the box already, and what it is given alone would not hold.
fn apart(one: &str, other: &str) -> Result<(), String> {
    let (inner, outer) = if is_within(one, other) {
        (one, other)
    } else if is_within(other, one) {
        (other, one)
    } else {
        return Ok(());
    };
    if inner == outer {
        return Err(format!("{inner} is given twice"));
    }
    Err(format!("{inner} is in {outer}, which the box has already: give one of them"))
}

/// Why a box cannot have a folder, and nor can an app in place (ADR 1471).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// There is nothing at its path, or no folder, or it cannot be looked at.
    Missing,
    /// A link leads to it.
    Link,
    /// Its path has characters that do not show.
    Name,
    /// It is the home folder, or holds it.
    Home,
    /// It is in a folder of keys, or in one that decides what starts.
    Keys,
    /// It is the system's, another person's, or holds applications.
    System,
}

/// A folder that is kept from a program: why, and in words for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotUsable {
    /// Why.
    pub why: Kept,
    /// The same in words, with the folder's path.
    pub words: String,
}

impl NotUsable {
    fn of(why: Kept, words: impl Into<String>) -> NotUsable {
        NotUsable { why, words: words.into() }
    }
}

/// The real path of the folder at `given`, if a box of the person whose
/// home is `home` can have it.
///
/// # Errors
///
/// Which folder cannot be given and why, in words for the person.
pub fn usable(given: &Path, home: &str) -> Result<String, String> {
    usable_or_why(given, home).map_err(|not| not.words)
}

/// [`usable`], for one who has words of its own for each reason.
///
/// # Errors
///
/// Why the folder cannot be given.
pub fn usable_or_why(given: &Path, home: &str) -> Result<String, NotUsable> {
    let not = NotUsable::of;
    let shown = given.display();
    let whole =
        std::path::absolute(given).map_err(|err| not(Kept::Missing, format!("{shown}: {err}")))?;
    let found = fs::symlink_metadata(&whole).map_err(|err| {
        let words = match err.kind() {
            io::ErrorKind::NotFound => {
                format!("{shown} is not there: it was moved or removed, or never made")
            }
            _ => format!("{shown} cannot be looked at: {err}"),
        };
        not(Kept::Missing, words)
    })?;
    let real = fs::canonicalize(&whole)
        .map_err(|err| not(Kept::Missing, format!("{shown} cannot be used: {err}")))?;
    if found.is_symlink() {
        // What a link leads to can change between two starts, and the box
        // would have a folder that nobody picked.
        let words = format!("{shown} is a link to {}: give the folder itself", real.display());
        return Err(not(Kept::Link, words));
    }
    if !found.is_dir() {
        return Err(not(Kept::Missing, format!("{shown} is no folder")));
    }
    let real = real.into_os_string().into_string().ok().filter(|path| shows(path));
    let Some(real) = real else {
        let words = format!("{shown} has a name that a box cannot take: rename it");
        return Err(not(Kept::Name, words));
    };
    let unknown = |words: String| not(Kept::System, words);
    let home = fs::canonicalize(home).map_err(|err| unknown(format!("your home folder: {err}")))?;
    let home = home
        .into_os_string()
        .into_string()
        .map_err(|_| unknown("your home folder's name is no text".into()))?;
    allowed(&real, &home)?;
    Ok(real)
}

/// Whether the folder at the real path `real` is one that a box may have,
/// for the home at the real path `home`.
fn allowed(real: &str, home: &str) -> Result<(), NotUsable> {
    let not = |why, words| Err(NotUsable::of(why, words));
    if real == home {
        let words = format!(
            "{real} is your home folder, with your keys and what starts by itself: give the \
             folders in it that the program needs"
        );
        return not(Kept::Home, words);
    }
    if is_within(home, real) {
        let words =
            format!("{real} holds your home folder: give the folders that the program needs");
        return not(Kept::Home, words);
    }
    let Some(inner) = real.strip_prefix(home).and_then(|rest| rest.strip_prefix('/')) else {
        // Below these two each folder is a disk or one that people share.
        if ["/shared/", "/volumes/"].iter().any(|root| real.starts_with(root)) {
            return Ok(());
        }
        let words = format!(
            "{real} is the system's or another person's: a box takes folders in your home, in \
             /shared and on the disks in /volumes"
        );
        return not(Kept::System, words);
    };
    if is_within(inner, PROGRAMS) {
        let words = format!("{real} is where your applications are: a box cannot have it");
        return not(Kept::System, words);
    }
    if let Some(place) = HIDDEN.iter().find(|place| is_within(inner, place)) {
        let words =
            format!("{real} is in ~/{place}, which holds keys or your boxes: no box has it");
        return not(Kept::Keys, words);
    }
    if let Some(place) = STARTS.iter().find(|place| is_within(inner, place)) {
        let words = format!("{real} is in ~/{place}, which decides what starts: no box has it");
        return not(Kept::Keys, words);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
