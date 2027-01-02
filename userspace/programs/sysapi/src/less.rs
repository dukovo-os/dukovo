// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A child with less than its app (ADR 1472): what an app says to have one
//! started, and what it hears.
//!
//! An app in Dukovo's sandbox finds a socket at [`AT`]. One connection is one
//! child. [`start`] sends one line of JSON, and with its first byte the
//! descriptors: the child's input, output and error output, then each folder
//! that the child is to have, open. Folders go as descriptors and never as
//! names alone, so a child has what its app could open and nothing else. The
//! answer says that the child runs, or why not ([`Refused`]). A line on the
//! connection sends the child a signal ([`Running::signal`]); how it ended
//! comes as the last one ([`Running::wait`]). When the connection closes, the
//! child ends with all that it started.
//!
//! What answers is `bundle run-less` (bundle(1)), which holds to the limits
//! here. The text of a [`SmallFile`] may be a secret: it is in the line and
//! nowhere else, in no error and in nothing that is printed.
//!
//! When a start is refused, the words of [`Refused`] say what was wrong. When
//! there is nobody at [`AT`], the program runs in no app's sandbox.

use std::fmt::{self, Write as _};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use self::json::{Value, list, members, quote};
use crate::net;

mod json;

/// The folder of the socket in an app's view, and the socket's name in it.
pub const FOLDER: &str = "/system/live/less";
/// The socket's name in [`FOLDER`].
pub const SOCKET: &str = "start";
/// Where an app connects for a child.
pub const AT: &str = "/system/live/less/start";

/// The child's home, an empty folder in its own memory.
pub const HOME: &str = "/tmp/home";

/// The longest line that asks for a child: the arguments of a command line
/// that names many files fit in it, and a longer list goes to the child's
/// input.
pub const LINE_MOST: usize = 128 << 10;
/// The longest line after that one.
pub const SIGNAL_LINE_MOST: usize = 64;
/// The longest answer.
pub const ANSWER_MOST: usize = 4 << 10;
/// The most characters of a refusal's words in an answer, which holds as many
/// whatever they are: each takes six bytes at most.
const WORDS_MOST: usize = 640;
/// The most arguments.
pub const ARGUMENTS_MOST: usize = 1024;
/// The most variables of the environment.
pub const VARIABLES_MOST: usize = 128;
/// The most folders. They go with one message, which carries
/// [`net::FDS_MAX`] descriptors, three of them the child's streams.
pub const FOLDERS_MOST: usize = 16;
/// The most small files.
pub const FILES_MOST: usize = 8;
/// The most bytes of text that the small files have together.
pub const TEXT_MOST: usize = 64 << 10;
/// The most memory of all children of an app together, in bytes.
pub const MEMORY_MOST: u64 = 4 << 30;
/// The most threads of all children of an app together.
pub const THREADS_MOST: u32 = 1024;

/// A folder for the child, at the path `at`, where the app has it.
#[derive(Clone, Copy, Debug)]
pub struct Folder<'a> {
    /// Its path in the child's view.
    pub at: &'a str,
    /// Whether the child may change what is in it.
    pub change: bool,
    /// The folder, open.
    pub open: BorrowedFd<'a>,
}

/// A small file that is made in the child's memory and goes with it, below
/// `/tmp`.
#[derive(Clone, PartialEq, Eq)]
pub struct SmallFile {
    /// Its path.
    pub at: String,
    /// What is in it, which may be a secret.
    pub text: String,
}

/// Says that there is a text, and never what it is.
impl fmt::Debug for SmallFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = format_args!("{} bytes that are not shown", self.text.len());
        f.debug_struct("SmallFile").field("at", &self.at).field("text", &text).finish()
    }
}

