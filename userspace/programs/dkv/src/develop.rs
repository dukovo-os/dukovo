// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that runs from its developer's folder (ADR 1244): the ID it has
//! while it does, and what `bundle develop --news` writes about it, for
//! `dukovo` on the developer's computer to read, one object of JSON a line
//! on standard output. With `--trace`, pieces of the app's trace
//! ([`crate::trace`]) come between the lines ([`Told`]).

use serde::{Deserialize, Serialize};

pub use manifest::bundle::{DEVELOPED as SUFFIX, DEVELOPING, FromFolder, is_developed};

/// The longest line of news. A longer one is not news of ours.
pub const LINE_MOST: usize = 256 << 10;

/// What a piece of a trace starts with, in place of the `{` of a line: a
/// byte that no JSON has. The piece's length follows, four bytes with the
/// lowest first, then the piece.
const TRACE: u8 = 0x1e;

/// The longest piece of a trace.
pub const TRACE_MOST: usize = 256 << 10;

/// How many return addresses a refusal has at most.
pub const FRAMES_MOST: usize = 64;

/// The ID that the app of the full ID `full_id` has while it runs from a
/// folder as `what`: the ending is behind its ID, and so before the line of
/// one that has a line. `org.example.notes.dev`, `org.example.lang.dev@3`.
#[must_use]
pub fn id_of(full_id: &str, what: FromFolder) -> String {
    let ending = what.ending();
    match full_id.split_once('@') {
        Some((id, line)) => format!("{id}{ending}@{line}"),
        None => format!("{full_id}{ending}"),
    }
}

/// Checks that a bundle may have the full ID `full_id`: not one with an
/// ending of [`FromFolder`], as it would take the data and the permissions of
/// the app that another bundle is while it runs from a folder.
///
/// # Errors
///
/// For an ID that has such an ending, in words.
pub fn check_id(full_id: &str) -> Result<(), String> {
    if let Some(what) = FromFolder::of(full_id) {
        return Err(format!(
            "its ID, {full_id}, ends in {}, which marks an app that runs from its developer's \
             folder: no bundle has such an ID",
            what.ending()
        ));
    }
    Ok(())
}

/// A line of news.
///
/// A kind a reader does not know is passed over: an older `dukovo` may talk
/// to a newer Dukovo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum News {
    /// The app runs.
    Started {
        /// Its ID, which has an ending of [`FromFolder`].
        id: String,
        /// What people call it.
        name: String,
        /// The version in its manifest.
        version: String,
        /// The process that hands SIGUSR1 on to it, by which an app made
        /// with DukUI reads its words and pictures again. Its runner does
        /// not say; `bundle develop` is the process.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        process: Option<u32>,
    },
    /// Text the app wrote to standard output.
    Out {
        /// The text. Bytes that are no UTF-8 are replaced.
        text: String,
    },
    /// Text the app wrote to standard error.
    Err {
        /// See [`News::Out`].
        text: String,
    },
    /// The system refused the app something. Each thing is said once, when
    /// it first happens, and its count at the end in [`News::Ended`].
    Refused(Refused),
    /// The app ended.
    Ended {
        /// Its exit code, 128 and the signal's number if a signal ended it.
        code: i32,
        /// Why, when it ended badly: the message of its panic, or what the
        /// report of it says.
        why: Option<String>,
        /// Return addresses at the end, as in [`Refused::frames`].
        frames: Vec<u64>,
        /// How often each thing was refused, in the order it was said.
        refused: Vec<u32>,
        /// The permissions it used, and those it has of which the system
        /// cannot tell.
        used: Vec<String>,
    },
}

/// Something the system refused an app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    /// The permission that would have allowed it. None if none would.
    pub permission: Option<String>,
    /// What was refused, in English: `connect to sync.example.org, port 443`.
    pub what: String,
    /// Whether the manifest asks for the permission, and a person said no.
    pub asked: bool,
    /// Where in the program that was: the call, then the return addresses
    /// of its callers, each as an address of the program's file (its load
    /// address taken off). Empty if that is not known.
    pub frames: Vec<u64>,
}

