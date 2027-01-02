// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs that an app starts with less than it has
//! ([`Less`](crate::child::Less)), played by a test.
//!
//! [`TestChildren`] is for the whole process of the test, as a task of the
//! app's starts a child from any thread: while one is there, a second one
//! waits for its end, so tests that play children run one after the other.

use std::io::{self, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::Access;
use crate::child::{Asked, Ended, Net, NotStarted, Signal, Streams};

/// What a test says of a child that the app asks for.
type Plays = dyn Fn(&AskedChild) -> Result<PlayedChild, NotStarted> + Send + Sync;

struct Play {
    plays: Box<Plays>,
    asked: Mutex<Vec<AskedChild>>,
}

static ONE: Mutex<()> = Mutex::new(());
static NOW: Mutex<Option<Arc<Play>>> = Mutex::new(None);

/// Holds off every test that plays children, for one that needs nobody to.
#[cfg(test)]
pub(super) fn nobody_plays() -> MutexGuard<'static, ()> {
    locked(&ONE)
}

/// What holds no half-made change is good after a panic too.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Plays the programs that the app starts with [`Less`](crate::child::Less),
/// for as long as it lives, and records what the app asked for. No program
/// runs.
pub struct TestChildren {
    play: Arc<Play>,
    _one: MutexGuard<'static, ()>,
}

impl TestChildren {
    /// Answers each start with what `plays` says of it.
    #[must_use = "the children are played for as long as this is kept"]
    pub fn new(
        plays: impl Fn(&AskedChild) -> Result<PlayedChild, NotStarted> + Send + Sync + 'static,
    ) -> TestChildren {
        let one = locked(&ONE);
        let play = Arc::new(Play { plays: Box::new(plays), asked: Mutex::default() });
        *locked(&NOW) = Some(Arc::clone(&play));
        TestChildren { play, _one: one }
    }

    /// What the app asked for since the last call, in its order.
    pub fn take_asked(&mut self) -> Vec<AskedChild> {
        std::mem::take(&mut locked(&self.play.asked))
    }
}

impl std::fmt::Debug for TestChildren {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestChildren").field("asked", &self.play.asked).finish_non_exhaustive()
    }
}

impl Drop for TestChildren {
    fn drop(&mut self) {
        *locked(&NOW) = None;
    }
}

/// A child that the app asked for. Its `Debug` leaves out what its small files
/// hold, as what the app gives it does.
#[derive(Clone, Debug)]
pub struct AskedChild(Asked);

impl AskedChild {
    /// The program's path.
    #[must_use]
    pub fn program(&self) -> &str {
        &self.0.program
    }

    /// Its arguments.
    #[must_use]
    pub fn args(&self) -> &[String] {
        &self.0.arguments
    }

    /// The variable `name` that the app gave it.
    #[must_use]
    pub fn env(&self, name: &str) -> Option<&str> {
        let found = self.0.environment.iter().rfind(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The folders it has, and what it may do there.
    #[must_use]
    pub fn folders(&self) -> Vec<(PathBuf, Access)> {
        self.0.folders.iter().map(|(folder, access)| (folder.path(), *access)).collect()
    }

    /// What the small file at `path` holds.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&str> {
        self.0.files.iter().find(|file| file.at == path).map(|file| file.text.as_str())
    }

    /// The folder it starts in, if the app named one.
    #[must_use]
    pub fn starts_in(&self) -> Option<&str> {
        self.0.starts_in.as_deref()
    }

    /// What it reads from its input.
    #[must_use]
    pub fn input(&self) -> &[u8] {
        &self.0.input.0
    }

    /// Its network.
    #[must_use]
    pub fn net(&self) -> Net {
        self.0.net
    }

    /// The most memory it may have, in bytes.
    #[must_use]
    pub fn memory(&self) -> u64 {
        self.0.memory
    }

    /// The most threads it may have.
    #[must_use]
    pub fn threads(&self) -> u32 {
        self.0.threads
    }

    /// The time it may run, if it has one.
    #[must_use]
    pub fn within(&self) -> Option<Duration> {
        self.0.within
    }

    /// Whether the app's other children go before it.
    #[must_use]
    pub fn gives_way(&self) -> bool {
        self.0.gives_way
    }

    /// Whether `text` is anywhere but in a small file: where other programs
    /// could read it, if it is a secret.
    #[must_use]
    pub fn shows(&self, text: &str) -> bool {
        let Asked { program, arguments, environment, starts_in, folders, files, .. } = &self.0;
        let words = [program].into_iter().chain(arguments).chain(starts_in);
        let variables = environment.iter().flat_map(|(name, value)| [name, value]);
        words
            .chain(variables)
            .chain(files.iter().map(|file| &file.at))
            .any(|word| word.contains(text))
            || folders.iter().any(|(folder, _)| folder.path().to_string_lossy().contains(text))
    }
}

/// What a child that a test plays says, and how it ends.
#[derive(Clone, Debug)]
pub struct PlayedChild {
    output: Vec<u8>,
    errors: Vec<u8>,
    /// None for one that runs until it is told to end.
    ends: Option<Ended>,
}

impl PlayedChild {
    /// One that says nothing and ends like this.
    #[must_use]
    pub fn ends(ended: Ended) -> PlayedChild {
        PlayedChild { output: Vec::new(), errors: Vec::new(), ends: Some(ended) }
    }

