// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd(8) and authd(8) say to each other (ADR 1222).
//!
//! authd starts a person's docd, gives it the sockets their programs reach
//! it by, and ends it with their last session. docd asks authd for what it
//! cannot do as the person: a piece of work as root, which authd does after
//! the person's yes on the trusted prompt.
//!
//! authd starts `/system/commands/docd` as the person at the first
//! connection to a [`Socket`], and again at the next one after docd ended. It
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
//!
//! A single file that gets another text is no such job ([`Asked::Write`]):
//! authd compares what docd says of it with the file it finds, and writes
//! the very text that it asked about.

use serde::{Deserialize, Serialize};

use crate::places::Keeper;
use crate::shared::News;
use crate::write::Write;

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

/// The folder with the sockets that the programs of the account `uid` reach
/// docd by. It is root's, so that no program of theirs can put a socket of
/// its own in docd's place.
#[must_use]
pub fn folder(uid: u32) -> String {
    format!("/system/live/authd/files/{uid}")
}

/// The folder of the folders in which the services of files keep what can be
/// made again, [`state`].
pub const STATE: &str = "/system/state/files";

/// The folder of the account `uid` for what the services of its files keep
/// and can make again: the index of findd(8) and small pictures. authd makes
/// it, for that account alone, at the sign-in, and takes it away with the
/// account. It is in no app's view and in no snapshot.
#[must_use]
pub fn state(uid: u32) -> String {
    format!("{STATE}/{uid}")
}

/// A socket by which programs of a person reach their docd. authd makes them
/// all, starts docd at the first connection to any, and gives them all to
/// docd when it asks to [`Asked::Serve`]. Which one a program came by says
/// what it may ask, so no message has to (ADR 1221).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Socket {
    /// For the person's programs that are in no sandbox. No sandbox holds
    /// it.
    Files,
    /// For confined apps, the only one in their view. It is in a folder of
    /// its own, which the runner attaches there.
    Apps,
    /// For the person's programs that are in no sandbox and look for files.
    /// docd starts findd(8) and gives it this one.
    Find,
}

impl Socket {
    /// Every socket, in the order in which docd gets them.
    pub const ALL: [Socket; 3] = [Socket::Files, Socket::Apps, Socket::Find];

    /// Its path for the account `uid`.
    #[must_use]
    pub fn path(self, uid: u32) -> String {
        let folder = folder(uid);
        match self {
            Socket::Files => crate::join(&folder, "files"),
            Socket::Find => crate::join(&folder, "find"),
            Socket::Apps => crate::join(&apps_folder(uid), "files"),
        }
    }
}

/// The folder that holds [`Socket::Apps`] and nothing else.
#[must_use]
pub fn apps_folder(uid: u32) -> String {
    crate::join(&folder(uid), "apps")
}

/// Where a confined app finds [`Socket::Apps`]: the runner attaches
/// [`apps_folder`] at this folder, below the root of the app's view.
pub const APPS_AT: &str = "system/live/docd";

/// The socket of docd for a program of the account `uid` that is in no
/// sandbox.
#[must_use]
pub fn socket(uid: u32) -> String {
    Socket::Files.path(uid)
}

/// What docd asks of authd.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asked {
    /// It is there, and serves the files of its person: the first thing it
    /// asks, and again when the connection ends without [`Told::End`], as
    /// it does when authd was started again. With the `ok` come the sockets
    /// to listen on, those of [`Socket::ALL`], which take the place of the
    /// ones it had. The connection stays open, and each further line on it
    /// is a [`Told`].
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
    /// Have a file written as root (ADR 1351). Two descriptors come with it:
    /// the text, in a sealed memory file, and the one that
    /// [`Wrote`](crate::write::Wrote) is said to, as a line, once the person
    /// said yes and it ended.
    Write {
        /// The first process of the app that asked docd for it. The prompt
        /// opens on the screen it was started from, and names it.
        program: u32,
        /// Which file.
        write: Box<Write>,
    },
    /// A connection to bundled(8) that speaks for the person's account,
    /// which comes with the `ok`: by it docd learns which app a process is,
    /// and which apps open a kind of file.
    Bundled,
    /// A folder of the person's own names other people in its access list,
    /// or names others than before, or was moved. authd takes note of it and
    /// tells those who are new to it.
    Shared(News),
}

