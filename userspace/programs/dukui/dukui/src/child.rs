// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that an app starts with less than it has itself (ADR 1472).
//!
//! [`Less`] says what the program gets: folders, small files, the network or
//! none, and limits. The system makes that and nothing else for it
//! (`sysapi::less`, answered by `bundle run-less`), and gives the app a
//! [`Child`] with the three pipes to it. The folders go there open, so the
//! child has what the app could open and no more.
//!
//! Every call that waits has a form for a task and a form that blocks. The
//! one for a task works in a thread of its own: a child may run for as long as
//! the app does, a start waits for a place among the children, and the pool's
//! threads are for files.
//!
//! When a child does not start, [`NotStarted`] has the system's sentence. In a
//! test [`TestChildren`](crate::testing::TestChildren) plays the children;
//! without it, and wherever the app is in no sandbox of Dukovo's, a start is
//! answered with [`NotStarted::NotHere`].

use std::fmt;
use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read, Write};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use tokio::sync::oneshot;

use self::system::Running;
use crate::{Access, FileRef};

#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "child/elsewhere.rs")]
mod system;

/// The most that [`Child::read_to_end`] takes of each of the two outputs:
/// more than any text a person reads, and less than would harm the app.
const SAID_MOST: u64 = 64 << 20;

/// A program to start that has less than the app: nothing but the system's
/// commands and what is named here.
///
/// It has none of the app's folders, settings, secrets or permissions, and
/// none of its environment. Its home is `/tmp/home`, which is empty and, like
/// all of its `/tmp`, in its own memory. Nobody is asked, as it never has more
/// than the app.
///
/// What stays open to it is in the handbook ("A program with less than your
/// app"). Above all: a child that has a secret runs one of the system's own
/// programs, and reads no settings from a folder that others write to, as
/// these can send the secret elsewhere. One that runs a program you do not
/// know has none.
#[derive(Clone, Debug)]
#[must_use = "a program starts with `start`"]
pub struct Less(pub(crate) Asked);

/// What was asked for.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub(crate) program: String,
    pub(crate) arguments: Vec<String>,
    pub(crate) environment: Vec<(String, String)>,
    pub(crate) starts_in: Option<String>,
    pub(crate) folders: Vec<(FileRef, Access)>,
    pub(crate) files: Vec<SmallFile>,
    pub(crate) input: Unsaid,
    pub(crate) net: Net,
    pub(crate) memory: u64,
    pub(crate) threads: u32,
    pub(crate) within: Option<Duration>,
    pub(crate) gives_way: bool,
}

/// A file in the child's memory.
#[derive(Clone)]
pub(crate) struct SmallFile {
    pub(crate) at: String,
    pub(crate) text: String,
}

/// Says that there is a text, and never what it is: it may be a secret.
impl fmt::Debug for SmallFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({} bytes that are not shown)", self.at, self.text.len())
    }
}

/// What a child is to read. It may be a secret too, and its `Debug` says no
/// more than how much it is.
#[derive(Clone, Default)]
pub(crate) struct Unsaid(pub(crate) Vec<u8>);

impl fmt::Debug for Unsaid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes that are not shown", self.0.len())
    }
}

/// The network of a child.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Net {
    /// None.
    #[default]
    None,
    /// The app's own: what its manifest asks for and the person allowed. With
    /// it the child also reaches the services on this computer.
    AsThisApp,
}

impl Less {
    /// The program at `program`, a whole path, as the child sees it: one of
    /// the system's in `/system/commands`, or one in a folder that it gets.
    pub fn new(program: impl Into<String>) -> Less {
        Less(Asked {
            program: program.into(),
            arguments: Vec::new(),
            environment: Vec::new(),
            starts_in: None,
            folders: Vec::new(),
            files: Vec::new(),
            input: Unsaid::default(),
            net: Net::None,
            memory: 1 << 30,
            threads: 256,
            within: None,
            gives_way: false,
        })
    }

    /// One more argument.
    pub fn arg(mut self, argument: impl Into<String>) -> Less {
        self.0.arguments.push(argument.into());
        self
    }

    /// More arguments. A list that may be long, such as one of files, goes to
    /// the program's input, if it takes one there.
    pub fn args(mut self, arguments: impl IntoIterator<Item = impl Into<String>>) -> Less {
        self.0.arguments.extend(arguments.into_iter().map(Into::into));
        self
    }

    /// A variable of its environment. Nothing of the app's own goes along.
    /// No secret belongs here, as other programs of the person's may read a
    /// program's variables: it goes into a [`file`](Less::file).
    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Less {
        self.0.environment.push((name.into(), value.into()));
        self
    }

