// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asks an app's test program for its previews: which there are, and how
//! each looks, and what is wrong with it, in other themes, languages and
//! sizes ([`dukui_host::report`] has the words).
//!
//! One run of the program shows them all, on every core. The program tells
//! as a preview begins to be shown in a variant and as it was seen there, so
//! one that ends the program, or never ends, is known by what had begun. It
//! costs its own answer alone, which then says why it failed: the program is
//! run again for the rest.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use std::{fs, io, thread};

use dukui_host::report::{self, Ask, Listed, Seen, Told, Variant};

use crate::job;

/// How long a program may tell nothing while it shows previews. One that
/// does not come to rest says so itself, after five seconds in each of the
/// few steps that it is opened in.
pub(crate) const SILENT_MOST: Duration = Duration::from_secs(40);
/// More previews than any app has.
const PREVIEWS_MOST: usize = 10_000;
/// How many of the last lines a program wrote are told when it ended.
const WORDS_MOST: usize = 5;
/// How many folders of one process are tried before there is no place for
/// another.
const FOLDERS_MOST: u32 = 1000;
/// The variables that name the folder for what is temporary: Unix has the
/// first, and Windows looks for the others in turn.
const TEMP: [&str; 3] = ["TMPDIR", "TMP", "TEMP"];

/// A program of an app's for this computer, mostly a test program.
#[derive(Clone, Debug)]
pub struct Program {
    /// Its file.
    pub path: PathBuf,
    /// The folder with the app's `Cargo.toml`, whose words and pictures the
    /// previews show.
    pub project: PathBuf,
    /// The folder with Dukovo's fonts, icons and time zones, as
    /// `/system/resources` has them. Without it a few letters are all there
    /// is.
    pub resources: Option<PathBuf>,
}

/// What previews are asked for.
#[derive(Clone, Debug)]
pub struct Question {
    /// What each is shown with, by names that differ.
    pub variants: Vec<Variant>,
    /// A picture of each variant is wanted.
    pub pictures: bool,
    /// What is wrong in each variant is wanted.
    pub findings: bool,
    /// One is shown after the other, so that the times they take to open
    /// are their own.
    pub in_turn: bool,
}

/// A preview's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// Which it is.
    pub preview: Listed,
    /// What was seen of it in each variant, in the order of the question.
    pub seen: Vec<Seen>,
}

/// What the previews answered. The files of their pictures go with it.
#[derive(Debug)]
pub struct Answers {
    /// Each preview's, in the order they were asked.
    pub answers: Vec<Answer>,
    _folder: Folder,
}

/// Ends what [`list`], [`ask`] and [`crate::build_once`] run, from any
/// thread.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<Mutex<Stopping>>);

#[derive(Debug, Default)]
struct Stopping {
    stopped: bool,
    runs: job::Stop,
}

impl Stop {
    /// Ends the program that runs, and lets none start.
    pub fn stop(&self) {
        let mut stopping = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        stopping.stopped = true;
        stopping.runs.stop();
    }

    /// What ends the next program, or none if none is to start.
    pub(crate) fn next(&self) -> Option<job::Stop> {
        let mut stopping = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if stopping.stopped {
            return None;
        }
        stopping.runs = job::Stop::default();
        Some(stopping.runs.clone())
    }
}

/// The previews `program` has, by their places in the code. None if it was
/// stopped.
///
/// # Errors
///
/// When the program does not start, or fails to say.
pub fn list(program: &Program, stop: &Stop) -> io::Result<Option<Vec<Listed>>> {
    let mut previews = Vec::new();
    let heard = |line: &str| {
        let Some(listed) = Listed::read(line) else { return false };
        // One that lists without end is as one that says nothing.
        let has_room = previews.len() < PREVIEWS_MOST;
        if has_room {
            previews.push(listed);
        }
        has_room
    };
    match program.previews(report::LIST.into(), None, cores(), stop, SILENT_MOST, heard)? {
        End::Ended { good: true, .. } => {}
        End::Ended { good: false, said } => {
            return Err(io::Error::other(format!(
                "the previews cannot be listed: {}",
                tail(&said)
            )));
        }
        End::Silent => {
            return Err(io::Error::other("the test program was asked for its previews and hangs"));
        }
        End::Stopped => return Ok(None),
    }
    // Two that a macro makes are at one line.
    previews.sort_by(|a, b| (&a.file, a.line, &a.test).cmp(&(&b.file, b.line, &b.test)));
    Ok(Some(previews))
}

/// Whether the person means `preview` with `name`: as they read it, or as
/// its function is called.
#[must_use]
pub fn is_called(preview: &Listed, name: &str) -> bool {
    let function = preview.test.rsplit("::").nth(1);
    preview.name.eq_ignore_ascii_case(name) || function == Some(name)
}

/// Has `program` show `previews` as `question` says, and calls `seen` with
/// each variant of each as it is there. The paths of the pictures are whole,
/// and hold as long as what is returned. None if it was stopped.
///
/// # Errors
///
/// When there is no folder for the answers, or the program does not start. A
/// preview that cannot be shown is no error: its answer says why.
pub fn ask(
    program: &Program,
    previews: &[Listed],
    question: &Question,
    stop: &Stop,
    seen: impl FnMut(&Listed, &Seen),
) -> io::Result<Option<Answers>> {
    ask_within(SILENT_MOST, program, previews, question, stop, seen)
}