/// A child to start.
#[derive(Clone, Copy, Debug)]
pub struct Child<'a> {
    /// The program's path in the child's view.
    pub program: &'a str,
    /// Its arguments, without its own name.
    pub arguments: &'a [String],
    /// Variables for its environment, beside those that every child has.
    pub environment: &'a [(String, String)],
    /// The folder it starts in; its home where there is none.
    pub starts_in: Option<&'a str>,
    /// The folders it has.
    pub folders: &'a [Folder<'a>],
    /// The small files it finds.
    pub files: &'a [SmallFile],
    /// Whether it has the app's network, or none.
    pub network: bool,
    /// The most memory that it and what it starts have together, in bytes.
    pub memory: u64,
    /// The most threads that they have together.
    pub threads: u32,
    /// How many seconds it may run; none for as long as the app does.
    pub seconds: Option<u32>,
    /// Whether the app's other children go before it where a processor or a
    /// disk has too much to do.
    pub gives_way: bool,
}

impl Child<'_> {
    /// The line that asks for it.
    fn line(&self) -> String {
        let mut line = String::from("{\"program\":");
        quote(&mut line, self.program);
        line.push_str(",\"arguments\":");
        list(&mut line, self.arguments, |line, argument| quote(line, argument));
        line.push_str(",\"environment\":");
        list(&mut line, self.environment, |line, (name, value)| {
            list(line, [name, value], |line, text| quote(line, text));
        });
        if let Some(folder) = self.starts_in {
            line.push_str(",\"in\":");
            quote(&mut line, folder);
        }
        line.push_str(",\"folders\":");
        list(&mut line, self.folders, |line, folder| {
            line.push_str("{\"at\":");
            quote(line, folder.at);
            // Writing to a string cannot fail.
            let _ = write!(line, ",\"change\":{}}}", folder.change);
        });
        line.push_str(",\"files\":");
        list(&mut line, self.files, |line, file| {
            line.push_str("{\"at\":");
            quote(line, &file.at);
            line.push_str(",\"text\":");
            quote(line, &file.text);
            line.push('}');
        });
        let _ = write!(
            line,
            ",\"network\":{},\"memory\":{},\"threads\":{},\"gives_way\":{}",
            self.network, self.memory, self.threads, self.gives_way
        );
        if let Some(seconds) = self.seconds {
            let _ = write!(line, ",\"seconds\":{seconds}");
        }
        line.push_str("}\n");
        line
    }
}

/// Why no child was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// What was asked is past a limit, or no request at all.
    Wrong,
    /// A folder cannot be given, or not at that path.
    Folder,
    /// The program is not in the child's view, or is none.
    Program,
    /// The app has as many children as it may, and none ended in time.
    Busy,
    /// Nobody starts children here: the program is in no app's sandbox, or
    /// the app runs where no child can be kept apart.
    NotHere,
    /// The system could not do it, as with no memory left.
    Failed,
}

impl Why {
    const ALL: [(Why, &'static str); 6] = [
        (Why::Wrong, "wrong"),
        (Why::Folder, "folder"),
        (Why::Program, "program"),
        (Why::Busy, "busy"),
        (Why::NotHere, "not-here"),
        (Why::Failed, "failed"),
    ];

    /// Its word in the answer.
    #[must_use]
    pub fn word(self) -> &'static str {
        Why::ALL.iter().find(|(why, _)| *why == self).map_or("failed", |(_, word)| word)
    }

    /// What `word` stands for. One that is not known says no more than that
    /// the child was not started.
    fn of(word: &str) -> Why {
        Why::ALL.iter().find(|(_, known)| *known == word).map_or(Why::Failed, |(why, _)| *why)
    }
}

/// Why no child was started, with words for whoever reads the app's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The reason.
    pub why: Why,
    /// The same in a sentence.
    pub words: String,
}

impl Refused {
    /// A refusal for the reason `why`, in `words`.
    pub fn new(why: Why, words: impl Into<String>) -> Refused {
        Refused { why, words: words.into() }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words)
    }
}

impl std::error::Error for Refused {}

/// A signal to the child's first process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// As Ctrl+C: SIGINT.
    Interrupt,
    /// To end, with time to put things in order: SIGTERM.
    End,
    /// To end at once: SIGKILL.
    Kill,
}