impl News {
    /// The line for this, without the end of line.
    ///
    /// # Panics
    ///
    /// Never: the types here have a form in JSON.
    #[must_use]
    pub fn line(&self) -> String {
        serde_json::to_string(self).expect("news has a form in JSON")
    }

    /// What `line` says, or None if it is no news this version knows.
    #[must_use]
    pub fn read(line: &str) -> Option<News> {
        if line.len() > LINE_MOST {
            return None;
        }
        serde_json::from_str(line).ok()
    }
}

/// `piece` of a trace as it goes between lines of news, at most
/// [`TRACE_MOST`] bytes of it.
#[must_use]
pub fn between_lines(piece: &[u8]) -> Vec<u8> {
    let piece = &piece[..piece.len().min(TRACE_MOST)];
    let mut bytes = Vec::with_capacity(piece.len() + 5);
    bytes.push(TRACE);
    bytes.extend_from_slice(&(piece.len() as u32).to_le_bytes());
    bytes.extend_from_slice(piece);
    bytes
}

/// What `bundle develop --news` writes, taken apart as it comes.
#[derive(Debug, Default)]
pub struct Told {
    /// The start of what is not whole yet.
    held: Vec<u8>,
    /// It is in a line that is longer than one may be.
    in_long: bool,
}

/// One of the things that [`Told`] takes apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said<'a> {
    /// A line, without its end.
    Line(&'a [u8]),
    /// The next piece of the trace.
    Trace(&'a [u8]),
}

impl Told {
    /// Takes in `bytes`, and gives `each` what is whole with them, in
    /// order. A line that is longer than [`LINE_MOST`] is left out, and so
    /// is a piece that is longer than [`TRACE_MOST`], which nobody writes,
    /// with the rest of its line.
    pub fn take(&mut self, bytes: &[u8], mut each: impl FnMut(Said<'_>)) {
        // Most of the time nothing is held, and nothing is copied.
        let held = std::mem::take(&mut self.held);
        let whole;
        let mut rest = if held.is_empty() {
            bytes
        } else {
            whole = [&held, bytes].concat();
            &whole
        };
        while let Some(said) = self.next(&mut rest) {
            each(said);
        }
        self.held = rest.to_vec();
    }

    /// The next thing that `rest` starts with, if it is whole: `rest` is
    /// what is behind it.
    fn next<'a>(&mut self, rest: &mut &'a [u8]) -> Option<Said<'a>> {
        loop {
            if !self.in_long && rest.first() == Some(&TRACE) {
                let length = u32::from_le_bytes(*rest[1..].first_chunk()?) as usize;
                if length <= TRACE_MOST {
                    let (piece, after) = rest[5..].split_at_checked(length)?;
                    *rest = after;
                    return Some(Said::Trace(piece));
                }
                self.in_long = true;
            }
            let end = rest.iter().position(|&byte| byte == b'\n');
            let Some(end) = end else {
                if self.in_long || rest.len() > LINE_MOST {
                    self.in_long = true;
                    *rest = &[];
                }
                return None;
            };
            let line = &rest[..end];
            *rest = &rest[end + 1..];
            if !std::mem::take(&mut self.in_long) && line.len() <= LINE_MOST {
                return Some(Said::Line(line));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_as_it_was_written() {
        let news = News::Refused(Refused {
            permission: Some("network.outbound".into()),
            what: "connect to sync.example.org, port 443".into(),
            asked: false,
            frames: vec![0x1234, 0x5678],
        });
        assert_eq!(News::read(&news.line()), Some(news.clone()));
        assert!(news.line().starts_with("{\"kind\":\"refused\",\"permission\":"));
        assert!(!news.line().contains('\n'));
    }

    #[test]
    fn the_id_of_an_app_that_runs_from_a_folder_ends_in_dev_before_its_line() {
        let own = |id| id_of(id, FromFolder::Build);
        assert_eq!(own("org.example.notes"), "org.example.notes.dev");
        assert_eq!(own("org.example.lang@3"), "org.example.lang.dev@3");
        assert!(is_developed(&own("org.example.lang@3")));
        assert!(!is_developed("org.example.lang@3"));
    }

    #[test]
    fn a_package_of_somebody_else_has_another_id_than_the_developers_own_build() {
        for id in ["org.example.notes", "org.example.lang@3"] {
            let [own, package] = [FromFolder::Build, FromFolder::Package].map(|what| {
                let id = id_of(id, what);
                assert_eq!(FromFolder::of(&id), Some(what), "{id}");
                (id, what.mark())
            });
            assert_ne!(own.0, package.0);
            assert_ne!(own.1, package.1);
        }
        assert_eq!(
            id_of("org.example.lang@3", FromFolder::Package),
            "org.example.lang.dev-package@3"
        );
    }

    #[test]
    fn no_bundle_has_an_id_that_ends_in_dev() {
        for id in ["org.example.notes", "dev.example.notes", "org.example.notes-dev", "a.b@3.dev"] {
            assert_eq!(check_id(id), Ok(()), "{id}");
        }
        for id in [
            "org.example.notes.dev",
            "org.example.lang.dev@3",
            "org.example.notes.dev-package",
            "org.example.lang.dev-package@3",
        ] {
            assert!(check_id(id).unwrap_err().contains("ends in .dev"), "{id}");
        }
    }

    #[test]
    fn news_of_a_later_version_is_passed_over() {
        assert_eq!(News::read("{\"kind\":\"sang\",\"song\":1}"), None);
        assert_eq!(News::read("no JSON"), None);
        let more = "{\"kind\":\"out\",\"text\":\"a\",\"at\":3}";
        assert_eq!(News::read(more), Some(News::Out { text: "a".into() }));
    }

    /// What [`Told`] makes of `bytes` that come `at_once` at a time.
    fn told(bytes: &[u8], at_once: usize) -> Vec<(bool, Vec<u8>)> {
        let (mut told, mut all) = (Told::default(), Vec::new());
        for some in bytes.chunks(at_once) {
            told.take(some, |said| {
                all.push(match said {
                    Said::Line(line) => (false, line.to_vec()),
                    Said::Trace(piece) => (true, piece.to_vec()),
                });
            });
        }
        all
    }

    #[test]
    fn lines_and_pieces_of_a_trace_come_apart_however_they_are_cut() {
        let piece = b"{\n\x1e\0\xff\n";
        let mut bytes = b"{\"a\":1}\n".to_vec();
        bytes.extend(between_lines(piece));
        bytes.extend(between_lines(b""));
        bytes.extend(b"\n{}\n{\"rest");
        let expected = [
            (false, b"{\"a\":1}".to_vec()),
            (true, piece.to_vec()),
            (true, Vec::new()),
            (false, Vec::new()),
            (false, b"{}".to_vec()),
        ];
        for at_once in [1, 2, 5, 7, bytes.len()] {
            assert_eq!(told(&bytes, at_once), expected, "{at_once} at a time");
        }
    }

    #[test]
    fn what_is_too_long_is_left_out_with_its_line_and_never_kept() {
        let mut bytes = vec![b'a'; LINE_MOST + 10];
        bytes.extend(b"\n{}\n");
        bytes.push(TRACE);
        bytes.extend((TRACE_MOST as u32 + 1).to_le_bytes());
        bytes.extend(b"more\n[]\n");
        let expected = [(false, b"{}".to_vec()), (false, b"[]".to_vec())];
        for at_once in [1000, bytes.len()] {
            assert_eq!(told(&bytes, at_once), expected, "{at_once} at a time");
        }
        let mut endless = Told::default();
        for _ in 0..4 {
            endless.take(&vec![b'a'; LINE_MOST], |said| panic!("{said:?}"));
            assert!(endless.held.len() <= LINE_MOST);
        }
    }
}
