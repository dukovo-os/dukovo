// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program of an app's that runs alive, one of its previews or the app
//! itself, and the pipe to it ([`dukui_host::wire`]).
//!
//! Whoever shows it never waits for it. What it is told waits in a row that
//! one thread writes, what it says is heard on another, and a third keeps
//! the end of what it writes to its standard error, for when it ends. It
//! can do no harm by hanging: once nobody holds it any more it is asked to
//! end, and is ended after a second.

use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dukui_host::report::{HOME, LIVE, MODE, PROJECT, RESOURCES};
use dukui_host::wire::{self, Painted, Receiver, Say, Sender, Tell};

use crate::job;
use crate::kept;
use crate::previews::Program;

/// How long the program has to end once it was asked to.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// How long its end is waited for between two looks, once it is near.
const LOOK: Duration = Duration::from_millis(5);
/// How many of the last lines of its standard error are kept: a panic with
/// the places it came through.
const LINES_MOST: usize = 200;
/// How much of such a line is kept, in characters: more than a window's
/// width.
const LINE_MOST: usize = 1000;
/// How much a program is told that does not listen. A person does not press
/// so many keys while it hangs.
const TOLD_MOST: usize = 10_000;

/// What came from the program.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// It said this.
    Said(Say),
    /// This of its picture is another. The next comes once it was told
    /// [`Tell::Painted`].
    Painted(Painted),
    /// It ended, and says nothing more.
    Ended(Ended),
}

/// How a program ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// It says that all is well.
    pub good: bool,
    /// How it ended, in the words of the system: `exit status: 101`.
    pub how: String,
    /// The last lines of its standard error, 200 at the most.
    pub said: Vec<String>,
}

/// A program that runs. It is ended when this is dropped, which waits for
/// nothing.
#[derive(Debug)]
pub struct Alive {
    process: Arc<Process>,
    told: Arc<Told>,
    printed: Arc<Printed>,
    hears: Option<JoinHandle<()>>,
}

impl Alive {
    /// Starts `program` with the preview that the test `test` runs, or with
    /// none the app itself, for which `program` is its own. It keeps its
    /// files in `home`, which is there. `heard` is told what comes from it,
    /// on a thread of its own, and holds the program back as long as it
    /// takes.
    ///
    /// # Errors
    ///
    /// When it does not start.
    pub fn start(
        program: &Program,
        test: Option<&str>,
        home: &Path,
        heard: impl FnMut(Heard) + Send + 'static,
    ) -> io::Result<Alive> {
        let mut cmd = Command::new(&program.path);
        if let Some(test) = test {
            // On its first thread, where the harness counts no time.
            cmd.args([test, "--exact", "--nocapture", "--test-threads", "1"]);
        }
        cmd.current_dir(&program.project)
            .env(PROJECT, &program.project)
            .env(MODE, LIVE)
            .env(HOME, home);
        if let Some(resources) = &program.resources {
            cmd.env(RESOURCES, resources);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        job::in_a_group(&mut cmd);
        let mut child = kept::start(&mut cmd)?;
        let ends = child.stdin.take().zip(child.stdout.take()).zip(child.stderr.take());
        let running = Mutex::new(Running { child, ended: false });
        let process = Arc::new(Process { running, end: Condvar::new() });
        let mut alive =
            Alive { process, told: Arc::default(), printed: Arc::default(), hears: None };
        // Where a thread does not start, what is dropped ends the program.
        let ((stdin, stdout), stderr) =
            ends.ok_or_else(|| io::Error::other("a program without its pipes"))?;
        let (written, all) = mpsc::channel();
        let printed = Arc::clone(&alive.printed);
        named("preview-errors", move || {
            keep(stderr, &printed);
            // Nobody waits for it before the program ends.
            let _ = written.send(());
        })?;
        let told = Arc::clone(&alive.told);
        named("preview-tell", move || tell(&told, stdin))?;
        let (process, printed) = (Arc::clone(&alive.process), Arc::clone(&alive.printed));
        let told = Arc::clone(&alive.told);
        let hears = move || hear(stdout, &told, &process, &all, &printed, heard);
        alive.hears = Some(named("preview-hear", hears)?);
        Ok(alive)
    }

    /// Tells it `tell`, after what it was told before.
    pub fn tell(&self, tell: Tell) {
        self.told.push(tell);
    }

    /// The last lines it wrote to its standard error, 200 at the most.
    #[must_use]
    pub fn printed(&self) -> Vec<String> {
        lock(&self.printed).iter().cloned().collect()
    }

    /// Ends it, and waits until it has.
    pub fn end(mut self) {
        let hears = self.hears.take();
        drop(self);
        if let Some(hears) = hears {
            // One that panicked said so on standard error.
            let _ = hears.join();
        }
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        self.told.close();
        let process = Arc::clone(&self.process);
        // With no thread to wait on, it is not waited for.
        if named("preview-end", move || process.end_within(LAST_WORDS)).is_err() {
            self.process.end_within(Duration::ZERO);
        }
    }
}

fn named<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    thread::Builder::new().name(name.to_owned()).spawn(work)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // What each guards is whole at every step.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last lines a program wrote to its standard error.
type Printed = Mutex<VecDeque<String>>;

/// The row of what the program is to be told.
#[derive(Debug, Default)]
struct Told {
    row: Mutex<Row>,
    more: Condvar,
    /// How often it was told that there is room for a picture, less the
    /// pictures that came.
    room: AtomicUsize,
}

#[derive(Debug, Default)]
struct Row {
    waits: VecDeque<Tell>,
    closed: bool,
}

impl Told {
    /// Puts `tell` at the end of the row, or in the place of the last if
    /// that is no matter any more.
    fn push(&self, tell: Tell) {
        if tell == Tell::Painted {
            self.room.fetch_add(1, Ordering::Relaxed);
        }
        let mut row = lock(&self.row);
        let full = row.waits.len() >= TOLD_MOST;
        match (&tell, row.waits.back_mut()) {
            (Tell::Input(input), Some(Tell::Input(last))) if input.replaces(last) => {
                *last = input.clone();
            }
            (Tell::Input(_), _) if full => {}
            _ => row.waits.push_back(tell),
        }
        self.more.notify_one();
    }

