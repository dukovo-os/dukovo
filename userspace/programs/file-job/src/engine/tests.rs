// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Jobs on a model of a computer's files: what each act does, and that no
//! error, drive that goes, power cut or change by somebody else loses a
//! file.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use file_work::archive::Password;
use file_work::plan::{Act, Item, Person, Plan, Step, Word};
use file_work::said::{Answer, Choice, Ended, How, Left, Report, Why};

use super::Job;
use crate::model::{Computer, DiskKind, ELSEWHERE, Model, Rng, Trouble, What};
use crate::talk::Talk;

mod acts;
mod chance;
mod handed;
mod ledger;
mod old;
mod pack;
mod root;
mod unpack;

const HOME: &str = "/users/dana";
const STICK: &str = "/volumes/STICK";
const DISK: &str = "/volumes/DISK";
const NAS: &str = "/network/nas";
const SHARED: &str = "/shared";

/// A computer with a system drive that has two filesystems, a FAT stick, a
/// second disk that can be taken out, and a folder of another computer.
fn computer(seed: u64) -> Computer {
    let mut computer = Computer::new(seed);
    let quick = seed.is_multiple_of(8);
    let system = DiskKind { clones: true, quick, ..DiskKind::default() };
    computer.attach("/", "sda2", system);
    for path in [HOME, STICK, DISK, NAS, SHARED] {
        computer.put(path, folder());
    }
    computer.attach(HOME, "sda2", system);
    let stick = DiskKind { removable: true, fat: true, quick, ..DiskKind::default() };
    computer.attach(STICK, "sdb1", stick);
    computer.attach(DISK, "sdc1", DiskKind { removable: true, quick, ..DiskKind::default() });
    computer.attach(NAS, "nas:/all", DiskKind { remote: true, quick, ..DiskKind::default() });
    computer
}

fn folder() -> What {
    What::Folder(BTreeMap::new())
}

fn file(text: &str) -> What {
    What::File(text.as_bytes().to_vec())
}

fn dana() -> Person {
    Person { uid: 1000, home: HOME.into() }
}

fn plan(act: Act) -> Plan {
    Plan::new(act, dana())
}

/// Whoever started the job: hears what it says, and answers.
struct Starter<'a> {
    model: &'a Model,
    said: Vec<Report>,
    /// How many reports there were at its last answer.
    answered: usize,
    /// Whether no time passes for it, whatever the job does.
    is_still: bool,
    /// What it says once this many calls were made.
    says: Option<(u64, Word)>,
    answer: Answer,
    /// The passwords it knows, the last one first.
    passwords: Vec<&'static str>,
    /// Where the job said that folders are copied to, before the power cut.
    named: Vec<(String, String, Option<u64>)>,
    /// The steps that it said before that.
    noted: Vec<Step>,
}

impl<'a> Starter<'a> {
    fn new(model: &'a Model, others: Choice) -> Starter<'a> {
        let answer = Answer { rows: Vec::new(), unchosen: Vec::new(), others, leave_same: false };
        Starter {
            model,
            said: Vec::new(),
            answered: 0,
            is_still: false,
            says: None,
            answer,
            passwords: Vec::new(),
            named: Vec::new(),
            noted: Vec::new(),
        }
    }

    /// Has the `items` go where the job said that they do, for the job that
    /// goes on after the power cut.
    fn name(&self, items: &mut [Item]) {
        for (path, to, sum) in &self.named {
            for item in items.iter_mut().filter(|item| item.path == *path) {
                *item = Item { sum: *sum, ..Item::going(&**path, &**to) };
            }
        }
    }
}

impl Talk for Starter<'_> {
    fn say(&mut self, report: Report) {
        if self.model.cut.lock().unwrap().is_none() {
            match &report {
                Report::Named { path, to, sum } => {
                    self.named.push((path.clone(), to.clone(), *sum));
                }
                Report::Steps(steps) => self.noted.extend(steps.iter().cloned()),
                _ => {}
            }
        }
        self.said.push(report);
    }

