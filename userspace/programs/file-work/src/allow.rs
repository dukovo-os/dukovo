// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd(8) and authd(8) say to each other (ADR 1222).
//!
//! authd starts a person's docd, gives it the socket their programs reach
//! it by, and ends it with their last session. docd asks authd for what it
//! cannot do as the person: a piece of work as root, which authd does after
//! the person's yes on the trusted prompt.
//!
//! authd starts `/system/commands/docd` as the person at the first
//! connection to [`socket`], and again at the next one after docd ended. It
//! has no arguments, the null device for its standard streams, the person's
//! home to work in, and `HOME`, `USER`, `LOGNAME`, `SHELL`, `PATH`, `LANG`
//! and `XDG_RUNTIME_DIR`. It belongs to no session, so that the end of one
//! does not cut its work off while the person has another. What is said here
//! gives it all the rest: it connects to authd and asks to [`Asked::Serve`].
//!
//! Each [`Asked`] is one `files` request on authd's own socket, written as
//! a line of JSON. authd takes them from the docd that it started and from
//! no other process. It answers `ok`, or `no` and a [`Refused`]. A request
//! for work brings three descriptors, in this order: the one the plan is
//! read from, the one the job reports to, and the one it hears further
//! words from. The plan is lines as a job reads them, from the
//! [`Plan`](crate::plan::Plan) to [`Word::Begin`](crate::plan::Word::Begin).
//! authd believes nothing in it but what is asked for: whose work it is, the
//! files' numbers and times and `as_of` are its own to fill in.

use serde::{Deserialize, Serialize};

use crate::places::Keeper;

/// The most items or steps a plan done as root may have. What is in a
/// folder that it names counts as none.
pub const ITEMS_MAX: usize = 10_000;

/// The most bytes all the lines of such a plan may have.
pub const PLAN_MAX: usize = 16 << 20;

/// How long docd has to write the whole plan, in seconds.
pub const PLAN_SECONDS: u64 = 10;

/// How long docd and its jobs have to end once authd said [`Told::End`],
/// in seconds.
pub const END_SECONDS: u64 = 10;

/// The most characters of [`Running::what`] and of [`Running::left`].
pub const WORDS_MAX: usize = 120;

/// The folder with the sockets that the programs of the account `uid` reach
/// docd by. It is root's, so that no program of theirs can put a socket of
/// its own in docd's place.
#[must_use]
pub fn folder(uid: u32) -> String {
    format!("/system/live/authd/files/{uid}")
}

/// The socket of docd for the programs of the account `uid` that are in no
/// sandbox. authd starts docd at the first connection to it.
#[must_use]
pub fn socket(uid: u32) -> String {
    crate::join(&folder(uid), "files")
}

/// What docd asks of authd.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asked {
    /// It is there, and serves the files of its person: the first thing it
    /// asks, and again when the connection ends without [`Told::End`], as
    /// it does when authd was started again. With the `ok` comes the socket
    /// to listen on, which takes the place of the one it had. The connection
    /// stays open, and each further line on it is a [`Told`].
    Serve,
    /// What it is doing, so that a sign-out can wait for it; none once
    /// nothing runs. It says so again when the words change, but not more
    /// than once a second.
    Running(Option<Running>),
    /// Have the plan done as root.
    Allow {
        /// The process that asked docd for the work. The prompt opens on
        /// the screen it was started from.
        program: u32,
    },
}

/// Work that a sign-out waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// What it is, for a sentence to go on from: "Copying 214 files".
    pub what: String,
    /// How long it takes yet, when that is known: "About 2 minutes left".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// How much of it is done, in hundredths, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// How many more jobs run beside it.
    #[serde(default)]
    pub more: u32,
}

impl Running {
    /// Whether its words are a line each that fits a dialog, and its numbers
    /// are what they say.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let is_line = |words: &str| {
            !words.trim().is_empty()
                && words.chars().count() <= WORDS_MAX
                && !words.chars().any(char::is_control)
        };
        is_line(&self.what)
            && self.left.as_deref().is_none_or(is_line)
            && self.percent.is_none_or(|percent| percent <= 100)
    }
}

