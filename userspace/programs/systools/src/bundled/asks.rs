// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runs that wait for the person's answer before a command reaches an
//! app's data (ADR 1099): a command of theirs that `bundle data` runs, and
//! an app that is run with arguments that reach its data.
//!
//! A run waits on its own connection, which authd opened, in the thread
//! that answers it, and is known by a number here until it is allowed or
//! its runner goes. The service that shows the cards has the words of what
//! it asks by that number (`asked`), and says the yes (`allow`), on the
//! connection that speaks for the account.
//!
//! The number is no secret, and gives nothing: whoever says it to that
//! service has a card shown at most, and only the process that asked authd
//! for the run has that. Each answer is for one number, which no other run
//! gets, so a yes is for the words that were shown and for one run. A no is
//! not said here: the program that asked hears it and ends, and its runner
//! after it, on which the run is asked about no more.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, MutexGuard, PoisonError};

use sysapi::poll::{self, PollFd};

use crate::bundles::data_ask::Asker;

/// The most runs of one account that wait at once: more than anybody reads
/// the cards of, and few enough that a program that starts them without end
/// costs bundled little.
const WAITING_MAX: usize = 32;

/// What the runs that wait ask.
#[derive(Default)]
pub(super) struct Asks(Mutex<Waiting>);

#[derive(Default)]
struct Waiting {
    /// The number given last.
    last: u64,
    runs: Vec<Run>,
}

/// A run that waits.
struct Run {
    number: u64,
    uid: u32,
    asker: Asker,
    /// The end of the pipe its thread waits on: one byte is the yes.
    yes: OwnedFd,
}

/// One that waits, for as long as this is there.
struct Asked<'a> {
    asks: &'a Asks,
    number: u64,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.asks.waiting().runs.retain(|run| run.number != self.number);
    }
}

impl Asks {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until the person allows what `asker` asks for the account
    /// `uid`. `tell` says the number of it to the runner, which is at the
    /// other end of `stream` and says nothing until it is answered.
    ///
    /// # Errors
    ///
    /// What the runner is to be told, or nothing when it went away.
    pub(super) fn wait(
        &self,
        uid: u32,
        asker: Asker,
        stream: &UnixStream,
        tell: impl FnOnce(u64) -> io::Result<()>,
    ) -> Result<(), Option<String>> {
        let failed = |e: io::Error| Some(format!("you cannot be asked: {e}"));
        let (answer, yes) = sysapi::fd::pipe().map_err(failed)?;
        let asked = self.add(uid, asker, yes).map_err(Some)?;
        tell(asked.number).map_err(|_| None)?;
        loop {
            let mut fds =
                [stream.as_fd(), answer.as_fd()].map(|waited| PollFd::new(waited, libc::POLLIN));
            match poll::poll(&mut fds, None) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(failed(e)),
                Ok(_) => {}
            }
            let [runner, answered] = fds.map(|fd| fd.revents() != 0);
            // One that goes on without its answer, or is gone, has none.
            if runner {
                return Err(None);
            }
            if answered {
                let mut byte = [0];
                return File::from(answer).read_exact(&mut byte).map_err(|_| None);
            }
        }
    }

    fn add(&self, uid: u32, asker: Asker, yes: OwnedFd) -> Result<Asked<'_>, String> {
        let mut waiting = self.waiting();
        if waiting.runs.iter().filter(|run| run.uid == uid).count() >= WAITING_MAX {
            return Err(format!("{WAITING_MAX} commands wait for your answer already"));
        }
        waiting.last += 1;
        let number = waiting.last;
        waiting.runs.push(Run { number, uid, asker, yes });
        Ok(Asked { asks: self, number })
    }

    /// What the run `number` of the account `uid` asks, while it waits.
    pub(super) fn asked(&self, uid: u32, number: u64) -> Result<Asker, String> {
        let waiting = self.waiting();
        let run = waiting.runs.iter().find(|run| run.uid == uid && run.number == number);
        run.map(|run| run.asker.clone()).ok_or_else(over)
    }

    /// Has the run `number` of the account `uid` go on, as the person
    /// allowed what it asks. It waits no more, so it is allowed once.
    pub(super) fn allow(&self, uid: u32, number: u64) -> Result<Asker, String> {
        let run = {
            let mut waiting = self.waiting();
            let at = waiting.runs.iter().position(|run| run.uid == uid && run.number == number);
            waiting.runs.remove(at.ok_or_else(over)?)
        };
        // A new pipe has room for a byte, so this waits for nobody.
        File::from(run.yes).write_all(&[1]).map_err(|_| over())?;
        Ok(run.asker)
    }
}