    /// The folder it starts in, as the child sees it; its home if none is
    /// named.
    pub fn starts_in(mut self, folder: impl Into<String>) -> Less {
        self.0.starts_in = Some(folder.into());
        self
    }

    /// A folder that the app has, at the same path. [`Access::ReadWrite`] lets
    /// the child change everything in it, also files that run later, so give
    /// [`Access::Read`] where reading is enough. Two of them are never one in
    /// the other. One that a link leads to is refused, as somebody who writes
    /// there may have put it: give the folder by its own path.
    pub fn folder(mut self, folder: &FileRef, access: Access) -> Less {
        self.0.folders.push((folder.clone(), access));
        self
    }

    /// A small file with `text` in it, at `path` below `/tmp`, which goes with
    /// the child. This is the way for a secret: the file is in the child's
    /// memory alone, and what it holds is in no error and no log.
    ///
    /// Everything that runs in the child can read it. So give a secret only to
    /// one of the system's own programs, and with no folder whose settings that
    /// program reads and others write: a repository's can send it to another
    /// server.
    pub fn file(mut self, path: impl Into<String>, text: impl Into<String>) -> Less {
        self.0.files.push(SmallFile { at: path.into(), text: text.into() });
        self
    }

    /// What it reads from its input, which ends after it.
    /// [`Child::read_to_end`] and [`Child::wait`] write it. For one that is to
    /// hear more as it runs, see [`Child::take_input`].
    pub fn input(mut self, bytes: impl Into<Vec<u8>>) -> Less {
        self.0.input = Unsaid(bytes.into());
        self
    }

    /// Its network: none, unless this says otherwise.
    pub fn net(mut self, net: Net) -> Less {
        self.0.net = net;
        self
    }

    /// The most memory, in bytes, that it has with all it starts, what it
    /// writes to `/tmp` included: 1 GiB unless this says otherwise, and 4 GiB
    /// at most, which all children of the app share.
    pub fn memory(mut self, bytes: u64) -> Less {
        self.0.memory = bytes;
        self
    }

    /// The most threads that it has with all it starts: 256 unless this says
    /// otherwise, and 1,024 at most, which all children of the app share.
    pub fn threads(mut self, most: u32) -> Less {
        self.0.threads = most;
        self
    }

    /// The time it may run, in whole seconds. Then it ends, and
    /// [`Ended::OutOfTime`] says so.
    pub fn within(mut self, time: Duration) -> Less {
        self.0.within = Some(time);
        self
    }

    /// Lets the app's other children go before it, at the processors and the
    /// disks: for work that nobody waits for, such as an index that makes the
    /// next search quicker. With nothing else to do for them it is as fast as
    /// any other child.
    pub fn gives_way(mut self) -> Less {
        self.0.gives_way = true;
        self
    }

    /// Starts it.
    ///
    /// An app has 16 children at once. The next one waits a few seconds for
    /// one of them to end.
    ///
    /// # Errors
    ///
    /// Why it was not started.
    pub async fn start(self) -> Result<Child, NotStarted> {
        let started = in_thread(move || self.start_blocking()).await;
        started.map_err(|error| NotStarted::Failed(error.to_string()))?
    }

    /// Starts it, as [`start`](Less::start) does, for a thread that may wait.
    ///
    /// # Errors
    ///
    /// Why it was not started.
    pub fn start_blocking(self) -> Result<Child, NotStarted> {
        let Less(mut asked) = self;
        let no_pipe = |error: io::Error| NotStarted::Failed(format!("no pipe to it: {error}"));
        let (its_input, input) = io::pipe().map_err(no_pipe)?;
        let (output, its_output) = io::pipe().map_err(no_pipe)?;
        let (errors, its_errors) = io::pipe().map_err(no_pipe)?;
        let streams = Streams { input: its_input, output: its_output, errors: its_errors };
        #[cfg(feature = "testing")]
        let played = crate::testing::played(&asked);
        #[cfg(not(feature = "testing"))]
        let played: Option<std::convert::Infallible> = None;
        let runs = match played {
            #[cfg(feature = "testing")]
            Some(played) => Runs::Played(played.start(streams)?),
            #[cfg(not(feature = "testing"))]
            Some(never) => match never {},
            None => Runs::Running(system::start(&asked, &streams)?),
        };
        Ok(Child {
            runs: Arc::new(runs),
            input: Some(input),
            output: Some(output),
            errors: Some(errors),
            to_say: std::mem::take(&mut asked.input),
        })
    }
}

/// The child's own ends of its pipes.
pub(crate) struct Streams {
    pub(crate) input: PipeReader,
    pub(crate) output: PipeWriter,
    pub(crate) errors: PipeWriter,
}

