// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which files have words inside, and the text of those that are nothing
//! but text. What is inside all others is read by a program that is thrown
//! away after each file, since taking a file of a stranger apart is where
//! readers go wrong.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::class::Class;
use crate::walk::Inside;

/// How large a file is at the most whose inside is looked at.
pub const FILE_MOST: u64 = 16 << 20;

/// How many bytes of text of one file are read. A long book has about this
/// much.
pub const TEXT_MOST: usize = 2 << 20;

/// How many of a file's first bytes tell whether it is text.
const FIRST: usize = 8 << 10;

/// Whether to look for words inside a file of this class and size.
#[must_use]
pub fn may_have_words(class: Class, size: u64) -> bool {
    let of_words = matches!(class, Class::Text | Class::Document | Class::Song | Class::Other);
    of_words && (1..=FILE_MOST).contains(&size)
}

/// Reads files that are nothing but text, for a walk without findd(8).
#[derive(Clone, Copy, Debug)]
pub struct PlainText;

impl Inside for PlainText {
    fn text(&mut self, path: &Path, _name: &str) -> Option<String> {
        plain(&open(path).ok()?, TEXT_MOST).ok().flatten().map(|(text, _)| text)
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

/// The first `most` bytes of `file`, if it is text in UTF-8, and whether
/// there is more of it. None for anything else.
///
/// # Errors
///
/// What reading `file` fails with.
pub fn plain(file: &File, most: usize) -> io::Result<Option<(String, bool)>> {
    let mut bytes = Vec::new();
    file.take(FIRST as u64).read_to_end(&mut bytes)?;
    // No text has this byte, and nearly all else does.
    if bytes.contains(&0) {
        return Ok(None);
    }
    file.take((most as u64 + 1).saturating_sub(bytes.len() as u64)).read_to_end(&mut bytes)?;
    let more = bytes.len() > most;
    bytes.truncate(most);
    if bytes.starts_with(b"\xef\xbb\xbf") {
        bytes.drain(..3);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let whole = error.utf8_error();
            // The cut may go through a letter.
            if !more || whole.error_len().is_some() {
                return Ok(None);
            }
            let mut bytes = error.into_bytes();
            bytes.truncate(whole.valid_up_to());
            String::from_utf8(bytes).unwrap_or_default()
        }
    };
    Ok(Some((text, more)))
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use super::{FILE_MOST, PlainText, may_have_words, open, plain};
    use crate::class::Class;
    use crate::walk::Inside;

    fn read(name: &str, bytes: &[u8], most: usize) -> Option<(String, bool)> {
        let path = std::env::temp_dir().join(format!("finding-text-{}-{name}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        let read = plain(&File::open(&path).unwrap(), most).unwrap();
        fs::remove_file(&path).unwrap();
        read
    }

    #[test]
    fn only_files_are_opened() {
        let path = std::env::temp_dir().join(format!("finding-open-{}", std::process::id()));
        fs::write(&path, "the tax").unwrap();
        assert_eq!(PlainText.text(&path, "x").as_deref(), Some("the tax"));
        let link = path.with_extension("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(open(&link).is_err());
        assert!(open(&std::env::temp_dir()).is_err());
        fs::remove_file(link).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn text_is_read_as_far_as_asked() {
        let whole = |text: &str| Some((text.to_owned(), false));
        assert_eq!(read("whole", "é tax".as_bytes(), 100), whole("é tax"));
        assert_eq!(read("just", "é tax".as_bytes(), 6), whole("é tax"));
        assert_eq!(read("cut", "tax é".as_bytes(), 5), Some(("tax ".into(), true)));
        assert_eq!(read("marked", b"\xef\xbb\xbftax", 100), whole("tax"));
        assert_eq!(read("empty", b"", 100), whole(""));
        let long = "word ".repeat(10_000);
        assert_eq!(read("long", long.as_bytes(), 1 << 20), whole(&long));
    }

    #[test]
    fn what_is_no_text_is_none() {
        assert_eq!(read("zero", b"a\0b", 100), None);
        assert_eq!(read("latin", b"caf\xe9 au lait", 100), None);
        assert_eq!(read("half", b"caf\xc3", 100), None);
        assert_eq!(read("latin-cut", b"caf\xe9 au lait", 8), None);
    }

    #[test]
    fn pictures_and_large_files_are_not_looked_into() {
        assert!(may_have_words(Class::Document, FILE_MOST));
        assert!(!may_have_words(Class::Document, FILE_MOST + 1));
        assert!(!may_have_words(Class::Text, 0));
        assert!(!may_have_words(Class::Picture, 10) && !may_have_words(Class::Folder, 10));
    }
}
