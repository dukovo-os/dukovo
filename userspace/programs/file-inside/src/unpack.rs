// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An archive on its way out of a worker: what the worker says, one line
//! ([`Out`]) after the other with the files' bytes between them, and the
//! end at which file-job(8) hears it.
//!
//! The worker never holds the folder it is unpacked into. Whoever does
//! checks each name, and where each link leads: here only the shape of what
//! is said is checked.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use file_work::archive::Unpack;
use file_work::inside::Holds;
use file_work::lines::LINE_MAX;
use serde::{Deserialize, Serialize};
use sysapi::deadline::Deadline;

use crate::check::PATH_MAX;
use crate::reads::FILE_WORKER;
use crate::words::{Ask, Question};
use crate::worker::Worker;

/// The argument that has the program unpack: then no limit of time ends it.
pub const ARGUMENT: &str = "unpack";

/// The most bytes that follow one line.
pub const PIECE_MAX: usize = 1 << 20;

/// How long [`Unpacking::hear`] waits before it says so.
const TURN: Duration = Duration::from_millis(100);

/// One thing in an archive.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    /// Its name with its folders, as the archive has it.
    pub path: String,
    /// What it is.
    #[serde(default)]
    pub what: What,
    /// When it was changed, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    /// Its rights as Unix has them, where the archive says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    /// Whether it is locked with a password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// What a thing in an archive is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    /// A file. Its bytes follow, and [`Out::End`].
    #[default]
    File,
    /// A folder.
    Folder,
    /// A link, and where it leads.
    Link(String),
    /// Another name of an earlier thing, which had this path.
    Same(String),
    /// A device, a pipe or a socket.
    Special,
}

/// Why a thing, or the rest of an archive, does not come out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Failed {
    /// It is broken or cut short.
    Damaged,
    /// It needs a password.
    Locked,
    /// The password is not the one it was locked with.
    WrongPassword,
    /// It is packed in a way that is not read, or that takes too much
    /// memory.
    Method,
    /// The archive cannot be read.
    Unread,
}

/// A line from a worker that unpacks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Out {
    /// What the archive says that it holds, before all else, where it has a
    /// table that says so.
    Holds(Holds),
    /// The next thing.
    Thing(Thing),
    /// More of the file that came last.
    Bytes {
        /// This many of its bytes follow the line, [`PIECE_MAX`] at the
        /// most.
        count: usize,
        /// How many bytes of the archive were read by now.
        taken: u64,
    },
    /// That was all of the file, or why there is no more of it.
    End(Option<Failed>),
    /// That was all of the archive, or why no more comes out: the last line.
    Over(Option<Failed>),
}

/// What comes next out of an archive.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// See [`Out::Holds`].
    Holds(Holds),
    /// The next thing: after a file come its bytes and [`Piece::End`].
    Thing(Thing),
    /// More bytes of the file.
    Bytes(&'a [u8]),
    /// See [`Out::End`].
    End(Option<Failed>),
    /// See [`Out::Over`].
    Over(Option<Failed>),
    /// Nothing came for a moment: time to look what else there is to do.
    Waits,
}

/// An archive that is being unpacked. The worker ends when this goes.
#[derive(Debug)]
pub struct Unpacking {
    worker: Worker,
    /// What came and was not given on, from `at` to `end`.
    bytes: Vec<u8>,
    at: usize,
    end: usize,
    /// How many bytes of a file come before the next line.
    left: usize,
    is_in_file: bool,
    taken: u64,
}

impl Unpacking {
    /// Has a worker of its own unpack `file`, whose name is `name`.
    ///
    /// # Errors
    ///
    /// What starting it fails with.
    pub fn start(file: &File, name: &str, how: Unpack) -> io::Result<Unpacking> {
        Unpacking::by(Worker::start(Path::new(FILE_WORKER), &[ARGUMENT])?, file, name, how)
    }

