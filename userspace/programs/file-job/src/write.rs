// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One file that is written as an administrator (ADR 1351): a text takes
//! the place of what a file held, and nothing else of the file changes.
//!
//! A copy gets its rights from the folder it goes to. This one has those of
//! the file it stands in for, all of them, or the file is not written: a
//! file of the system's must become neither more open nor more closed
//! because somebody changed a line in it.
//!
//! The text goes to a new file beside the old one, readable by root alone
//! until it has the old one's rights, is written out, and takes the name in
//! one step. So the name stands for the whole old file or the whole new one
//! at every moment, after a power cut too. The folder and the old file are
//! descriptors that whoever calls has held since it looked at them, and the
//! old file is compared once more right before that step.

use std::io;

use file_work::names::{is_part_of, part};
use file_work::plan::Seen;
use file_work::said::Why;
use file_work::write::{Hash, NotWritten, TEXT_MAX};
use sha2::{Digest, Sha256};

use crate::files::{Facts, Files, Held, Kind};
use crate::why::{because, why};

/// The mark of a file that is not yet whole, by which the next such write
/// finds what one left that the power cut off.
const MARK: u32 = 0x000e_d170;

/// The SHA-256 of `text`.
#[must_use]
pub fn hash(text: &[u8]) -> Hash {
    Sha256::digest(text).into()
}

/// A file that was looked at and is held open.
pub struct Old<'a, F: Files> {
    /// The folder it is in.
    pub folder: &'a F::Folder,
    /// Its name there.
    pub name: &'a str,
    /// The file, open to be read.
    pub file: &'a F::File,
    /// What it was.
    pub facts: Facts,
    /// What it held.
    pub hash: Hash,
}

impl<F: Files> Clone for Old<'_, F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: Files> Copy for Old<'_, F> {}

/// Reads all of `file`, which is `size` bytes long.
///
/// # Errors
///
/// What reading it fails with; [`Why::Changed`] if it has another length,
/// and [`Why::TooLarge`] past [`TEXT_MAX`].
pub fn read<F: Files>(files: &F, file: &F::File, size: u64) -> io::Result<Vec<u8>> {
    let len = usize::try_from(size).ok().filter(|_| size <= TEXT_MAX);
    let len = len.ok_or_else(|| because(Why::TooLarge))?;
    // One byte more shows that it has grown.
    let mut text = vec![0; len + 1];
    let mut at = 0;
    while at < text.len() {
        match files.read(file, at as u64, &mut text[at..])? {
            0 => break,
            read => at += read,
        }
    }
    if at != len {
        return Err(because(Why::Changed));
    }
    text.truncate(len);
    Ok(text)
}

/// Has `text` take the place of what the `old` file holds, and says which
/// file it is then.
///
/// # Errors
///
/// Why the file was not written: it is as it was then.
pub fn write<F: Files>(files: &F, old: Old<'_, F>, text: &[u8]) -> Result<Seen, NotWritten> {
    let Old { folder, name, .. } = old;
    is_still(files, old)?;
    clear(files, folder, name);
    let new = part(name, MARK, files.random());
    // Root's alone: the text may be of a file that not everyone reads.
    let file = files.create(folder, &new, 0o600).map_err(|e| not_written(&e))?;
    let done = fill(files, old, &file, text).and_then(|()| {
        is_still(files, old)?;
        files.replace(folder, &new, name).map_err(|e| not_written(&e))
    });
    if let Err(why) = done {
        // What is left of it goes with the next write.
        let _ = files.remove(folder, &new);
        return Err(why);
    }
    // It has the name. A drive that does not take this has the old file
    // after a power cut, or the new one, and is in trouble that everything
    // else on it meets too.
    let _ = files.sync(Held::Folder(folder));
    files.facts_of(Held::File(&file)).map(|facts| facts.seen).map_err(|e| not_written(&e))
}

/// Puts `text` and all that the `old` file has beside its content into
/// `file`, and has it on the drive.
fn fill<F: Files>(
    files: &F,
    old: Old<'_, F>,
    file: &F::File,
    text: &[u8],
) -> Result<(), NotWritten> {
    files.write(file, 0, text).map_err(|e| not_written(&e))?;
    // Whatever keeps the drive from it, the file is not the same without.
    files.become_like(old.file, file).map_err(|error| match why(&error) {
        Why::Full => NotWritten::Full,
        _ => NotWritten::NotKept,
    })?;
    let facts = files.facts_of(Held::File(file)).map_err(|e| not_written(&e))?;
    if (facts.owner, facts.mode) != (old.facts.owner, old.facts.mode) {
        return Err(NotWritten::NotKept);
    }
    files.sync(Held::File(file)).map_err(|e| not_written(&e))
}

/// Whether the name still stands for the `old` file, and that is as it was,
/// its rights and its content too.
fn is_still<F: Files>(files: &F, old: Old<'_, F>) -> Result<(), NotWritten> {
    let there = files.facts(old.folder, old.name).map_err(|e| not_written(&e))?;
    let is_it = |facts: &Facts| {
        facts.kind == Kind::File
            && (facts.seen, facts.mode, facts.owner)
                == (old.facts.seen, old.facts.mode, old.facts.owner)
    };
    if !there.as_ref().is_some_and(is_it) {
        return Err(NotWritten::Changed);
    }
    let held = files.facts_of(Held::File(old.file)).map_err(|e| not_written(&e))?;
    if !is_it(&held) {
        return Err(NotWritten::Changed);
    }
    // A program that has the file mapped can change it without the time
    // showing it at once.
    let text = read(files, old.file, held.seen.size).map_err(|e| not_written(&e))?;
    if hash(&text) == old.hash { Ok(()) } else { Err(NotWritten::Changed) }
}

/// Takes away what an earlier write of `name` left when the power went.
fn clear<F: Files>(files: &F, folder: &F::Folder, name: &str) {
    let before = part(name, MARK, 0);
    let before = before.rsplit_once('-').map_or("", |(before, _)| before);
    // It costs no more than room.
    let names = files.names(folder).unwrap_or_default();
    for left in names.iter().filter(|left| left.starts_with(before) && is_part_of(left, MARK)) {
        let _ = files.remove(folder, left);
    }
}

fn not_written(error: &io::Error) -> NotWritten {
    match why(error) {
        Why::Full => NotWritten::Full,
        // It went, or something else has its name.
        Why::Changed | Why::Missing => NotWritten::Changed,
        why => NotWritten::Failed(why),
    }
}

#[cfg(test)]
mod tests;