impl Signal {
    /// The line that asks for it.
    #[must_use]
    pub fn line(self) -> &'static str {
        match self {
            Signal::Interrupt => "{\"signal\":\"interrupt\"}\n",
            Signal::End => "{\"signal\":\"end\"}\n",
            Signal::Kill => "{\"signal\":\"kill\"}\n",
        }
    }
}

/// How a child ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// Its first process's exit status, if that ended by itself.
    pub status: Option<i32>,
    /// The signal that ended its first process.
    pub signal: Option<i32>,
    /// It was refused memory at its limit at least once.
    pub out_of_memory: bool,
    /// Its time was over.
    pub out_of_time: bool,
}

/// A line that answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The child runs.
    Started,
    /// It does not.
    Refused(Refused),
    /// Its first process ended. The connection closes once all that it
    /// started has ended too.
    Ended(Ended),
}

impl Answer {
    /// The line.
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = String::from("{\"answer\":");
        match self {
            Answer::Started => quote(&mut line, "started"),
            Answer::Refused(Refused { why, words }) => {
                quote(&mut line, "refused");
                line.push_str(",\"why\":");
                quote(&mut line, why.word());
                line.push_str(",\"words\":");
                // A path in them may be as long as the whole answer.
                let end = words.char_indices().nth(WORDS_MOST).map_or(words.len(), |(end, _)| end);
                quote(&mut line, &words[..end]);
            }
            Answer::Ended(ended) => {
                quote(&mut line, "ended");
                for (name, number) in [("status", ended.status), ("signal", ended.signal)] {
                    if let Some(number) = number {
                        let _ = write!(line, ",\"{name}\":{number}");
                    }
                }
                let _ = write!(
                    line,
                    ",\"out_of_memory\":{},\"out_of_time\":{}",
                    ended.out_of_memory, ended.out_of_time
                );
            }
        }
        line.push_str("}\n");
        line
    }

    /// The answer in `line`, or none for what is no answer. What is not known
    /// in one is passed over.
    #[must_use]
    pub fn read(line: &str) -> Option<Answer> {
        let mut answer = None;
        let (mut why, mut words) = (Why::Failed, String::new());
        let mut ended = Ended::default();
        for (name, value) in members(line)? {
            match (name.as_str(), value) {
                ("answer", Value::Text(text)) => answer = Some(text),
                ("why", Value::Text(text)) => why = Why::of(&text),
                ("words", Value::Text(text)) => words = text,
                ("status", Value::Number(number)) => ended.status = Some(number),
                ("signal", Value::Number(number)) => ended.signal = Some(number),
                ("out_of_memory", Value::Truth(truth)) => ended.out_of_memory = truth,
                ("out_of_time", Value::Truth(truth)) => ended.out_of_time = truth,
                _ => {}
            }
        }
        match answer?.as_str() {
            "started" => Some(Answer::Started),
            "refused" => Some(Answer::Refused(Refused { why, words })),
            "ended" => Some(Answer::Ended(ended)),
            _ => None,
        }
    }
}

/// A child that runs. It ends, with all that it started, when this is
/// dropped or [`Running::end`] is called.
#[derive(Debug)]
pub struct Running {
    connection: UnixStream,
    /// What was read of the answers and is no whole line yet, and how the
    /// child ended, once that is known.
    heard: Mutex<Heard>,
}

#[derive(Debug, Default)]
struct Heard {
    rest: Vec<u8>,
    ended: Option<Ended>,
}

/// Starts `child` with `streams` as its input, output and error output: each
/// a pipe, a plain file or the null device, which the child shares with
/// whoever else has it. Waits until it runs, which a place for one more child
/// can take a few seconds.
///
/// # Errors
///
/// Why it was not started.
pub fn start(child: &Child<'_>, streams: [BorrowedFd<'_>; 3]) -> Result<Running, Refused> {
    start_at(Path::new(AT), child, streams)
}

