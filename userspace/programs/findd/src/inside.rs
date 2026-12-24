// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words inside files.

use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use finding::letters::cut;
use finding::text;
use finding::walk::Inside;

/// How many bytes of text of one file are read. A long book has about this
/// much.
pub const TEXT_MOST: usize = 2 << 20;

/// How many different words of one file are kept. What has more is a list
/// of numbers or a table of data.
const WORDS_MOST: usize = 50_000;

/// What reading a file came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// It has this text; its title, if it has one, with it.
    Text(String),
    /// It has none that anyone here can read, and will not until it
    /// changes.
    Nothing,
    /// It could not be read now, and can be tried again.
    Later,
}

/// Reads the text of files.
pub trait Reads: Send + Sync {
    /// The first `most` bytes of the text of `file`, whose name is `name`.
    fn read(&self, file: &File, name: &str, most: usize) -> Read;
}

/// Reads files that are nothing but text.
#[derive(Clone, Copy, Debug)]
pub struct Plain;

impl Reads for Plain {
    fn read(&self, file: &File, _name: &str, most: usize) -> Read {
        match text::plain(file, most) {
            Ok(Some((text, _))) => Read::Text(text),
            // A drive that fails to read it once does so again.
            Ok(None) | Err(_) => Read::Nothing,
        }
    }
}

/// Opens the file at `path` to read it: only a file, and no link to one.
///
/// # Errors
///
/// What opening it fails with; `ErrorKind::InvalidInput` for what is no
/// file.
pub fn open(path: &Path) -> io::Result<File> {
    // Without waiting, or a pipe would be waited for before it can be told
    // from a file.
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file = File::options().read(true).custom_flags(flags).open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(io::ErrorKind::InvalidInput.into()) }
}

/// The different words of `text`, folded, with a space between each two:
/// what the index keeps of it.
#[must_use]
pub fn words(text: &str) -> String {
    let mut words = BTreeSet::new();
    cut(text, |_, word| {
        if !words.contains(word) && words.len() < WORDS_MOST {
            words.insert(word.to_owned());
        }
    });
    let mut all = String::with_capacity(words.iter().map(|word| word.len() + 1).sum());
    for word in &words {
        all.push_str(word);
        all.push(' ');
    }
    all
}

/// Reads the files of a walk through folders that are in no index.
pub struct ForWalk<'a>(pub &'a dyn Reads);

impl Inside for ForWalk<'_> {
    fn text(&mut self, path: &Path, name: &str) -> Option<String> {
        match self.0.read(&open(path).ok()?, name, TEXT_MOST) {
            Read::Text(text) => Some(text),
            Read::Nothing | Read::Later => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Plain, Read, Reads, open, words};

    #[test]
    fn each_word_is_kept_once() {
        assert_eq!(words("The tax, the TAX; Été 2026"), "2026 ete tax the ");
        assert_eq!(words(" ,;"), "");
    }

    #[test]
    fn only_files_are_opened() {
        let path = std::env::temp_dir().join(format!("findd-inside-{}", std::process::id()));
        fs::write(&path, "the tax").unwrap();
        let read = Plain.read(&open(&path).unwrap(), "x", 100);
        assert_eq!(read, Read::Text("the tax".into()));
        fs::write(&path, "a\0b").unwrap();
        assert_eq!(Plain.read(&open(&path).unwrap(), "x", 100), Read::Nothing);
        let link = path.with_extension("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(open(&link).is_err());
        assert!(open(&std::env::temp_dir()).is_err());
        fs::remove_file(link).unwrap();
        fs::remove_file(path).unwrap();
    }
}
