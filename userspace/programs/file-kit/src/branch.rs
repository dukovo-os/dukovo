// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The branch of a folder that Git keeps the history of: what the first line
//! of its `.git/HEAD` names. Nothing else of it is read, no setting of it
//! counts and no program is started, so a folder from anywhere can be looked
//! at. What somebody put there to lead a reader astray, as a link, a pipe or
//! a file without an end, is no branch: [`read`].

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use dukui::{FileRef, Text, t};
use file_work::holding::{real, top_of};
use file_work::places::is_away;
use manifest::unseen::hides_characters;
use sysapi::dir::Dir;

/// The most bytes read of a file. A branch's name is at most 255 bytes long
/// and a path 4,096, and what is longer is none of Git's making.
const READ_MAX: u64 = 4096;

/// How many characters of a name or a commit show where there is little room.
const SHORT: usize = 24;
const COMMIT: usize = 7;

/// What a folder is at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Branch {
    /// The branch with this name.
    Named(String),
    /// The commit with this hash, and no branch.
    At(String),
}

impl Branch {
    /// The one that the text of a `HEAD` names: none when Git would not have
    /// written it, or when a name holds a character that is not seen, as one
    /// that turns the direction of what comes after it.
    fn of(head: &str) -> Option<Branch> {
        let line = head.lines().next()?.trim_end();
        let Some(name) = line.strip_prefix("ref: refs/heads/") else {
            let is_hash = [40, 64].contains(&line.len());
            let is_hash = is_hash && line.bytes().all(|byte| byte.is_ascii_hexdigit());
            return is_hash.then(|| Branch::At(line.to_ascii_lowercase()));
        };
        let is_part = |part: &str| !part.is_empty() && !part.starts_with('.');
        let is_name = name.split('/').all(is_part)
            && !name.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
            && !hides_characters(name);
        is_name.then(|| Branch::Named(name.to_owned()))
    }

    /// It, as a small word beside the folder's name.
    #[must_use]
    pub fn short(&self) -> Text {
        match self {
            Branch::Named(name) if name.chars().count() > SHORT => {
                // Names that begin alike often differ at their end.
                let skipped = name.chars().count() - (SHORT / 2 - 1);
                let first: String = name.chars().take(SHORT / 2).collect();
                let last: String = name.chars().skip(skipped).collect();
                Text::data(&format!("{first}…{last}"))
            }
            _ => self.words(),
        }
    }

    /// It, where there is room.
    #[must_use]
    pub fn words(&self) -> Text {
        match self {
            Branch::Named(name) => Text::data(name),
            Branch::At(hash) => t!("file-kit-branch-at", commit = &hash[..COMMIT]),
        }
    }

    /// What the reader says of it among the words of the folder's row.
    #[must_use]
    pub fn spoken(&self) -> Text {
        match self {
            Branch::Named(name) => t!("file-kit-branch-spoken", name = name.as_str()),
            Branch::At(hash) => t!("file-kit-branch-at-spoken", commit = &hash[..COMMIT]),
        }
    }
}

/// The branch of a folder, and the file that says it.
#[derive(Clone, Debug)]
pub struct Found {
    /// What the folder is at.
    pub branch: Branch,
    /// Its `HEAD` as it was before it was read, so that a watch of it tells
    /// each change since.
    pub head: FileRef,
}

/// The branch of the folder at `folder`, for the person whose home is at
/// `home`; none for a folder that is no repository's. A `.git` that is a file
/// and names another folder, as in a second work tree, counts only when that
/// one is in the same home or on the same drive. Nothing on another computer
/// or a phone is asked unless `away` says so. This waits for the disk.
#[must_use]
pub fn read(folder: &str, home: &str, away: bool) -> Option<Found> {
    let may_go = |path: &str| away || !is_away(path);
    let folder = real(Path::new(folder), may_go)?;
    let at = Dir::open(folder.to_str()?).ok()?;
    let git = at.open_at(".git", false).ok().map(File::from)?;
    let git = if git.metadata().ok()?.is_dir() {
        folder.join(".git")
    } else {
        let told = first_of(git).ok()?;
        let told = told.lines().next()?.strip_prefix("gitdir: ")?;
        let other = real(&folder.join(told.trim_end()), may_go)?;
        if top_of(other.to_str()?, home) != top_of(folder.to_str()?, home) {
            return None;
        }
        other
    };
    let path = git.join("HEAD");
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let head = FileRef::at(path);
    head.metadata_blocking().ok()?;
    let text = Dir::open(git.to_str()?).ok()?.open_at("HEAD", false).ok()?;
    let branch = Branch::of(&first_of(File::from(text)).ok()?)?;
    Some(Found { branch, head })
}

/// All of the small text `file`.
///
/// # Errors
///
/// When it is no file, is larger than [`READ_MAX`], or is no text.
fn first_of(file: File) -> io::Result<String> {
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut text = String::new();
    // One byte more tells a larger one, whatever it says its size is.
    if file.take(READ_MAX + 1).read_to_string(&mut text)? as u64 > READ_MAX {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
