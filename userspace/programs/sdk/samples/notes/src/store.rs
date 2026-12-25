//! The notes on disk: one text file for each, `NUMBER.txt`, in the app's own
//! folder. These calls read and write the disk, so the window makes them in
//! tasks and never while it draws.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use dukui::serde::{Deserialize, Serialize};

/// The most notes kept: more than a person writes by hand, and few enough to
/// hold them all in memory.
pub const MOST_NOTES: usize = 1000;

/// The most characters in a note: some thirty pages.
pub const MOST_CHARS: usize = 65_536;

/// The most bytes read from a note's file: `MOST_CHARS` of the widest
/// characters.
const MOST_BYTES: u64 = 4 * MOST_CHARS as u64;

/// What the folder held. A command carries it to the window, and a recording
/// of the app, which `dukovo run --watch` makes, holds what commands carry.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(crate = "dukui::serde")]
pub struct Loaded {
    pub notes: BTreeMap<u32, String>,
    /// The highest number a note's file has, read or not, so that a new
    /// note never takes the place of one.
    pub last: u32,
    /// How many note files could not be read, such as one that is too large
    /// or is no text.
    pub unread: usize,
}

/// Reads the notes in `folder`, the newest `MOST_NOTES` of them.
pub fn load(folder: &Path) -> io::Result<Loaded> {
    let mut numbers: Vec<u32> = Vec::new();
    for entry in fs::read_dir(folder)? {
        if let Some(number) = entry?.file_name().to_str().and_then(number_of) {
            numbers.push(number);
        }
    }
    numbers.sort_unstable_by(|a, b| b.cmp(a));
    let mut loaded = Loaded {
        last: numbers.first().copied().unwrap_or(0),
        ..Loaded::default()
    };
    for number in numbers.into_iter().take(MOST_NOTES) {
        match read(&path_of(folder, number)) {
            Ok(text) => {
                loaded.notes.insert(number, text);
            }
            Err(_) => loaded.unread += 1,
        }
    }
    Ok(loaded)
}

/// Writes a note's file whole, beside it and then moved into its place, so
/// that a full disk leaves the old one.
pub fn save(folder: &Path, number: u32, text: &str) -> io::Result<()> {
    let partial = folder.join(format!("{number}.partial"));
    fs::write(&partial, text)?;
    fs::rename(&partial, path_of(folder, number))
}

/// Takes a note's file away.
pub fn remove(folder: &Path, number: u32) -> io::Result<()> {
    match fs::remove_file(path_of(folder, number)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn path_of(folder: &Path, number: u32) -> PathBuf {
    folder.join(format!("{number}.txt"))
}

/// The number of the note whose file has this name, if it is a note's.
fn number_of(name: &str) -> Option<u32> {
    let digits = name.strip_suffix(".txt")?;
    let number = digits.parse::<u32>().ok()?;
    (digits == number.to_string()).then_some(number)
}

fn read(path: &Path) -> io::Result<String> {
    if fs::metadata(path)?.len() > MOST_BYTES {
        return Err(io::Error::other("the note is too large"));
    }
    fs::read_to_string(path)
}