/// [`start`], by the socket at `at`: for a test.
///
/// # Errors
///
/// As [`start`].
pub fn start_at(
    at: &Path,
    child: &Child<'_>,
    streams: [BorrowedFd<'_>; 3],
) -> Result<Running, Refused> {
    let line = child.line();
    if line.len() > LINE_MOST {
        return Err(Refused::new(Why::Wrong, "what the child is to have is too long to be sent"));
    }
    if child.folders.len() > FOLDERS_MOST {
        return Err(Refused::new(
            Why::Folder,
            format!("a child has {FOLDERS_MOST} folders at most"),
        ));
    }
    let connection = UnixStream::connect(at).map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            Refused::new(Why::NotHere, "nobody starts a child here")
        }
        _ => unanswered(&error),
    })?;
    let open = streams.into_iter().chain(child.folders.iter().map(|folder| folder.open));
    let open: Vec<BorrowedFd<'_>> = open.collect();
    // One that is refused before it is read whole has its answer already.
    if let Err(error) = net::send_with_fds(&connection, line.as_bytes(), &open)
        && !matches!(error.kind(), ErrorKind::BrokenPipe | ErrorKind::ConnectionReset)
    {
        return Err(unanswered(&error));
    }
    let running = Running { connection, heard: Mutex::default() };
    let answer = next(&running.connection, &mut running.heard());
    match answer.map_err(|error| unanswered(&error))? {
        Some(Answer::Started) => Ok(running),
        Some(Answer::Refused(refused)) => Err(refused),
        Some(Answer::Ended(_)) | None => {
            Err(Refused::new(Why::Failed, "what starts a child ended without an answer"))
        }
    }
}

fn unanswered(error: &io::Error) -> Refused {
    Refused::new(Why::Failed, format!("what starts a child cannot be asked: {error}"))
}

/// The next answer on `connection`; none at its end.
fn next(mut connection: &UnixStream, heard: &mut Heard) -> io::Result<Option<Answer>> {
    loop {
        if let Some(end) = heard.rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = heard.rest.drain(..=end).collect();
            let answer = std::str::from_utf8(&line).ok().and_then(Answer::read);
            return answer.map(Some).ok_or_else(|| ErrorKind::InvalidData.into());
        }
        if heard.rest.len() > ANSWER_MOST {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut part = [0; 512];
        match connection.read(&mut part) {
            Ok(0) => return Ok(None),
            Ok(read) => heard.rest.extend_from_slice(&part[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

impl Running {
    fn heard(&self) -> std::sync::MutexGuard<'_, Heard> {
        // Each change under the lock leaves it whole.
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the child's first process `signal`. One that has ended hears
    /// nothing, which is no error.
    ///
    /// # Errors
    ///
    /// What writing to the connection fails with, but for its end.
    pub fn signal(&self, signal: Signal) -> io::Result<()> {
        match (&self.connection).write_all(signal.line().as_bytes()) {
            Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
            written => written,
        }
    }

    /// Waits until the child has ended, and all that it started. A second
    /// call gives the same.
    ///
    /// # Errors
    ///
    /// `ErrorKind::UnexpectedEof` when nobody says how it ended: what started
    /// it is gone, and the child with it, or [`Running::end`] was called.
    pub fn wait(&self) -> io::Result<Ended> {
        let mut heard = self.heard();
        loop {
            match next(&self.connection, &mut heard) {
                Ok(Some(Answer::Ended(ended))) => heard.ended = Some(ended),
                Ok(Some(_)) => return Err(ErrorKind::InvalidData.into()),
                Ok(None) => return heard.ended.ok_or_else(|| ErrorKind::UnexpectedEof.into()),
                Err(error) if error.kind() == ErrorKind::ConnectionReset => {
                    return heard.ended.ok_or_else(|| ErrorKind::UnexpectedEof.into());
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Has the child end with all that it started: SIGTERM, and two seconds
    /// later what is left is stopped. It waits for nothing.
    pub fn end(&self) {
        // A connection that is closed at the other end is at its end already.
        let _ = self.connection.shutdown(Shutdown::Both);
    }
}

impl AsFd for Running {
    /// The connection, for a program that waits for the child's end among
    /// other things: it can be read once there is something to hear.
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.connection.as_fd()
    }
}

#[cfg(test)]
mod tests;
