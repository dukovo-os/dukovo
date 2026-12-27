// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What there is at a path, for a window that waits for the answer.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{fs, thread};

/// How long what waits for a size waits for it.
pub const SOON: Duration = Duration::from_millis(500);

/// How long a window that opens waits to hear of the folder it begins in.
const AT_ONCE: Duration = Duration::from_millis(50);

/// Whether a folder is at `path`. One on a drive that takes its time to say
/// so counts as there: the window says what comes of it.
#[must_use]
pub fn is_folder(path: &str) -> bool {
    let (sender, receiver) = mpsc::channel();
    let path = path.to_owned();
    thread::spawn(move || sender.send(Path::new(&path).is_dir()));
    receiver.recv_timeout(AT_ONCE).unwrap_or(true)
}

/// What the files and folders at `paths` take, in bytes, with everything in
/// them, or nothing if that is not known after the time `within`: they may
/// be many, on a slow drive. What cannot be looked at counts for nothing.
#[must_use]
pub fn taken(paths: Vec<String>, within: Duration) -> Option<u64> {
    let until = Instant::now() + within;
    let (sender, receiver) = mpsc::channel();
    // A drive can hold a single look at it up for longer than that.
    thread::spawn(move || {
        let bytes = paths.iter().map(|path| of_all(Path::new(path), until)).sum::<Option<u64>>();
        let _ = sender.send(bytes);
    });
    receiver.recv_timeout(within).ok().flatten()
}

/// The bytes that what is at `path` takes, unless it is later than `until`
/// before they are counted.
fn of_all(path: &Path, until: Instant) -> Option<u64> {
    if Instant::now() > until {
        return None;
    }
    let Ok(facts) = fs::symlink_metadata(path) else { return Some(0) };
    if !facts.is_dir() {
        return Some(facts.len());
    }
    let inside = fs::read_dir(path).into_iter().flatten().flatten();
    inside.map(|entry| of_all(&entry.path(), until)).sum()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{is_folder, taken};
    use crate::scratch::Scratch;

    #[test]
    fn a_folder_is_there_and_a_file_is_none() {
        let scratch = Scratch::new();
        scratch.write("old/a.txt", "12345");
        let is = |name| is_folder(&scratch.path(name));
        assert!(is("old") && !is("old/a.txt") && !is("gone"));
    }

    #[test]
    fn a_folder_takes_what_its_files_do() {
        let scratch = Scratch::new();
        scratch.write("old/a.txt", "12345");
        scratch.write("old/deep/b.txt", "123");
        let taken = |name| taken(vec![scratch.path(name)], Duration::from_secs(20));
        assert_eq!(taken("old"), Some(8));
        assert_eq!(taken("old/a.txt"), Some(5));
        assert_eq!(taken("gone"), Some(0));
    }

    #[test]
    fn a_size_that_takes_too_long_to_count_is_unknown() {
        let scratch = Scratch::new();
        scratch.write("old/a.txt", "12345");
        assert_eq!(taken(vec![scratch.path("old")], Duration::ZERO), None);
    }
}