/// Why a child was not started. Its sentence is for the app's log: what the
/// person is told is the app's to say.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotStarted {
    /// What was asked for is past a limit.
    Wrong(String),
    /// A folder cannot be given, or does not go to that path: it is one of the
    /// system's places, is in another of the folders, or holds a place that
    /// the system covers for the app.
    Folder(String),
    /// The program is not where the child would find it, or is none.
    Program(String),
    /// As many children run as the app may have, and none ended in time.
    Busy,
    /// Nobody starts children here: the app runs in no sandbox, or where none
    /// can be kept apart, as in a test and in a help session.
    NotHere,
    /// The system could not do it.
    Failed(String),
}

impl fmt::Display for NotStarted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotStarted::Wrong(words)
            | NotStarted::Folder(words)
            | NotStarted::Program(words)
            | NotStarted::Failed(words) => write!(f, "the program did not start: {words}"),
            NotStarted::Busy => f.write_str("as many programs run as the app may start"),
            NotStarted::NotHere => f.write_str("no program with less than the app starts here"),
        }
    }
}

impl std::error::Error for NotStarted {}

/// A signal for a child's first process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// As Ctrl+C in a terminal.
    Interrupt,
    /// To end, with time to put things in order.
    End,
    /// To end at once.
    Kill,
}

/// Signals a [`Child`] that another thread reads or waits for
/// ([`Child::signals`]), as a button does that stops a long task. It does not
/// keep the child: that ends when it is dropped, as without this.
#[derive(Clone, Debug)]
pub struct Signals(Weak<Runs>);

impl Signals {
    /// Sends the child's first process `signal`. One that has ended, or was
    /// dropped, hears nothing, which is no error.
    ///
    /// # Errors
    ///
    /// When what started it cannot be told.
    pub fn send(&self, signal: Signal) -> io::Result<()> {
        self.0.upgrade().map_or(Ok(()), |runs| runs.signal(signal))
    }
}

/// How a child ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a program that failed says so here"]
pub enum Ended {
    /// By itself, with this status: 0 when all went well.
    Status(i32),
    /// By this signal.
    Signal(i32),
    /// Not well, after it was refused memory at its limit.
    OutOfMemory,
    /// Its time was over.
    OutOfTime,
}

/// What a child said, all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// To its output.
    pub output: Vec<u8>,
    /// To its error output.
    pub errors: Vec<u8>,
}

/// A program that runs with less than the app. Dropping it ends the program
/// and all that it started: it has two seconds to put things in order.
#[derive(Debug)]
pub struct Child {
    runs: Arc<Runs>,
    input: Option<PipeWriter>,
    output: Option<PipeReader>,
    errors: Option<PipeReader>,
    /// What is still to be written to its input.
    to_say: Unsaid,
}

#[derive(Debug)]
enum Runs {
    Running(Running),
    #[cfg(feature = "testing")]
    Played(crate::testing::Playing),
}

impl Runs {
    fn signal(&self, signal: Signal) -> io::Result<()> {
        match self {
            Runs::Running(running) => running.signal(signal),
            #[cfg(feature = "testing")]
            Runs::Played(playing) => {
                playing.signal(signal);
                Ok(())
            }
        }
    }

    fn wait(&self) -> io::Result<Ended> {
        match self {
            Runs::Running(running) => running.wait(),
            #[cfg(feature = "testing")]
            Runs::Played(playing) => playing.wait(),
        }
    }

    fn end(&self) {
        match self {
            Runs::Running(running) => running.end(),
            #[cfg(feature = "testing")]
            Runs::Played(playing) => playing.end(),
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.runs.end();
    }
}

impl Child {
    /// Its input, for what the app says as it runs. It ends when this is
    /// dropped. None if it was taken before, and then or once
    /// [`read_to_end`](Child::read_to_end) or [`wait`](Child::wait) was called.
    pub fn take_input(&mut self) -> Option<PipeWriter> {
        self.input.take()
    }

    /// Its output, for what the app reads as it comes, in a thread that may
    /// wait. None as for [`take_input`](Child::take_input).
    pub fn take_output(&mut self) -> Option<PipeReader> {
        self.output.take()
    }

    /// Its error output, as [`take_output`](Child::take_output).
    pub fn take_errors(&mut self) -> Option<PipeReader> {
        self.errors.take()
    }

    /// Sends its first process `signal`. One that has ended hears nothing,
    /// which is no error.
    ///
    /// # Errors
    ///
    /// When what started it cannot be told.
    pub fn signal(&self, signal: Signal) -> io::Result<()> {
        self.runs.signal(signal)
    }

    /// What signals it from another thread, while one reads what it says or
    /// waits for its end.
    #[must_use]
    pub fn signals(&self) -> Signals {
        Signals(Arc::downgrade(&self.runs))
    }

