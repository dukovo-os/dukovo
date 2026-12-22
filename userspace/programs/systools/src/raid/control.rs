// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel/raid/<n>/control`, where a controller is asked for a change.
//!
//! The file answers each open on its own: one write is one request, the
//! write returns when the controller has ended it, and the same handle then
//! reads one line, `result=done` with the facts of what was made, or
//! `result=failed` and `why=`. A refused write fails with an errno as well,
//! and the line still holds the reason. Only root may open it.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use crate::util;

/// The longest answer read: a line of a change's facts, or its reason.
const ANSWER_MAX: usize = 4096;

/// What a change that was made says of itself, by key: `volume` and `os`
/// after `create`.
pub(crate) type Facts = BTreeMap<String, String>;

/// What sort of failure ended a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The request is not one, or a value in it cannot be.
    Invalid,
    /// It names a disk or a volume that is not there.
    NotFound,
    /// What it would change is in use, or in a state that forbids it.
    Busy,
    /// The controller refused, or its answer could not be read.
    Refused,
    /// The controller did not answer.
    Lost,
    /// The caller may not change the controller.
    Denied,
    /// This kernel has no way to change the controller.
    Unsupported,
}

/// Why a change was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) kind: Kind,
    /// The reason, in words that follow "because".
    pub(crate) why: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

/// What one request on a control file gave.
pub(crate) struct Transaction {
    /// How the write ended.
    pub(crate) written: io::Result<()>,
    /// What the same handle then read.
    pub(crate) answer: String,
}

/// Where requests go: a controller's control file, or a test's stand-in.
pub(crate) trait Channel {
    /// Writes `line` and reads the answer from the same handle.
    ///
    /// # Errors
    ///
    /// The open failed, so no request was made.
    fn transact(&self, line: &str) -> io::Result<Transaction>;
}

/// The control file of one controller.
pub(crate) struct ControlFile(PathBuf);

impl ControlFile {
    /// The control file of controller `n` of those in `root`.
    pub(crate) fn of(root: &Path, n: u32) -> ControlFile {
        ControlFile(root.join(n.to_string()).join("control"))
    }
}

impl Channel for ControlFile {
    fn transact(&self, line: &str) -> io::Result<Transaction> {
        let mut file = File::options().read(true).write(true).open(&self.0)?;
        // One write is one request, so it is not split.
        let written = file.write(line.as_bytes()).and_then(|taken| {
            if taken == line.len() {
                Ok(())
            } else {
                Err(io::Error::other("the request was not taken whole"))
            }
        });
        // The write moved the handle's place, and the answer starts at 0.
        let mut answer = vec![0; ANSWER_MAX];
        let length = file.read_at(&mut answer, 0).unwrap_or(0);
        answer.truncate(length);
        Ok(Transaction { written, answer: String::from_utf8_lossy(&answer).into_owned() })
    }
}

fn kind_of(error: &io::Error) -> Kind {
    match error.kind() {
        io::ErrorKind::InvalidInput => Kind::Invalid,
        io::ErrorKind::NotFound => Kind::NotFound,
        io::ErrorKind::ResourceBusy => Kind::Busy,
        io::ErrorKind::TimedOut => Kind::Lost,
        io::ErrorKind::PermissionDenied => Kind::Denied,
        io::ErrorKind::Unsupported => Kind::Unsupported,
        _ => Kind::Refused,
    }
}

