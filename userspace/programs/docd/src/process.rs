// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The processes that do the work, file-job(8): one for each job. One more
//! waits for its plan, so that a new folder takes no longer than if docd
//! made it itself.

use std::io::{self, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{Builder, JoinHandle};

use file_work::lines;
use file_work::plan::Word;
use file_work::said::Report;

use crate::jobs::Order;
use crate::records::write_order;
use crate::report::report;

/// The program.
const FILE_JOB: &str = "/system/commands/file-job";

/// How much of the memory a thread's calls have: none of docd's goes deep.
const STACK: usize = 256 << 10;

/// Runs `work` on a thread of its own.
///
/// # Errors
///
/// When there can be no more of them.
pub fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    Builder::new().name(name.into()).stack_size(STACK).spawn(work)
}

/// A job's process, by what is written to it and read from it.
pub struct Process {
    /// Where its plan and its words go. It stops when this closes.
    pub words: Box<dyn Write + Send>,
    /// Where its reports come from.
    pub reports: Box<dyn Read + Send>,
    /// The process, if it is one of docd's own.
    pub child: Option<Child>,
}

/// Starts a process that waits for its plan.
pub type Start = dyn Fn() -> io::Result<Process> + Send + Sync;

/// Starts file-job(8).
///
/// # Errors
///
/// What starting it fails with.
pub fn file_job() -> io::Result<Process> {
    let mut started = Command::new(FILE_JOB);
    let mut child = started.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let missing = || io::Error::other("it has no pipe");
    let words = Box::new(child.stdin.take().ok_or_else(missing)?);
    let reports = Box::new(child.stdout.take().ok_or_else(missing)?);
    Ok(Process { words, reports, child: Some(child) })
}

/// The processes that are started.
pub struct Processes {
    start: Box<Start>,
    /// The one that waits.
    spare: Mutex<Option<Process>>,
}

impl Processes {
    /// None yet: `start` starts one.
    #[must_use]
    pub fn new(start: Box<Start>) -> Processes {
        Processes { start, spare: Mutex::new(None) }
    }

    /// Has one wait for its plan, if none does.
    pub fn keep_one(&self) {
        let mut spare = self.spare.lock().unwrap_or_else(PoisonError::into_inner);
        if spare.is_none() {
            match (self.start)() {
                Ok(process) => *spare = Some(process),
                Err(why) => report(&format!("{FILE_JOB}: {why}")),
            }
        }
    }

    fn begin(&self, order: &Order) -> io::Result<Process> {
        let spare = self.spare.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(mut process) = spare
            && write_order(&mut process.words, order).is_ok()
        {
            return Ok(process);
        }
        // The one that waited is gone, as when the memory was short.
        let mut process = (self.start)()?;
        write_order(&mut process.words, order)?;
        Ok(process)
    }

    /// Does `order` in a process, tells it the `words` as they come, and
    /// gives each of its reports to `hears`; none once it is gone. Returns
    /// at once.
    pub fn run(
        self: &Arc<Processes>,
        order: Arc<Order>,
        words: Receiver<Word>,
        hears: impl Fn(Option<Report>) + Clone + Send + 'static,
    ) {
        let (processes, gone) = (self.clone(), hears.clone());
        let work = move || {
            let process = match processes.begin(&order) {
                Ok(process) => process,
                Err(why) => {
                    report(&format!("{FILE_JOB}: {why}"));
                    return hears(None);
                }
            };
            drop(order);
            attend(process, words, hears);
            processes.keep_one();
        };
        if let Err(why) = thread("job", work) {
            report(&format!("a job has no thread: {why}"));
            gone(None);
        }
    }
}

/// Tells a process that has its plan the `words`, and gives its reports to
/// `hears`. Returns once both are on their way.
pub fn attend(
    process: Process,
    words: Receiver<Word>,
    hears: impl Fn(Option<Report>) + Clone + Send + 'static,
) {
    let Process { words: mut to, reports, child } = process;
    let gone = hears.clone();
    let reads = thread("reports", move || {
        read(reports, &hears);
        if let Some(mut child) = child {
            // It closed its pipe as it ended, or soon does.
            let _ = child.wait();
        }
        hears(None);
    });
    let writes = thread("words", move || {
        while let Ok(word) = words.recv() {
            if lines::write(&mut to, &word).is_err() {
                break;
            }
        }
    });
    if let Err(why) = reads.and(writes) {
        report(&format!("a job has no thread: {why}"));
        gone(None);
    }
}

fn read(from: impl Read, hears: &impl Fn(Option<Report>)) {
    let mut from = BufReader::new(from);
    loop {
        match lines::read(&mut from) {
            Ok(Some(report)) => hears(Some(report)),
            Ok(None) => break,
            Err(why) => {
                report(&format!("a job makes no sense: {why}"));
                break;
            }
        }
    }
}
