// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8), the person's file service, as an app asks it about files that
//! the person hands over (ADRs 1221 and 1225 to 1227): the chooser, the
//! tickets that files are dragged and copied by, and a descriptor to read a
//! file by at the speed of its disk.
//!
//! An app in a sandbox finds docd at a socket of its own, and any other
//! program of the person's at theirs; docd tells them apart by the socket
//! alone. Each question has a connection of its own, which ends with the
//! answer. All of them wait for docd, so they are asked on the blocking
//! pool or on a thread made for one, and never on the UI thread.
//!
//! Where docd is not there, as in the installer and for a program of the
//! administrator's, an app does without: DukUI's own chooser opens, and
//! files are dragged and copied as the paths they have. The log says why
//! docd did not do what was asked.

#[cfg(test)]
pub(crate) mod stand_in;
#[cfg(test)]
mod tests;

use std::fmt;
use std::fs::File;
use std::io;
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use file_work::allow::{self, APPS_AT};
use file_work::apps::{self, Answer, Choose, DOCUMENTS, Handed, Offer, Offered, Refused};
use file_work::ask::{self, Answered, Asked, Hello, VERSION};
use file_work::wire::{BESIDE_MAX, Reader, send};
use serde::Serialize;

use super::FileRef;
use crate::log;

/// Why docd did not do what was asked.
#[derive(Debug)]
pub(crate) enum NotDone {
    /// It is not there, or went before it answered.
    Gone(io::Error),
    /// It says why.
    Refused(Refused),
}

impl From<io::Error> for NotDone {
    fn from(error: io::Error) -> NotDone {
        NotDone::Gone(error)
    }
}

impl fmt::Display for NotDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotDone::Gone(error) => write!(f, "the file service is not there: {error}"),
            NotDone::Refused(why) => write!(f, "the file service refuses: {why:?}"),
        }
    }
}

/// Where docd is found, and where an app finds what it was handed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Service {
    socket: PathBuf,
    documents: PathBuf,
    /// Whether the app is in a sandbox, whose files docd cannot reach by
    /// the paths the app has.
    confined: bool,
}

/// What an answer brings: files, each with a descriptor if one came.
type Files = Vec<(Handed, Option<File>)>;

impl Service {
    /// The docd of who runs the app, if there is one: none for root, whose
    /// files it does not look after.
    pub(crate) fn of_the_person() -> Option<Arc<Service>> {
        static FOUND: OnceLock<Option<Arc<Service>>> = OnceLock::new();
        let found = FOUND.get_or_init(|| {
            let uid = sysapi::process::euid();
            let inside = Path::new("/").join(APPS_AT).join("files");
            let confined = inside.exists();
            let socket = if confined { inside } else { allow::socket(uid).into() };
            let service = Service { socket, documents: DOCUMENTS.into(), confined };
            (uid != 0 && service.socket.exists()).then(|| Arc::new(service))
        });
        found.clone()
    }

    /// The docd at `socket`, which hands files over in `documents`.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn at(socket: PathBuf, documents: PathBuf, confined: bool) -> Arc<Service> {
        Arc::new(Service { socket, documents, confined })
    }

    /// Asks docd for what `ask` says, with the descriptors `beside` it.
    fn begin(&self, ask: apps::Ask, beside: &[BorrowedFd<'_>]) -> io::Result<Asking> {
        let link = UnixStream::connect(&self.socket)?;
        let mut lines = line(&Hello { version: VERSION })?;
        lines.extend(line(&Asked { id: 0, ask: ask::Ask::App(ask) })?);
        send(&link, &lines, beside)?;
        Ok(Asking { link, reader: Reader::default(), greeted: false })
    }

    /// The files of `ask`, which is answered with files in the app's hands.
    fn handed(&self, ask: apps::Ask) -> Result<Files, NotDone> {
        self.begin(ask, &[])?.files()
    }

    /// A ticket for `files`, for one reader to be handed them, to be changed
    /// too if `change`.
    pub(crate) fn ticket(&self, files: &[FileRef], change: bool) -> Result<String, NotDone> {
        // A file the app has for itself goes by a descriptor, and is a copy
        // to whoever takes it.
        let mut own = Vec::new();
        let mut offered = Vec::with_capacity(files.len());
        for file in files {
            let path = file.path();
            if self.confined && !path.starts_with(&self.documents) {
                own.push(File::open(&path)?);
                offered.push(Offered::Made(file.name()));
            } else {
                offered.push(Offered::At(text(&path)?));
            }
        }
        if own.len() > BESIDE_MAX {
            return Err(NotDone::Refused(Refused::TooMany));
        }
        let beside: Vec<BorrowedFd<'_>> = own.iter().map(AsFd::as_fd).collect();
        let offer = apps::Ask::Offer(Offer { files: offered, change });
        match self.begin(offer, &beside)?.answer()?.0 {
            Answer::Ticket(ticket) => Ok(ticket),
            other => Err(unasked(&other)),
        }
    }

    /// The files of `ticket`, once, to be changed too if the person said so
    /// (`change`) and its giver allows it.
    pub(crate) fn take(
        self: &Arc<Service>,
        ticket: String,
        change: bool,
    ) -> Result<Vec<FileRef>, NotDone> {
        let files = self.handed(apps::Ask::Take { ticket, change })?;
        let given = |(handed, file)| FileRef::given(self, handed, file, false);
        Ok(files.into_iter().map(given).collect())
    }

    /// Asks the person to choose. The answer is waited for apart, as they
    /// take their time.
    pub(crate) fn choose(self: &Arc<Service>, choose: Choose) -> Result<Choosing, NotDone> {
        let asking = self.begin(apps::Ask::Choose(choose), &[])?;
        Ok(Choosing { asking, service: Arc::clone(self) })
    }

    /// A descriptor to read the file at `path` by, which the app was handed
    /// before.
    pub(super) fn again(&self, path: &Path) -> Result<File, NotDone> {
        let files = self.handed(apps::Ask::Again { files: vec![text(path)?] })?;
        let file = files.into_iter().next().and_then(|(_, file)| file);
        file.ok_or(NotDone::Refused(Refused::NotYours))
    }

    /// Whether the file at `path` is one that docd serves, so that it can
    /// give a descriptor of the file itself.
    pub(super) fn serves(&self, path: &Path) -> bool {
        self.confined && path.starts_with(&self.documents)
    }
}