    /// Has `worker`, which was started with [`ARGUMENT`], do so.
    ///
    /// # Errors
    ///
    /// When it is gone.
    pub fn by(worker: Worker, file: &File, name: &str, how: Unpack) -> io::Result<Unpacking> {
        worker.ask(&Question { name: name.to_owned(), ask: Ask::Unpack(how) }, file)?;
        Ok(Unpacking::of(worker))
    }

    /// What the worker at the other end of `stream` says, played by a test.
    #[must_use]
    pub fn played(stream: UnixStream) -> Unpacking {
        Unpacking::of(Worker::played(stream))
    }

    fn of(worker: Worker) -> Unpacking {
        let bytes = vec![0; LINE_MAX + PIECE_MAX];
        Unpacking { worker, bytes, at: 0, end: 0, left: 0, is_in_file: false, taken: 0 }
    }

    /// How many bytes of the archive were read by now.
    #[must_use]
    pub fn taken(&self) -> u64 {
        self.taken
    }

    /// What comes next. After [`Piece::Over`] nothing does.
    ///
    /// # Errors
    ///
    /// `ErrorKind::InvalidData` for what no worker says, and
    /// `ErrorKind::UnexpectedEof` when it is gone, ended by a limit or by
    /// what is in the archive.
    pub fn hear(&mut self) -> io::Result<Piece<'_>> {
        loop {
            let waiting = self.bytes.get(self.at..self.end).unwrap_or_default();
            if self.left > 0 && !waiting.is_empty() {
                let from = self.at;
                let count = waiting.len().min(self.left);
                (self.at, self.left) = (from + count, self.left - count);
                return Ok(Piece::Bytes(self.bytes.get(from..from + count).unwrap_or_default()));
            }
            if self.left == 0
                && let Some(length) = waiting.iter().position(|&byte| byte == b'\n')
            {
                let out = waiting.get(..length).unwrap_or_default();
                let out = serde_json::from_slice(out).map_err(|_| io::ErrorKind::InvalidData)?;
                self.at += length + 1;
                if let Some(piece) = self.said(out)? {
                    return Ok(piece);
                }
                continue;
            }
            if waiting.len() >= LINE_MAX {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if !self.receive()? {
                return Ok(Piece::Waits);
            }
        }
    }

    /// Takes a line; none when it only says that bytes come.
    fn said(&mut self, out: Out) -> io::Result<Option<Piece<'static>>> {
        let fits = match &out {
            Out::Bytes { count, .. } => self.is_in_file && *count <= PIECE_MAX,
            Out::End(_) => self.is_in_file,
            Out::Thing(thing) => !self.is_in_file && is_sound(thing),
            Out::Holds(_) | Out::Over(_) => !self.is_in_file,
        };
        if !fits {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(match out {
            Out::Bytes { count, taken } => {
                (self.left, self.taken) = (count, taken);
                return Ok(None);
            }
            Out::Thing(thing) => {
                self.is_in_file = thing.what == What::File;
                Piece::Thing(thing)
            }
            Out::End(how) => {
                self.is_in_file = false;
                Piece::End(how)
            }
            Out::Holds(holds) => Piece::Holds(holds),
            Out::Over(how) => Piece::Over(how),
        }))
    }

    /// Takes in more of what the worker said, if it does within a moment.
    fn receive(&mut self) -> io::Result<bool> {
        // The start of a line goes to the front, so that all of it fits.
        self.bytes.copy_within(self.at..self.end, 0);
        (self.at, self.end) = (0, self.end - self.at);
        let room = self.bytes.get_mut(self.end..).unwrap_or_default();
        match Deadline::new(self.worker.stream(), TURN)?.read(room) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                self.end += count;
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => Ok(false),
            Err(error) => Err(error),
        }
    }
}