    /// Takes the room for a picture. Returns whether there was some.
    fn has_room(&self) -> bool {
        let less = |room: usize| room.checked_sub(1);
        self.room.try_update(Ordering::Relaxed, Ordering::Relaxed, less).is_ok()
    }

    fn close(&self) {
        lock(&self.row).closed = true;
        self.more.notify_one();
    }

    /// Waits for the next to be told. None once there is no more.
    fn next(&self) -> Option<Tell> {
        let empty = |row: &mut Row| row.waits.is_empty() && !row.closed;
        let row = self.more.wait_while(lock(&self.row), empty);
        row.unwrap_or_else(PoisonError::into_inner).waits.pop_front()
    }
}

/// Tells the program what is in the row, and to end once the row is closed.
fn tell(told: &Told, to: impl Write) {
    let mut to = Sender::new(to);
    while let Some(tell) = told.next() {
        if to.tell(&tell).is_err() {
            // It ended, which is heard on the other thread.
            return;
        }
    }
    // The end of the pipe says the same.
    let _ = to.tell(&Tell::End);
}

/// Keeps the last lines of `from` in `printed`, until it ends.
fn keep(from: impl Read, printed: &Printed) {
    // What cannot be read is as what was not written.
    let _ = job::lines(&mut BufReader::new(from), |line| {
        let line = String::from_utf8_lossy(line);
        let shown = line.chars().map(|one| if one == '\t' { ' ' } else { one });
        let line = shown.filter(|one| !one.is_control()).take(LINE_MOST).collect();
        let mut printed = lock(printed);
        if printed.len() == LINES_MOST {
            printed.pop_front();
        }
        printed.push_back(line);
    });
}

/// Hears the program to its end. Something comes from `all` once everything
/// it wrote is in `printed`.
fn hear(
    from: impl Read,
    told: &Told,
    process: &Process,
    all: &mpsc::Receiver<()>,
    printed: &Printed,
    mut heard: impl FnMut(Heard),
) {
    let spoke = listen(from, told, &mut heard);
    let status = process.wait(LAST_WORDS);
    // A program it started may hold its standard error for as long as that
    // one runs.
    let _ = all.recv_timeout(LAST_WORDS);
    let mut said: Vec<String> = lock(printed).iter().cloned().collect();
    if let Err(error) = spoke {
        said.push(error.to_string());
    }
    let (good, how) = status.map_or_else(
        |error| (false, error.to_string()),
        |status| (status.success(), status.to_string()),
    );
    heard(Heard::Ended(Ended { good, how, said }));
}

/// Hears it as long as what it says reads. A picture may be hundreds of
/// megabytes, so one that nobody has room for is as a message that does not
/// read: those that wait to be shown would fill the memory.
fn listen(from: impl Read, told: &Told, heard: &mut impl FnMut(Heard)) -> io::Result<()> {
    let mut from = Receiver::new(BufReader::new(from));
    if from.greeting()?.is_none() {
        return Ok(());
    }
    while let Some(message) = from.heard()? {
        heard(match message {
            wire::Heard::Said(said) => Heard::Said(said),
            wire::Heard::Painted(_) if !told.has_room() => {
                return Err(io::Error::other("it sent a picture before its last was shown"));
            }
            wire::Heard::Painted(painted) => Heard::Painted(painted),
        });
    }
    Ok(())
}

/// The program as the system knows it.
#[derive(Debug)]
struct Process {
    running: Mutex<Running>,
    end: Condvar,
}

#[derive(Debug)]
struct Running {
    child: Child,
    /// Whether it has ended and was waited for: its number may be another's
    /// from then on.
    ended: bool,
}

impl Process {
    /// Waits `most` for its end, which is near, and ends it if it does not
    /// come.
    fn wait(&self, most: Duration) -> io::Result<ExitStatus> {
        let began = Instant::now();
        loop {
            let mut running = lock(&self.running);
            let mut status = running.child.try_wait()?;
            if status.is_none() && began.elapsed() >= most {
                job::end(&mut running.child);
                status = Some(running.child.wait()?);
            }
            if let Some(status) = status {
                running.ended = true;
                self.end.notify_all();
                return Ok(status);
            }
            drop(running);
            thread::sleep(LOOK);
        }
    }

    /// Ends it, unless it does so by itself within `most`.
    fn end_within(&self, most: Duration) {
        let runs = |running: &mut Running| !running.ended;
        let waited = self.end.wait_timeout_while(lock(&self.running), most, runs);
        let (mut running, _) = waited.unwrap_or_else(PoisonError::into_inner);
        if !running.ended {
            job::end(&mut running.child);
        }
    }
}

#[cfg(test)]
mod tests;