/// What authd tells the docd that serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The person's last session ended. Each job finishes or takes away the
    /// one file it is at, and docd ends within [`END_SECONDS`].
    End,
}

/// Why authd did not do what docd asked.
///
/// What authd finds on the disk is never among it: root sees into folders
/// that the person may not look into, and a refusal before the yes would
/// tell every program of theirs what is there. So the prompt opens for a
/// file that is gone too, and the job then says so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refused {
    /// The person closed the prompt, or did not answer it.
    Canceled,
    /// The person is no administrator.
    NotAdministrator,
    /// The program that asked was started from no screen of the person's, as
    /// over SSH, or has ended: there is nowhere to ask.
    NoScreen,
    /// A prompt is open for this docd already, or too many of its jobs run
    /// as root.
    Busy,
    /// Nobody changes this by hand, an administrator neither: the first such
    /// path in the plan, and who looks after it.
    Kept {
        /// The path.
        path: String,
        /// Whose it is.
        keeper: Keeper,
    },
    /// The plan has more than [`ITEMS_MAX`] items, or is longer than
    /// [`PLAN_MAX`].
    TooLong,
    /// It is no plan: a line is none of the words, a path is not whole, or
    /// it took longer than [`PLAN_SECONDS`]. This says which, for the log.
    Unclear(String),
    /// Something else kept authd from it, in words for the person.
    Failed(String),
}

impl Refused {
    /// The refusal in what authd says after `no`. It has some that are the
    /// same for every request, and are words for the person.
    #[must_use]
    pub fn read(said: &str) -> Refused {
        serde_json::from_str(said).unwrap_or_else(|_| Refused::Failed(said.to_owned()))
    }

    /// What authd says after `no`.
    #[must_use]
    pub fn write(&self) -> String {
        // Text and names always have a form in JSON.
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Refused, Running, Told, WORDS_MAX, socket};
    use crate::places::Keeper;

    fn copying() -> Running {
        Running {
            what: "Copying 214 files".into(),
            left: Some("About 2 minutes left".into()),
            percent: Some(64),
            more: 0,
        }
    }

    #[test]
    fn the_words_are_these() {
        let line = |asked: &Asked| serde_json::to_string(asked).unwrap();
        assert_eq!(line(&Asked::Serve), r#""serve""#);
        assert_eq!(line(&Asked::Running(None)), r#"{"running":null}"#);
        assert_eq!(
            line(&Asked::Running(Some(copying()))),
            r#"{"running":{"what":"Copying 214 files","left":"About 2 minutes left","percent":64,"more":0}}"#
        );
        assert_eq!(line(&Asked::Allow { program: 412 }), r#"{"allow":{"program":412}}"#);
        assert_eq!(serde_json::to_string(&Told::End).unwrap(), r#""end""#);
        assert_eq!(socket(1000), "/system/live/authd/files/1000/files");
    }

    #[test]
    fn a_refusal_comes_back_as_it_was_and_other_words_are_a_failure() {
        let kept = Refused::Kept { path: "/system/commands".into(), keeper: Keeper::System };
        assert_eq!(kept.write(), r#"{"kept":{"path":"/system/commands","keeper":"system"}}"#);
        for refused in [Refused::Canceled, kept, Refused::Unclear("a line\nor two".into())] {
            assert!(!refused.write().contains('\n'));
            assert_eq!(Refused::read(&refused.write()), refused);
        }
        let words = "too many requests at once";
        assert_eq!(Refused::read(words), Refused::Failed(words.into()));
    }

    #[test]
    fn work_that_holds_a_sign_out_has_words_that_fit_a_dialog() {
        assert!(copying().is_sound());
        assert!(Running { left: None, percent: None, ..copying() }.is_sound());
        for bad in [
            Running { what: " ".into(), ..copying() },
            Running { what: "a".repeat(WORDS_MAX + 1), ..copying() },
            Running { what: "Copying\n2 files".into(), ..copying() },
            Running { left: Some(String::new()), ..copying() },
            Running { percent: Some(101), ..copying() },
        ] {
            assert!(!bad.is_sound(), "{bad:?}");
        }
    }
}