/// Whether the system could have such names at all.
fn is_sound(thing: &Thing) -> bool {
    let fits = |path: &str| path.len() <= PATH_MAX && !path.contains('\0');
    fits(&thing.path)
        && match &thing.what {
            What::Link(to) | What::Same(to) => fits(to),
            What::File | What::Folder | What::Special => true,
        }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Write};
    use std::os::unix::net::UnixStream;
    use std::thread;

    use file_work::inside::Holds;
    use file_work::lines;

    use super::{Failed, Out, PATH_MAX, PIECE_MAX, Piece, Thing, Unpacking, What};

    fn file(path: &str) -> Out {
        Out::Thing(Thing { path: path.into(), ..Thing::default() })
    }

    /// What is heard of `said`, each with this many bytes after it.
    fn hear(said: Vec<(Out, usize)>) -> Result<Vec<String>, ErrorKind> {
        let (here, mut there) = UnixStream::pair().unwrap();
        let writer = thread::spawn(move || {
            for (out, bytes) in said {
                let written = lines::write(&mut there, &out);
                if written.and_then(|()| there.write_all(&vec![b'x'; bytes])).is_err() {
                    return;
                }
            }
        });
        let mut unpacking = Unpacking::played(here);
        let mut heard = Vec::new();
        let mut bytes = 0;
        let end = loop {
            let piece = unpacking.hear();
            if !matches!(piece, Ok(Piece::Bytes(_) | Piece::Waits)) && bytes > 0 {
                heard.push(format!("{} bytes", std::mem::take(&mut bytes)));
            }
            match piece {
                Ok(Piece::Bytes(piece)) => {
                    assert!(piece.iter().all(|&byte| byte == b'x'));
                    bytes += piece.len();
                }
                Ok(Piece::Waits) => {}
                Ok(Piece::Thing(thing)) => heard.push(thing.path),
                Ok(Piece::Over(_)) => break Ok(heard),
                Ok(piece) => heard.push(format!("{piece:?}")),
                Err(error) => break Err(error.kind()),
            }
        };
        drop(unpacking);
        writer.join().unwrap();
        end
    }

    #[test]
    fn an_archive_comes_thing_by_thing() {
        let bytes = |count| (Out::Bytes { count, taken: 1 }, count);
        let folder = Thing { path: "a".into(), what: What::Folder, ..Thing::default() };
        let heard = hear(vec![
            (Out::Holds(Holds { things: 3, ..Holds::default() }), 0),
            (Out::Thing(folder), 0),
            (file("a/large"), 0),
            bytes(PIECE_MAX),
            bytes(PIECE_MAX),
            bytes(3),
            (Out::End(None), 0),
            (file("a/broken"), 0),
            (Out::End(Some(Failed::Damaged)), 0),
            (Out::Over(None), 0),
        ]);
        let holds = "Holds(Holds { things: 3, bytes: 0, locked: false, more: false })";
        let bytes = format!("{} bytes", 2 * PIECE_MAX + 3);
        let broken = "End(Some(Damaged))";
        let all = [holds, "a", "a/large", &bytes, "End(None)", "a/broken", broken];
        assert_eq!(heard.unwrap(), all);
    }

    #[test]
    fn what_no_worker_says_ends_it() {
        let bytes = Out::Bytes { count: 1, taken: 0 };
        let to = What::Link("\0".into());
        for said in [
            vec![(bytes.clone(), 1)],
            vec![(Out::End(None), 0)],
            vec![(file("a"), 0), (file("b"), 0)],
            vec![(file("a"), 0), (Out::Over(None), 0)],
            vec![(file("a"), 0), (Out::Bytes { count: PIECE_MAX + 1, taken: 0 }, 0)],
            vec![(file("a\0"), 0)],
            vec![(file(&"a".repeat(PATH_MAX + 1)), 0)],
            vec![(Out::Thing(Thing { path: "a".into(), what: to, ..Thing::default() }), 0)],
            vec![(file("a"), 1), (Out::End(None), 0)],
        ] {
            assert_eq!(hear(said.clone()), Err(ErrorKind::InvalidData), "{said:?}");
        }
        assert_eq!(hear(vec![(file("a"), 0), (bytes, 1)]), Err(ErrorKind::UnexpectedEof));
    }
}
