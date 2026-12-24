// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that writes the person's settings file.
//!
//! windowd draws, and answers every program, on one thread, and a writer of
//! a settings file may stand still: it waits up to a second for another that
//! has the file's lock (`settings_file::change`), and then for the disk. So
//! an [`Edit`] is handed to a thread of its own, which makes one after the
//! other, in the order they came. What became of each is taken with
//! [`Writer::take`], and [`Writer::waited_on`] can be read when there is
//! something to take.
//!
//! The thread starts with the first edit and ends with the [`Writer`]. A
//! change of the file is whole at any time, so windowd may end while one is
//! under way: the file then has it or has it not.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread;
use std::time::Instant;

use settings_file::{Change, change, with, without};
use sysapi::fd;

use super::files::OwnScreens;
use super::{Choice, with_app, with_choice};

/// How many edits wait for the thread at the most. A person makes one or two
/// a second, by keys and from menus, and the thread needs a second for one at
/// the worst; a program that has a window server make more would only fill its
/// memory.
const WAITING_MOST: usize = 64;

/// Something that windowd has the person's file hold.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// The application has an entry of its own, as [`with_app`] makes it.
    App {
        /// The application's ID.
        app: String,
        /// Whether it may share its windows' title bars.
        lets: bool,
    },
    /// A setting that a key of the desktop's changed.
    Choice(Choice),
    /// `screens` and `layouts` as they were.
    Screens(OwnScreens),
}

impl Edit {
    /// The text of a settings file that had `before`, or was not there, once
    /// it holds this. Everything else in it stays as it was written.
    ///
    /// # Errors
    ///
    /// Why the text cannot hold it.
    pub fn of(&self, before: Option<&str>) -> Result<String, String> {
        match self {
            Edit::App { app, lets } => with_app(before, app, *lets),
            Edit::Choice(choice) => with_choice(before, choice),
            Edit::Screens(own) => {
                let mut text = before.map(str::to_owned);
                for (name, value) in own.keys() {
                    text = match (value, text) {
                        (Some(value), text) => Some(with(text.as_deref(), &[], name, value)?),
                        (None, Some(text)) => Some(without(&text, &[], name)?),
                        (None, None) => None,
                    };
                }
                Ok(text.unwrap_or_else(|| "{}".to_owned()))
            }
        }
    }
}

/// What became of an edit: what it changed of the file, or why it is not in
/// it, for the person to read.
pub type Made = Result<Option<Change>, String>;

/// The thread, as the window server has it.
#[derive(Debug)]
struct Works {
    edits: Sender<Edit>,
    made: Receiver<Made>,
    /// The read end of a pipe that has a byte for each edit that was made.
    woken: File,
}

/// Writes one file on a thread of its own.
#[derive(Debug)]
pub struct Writer {
    file: PathBuf,
    /// The thread, from the first edit on.
    works: Option<Works>,
    /// The edits it has and has not answered, the oldest first.
    under_way: VecDeque<Edit>,
}

impl Writer {
    /// The writer of `file`, which starts no thread yet.
    pub fn new(file: PathBuf) -> Writer {
        Writer { file, works: None, under_way: VecDeque::new() }
    }

    /// The file it writes.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Hands `edit` to the thread.
    ///
    /// # Errors
    ///
    /// Why it is not made, for the person to read.
    pub fn write(&mut self, edit: Edit) -> Result<(), String> {
        if self.under_way.len() >= WAITING_MOST {
            return Err(format!("{WAITING_MOST} changes before it are not written yet"));
        }
        if self.works.is_none() {
            let works = Works::start(self.file.clone());
            self.works = Some(works.map_err(|err| format!("no thread writes the file: {err}"))?);
        }
        if let Some(works) = &self.works {
            // One that the thread ended before is answered for it by `take`.
            let _ = works.edits.send(edit.clone());
            self.under_way.push_back(edit);
        }
        Ok(())
    }

    /// Whether an edit is not answered yet.
    pub fn is_under_way(&self) -> bool {
        !self.under_way.is_empty()
    }

    /// The descriptor to wait on until it can be read, for an edit that was
    /// made.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.works.as_ref().map(|works| works.woken.as_fd())
    }

    /// The edits that were made, with what became of each, in the order they
    /// were handed over. With `until`, the others are waited for until then.
    pub fn take(&mut self, until: Option<Instant>) -> Vec<(Edit, Made)> {
        let mut taken = Vec::new();
        let Some(works) = &self.works else { return taken };
        // The bytes only woke the wait. With none there it fails at once.
        let _ = (&works.woken).read(&mut [0; WAITING_MOST]);
        let mut ended = false;
        while let Some(edit) = self.under_way.pop_front() {
            match works.next(until) {
                Next::Made(made) => taken.push((edit, made)),
                Next::Ended => {
                    ended = true;
                    taken.push((edit, Err("the thread that writes the file ended".to_owned())));
                }
                Next::NotYet => {
                    self.under_way.push_front(edit);
                    break;
                }
            }
        }
        if ended {
            // The next edit starts another.
            self.works = None;
        }
        taken
    }
}