/// `said` as a line.
fn line(said: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    file_work::lines::write(&mut line, said)?;
    Ok(line)
}

/// `path` in docd's words, which are text.
fn text(path: &Path) -> io::Result<String> {
    let whole = || io::Error::new(io::ErrorKind::InvalidInput, "a name that is not UTF-8");
    path.to_str().map(str::to_owned).ok_or_else(whole)
}

/// An answer to something else than was asked, or a refusal.
fn unasked(answer: &Answer) -> NotDone {
    match answer {
        Answer::Refused(why) => NotDone::Refused(why.clone()),
        _ => NotDone::Gone(io::Error::new(io::ErrorKind::InvalidData, "an unknown answer")),
    }
}

/// A question that docd was asked, until it answered.
struct Asking {
    link: UnixStream,
    reader: Reader,
    greeted: bool,
}

impl Asking {
    /// What docd answers next, with the descriptors beside it.
    fn answer(&mut self) -> Result<(Answer, Vec<OwnedFd>), NotDone> {
        let strange = || io::Error::new(io::ErrorKind::InvalidData, "an unknown answer");
        loop {
            while let Some(line) = self.reader.line()? {
                if !self.greeted {
                    let hello: Hello = serde_json::from_slice(line).map_err(io::Error::from)?;
                    if hello.version != VERSION {
                        return Err(strange().into());
                    }
                    self.greeted = true;
                    continue;
                }
                let answered: Answered = serde_json::from_slice(line).map_err(io::Error::from)?;
                let ask::Answer::App(answer) = answered.answer else {
                    return Err(strange().into());
                };
                let beside = self.reader.beside(answer.beside())?;
                return Ok((answer, beside));
            }
            if !self.reader.receive(&self.link)? {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
        }
    }

    /// The files docd answers with, which may come in several parts.
    fn files(mut self) -> Result<Files, NotDone> {
        let mut files = Files::new();
        loop {
            let (answer, beside) = self.answer()?;
            let Answer::Handed(group) = answer else { return Err(unasked(&answer)) };
            let mut beside = beside.into_iter().map(File::from);
            files.extend(group.rows.into_iter().map(|handed| {
                let file = if handed.descriptor { beside.next() } else { None };
                (handed, file)
            }));
            if !group.more {
                return Ok(files);
            }
        }
    }
}

/// A chooser that docd opened, until the person is done with it.
pub(crate) struct Choosing {
    asking: Asking,
    service: Arc<Service>,
}

impl Choosing {
    /// What closes it when nobody waits for its answer any more.
    pub(crate) fn closer(&self) -> io::Result<Closer> {
        Ok(Closer(self.asking.link.try_clone()?))
    }

    /// The files that the person chose, once they did: none if they closed
    /// it. It reads the disk.
    pub(crate) fn wait(self) -> Result<Vec<FileRef>, NotDone> {
        let files = self.asking.files()?;
        let given = |(handed, file)| FileRef::given(&self.service, handed, file, true);
        Ok(files.into_iter().map(given).collect())
    }
}

/// Closes a chooser as it is dropped, if the chooser is still open.
#[derive(Debug)]
pub(crate) struct Closer(UnixStream);

impl Drop for Closer {
    fn drop(&mut self) {
        // One that docd ended already is closed.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// `tried`, or none, with why in the log.
pub(crate) fn or_said<T>(what: &str, tried: Result<T, NotDone>) -> Option<T> {
    tried.inspect_err(|why| log::info(format_args!("{what}: {why}"))).ok()
}