/// Work that a sign-out waits for. It has no sentence in it: the words are
/// those of the program that shows it, and no text of a program of the
/// person's stands in a dialog of the system's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// What it does.
    #[serde(rename = "do")]
    pub doing: Doing,
    /// With how many files.
    pub count: u64,
    /// How many seconds it takes yet, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_s: Option<u64>,
    /// How much of it is done, in hundredths, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// How many more jobs run beside it.
    #[serde(default)]
    pub more: u32,
}

impl Running {
    /// Whether its numbers are what they say.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        self.percent.is_none_or(|percent| percent <= 100)
    }
}

/// What the work does that a sign-out waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Doing {
    /// It copies files.
    Copying,
    /// It moves them.
    Moving,
    /// It deletes them for good.
    Deleting,
    /// It empties the Trash.
    Emptying,
    /// It takes files out of the Trash.
    PuttingBack,
    /// It undoes what another job did.
    Undoing,
    /// Anything else.
    Other,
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
    /// The program is none that may ask for such a plan
    /// ([`administrator`](crate::administrator)). docd never hears it.
    NotAllowed,
    /// The person did nothing in the program's window a moment ago that the
    /// question could come of, or nothing since the last. docd never hears it.
    NoPress,
    /// An AI client called for it, and no yes of the person's would stand for
    /// that: nobody shows them the trusted prompt, or the program that says so
    /// was started by another. docd never hears it.
    PersonOnly,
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
    /// The file to write is not the one that docd found, or none that the
    /// person can read. authd says no more of it, since root sees more.
    Changed,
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
    use super::{APPS_AT, Asked, Doing, Refused, Running, Socket, Told, apps_folder, socket};
    use crate::is_in;
    use crate::places::Keeper;
    use crate::plan::{Moment, Seen};
    use crate::shared::News;
    use crate::write::Write;

    const SEEN: Seen = Seen {
        dev: 1,
        ino: 2,
        folder: false,
        size: 3,
        modified: Moment(4, 5),
        changed: Moment(6, 7),
    };

    fn copying() -> Running {
        Running { doing: Doing::Copying, count: 214, left_s: Some(120), percent: Some(64), more: 0 }
    }

    #[test]
    fn the_words_are_these() {
        let line = |asked: &Asked| serde_json::to_string(asked).unwrap();
        assert_eq!(line(&Asked::Serve), r#""serve""#);
        assert_eq!(line(&Asked::Running(None)), r#"{"running":null}"#);
        assert_eq!(
            line(&Asked::Running(Some(copying()))),
            r#"{"running":{"do":"copying","count":214,"left_s":120,"percent":64,"more":0}}"#
        );
        assert_eq!(line(&Asked::Allow { program: 412 }), r#"{"allow":{"program":412}}"#);
        let write = Write { path: "/a".into(), seen: SEEN, hash: [0; 32], back: true };
        let line_of = line(&Asked::Write { program: 412, write: Box::new(write) });
        assert!(line_of.starts_with(r#"{"write":{"program":412,"write":{"path":"/a","#));
        assert_eq!(serde_json::to_string(&Told::End).unwrap(), r#""end""#);
        assert_eq!(line(&Asked::Bundled), r#""bundled""#);
        let news = News { path: "/users/dana/lake".into(), was: None, with: vec![1001] };
        assert_eq!(
            line(&Asked::Shared(news)),
            r#"{"shared":{"path":"/users/dana/lake","with":[1001]}}"#
        );
    }

    #[test]
    fn the_socket_for_apps_is_alone_in_its_folder() {
        assert_eq!(socket(1000), "/system/live/authd/files/1000/files");
        let apps = Socket::Apps.path(1000);
        assert_eq!(apps, "/system/live/authd/files/1000/apps/files");
        let others = Socket::ALL.into_iter().filter(|socket| *socket != Socket::Apps);
        assert!(others.map(|one| one.path(1000)).all(|path| !is_in(&path, &apps_folder(1000))));
        assert!(!APPS_AT.starts_with('/'), "it is joined to the root of a view");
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
    fn work_that_holds_a_sign_out_is_done_to_a_hundredth_at_most() {
        let done = |percent| Running { percent, ..copying() };
        assert!([None, Some(0), Some(100)].into_iter().all(|percent| done(percent).is_sound()));
        assert!(!done(Some(101)).is_sound());
    }
}