/// What the thread has to say.
enum Next {
    Made(Made),
    /// Nothing, and no more to come.
    Ended,
    NotYet,
}

impl Works {
    /// Starts a thread that writes `file`.
    fn start(file: PathBuf) -> io::Result<Works> {
        let (woken, wakes) = fd::pipe()?;
        // Neither end is waited on: a pipe that is full has woken the window
        // server already.
        fd::set_nonblocking(&woken, true)?;
        fd::set_nonblocking(&wakes, true)?;
        let (edits, asked) = channel::<Edit>();
        let (answers, made) = channel();
        let wakes = File::from(wakes);
        thread::Builder::new().name("settings".to_owned()).spawn(move || {
            for edit in asked {
                let made = change(&file, |before| edit.of(before).map(Some));
                if answers.send(made).is_err() {
                    return;
                }
                // Full, as above, or the window server is gone.
                let _ = (&wakes).write(&[0]);
            }
        })?;
        Ok(Works { edits, made, woken: File::from(woken) })
    }

    /// The next answer: one that is there, or that comes `until` then.
    fn next(&self, until: Option<Instant>) -> Next {
        let Some(until) = until else {
            return match self.made.try_recv() {
                Ok(made) => Next::Made(made),
                Err(TryRecvError::Empty) => Next::NotYet,
                Err(TryRecvError::Disconnected) => Next::Ended,
            };
        };
        match self.made.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(made) => Next::Made(made),
            Err(RecvTimeoutError::Timeout) => Next::NotYet,
            Err(RecvTimeoutError::Disconnected) => Next::Ended,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use sysapi::poll::{PollFd, poll};

    use super::*;

    /// A file of a test's own, in a folder that goes with the test.
    struct Own(PathBuf);

    impl Own {
        fn new(name: &str) -> Own {
            let path = std::env::temp_dir().join(format!("writer-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Own(path)
        }

        fn file(&self) -> PathBuf {
            self.0.join("windowd.json")
        }

        /// The lock of the file, as another writer has it.
        fn held(&self) -> File {
            let lock = File::create(self.0.join(settings_file::locked_by("windowd.json"))).unwrap();
            lock.lock().unwrap();
            lock
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn turns(number: usize) -> Edit {
        Edit::Choice(Choice::of("magnifier", "percent", number))
    }

    fn soon() -> Option<Instant> {
        Some(Instant::now() + Duration::from_secs(30))
    }

    #[test]
    fn a_writer_waits_for_the_lock_on_its_own_thread_and_says_when_it_has_written() {
        let own = Own::new("lock");
        let mut writer = Writer::new(own.file());
        assert!(writer.waited_on().is_none(), "no thread before the first edit");
        let held = own.held();
        writer.write(turns(1)).unwrap();
        writer.write(turns(2)).unwrap();
        // Handed over, and back at once: nothing is written, and it can be
        // asked of without a wait.
        assert!(writer.is_under_way() && !own.file().exists());
        assert_eq!(writer.take(None), []);
        drop(held);
        let mut fds = [PollFd::new(writer.waited_on().unwrap(), libc::POLLIN)];
        poll(&mut fds, Some(Duration::from_secs(30))).unwrap();
        assert_ne!(fds[0].revents(), 0, "the wait of the window server ends");
        let edits: Vec<Edit> = writer.take(soon()).into_iter().map(|(edit, _)| edit).collect();
        assert_eq!(edits, [turns(1), turns(2)]);
        assert!(!writer.is_under_way());
        assert!(fs::read_to_string(own.file()).unwrap().contains("\"percent\": 2"));
    }

    #[test]
    fn no_more_edits_wait_than_a_person_makes_and_each_that_waits_is_made() {
        let own = Own::new("bound");
        let mut writer = Writer::new(own.file());
        let held = own.held();
        for number in 0..WAITING_MOST {
            writer.write(turns(number)).unwrap();
        }
        let refused = writer.write(turns(WAITING_MOST)).unwrap_err();
        assert_eq!(refused, "64 changes before it are not written yet");
        drop(held);
        assert_eq!(writer.take(soon()).len(), WAITING_MOST);
        writer.write(turns(WAITING_MOST)).unwrap();
        assert!(writer.take(soon()).iter().all(|(_, made)| made.is_ok()));
    }

    #[test]
    fn an_edit_that_a_file_does_not_take_is_answered_with_why_and_the_next_is_made() {
        let own = Own::new("refused");
        fs::write(own.file(), "[]").unwrap();
        let mut writer = Writer::new(own.file());
        writer.write(turns(1)).unwrap();
        let refused = writer.take(soon()).remove(0).1.unwrap_err();
        assert_eq!(refused, format!("{}: not a JSON object", own.file().display()));
        fs::write(own.file(), "{}").unwrap();
        writer.write(turns(1)).unwrap();
        assert!(matches!(&*writer.take(soon()), [(_, Ok(Some(_)))]));
    }
}