/// Asks for the change `line` says on `channel`.
///
/// # Errors
///
/// The change was not made: why, and what sort of failure it was.
pub(crate) fn request(channel: &dyn Channel, line: &str) -> Result<Facts, Refused> {
    let transaction = channel.transact(line).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Refused {
            kind: Kind::Unsupported,
            why: "this kernel cannot change a RAID controller".into(),
        },
        io::ErrorKind::PermissionDenied => Refused {
            kind: Kind::Denied,
            why: "only root may change a RAID controller: run it with elevate".into(),
        },
        _ => Refused { kind: kind_of(&error), why: util::strip_os_error(&error) },
    })?;
    let line = transaction.answer.strip_suffix('\n').unwrap_or(&transaction.answer);
    // `why` is last and takes the rest of the line.
    let (line, why) = match line.split_once("\twhy=") {
        Some((before, why)) => (before, Some(why)),
        None => (line, None),
    };
    let mut facts: Facts = line
        .split('\t')
        .filter_map(|field| field.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let done = facts.remove("result").as_deref() == Some("done");
    match transaction.written {
        Ok(()) if done => Ok(facts),
        written => {
            let kind = written.as_ref().err().map_or(Kind::Refused, kind_of);
            let why = why.map_or_else(
                || match written {
                    Err(error) => util::strip_os_error(&error),
                    Ok(()) => "the controller gave no answer".to_string(),
                },
                str::to_string,
            );
            Err(Refused { kind, why })
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A control file that keeps what it is asked and answers from a script.

    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    #[derive(Default)]
    pub(crate) struct Fake {
        pub(crate) asked: RefCell<Vec<String>>,
        answers: RefCell<VecDeque<(Option<io::ErrorKind>, String)>>,
    }

    impl Fake {
        /// The next request ends as `error` says and reads `answer`.
        pub(crate) fn then(self, error: Option<io::ErrorKind>, answer: &str) -> Fake {
            self.answers.borrow_mut().push_back((error, answer.to_string()));
            self
        }
    }

    impl Channel for Fake {
        fn transact(&self, line: &str) -> io::Result<Transaction> {
            self.asked.borrow_mut().push(line.to_string());
            let next = self.answers.borrow_mut().pop_front();
            let (error, answer) = next.unwrap_or((None, "result=done\n".to_string()));
            Ok(Transaction { written: error.map_or(Ok(()), |kind| Err(kind.into())), answer })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    #[test]
    fn a_change_that_is_made_gives_its_facts() {
        let fake = Fake::default().then(None, "result=done\tvolume=1\tos=sdc\n");
        let facts = request(&fake, "create\tlevel=raid0\tdisks=1").unwrap();
        assert_eq!(facts["volume"], "1");
        assert_eq!(facts["os"], "sdc");
        assert_eq!(*fake.asked.borrow(), ["create\tlevel=raid0\tdisks=1"]);
    }

    #[test]
    fn a_refused_write_gives_the_answers_reason_and_the_errnos_sort() {
        for (error, kind) in [
            (io::ErrorKind::InvalidInput, Kind::Invalid),
            (io::ErrorKind::ResourceBusy, Kind::Busy),
            (io::ErrorKind::NotFound, Kind::NotFound),
            (io::ErrorKind::TimedOut, Kind::Lost),
            (io::ErrorKind::Other, Kind::Refused),
        ] {
            let fake = Fake::default().then(Some(error), "result=failed\twhy=a = b\tand more\n");
            let refused = request(&fake, "scan").unwrap_err();
            assert_eq!((refused.kind, refused.why.as_str()), (kind, "a = b\tand more"));
        }
    }

    #[test]
    fn an_answer_that_says_nothing_is_no_success() {
        let fake = Fake::default().then(None, "");
        assert_eq!(request(&fake, "scan").unwrap_err().why, "the controller gave no answer");
        let fake = Fake::default().then(Some(io::ErrorKind::TimedOut), "");
        let refused = request(&fake, "scan").unwrap_err();
        assert_eq!(refused.kind, Kind::Lost);
        assert!(!refused.why.is_empty());
    }

    #[test]
    fn a_kernel_without_the_file_cannot_change_the_controller() {
        let file = ControlFile::of(Path::new("/nonexistent"), 0);
        let refused = request(&file, "scan").unwrap_err();
        assert_eq!(refused.kind, Kind::Unsupported);
    }
}
