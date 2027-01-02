// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The questions about apps' permissions that a person is being asked, one
//! at a time for each app, permission and place (ADR 1451).
//!
//! A build starts as many runs of a compiler at once as the machine has
//! processors. Before its first run was allowed, each of them finds that
//! nobody has said anything of it, and wants to ask. One asks, and the others
//! wait here for what comes of it: what was said for good holds for them too,
//! and a question that was closed is closed for those that waited behind it.
//! After a yes for one run the next one asks.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// What is asked, of whom and where.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Question {
    /// The account.
    pub uid: u32,
    /// The app.
    pub id: String,
    pub permission: String,
    /// Where it is asked: a terminal, or a screen session.
    pub place: String,
}

/// The questions that are asked now.
#[derive(Default)]
pub(super) struct Questions {
    lines: Mutex<HashMap<Question, Line>>,
    /// Signaled when a run is done with its question.
    done: Condvar,
}

/// The runs that want one question asked.
#[derive(Default)]
struct Line {
    /// How many there are: the one that asks, and those behind it.
    runs: usize,
    /// Whether one of them asks.
    asks: bool,
    /// How many times the person closed it.
    closed: u64,
}

/// What comes of a run's wait for its turn.
pub(super) enum Turn<'a> {
    /// It is the one that asks now, for as long as it keeps this, and looks
    /// first at what was said meanwhile.
    Asks(Asking<'a>),
    /// The question before it was closed, and so is its own.
    Closed,
}

/// The run that asks.
pub(super) struct Asking<'a> {
    questions: &'a Questions,
    question: Question,
}

impl Questions {
    fn lines(&self) -> MutexGuard<'_, HashMap<Question, Line>> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until no other run asks `question`.
    pub(super) fn turn(&self, question: Question) -> Turn<'_> {
        let mut lines = self.lines();
        let line = lines.entry(question.clone()).or_default();
        line.runs += 1;
        let closed = line.closed;
        loop {
            // The line is there while a run is in it, and this one is.
            let line = lines.entry(question.clone()).or_default();
            if line.closed != closed {
                leave(&mut lines, &question);
                return Turn::Closed;
            }
            if !line.asks {
                line.asks = true;
                return Turn::Asks(Asking { questions: self, question });
            }
            lines = self.done.wait(lines).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Takes a run out of the line for `question`, which goes with its last.
fn leave(lines: &mut HashMap<Question, Line>, question: &Question) {
    if let Some(line) = lines.get_mut(question) {
        line.runs -= 1;
        if line.runs == 0 {
            lines.remove(question);
        }
    }
}

impl Asking<'_> {
    /// The person closed the question, or let its time pass: those that
    /// wait behind it are not asked again.
    pub(super) fn closed(self) {
        if let Some(line) = self.questions.lines().get_mut(&self.question) {
            line.closed += 1;
        }
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let mut lines = self.questions.lines();
        if let Some(line) = lines.get_mut(&self.question) {
            line.asks = false;
        }
        leave(&mut lines, &self.question);
        drop(lines);
        self.questions.done.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use super::*;

    fn question(uid: u32, permission: &str, place: &str) -> Question {
        let (permission, place) = (permission.into(), place.into());
        Question { uid, id: "org.example.cc".into(), permission, place }
    }

    /// How a run ends its question.
    enum End {
        Answered,
        Closed,
    }

    /// A run that wants `question` asked.
    struct Run {
        /// Says `true` once it asks, `false` if its question was closed.
        asks: Receiver<bool>,
        ends: Sender<End>,
        thread: JoinHandle<()>,
    }

    impl Run {
        fn new(questions: &Arc<Questions>, question: Question) -> Run {
            let (says, asks) = mpsc::channel();
            let (ends, end) = mpsc::channel();
            let questions = Arc::clone(questions);
            let thread = std::thread::spawn(move || match questions.turn(question) {
                Turn::Closed => says.send(false).unwrap(),
                Turn::Asks(asking) => {
                    says.send(true).unwrap();
                    match end.recv().unwrap() {
                        End::Answered => drop(asking),
                        End::Closed => asking.closed(),
                    }
                }
            });
            Run { asks, ends, thread }
        }

        fn ends(self, end: End) {
            self.ends.send(end).unwrap();
            self.thread.join().unwrap();
        }
    }

    /// Waits until `runs` are in the line for `question`.
    fn in_line(questions: &Questions, question: &Question, runs: usize) {
        while questions.lines().get(question).map_or(0, |line| line.runs) != runs {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn one_run_asks_and_the_next_one_after_it() {
        let questions = Arc::new(Questions::default());
        let asked = question(1000, "memory.jit", "tty1");
        let first = Run::new(&questions, asked.clone());
        assert!(first.asks.recv().unwrap());
        let second = Run::new(&questions, asked.clone());
        in_line(&questions, &asked, 2);
        assert!(second.asks.try_recv().is_err(), "two ask the same at once");
        first.ends(End::Answered);
        assert!(second.asks.recv().unwrap());
        second.ends(End::Answered);
        assert!(questions.lines().is_empty());
    }

    #[test]
    fn a_question_that_was_closed_is_closed_for_those_behind_it() {
        let questions = Arc::new(Questions::default());
        let asked = question(1000, "memory.jit", "tty1");
        let first = Run::new(&questions, asked.clone());
        assert!(first.asks.recv().unwrap());
        let behind = [(); 3].map(|()| Run::new(&questions, asked.clone()));
        in_line(&questions, &asked, 4);
        first.ends(End::Closed);
        for run in behind {
            assert!(!run.asks.recv().unwrap(), "a closed question is asked again");
            run.thread.join().unwrap();
        }
        assert!(questions.lines().is_empty());
        // One that comes later asks.
        let later = Run::new(&questions, asked);
        assert!(later.asks.recv().unwrap());
        later.ends(End::Answered);
    }

    #[test]
    fn another_account_permission_or_place_waits_for_none_of_it() {
        let questions = Arc::new(Questions::default());
        let asked = [
            question(1000, "memory.jit", "tty1"),
            question(1001, "memory.jit", "tty1"),
            question(1000, "files.home", "tty1"),
            question(1000, "memory.jit", "tty2"),
        ];
        let runs = asked.map(|asked| Run::new(&questions, asked));
        assert!(runs.iter().all(|run| run.asks.recv().unwrap()));
        runs.into_iter().for_each(|run| run.ends(End::Answered));
    }
}
