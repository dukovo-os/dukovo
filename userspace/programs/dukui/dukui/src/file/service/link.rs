// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A question to docd(8) and its answer, along a socket.

use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

use file_work::administrator;
use file_work::apps::{Ask, Beside, Line};
use file_work::ask::{Answered, Asked, Hello, VERSION};
pub(super) use file_work::wire::BESIDE_MAX;
use file_work::wire::{Reader, send};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{NotDone, OpenLink, unknown};

/// `bytes` in a memory file that nobody changes any more.
pub(in crate::file) fn sealed(bytes: &[u8]) -> io::Result<File> {
    sysapi::memory::MemoryFile::sealed_with([bytes]).map(File::from)
}

/// The user this program runs as.
pub(super) fn euid() -> Option<u32> {
    Some(sysapi::process::euid())
}

/// Whether the person may write to the file at `path`: by its rights, or since
/// it is theirs, whatever those say. One that is not there may be.
pub(super) fn is_theirs(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else { return true };
    metadata.uid() == sysapi::process::euid() || sysapi::fs::access(path, libc::W_OK)
}

/// A question that docd was asked, until it answered.
pub(super) struct Asking {
    link: UnixStream,
    reader: Reader,
    greeted: bool,
}

impl Asking {
    /// Asks the docd at `socket` for what `ask` says, with descriptors of
    /// the files `beside` it.
    pub(super) fn begin(socket: &Path, ask: Ask, beside: &[&File]) -> io::Result<Asking> {
        let link = UnixStream::connect(socket)?;
        let mut lines = line(&Hello { version: VERSION })?;
        lines.extend(line(&Asked { id: 0, ask: Line::App(ask) })?);
        let beside: Vec<BorrowedFd<'_>> = beside.iter().map(|file| file.as_fd()).collect();
        send(&link, &lines, &beside)?;
        Ok(Asking { link, reader: Reader::default(), greeted: false })
    }

    /// What closes the connection when nobody waits for the answer any more.
    pub(super) fn closer(&self) -> io::Result<Closer> {
        Ok(Closer(self.link.try_clone()?))
    }

    /// The connection, to ask more questions on it, each with another number
    /// than 0.
    pub(super) fn link(&self) -> io::Result<UnixStream> {
        self.link.try_clone()
    }

    /// What docd answers next, with the files whose descriptors came beside
    /// it.
    pub(super) fn answer<R>(&mut self) -> Result<(R, Vec<File>), NotDone>
    where
        R: Beside + DeserializeOwned,
    {
        self.answered().map(|(_, answer, beside)| (answer, beside))
    }

    /// The same, where there are several questions, with the number of the
    /// one that it answers.
    pub(super) fn answered<R>(&mut self) -> Result<(u32, R, Vec<File>), NotDone>
    where
        R: Beside + DeserializeOwned,
    {
        loop {
            while let Some(line) = self.reader.line()? {
                if !self.greeted {
                    let hello: Hello = serde_json::from_slice(line).map_err(io::Error::from)?;
                    if hello.version != VERSION {
                        return Err(unknown());
                    }
                    self.greeted = true;
                    continue;
                }
                let answered: Answered<Line<R>> =
                    serde_json::from_slice(line).map_err(io::Error::from)?;
                let Line::App(answer) = answered.answer;
                let beside = self.reader.beside(answer.beside())?;
                return Ok((answered.id, answer, beside.into_iter().map(File::from).collect()));
            }
            if !self.reader.receive(&self.link)? {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
        }
    }
}

/// Sends authd(8) the `request`, which is over where the program stops
/// writing, and gives the line it answers with. `open` ends the wait when
/// nobody waits for the answer any more, and with it a prompt that is open.
///
/// # Errors
///
/// When authd is not there, or ends the connection before its line is whole.
pub(crate) fn asks_authd(request: &[u8], open: &OpenLink) -> io::Result<String> {
    asks_at(Path::new(administrator::SOCKET), request, open)
}

/// [`asks_authd`], with authd's socket at `socket`.
pub(super) fn asks_at(socket: &Path, request: &[u8], open: &OpenLink) -> io::Result<String> {
    let mut link = UnixStream::connect(socket)?;
    let ended = || io::Error::from(io::ErrorKind::UnexpectedEof);
    if !open.holds(Closer(link.try_clone()?)) {
        return Err(ended());
    }
    link.write_all(request)?;
    link.shutdown(Shutdown::Write)?;
    let mut said = String::new();
    link.take(administrator::REPLY_MAX as u64).read_to_string(&mut said)?;
    said.strip_suffix('\n').map(str::to_owned).ok_or_else(ended)
}

/// A connection to authd that it answered and keeps open for as long as what
/// it allowed lasts (ADR 1272).
#[derive(Debug)]
pub(crate) struct Lasting(BufReader<UnixStream>);

/// [`asks_authd`] for something that lasts, whose connection stays open after
/// the line it is answered with.
///
/// # Errors
///
/// As for [`asks_authd`].
pub(crate) fn asks_lasting(request: &[u8], open: &OpenLink) -> io::Result<(String, Lasting)> {
    asks_lasting_at(Path::new(administrator::SOCKET), request, open)
}

/// [`asks_lasting`], with authd's socket at `socket`.
pub(super) fn asks_lasting_at(
    socket: &Path,
    request: &[u8],
    open: &OpenLink,
) -> io::Result<(String, Lasting)> {
    let mut link = UnixStream::connect(socket)?;
    let ended = || io::Error::from(io::ErrorKind::UnexpectedEof);
    if !open.holds(Closer(link.try_clone()?)) {
        return Err(ended());
    }
    link.write_all(request)?;
    link.shutdown(Shutdown::Write)?;
    let mut link = BufReader::new(link);
    let mut said = String::new();
    (&mut link).take(administrator::REPLY_MAX as u64).read_line(&mut said)?;
    let said = said.strip_suffix('\n').map(str::to_owned).ok_or_else(ended)?;
    Ok((said, Lasting(link)))
}

impl Lasting {
    /// Waits until either side closes the connection. authd says nothing more
    /// on it, so whatever comes ends it too.
    pub(crate) fn wait(mut self) {
        let _ = self.0.fill_buf();
        let _ = self.0.get_ref().shutdown(Shutdown::Both);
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

/// `said` as a line.
pub(super) fn line(said: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    file_work::lines::write(&mut line, said)?;
    Ok(line)
}
