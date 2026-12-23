// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `bundle develop --news` writes about an app that runs from its
//! developer's folder, for `dukovo` on the developer's computer to read
//! (ADR 1244): one object of JSON a line, on standard output.

use serde::{Deserialize, Serialize};

/// The longest line of news. A longer one is not news of ours.
pub const LINE_MOST: usize = 256 << 10;

/// How many return addresses a refusal has at most.
pub const FRAMES_MOST: usize = 64;

/// What the ID of an app that runs from a folder ends in, behind the ID in
/// its manifest.
pub const SUFFIX: &str = ".dev";

/// A line of news.
///
/// A kind a reader does not know is passed over: an older `dukovo` may talk
/// to a newer Dukovo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum News {
    /// The app runs.
    Started {
        /// Its ID, which ends in [`SUFFIX`].
        id: String,
        /// What people call it.
        name: String,
        /// The version in its manifest.
        version: String,
    },
    /// Its first window has something in it.
    Shown {
        /// How long that took since the program was started.
        after_ms: u32,
        /// The window's size, in points.
        width: u32,
        /// See `width`.
        height: u32,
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
    fn news_of_a_later_version_is_passed_over() {
        assert_eq!(News::read("{\"kind\":\"sang\",\"song\":1}"), None);
        assert_eq!(News::read("no JSON"), None);
        let more = "{\"kind\":\"out\",\"text\":\"a\",\"at\":3}";
        assert_eq!(News::read(more), Some(News::Out { text: "a".into() }));
    }
}
