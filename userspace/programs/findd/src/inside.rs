// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words inside files.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;

use file_inside::Workers;
use file_work::inside::Nothing;
use finding::letters::cut;
use finding::text::{self, TEXT_MOST, open};
use finding::walk::Inside;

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

/// Reads files of every kind that has words: here what is nothing but text,
/// and each other in a process of its own, file-worker(8), which is thrown
/// away after it.
#[derive(Debug, Default)]
pub struct Every(pub Workers);

impl Reads for Every {
    fn read(&self, file: &File, name: &str, most: usize) -> Read {
        match text::plain(file, most) {
            Ok(None) => {}
            Ok(Some((text, _))) => return Read::Text(text),
            Err(_) => return Read::Nothing,
        }
        match self.0.words(file, name, most) {
            Ok(words) => Read::Text(match words.title {
                Some(title) => format!("{title}\n{}", words.text),
                None => words.text,
            }),
            Err(Nothing::Busy) => Read::Later,
            Err(_) => Read::Nothing,
        }
    }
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
    use std::fs::{self, File};
    use std::io::{Read as _, Write};
    use std::os::unix::net::UnixStream;

    use file_inside::words::{Said, Words};
    use file_inside::{Worker, Workers};
    use file_work::inside::{Answer, Nothing};
    use file_work::lines;

    use super::{Every, Read, Reads, words};

    /// Workers that answer each question with `said` and `then`.
    fn say(said: Said, then: &'static str) -> Every {
        Every(Workers::with(Box::new(move || {
            let (here, mut there) = UnixStream::pair()?;
            let said = said.clone();
            std::thread::spawn(move || {
                let _ = there.read(&mut [0; 1024]);
                let _ = lines::write(&mut there, &said);
                let _ = there.write_all(then.as_bytes());
                let _ = there.read(&mut [0]);
            });
            Ok(Worker::played(here))
        })))
    }

    #[test]
    fn a_worker_is_asked_for_all_that_is_not_plain_text() {
        let path = std::env::temp_dir().join(format!("findd-inside-{}", std::process::id()));
        let read = |every: &Every, bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            every.read(&File::open(&path).unwrap(), "a.odt", 1 << 10)
        };
        let title = Some("Wages".to_owned());
        let every = say(Said::Words(Words { bytes: 3, title, more: false }), "tax");
        assert_eq!(read(&every, b"PK\0"), Read::Text("Wages\ntax".into()));
        assert_eq!(read(&every, b"only text"), Read::Text("only text".into()));
        for (nothing, came) in [
            (Nothing::Busy, Read::Later),
            (Nothing::Locked, Read::Nothing),
            (Nothing::Unknown, Read::Nothing),
        ] {
            let every = say(Said::Inside(Answer::Nothing(nothing)), "");
            assert_eq!(read(&every, b"PK\0"), came);
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn each_word_is_kept_once() {
        assert_eq!(words("The tax, the TAX; Été 2026"), "2026 ete tax the ");
        assert_eq!(words(" ,;"), "");
    }
}