fn ask_within(
    silent_most: Duration,
    program: &Program,
    previews: &[Listed],
    question: &Question,
    stop: &Stop,
    seen: impl FnMut(&Listed, &Seen),
) -> io::Result<Option<Answers>> {
    let folder = Folder::new()?;
    let mut asking = Asking {
        program,
        previews,
        question,
        stop,
        silent_most,
        folder: &folder.0,
        there: BTreeMap::new(),
        seen,
    };
    if !asking.all()? {
        return Ok(None);
    }
    let mut there = asking.there;
    let answers = previews.iter().enumerate().map(|(place, preview)| Answer {
        preview: preview.clone(),
        seen: (0..question.variants.len())
            .filter_map(|variant| there.remove(&(place, variant)))
            .collect(),
    });
    let answers = answers.collect();
    Ok(Some(Answers { answers, _folder: folder }))
}

/// A preview in a variant, by their places among those asked for.
type Which = (usize, usize);

/// An [`ask`] under way.
struct Asking<'a, F> {
    program: &'a Program,
    previews: &'a [Listed],
    question: &'a Question,
    stop: &'a Stop,
    silent_most: Duration,
    folder: &'a Path,
    /// What was seen.
    there: BTreeMap<Which, Seen>,
    /// Told of each as it is there.
    seen: F,
}

impl<F: FnMut(&Listed, &Seen)> Asking<'_, F> {
    /// Asks until every preview was seen in every variant, or failed to be.
    /// Returns whether it was, and not stopped.
    fn all(&mut self) -> io::Result<bool> {
        let variants = 0..self.question.variants.len();
        let mut left: BTreeSet<Which> = (0..self.previews.len())
            .flat_map(|preview| variants.clone().map(move |variant| (preview, variant)))
            .collect();
        let mut alone = BTreeSet::new();
        while !left.is_empty() {
            let (end, begun) = self.run(&left)?;
            left.retain(|which| !self.there.contains_key(which));
            match end {
                End::Stopped => return Ok(false),
                // All that had begun was given its time.
                End::Silent if !begun.is_empty() => self.fail(&begun, &never_ended()),
                End::Silent => self.fail(&left, &never_ended()),
                End::Ended { said, .. } => match begun.len() {
                    0 => self.fail(&left, &not_shown(&said)),
                    1 => self.fail(&begun, &ended(&said)),
                    // One of them ended it.
                    _ => alone.extend(&begun),
                },
            }
            left.retain(|which| !self.there.contains_key(which) && !alone.contains(which));
        }
        for which in alone {
            let one = BTreeSet::from([which]);
            let (end, _) = self.run(&one)?;
            if self.there.contains_key(&which) {
                continue;
            }
            match end {
                End::Stopped => return Ok(false),
                End::Silent => self.fail(&one, &never_ended()),
                End::Ended { said, .. } => self.fail(&one, &ended(&said)),
            }
        }
        Ok(true)
    }

    /// Runs the program once for `left`, and gives how it ended and what had
    /// begun and was not seen.
    fn run(&mut self, left: &BTreeSet<Which>) -> io::Result<(End, BTreeSet<Which>)> {
        let mut previews: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (preview, variant) in left {
            previews.entry(self.previews[*preview].test.clone()).or_default().push(*variant);
        }
        let cores = if self.question.in_turn { 1 } else { cores() };
        let threads = previews.len().min(cores);
        let ask = Ask {
            out: self.folder.to_path_buf(),
            variants: self.question.variants.clone(),
            previews,
            pictures: self.question.pictures,
            findings: self.question.findings,
            at_once: cores.div_ceil(threads),
        };
        let file = self.folder.join("ask.json");
        ask.write(&file)?;
        let mut begun = BTreeSet::new();
        let (program, stop, silent_most) = (self.program, self.stop, self.silent_most);
        let temp = Some(self.folder);
        let end = program.previews(file.into(), temp, threads, stop, silent_most, |line| {
            let Some(told) = Told::read(line) else { return false };
            let (test, variant) = match &told {
                Told::Begins { test, variant } => (test, variant),
                Told::Seen { test, seen } => (test, &seen.variant),
            };
            let Some(which) = self.which(test, variant).filter(|which| left.contains(which)) else {
                return false;
            };
            // What is told twice is no answer, or one that tells the same for
            // ever would never be stopped.
            if self.there.contains_key(&which) {
                return false;
            }
            match told {
                Told::Begins { .. } => return begun.insert(which),
                Told::Seen { mut seen, .. } => {
                    seen.picture = seen.picture.map(|picture| self.folder.join(picture));
                    begun.remove(&which);
                    self.is_there(which, seen);
                }
            }
            true
        })?;
        Ok((end, begun))
    }

    /// The preview of `test` in the variant named `variant`.
    fn which(&self, test: &str, variant: &str) -> Option<Which> {
        let preview = self.previews.iter().position(|preview| preview.test == test)?;
        let variant = self.question.variants.iter().position(|one| one.name == variant)?;
        Some((preview, variant))
    }

    fn is_there(&mut self, which: Which, seen: Seen) {
        (self.seen)(&self.previews[which.0], &seen);
        self.there.insert(which, seen);
    }

    /// Has each of `failed` say `why` it was not seen.
    fn fail(&mut self, failed: &BTreeSet<Which>, why: &str) {
        for which in failed {
            let seen = Seen {
                variant: self.question.variants[which.1].name.clone(),
                picture: None,
                findings: Vec::new(),
                failed: Some(why.to_owned()),
                opened: Duration::ZERO,
            };
            self.is_there(*which, seen);
        }
    }
}