/// What is said of a run that waits no more.
fn over() -> String {
    "the command that asked has ended".into()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread::JoinHandle;

    use super::*;
    use crate::bundles::data_ask::{DataAsk, Reach};
    use crate::bundles::minisign::SecretKey;

    fn asker(program: &str) -> Asker {
        let ask = DataAsk::new(Reach::Read, "/".as_ref(), program.as_ref(), &["a"]).unwrap();
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        Asker { id: "org.example.mail".into(), key, by: 310, ask }
    }

    /// A run of the account 1000 that waits: its number, its runner's end,
    /// and what comes of it.
    fn waits(
        asks: &Arc<Asks>,
        program: &str,
    ) -> (u64, UnixStream, JoinHandle<Result<(), Option<String>>>) {
        let (ours, runner) = UnixStream::pair().unwrap();
        let (says, number) = std::sync::mpsc::channel();
        let (asks, asker) = (Arc::clone(asks), asker(program));
        let run = std::thread::spawn(move || {
            asks.wait(1000, asker, &ours, |number| says.send(number).map_err(io::Error::other))
        });
        (number.recv().unwrap(), runner, run)
    }

    #[test]
    fn a_yes_is_for_one_run_and_once() {
        let asks = Arc::new(Asks::default());
        let (ls, _ls_runner, ls_run) = waits(&asks, "ls");
        let (cat, cat_runner, cat_run) = waits(&asks, "cat");
        assert_ne!(ls, cat);
        assert_eq!(asks.asked(1000, ls), Ok(asker("ls")));
        assert_eq!(asks.allow(1000, ls), Ok(asker("ls")));
        assert_eq!(ls_run.join().unwrap(), Ok(()));
        assert!(asks.allow(1000, ls).is_err(), "a second time");
        // The other waits still, for its own.
        assert_eq!(asks.asked(1000, cat), Ok(asker("cat")));
        drop(cat_runner);
        assert_eq!(cat_run.join().unwrap(), Err(None));
        assert!(asks.asked(1000, cat).is_err() && asks.allow(1000, cat).is_err());
        let (next, _runner, _run) = waits(&asks, "ls");
        assert!(next > cat, "a number is given again");
    }

    #[test]
    fn another_account_neither_hears_of_a_run_nor_allows_it() {
        let asks = Arc::new(Asks::default());
        let (number, runner, run) = waits(&asks, "ls");
        assert!(asks.asked(1001, number).is_err() && asks.allow(1001, number).is_err());
        assert!(asks.asked(1000, number).is_ok());
        drop(runner);
        assert_eq!(run.join().unwrap(), Err(None));
    }

    #[test]
    fn a_runner_that_goes_on_without_an_answer_has_none() {
        let asks = Arc::new(Asks::default());
        let (number, runner, run) = waits(&asks, "ls");
        { &runner }.write_all(b"data\n").unwrap();
        assert_eq!(run.join().unwrap(), Err(None));
        assert!(asks.allow(1000, number).is_err());
    }

    #[test]
    fn one_account_fills_its_own_places_alone() {
        let asks = Asks::default();
        let pipe = || sysapi::fd::pipe().unwrap().1;
        let held: Vec<Asked<'_>> =
            (0..WAITING_MAX).map(|_| asks.add(1000, asker("ls"), pipe()).unwrap()).collect();
        assert!(asks.add(1000, asker("ls"), pipe()).is_err());
        assert!(asks.add(1001, asker("ls"), pipe()).is_ok());
        drop(held);
        assert!(asks.add(1000, asker("ls"), pipe()).is_ok());
    }
}