    fn heard(&mut self) -> Option<Word> {
        let calls = self.model.now().calls;
        self.says.take_if(|(at, _)| *at <= calls).map(|(_, word)| word)
    }

    fn hear(&mut self, _: Option<Duration>) -> Option<Word> {
        assert!(self.said.len() < 10_000, "the job does not end");
        let mut said = self.said.iter().rev();
        match said.find(|report| !matches!(report, Report::Progress(_))) {
            // Once: a job that is paused after that waits for more.
            Some(Report::Clashes { more, .. }) if self.answered < self.said.len() => {
                assert!(!more, "it waits after the last group");
                self.answered = self.said.len();
                Some(Word::Answer(self.answer.clone()))
            }
            Some(Report::Locked { .. }) => Some(match self.passwords.pop() {
                Some(password) => Word::Password(Password(password.into())),
                None => Word::Stop,
            }),
            Some(Report::Held { .. }) => {
                self.model.now().put_in();
                Some(Word::Go)
            }
            _ => Some(Word::Go),
        }
    }

    fn elapsed(&self) -> Duration {
        let calls = if self.is_still { 0 } else { self.model.now().calls };
        Duration::from_millis(calls)
    }
}

/// What came of a job.
#[derive(Debug)]
struct Came {
    steps: Vec<Step>,
    rest: Vec<Step>,
    left: Vec<Left>,
    ended: Ended,
    said: Vec<Report>,
}

impl Came {
    fn of(said: Vec<Report>) -> Came {
        let (mut steps, mut rest, mut left) = (Vec::new(), Vec::new(), Vec::new());
        for report in &said {
            match report {
                Report::Steps(more) => steps.extend(more.iter().cloned()),
                Report::Rest(more) => rest.extend(more.iter().cloned()),
                Report::Left(more) => left.extend(more.iter().cloned()),
                _ => {}
            }
        }
        let Some(Report::Ended(ended)) = said.last() else { panic!("no end: {said:?}") };
        Came { steps, rest, left, ended: ended.clone(), said }
    }

    fn held(&self) -> Vec<Why> {
        let held = self.said.iter().filter_map(|report| match report {
            Report::Held { why, .. } => Some(why.clone()),
            _ => None,
        });
        held.collect()
    }

    fn asked(&self) -> usize {
        self.said.iter().filter(|said| matches!(said, Report::Clashes { .. })).count()
    }
}

fn run(model: &Model, plan: &Plan, items: &[Item], choice: Choice) -> Came {
    let mut starter = Starter::new(model, choice);
    Job::new(model, &mut starter, plan).run(items, Vec::new());
    Came::of(starter.said)
}

fn undo(model: &Model, steps: Vec<Step>) -> Came {
    undo_with(model, &plan(Act::Undo), steps)
}

/// Undoes `steps` as the job with the plan `done` ran: as the person or as
/// root.
fn undo_with(model: &Model, done: &Plan, steps: Vec<Step>) -> Came {
    let mut starter = Starter::new(model, Choice::LeaveOut);
    let plan = Plan { as_of: done.as_of, ..plan(Act::Undo) };
    Job::new(model, &mut starter, &plan).run(&[], steps);
    Came::of(starter.said)
}

/// A tree's paths, with what files hold.
fn list(model: &Model, below: &str) -> Vec<String> {
    let tree = model.now().tree();
    let below = tree.iter().filter(|(path, _)| file_work::is_in(path, below) && *path != below);
    below
        .map(|(path, what)| match what {
            What::File(text) => format!("{path} = {}", String::from_utf8_lossy(text)),
            What::Folder(_) => format!("{path}/"),
            What::Link(target) => format!("{path} -> {target}"),
            What::Special => format!("{path} ?"),
        })
        .collect()
}