fn never_ended() -> String {
    "it never came to an end, and was stopped".to_owned()
}

fn ended(said: &str) -> String {
    match tail(said).as_str() {
        "" => "it ended the program".to_owned(),
        said => format!("it ended the program, which wrote last:\n{said}"),
    }
}

fn not_shown(said: &str) -> String {
    match tail(said).as_str() {
        "" => "the test program ended and did not show it".to_owned(),
        said => format!("the test program ended and did not show it. It wrote last:\n{said}"),
    }
}

/// The last lines of `said` that have words.
fn tail(said: &str) -> String {
    let lines: Vec<&str> = said.lines().filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(WORDS_MOST)..].join("\n")
}

/// How a run of a program ended.
#[derive(Debug)]
pub enum End {
    /// By itself.
    Ended {
        /// It says that all is well.
        good: bool,
        /// The end of what it wrote to its standard error.
        said: String,
    },
    /// It told nothing for too long, and was ended.
    Silent,
    /// It was stopped from outside.
    Stopped,
}

impl Program {
    /// The command that runs it, which finds here what a Dukovo has.
    #[must_use]
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.env(report::PROJECT, &self.project);
        if let Some(resources) = &self.resources {
            cmd.env(report::RESOURCES, resources);
        }
        cmd
    }

    /// Runs the tests of the previews, on `threads` threads, with `mode` as
    /// what they are to do, as [`Self::run`] does. What the program keeps for
    /// a while goes to the folder `temp`, if there is one: a preview that is
    /// ended leaves the home it was given.
    fn previews(
        &self,
        mode: OsString,
        temp: Option<&Path>,
        threads: usize,
        stop: &Stop,
        silent_most: Duration,
        heard: impl FnMut(&str) -> bool,
    ) -> io::Result<End> {
        let words = [report::TEST, "--nocapture", "--test-threads", &threads.to_string()];
        let mut variables = vec![(report::MODE, mode)];
        if let Some(temp) = temp {
            variables.extend(TEMP.map(|name| (name, temp.into())));
        }
        self.run(&words, &variables, silent_most, stop, heard)
    }

    /// Runs the tests that `words` name with `variables` set, until the
    /// program ends or `heard` had no line of its output for `silent_most`
    /// that it took for an answer.
    ///
    /// # Errors
    ///
    /// When the program does not start, or its output cannot be read.
    pub fn run(
        &self,
        words: &[&str],
        variables: &[(&str, OsString)],
        silent_most: Duration,
        stop: &Stop,
        mut heard: impl FnMut(&str) -> bool,
    ) -> io::Result<End> {
        let Some(own) = stop.next() else { return Ok(End::Stopped) };
        let mut cmd = self.command();
        cmd.args(words)
            .current_dir(&self.project)
            .envs(variables.iter().map(|(name, value)| (name, value)));
        let (answers, answered) = mpsc::channel();
        let (ran, silent) = thread::scope(|scope| {
            let (own, answered) = (&own, answered);
            let watch = scope.spawn(move || {
                loop {
                    match answered.recv_timeout(silent_most) {
                        Ok(()) => {}
                        Err(RecvTimeoutError::Timeout) => {
                            own.stop();
                            return true;
                        }
                        Err(RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
            let ran = job::run(
                cmd,
                own,
                |_| (),
                |output| {
                    job::lines(output, |line| {
                        if heard(&String::from_utf8_lossy(line)) {
                            // It is gone once it has stopped the program.
                            let _ = answers.send(());
                        }
                    })
                },
            );
            // The program may have closed its output long before it ended.
            drop(answers);
            (ran, watch.join().unwrap_or_default())
        });
        Ok(match ran? {
            Some(ran) => {
                ran.gave?;
                End::Ended { good: ran.good, said: ran.said }
            }
            None if silent => End::Silent,
            None => End::Stopped,
        })
    }
}

/// How many threads show previews at a time.
fn cores() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// A folder of an [`ask`]'s own, which goes with this.
#[derive(Debug)]
struct Folder(PathBuf);

impl Folder {
    fn new() -> io::Result<Folder> {
        let mut number = 0;
        loop {
            let name = format!("dukovo-previews-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Folder(path)),
                // It is another ask's, or was left by a process that had
                // this one's number.
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists && number < FOLDERS_MOST =>
                {
                    number += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // What stays is in the folder for what is temporary.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