    /// One that runs until it gets a signal, which then ends it, or until the
    /// app lets go of it.
    #[must_use]
    pub fn runs() -> PlayedChild {
        PlayedChild { output: Vec::new(), errors: Vec::new(), ends: None }
    }

    /// It, saying `bytes` to its output first.
    #[must_use]
    pub fn output(mut self, bytes: impl Into<Vec<u8>>) -> PlayedChild {
        self.output = bytes.into();
        self
    }

    /// It, saying `bytes` to its error output first.
    #[must_use]
    pub fn errors(mut self, bytes: impl Into<Vec<u8>>) -> PlayedChild {
        self.errors = bytes.into();
        self
    }
}

/// A child to play.
pub(crate) struct Played {
    play: Arc<Play>,
    asked: AskedChild,
}

/// What plays the child that was `asked` for, if a test does.
pub(crate) fn played(asked: &Asked) -> Option<Played> {
    let play = locked(&NOW).clone()?;
    Some(Played { play, asked: AskedChild(asked.clone()) })
}

/// A played child that runs.
#[derive(Clone, Debug)]
pub(crate) struct Playing(Arc<(Mutex<How>, Condvar)>);

/// How far it is.
#[derive(Clone, Copy, Debug)]
enum How {
    Runs,
    Ended(Ended),
    /// The app let go of it.
    Gone,
}

impl Played {
    pub(crate) fn start(self, streams: Streams) -> Result<Playing, NotStarted> {
        locked(&self.play.asked).push(self.asked.clone());
        let PlayedChild { output, errors, ends } = (self.play.plays)(&self.asked)?;
        let playing = Playing(Arc::new((Mutex::new(How::Runs), Condvar::new())));
        let Streams { mut input, output: mut to_output, errors: mut to_errors } = streams;
        let plays = playing.clone();
        let failed = |error: io::Error| NotStarted::Failed(error.to_string());
        let start = |work: Box<dyn FnOnce() + Send>| {
            thread::Builder::new().name("played child".to_owned()).spawn(work).map_err(failed)
        };
        // An app that reads none of it closes the pipe, which is no fault of
        // the test's.
        let errors_said = start(Box::new(move || drop(to_errors.write_all(&errors))))?;
        start(Box::new(move || drop(io::copy(&mut input.by_ref(), &mut io::sink()))))?;
        start(Box::new(move || {
            let _ = to_output.write_all(&output);
            let _ = errors_said.join();
            match ends {
                Some(ended) => plays.is(How::Ended(ended)),
                // Its output is open for as long as it runs.
                None => drop(plays.wait()),
            }
            drop(to_output);
        }))?;
        Ok(playing)
    }
}

impl Playing {
    fn is(&self, how: How) {
        let (now, changed) = &*self.0;
        let mut now = locked(now);
        if matches!(*now, How::Runs) {
            *now = how;
        }
        changed.notify_all();
    }

    pub(crate) fn signal(&self, signal: Signal) {
        self.is(How::Ended(Ended::Signal(match signal {
            Signal::Interrupt => 2,
            Signal::End => 15,
            Signal::Kill => 9,
        })));
    }

    pub(crate) fn end(&self) {
        self.is(How::Gone);
    }

    pub(crate) fn wait(&self) -> io::Result<Ended> {
        let (now, changed) = &*self.0;
        let now = changed.wait_while(locked(now), |now| matches!(now, How::Runs));
        match *now.unwrap_or_else(PoisonError::into_inner) {
            How::Ended(ended) => Ok(ended),
            How::Runs | How::Gone => Err(ErrorKind::UnexpectedEof.into()),
        }
    }
}