    /// Reads all that it says until it closes both outputs, which is at its
    /// end as a rule, and writes [`Less::input`] meanwhile. A program that
    /// failed has said something too, so ask [`wait`](Child::wait) how it ended
    /// before you use this.
    ///
    /// # Errors
    ///
    /// `ErrorKind::FileTooLarge` when one of them passes 64 MiB: the child is
    /// then ended. Take [`take_output`](Child::take_output) for one that says
    /// more. `ErrorKind::NotFound` when both outputs were taken or read before,
    /// as [`wait`](Child::wait) reads them.
    pub async fn read_to_end(&mut self) -> io::Result<Said> {
        self.has_to_say()?;
        in_thread(self.hearing(Keeps::All)).await?
    }

    /// Reads as [`read_to_end`](Child::read_to_end) does, for a thread that
    /// may wait.
    ///
    /// # Errors
    ///
    /// As [`read_to_end`](Child::read_to_end).
    pub fn read_to_end_blocking(&mut self) -> io::Result<Said> {
        self.has_to_say()?;
        self.hearing(Keeps::All)()
    }

    /// Whether anything of what it says is there to read.
    fn has_to_say(&self) -> io::Result<()> {
        if self.output.is_none() && self.errors.is_none() {
            let words = "what the program says was taken or read before";
            return Err(io::Error::new(ErrorKind::NotFound, words));
        }
        Ok(())
    }

    /// Waits until it has ended, with all that it started. What it says
    /// meanwhile and nobody took is read and dropped, so that it waits for no
    /// reader.
    ///
    /// # Errors
    ///
    /// When nobody can say how it ended, as when what started it is gone; the
    /// child is then gone too.
    pub async fn wait(&mut self) -> io::Result<Ended> {
        in_thread(self.waiting()).await?
    }

    /// Waits as [`wait`](Child::wait) does, for a thread that may.
    ///
    /// # Errors
    ///
    /// As [`wait`](Child::wait).
    pub fn wait_blocking(&mut self) -> io::Result<Ended> {
        self.waiting()()
    }

    fn waiting(&mut self) -> impl FnOnce() -> io::Result<Ended> + Send + 'static {
        let hears = self.hearing(Keeps::Nothing);
        let runs = Arc::clone(&self.runs);
        move || {
            hears()?;
            runs.wait()
        }
    }

    fn hearing(&mut self, keeps: Keeps) -> impl FnOnce() -> io::Result<Said> + Send + 'static {
        let runs = Arc::clone(&self.runs);
        let input = self.input.take();
        let (output, errors) = (self.output.take(), self.errors.take());
        let to_say = std::mem::take(&mut self.to_say);
        move || {
            let hear = |from| hear(from, keeps).inspect_err(|_| runs.end());
            thread::scope(|scope| {
                let named = || thread::Builder::new().name("child".to_owned());
                // A short text has room in the pipe, and a child that reads
                // none of a long one still ends.
                let says = named().spawn_scoped(scope, move || say(input, &to_say.0))?;
                let errors = named().spawn_scoped(scope, || hear(errors))?;
                let output = hear(output);
                let gone = |_| io::Error::other("a thread that reads what it says ended");
                says.join().map_err(gone)?;
                Ok(Said { errors: errors.join().map_err(gone)??, output: output? })
            })
        }
    }
}

/// What is kept of what a child says.
#[derive(Clone, Copy)]
enum Keeps {
    All,
    Nothing,
}

/// Writes `bytes` to the child's input and closes it.
fn say(input: Option<PipeWriter>, bytes: &[u8]) {
    if let Some(mut input) = input {
        // One that does not read it to its end has ended, or has read enough.
        let _ = input.write_all(bytes);
    }
}

/// Reads one of a child's outputs to its end.
fn hear(from: Option<PipeReader>, keeps: Keeps) -> io::Result<Vec<u8>> {
    let mut said = Vec::new();
    let Some(mut from) = from else { return Ok(said) };
    match keeps {
        Keeps::All => {
            from.take(SAID_MOST + 1).read_to_end(&mut said)?;
            if said.len() as u64 > SAID_MOST {
                let words = "the program says more than is read at once";
                return Err(io::Error::new(ErrorKind::FileTooLarge, words));
            }
        }
        Keeps::Nothing => drop(io::copy(&mut from, &mut io::sink())?),
    }
    Ok(said)
}

/// Runs `work`, which waits for a child or for its start, in a thread made for
/// it.
async fn in_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    let (sends, answer) = oneshot::channel();
    thread::Builder::new().name("child".to_owned()).spawn(move || {
        // A caller that dropped its future no longer waits.
        let _ = sends.send(work());
    })?;
    answer.await.map_err(|_| io::Error::other("a thread that waits for it ended"))
}
