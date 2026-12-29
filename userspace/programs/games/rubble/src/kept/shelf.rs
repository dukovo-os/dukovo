// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own walls: a folder with a `.rubble` file for each.
//!
//! Every file is read by the reader of strangers' files
//! ([`crate::walls::read`]), since anything may lie in the folder. One that
//! doesn't read is left where it is and named with its line. A wall is known
//! by the name of its file without the ending, which stays when the wall gets
//! another name, so its best score stays too.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use dukui::{FileError, FileRef};

use crate::walls::{self, MOST_BYTES, Wall, WallError};

/// The folder in the app's own.
pub const FOLDER: &str = "walls";
/// The ending of a wall's file.
pub const ENDING: &str = "rubble";
/// How many walls there can be.
pub const MOST: usize = 500;
/// The bytes of a file's name at most, without its ending: most file systems
/// take 255 with it.
const ID_BYTES: usize = 200;

/// The walls of a folder, and the files that are none.
#[derive(Debug, Default)]
pub struct Shelf {
    /// Each with the name of its file, in no order.
    pub walls: Vec<(String, Wall)>,
    /// The names of the files that don't read, and why.
    pub broken: Vec<(String, WallError)>,
    /// The names of the files beyond [`MOST`], which are not read.
    pub beyond: Vec<String>,
}

/// Whether `id` can be the name of a wall's file: it names one in the folder
/// and none elsewhere.
#[must_use]
pub fn is_id(id: &str) -> bool {
    (1..=ID_BYTES).contains(&id.len())
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.' | '(' | ')'))
}

/// An ID for a wall called `name`, which none of the `taken` is.
#[must_use]
pub fn id_for(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let mut id = words.collect::<Vec<_>>().join("-").to_lowercase();
    // Some letters have a mark of their own in lower case, which is none of
    // those that a file's name takes.
    id.retain(|c| c.is_alphanumeric() || c == '-');
    let id = &id[..id.floor_char_boundary(ID_BYTES - 8)];
    let id = if id.is_empty() { "wall" } else { id };
    let numbered = (2..).map(|number: u32| format!("{id}-{number}"));
    let mut all = std::iter::once(id.to_owned()).chain(numbered);
    all.find(|id| !taken(id)).unwrap_or_default()
}

/// Reads the walls in the app's folder at `path`: the first [`MOST`] files by
/// their names.
#[must_use]
pub fn read(path: &Path) -> Shelf {
    let mut names: Vec<String> = fs::read_dir(path.join(FOLDER))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let id = name.strip_suffix(ENDING)?.strip_suffix('.')?;
            is_id(id).then(|| id.to_owned())
        })
        .collect();
    names.sort_unstable();
    let beyond = names.split_off(names.len().min(MOST));
    let mut shelf = Shelf { beyond, ..Shelf::default() };
    for id in names {
        match read_one(&file(path, &id)) {
            Some(Ok(wall)) => shelf.walls.push((id, wall)),
            Some(Err(why)) => shelf.broken.push((id, why)),
            // It went meanwhile, or it is a folder.
            None => {}
        }
    }
    shelf
}

/// The file of the wall `id` in the app's folder at `path`.
#[must_use]
pub fn file(path: &Path, id: &str) -> std::path::PathBuf {
    path.join(FOLDER).join(format!("{id}.{ENDING}"))
}

/// The wall in the file at `path`; none if it can't be read at all. No more
/// is read than says that a file is too large.
fn read_one(path: &Path) -> Option<Result<Wall, WallError>> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(MOST_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    Some(walls::read(&bytes))
}

/// Writes `wall` as the wall `id`.
///
/// # Errors
///
/// The folder can't be made or the file can't be written.
pub fn write(path: &Path, id: &str, wall: &Wall) -> Result<(), FileError> {
    fs::create_dir_all(path.join(FOLDER)).map_err(FileError::from)?;
    FileRef::at(file(path, id)).write_blocking(wall.text().as_bytes())
}

/// Takes the file of the wall `id` away.
///
/// # Errors
///
/// The file is there and can't be taken away.
pub fn remove(path: &Path, id: &str) -> Result<(), FileError> {
    match fs::remove_file(file(path, id)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(FileError::from(error)),
        _ => Ok(()),
    }
}
