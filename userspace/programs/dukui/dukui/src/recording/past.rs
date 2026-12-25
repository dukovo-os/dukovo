// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The past of a running app, as it is written down: the runtime tells what
//! comes in from outside, and each batch that ran is a line of the
//! recording ([`super::batch`]).

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use super::around::Around;
use super::batch::{Batch, FORMAT, Head, Input};
use super::names::Names;
use super::play::Player;
use super::{KEPT, Left, Recording};
use crate::inspector::record::Via;
use crate::rng::Rng;
use crate::{DateTime, Origin};

/// The most a recording holds, in bytes of its file. An app that has more
/// of a past than that keeps the beginning of it, which can be played.
const MOST: usize = 64 << 20;

/// How many commands there are between two check numbers.
pub(crate) const CHECKED: usize = 100;

/// Who a step came from, as the line of time in the inspector tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    /// The person, or a client for them.
    Person,
    /// A task, a timer or the system.
    Outside,
    /// The app, from the step before.
    App,
}

/// A command that ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) id: &'static str,
    /// The type of the component or the model it ran in.
    pub(crate) to: &'static str,
    pub(crate) whose: Whose,
    pub(crate) via: Via,
    pub(crate) at: DateTime,
    /// The command as the app's code writes it, cut short.
    pub(crate) what: Box<str>,
    /// How long its `run` took.
    pub(crate) took: Duration,
}

impl Whose {
    pub(crate) fn of(via: Via, origin: &Origin) -> Whose {
        match via {
            Via::Timer | Via::System | Via::Frame | Via::Stream | Via::Task => Whose::Outside,
            Via::Start | Via::Change(_) | Via::Answer(_) | Via::Sent(_) => Whose::App,
            Via::App if *origin == Origin::App => Whose::App,
            _ => Whose::Person,
        }
    }
}

/// A number that differs once two runs of an app went different ways: the
/// FNV-1a hash of what they did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Check(u64);

impl Default for Check {
    fn default() -> Check {
        Check(0xcbf2_9ce4_8422_2325)
    }
}

impl Check {
    /// Adds `bytes` and their end, so that "ab" and "c" are not "a" and
    /// "bc".
    pub(crate) fn add(&mut self, bytes: &[u8]) {
        self.go_on(bytes);
        self.go_on(&[0xff]);
    }

    fn go_on(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    /// Adds `value` as the app's code writes it.
    pub(crate) fn add_debug(&mut self, value: &dyn std::fmt::Debug) {
        // Writing to a number does not fail.
        let _ = write!(self, "{value:?}");
        self.go_on(&[0xff]);
    }

    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

impl std::fmt::Write for Check {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.go_on(text.as_bytes());
        Ok(())
    }
}

/// The past of the app that runs.
pub(crate) struct Past {
    pub(crate) names: Names,
    head: Arc<Head>,
    lines: Vec<Arc<str>>,
    bytes: usize,
    /// The most bytes of lines it takes.
    room: usize,
    /// There was more of it than a recording holds.
    full: bool,
    /// When the last batch began.
    last: DateTime,
    /// What came since the last batch began to end.
    before: Vec<Input>,
    /// The batch that runs, until it takes nothing in any more.
    batch: Option<Batch>,
    /// Views were built since the batch last took something in.
    viewed: bool,
    /// The values of the system's, and the generator, as the last batch
    /// began.
    around: Around,
    random: Rng,
    steps: Vec<Step>,
    /// How many steps there were as the batch began.
    began: usize,
    check: Check,
    /// While a recording is played: nothing is written down, for the
    /// recording has it.
    pub(crate) player: Option<Player>,
}

/// The past of an app, if one is kept: never in a build that keeps none
/// ([`KEPT`]).
#[derive(Default)]
pub(crate) struct Holder(Option<Box<Past>>);

impl Holder {
    /// Keeps `past` from now on.
    pub(crate) fn begin(&mut self, past: Past) {
        if KEPT {
            self.0 = Some(Box::new(past));
        }
    }

    #[cfg(test)]
    pub(crate) fn end(&mut self) {
        self.0 = None;
    }

    pub(crate) fn get(&self) -> Option<&Past> {
        if KEPT { self.0.as_deref() } else { None }
    }

    pub(crate) fn get_mut(&mut self) -> Option<&mut Past> {
        if KEPT { self.0.as_deref_mut() } else { None }
    }
}

impl Past {
    /// The past of the app `app`, which begins at `at` with the generator
    /// `random`.
    pub(crate) fn new(app: &str, at: DateTime, random: &Rng) -> Past {
        let around = Around::now();
        let head = Head {
            format: FORMAT,
            app: app.to_owned(),
            at,
            random: random.state(),
            stored: std::collections::BTreeMap::new(),
            around: around.since(None),
        };
        Past {
            names: Names::default(),
            head: Arc::new(head),
            lines: Vec::new(),
            bytes: 0,
            room: MOST,
            full: false,
            last: at,
            before: Vec::new(),
            batch: None,
            viewed: false,
            around,
            random: random.clone(),
            steps: Vec::new(),
            began: 0,
            check: Check::default(),
            player: None,
        }
    }

    /// The app began with the stored file `name`, which holds `text`.
    pub(crate) fn began_with(&mut self, name: &str, text: String) {
        Arc::make_mut(&mut self.head).stored.insert(name.to_owned(), text);
    }

    /// Whether what comes in is to be written down.
    pub(crate) fn is_written(&self) -> bool {
        self.player.is_none() && !self.full
    }

    /// `input` came in.
    pub(crate) fn note(&mut self, input: Input) {
        let Some(batch) = &mut self.batch else { return self.before.push(input) };
        if batch.rounds.is_empty() {
            batch.rounds.push(Vec::new());
        }
        if std::mem::take(&mut self.viewed) {
            batch.rounds.push(Vec::new());
        }
        if let Some(round) = batch.rounds.last_mut() {
            round.push(input);
        }
    }

    /// A batch began at `at`, with the generator at `random`.
    pub(crate) fn batch_began(&mut self, at: DateTime, random: &Rng) {
        self.began = self.steps.len();
        self.viewed = false;
        self.last = at;
        if !self.is_written() {
            return;
        }
        let around = Around::now();
        let mut batch = Batch::new(at);
        batch.before = std::mem::take(&mut self.before);
        batch.around = around.since(Some(&self.around));
        batch.random = (*random != self.random).then(|| random.state());
        self.around = around;
        self.random = random.clone();
        self.batch = Some(batch);
    }

    /// The batch built its views.
    pub(crate) fn views_built(&mut self) {
        self.viewed = true;
    }

    /// The batch that began runs no more commands: what comes in from here
    /// on is of the next one.
    pub(crate) fn batch_ended(&mut self) {
        let Some(mut batch) = self.batch.take() else { return };
        batch.steps = u32::try_from(self.steps_of_batch()).unwrap_or(u32::MAX);
        batch.check = self.checks();
        // The time alone is no reason for a line: nothing ran that read it.
        if !batch.is_empty() {
            self.write(&batch);
        }
    }

    /// The check number, if the batch that ends ran the command it is due
    /// after.
    pub(crate) fn checks(&self) -> Option<u64> {
        (self.began / CHECKED < self.steps.len() / CHECKED).then(|| self.check.number())
    }

    /// Writes `batch`, which ran, or was played.
    pub(crate) fn write(&mut self, batch: &Batch) {
        if let Ok(line) = serde_json::to_string(batch) {
            self.write_line(line.into());
        }
    }

    /// Writes `line`, a batch as a recording has it. The commands of one
    /// that there is no room for are no steps of the app's past. A recording
    /// that is played is held already, so that all of it is taken.
    pub(crate) fn write_line(&mut self, line: Arc<str>) {
        if self.full {
            return;
        }
        if self.player.is_none() && self.bytes + line.len() > self.room {
            self.full = true;
            self.steps.truncate(self.began);
            return;
        }
        self.bytes += line.len() + 1;
        self.lines.push(line);
    }

    /// A command ran, which did what `did` says. Once the recording is full,
    /// none is a step of it.
    pub(crate) fn step(&mut self, step: Step, did: impl FnOnce(&mut Check)) {
        if self.full {
            return;
        }
        self.check.add(step.id.as_bytes());
        did(&mut self.check);
        self.steps.push(step);
    }

    /// Whether the app has more of a past than a recording holds.
    pub(crate) fn is_full(&self) -> bool {
        self.full
    }

    /// How many commands the batch under way, or the last one, ran.
    pub(crate) fn steps_of_batch(&self) -> usize {
        self.steps.len() - self.began
    }

    /// The commands that ran, the first first.
    pub(crate) fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The generator and the system's values are as a recording says.
    pub(crate) fn takes(&mut self, around: Around, random: Rng) {
        self.around = around;
        self.random = random;
    }

    pub(crate) fn around(&self) -> &Around {
        &self.around
    }

    /// What was written down so far, of windows that show what `left` has.
    pub(crate) fn recording(&self, left: Left) -> Recording {
        // What the windows show is of a time that a full one does not reach.
        let left = if self.full { Left { more: true, ..Left::default() } } else { left };
        let mut batches = self.lines.clone();
        if !self.before.is_empty() && !self.full {
            // What came since the last batch, as if the next began now.
            let batch = Batch { before: self.before.clone(), ..Batch::new(self.last) };
            batches.extend(serde_json::to_string(&batch).ok().map(Arc::from));
        }
        Recording { head: Arc::clone(&self.head), batches, steps: self.steps.len(), left }
    }

    /// What was written down so far and the batch under way, for an app that
    /// a command of that batch broke. It breaks again when it is played, so
    /// that where its windows were scrolled to is not in it.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn recording_of_broken(&self) -> Recording {
        let mut recording = self.recording(Left::default());
        if let Some(batch) = &self.batch {
            let ran = u32::try_from(self.steps_of_batch()).unwrap_or(u32::MAX);
            let batch = Batch { steps: ran, ..batch.clone() };
            recording.batches.extend(serde_json::to_string(&batch).ok().map(Arc::from));
        }
        recording
    }

    pub(crate) fn has_head(&mut self, head: Arc<Head>) {
        self.head = head;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a batch of `steps` commands in `past`.
    fn run(past: &mut Past, steps: usize) {
        past.batch_began(DateTime::UNIX_EPOCH, &Rng::seeded(1));
        for _ in 0..steps {
            let step = Step {
                id: "add",
                to: "Desk",
                whose: Whose::Person,
                via: Via::App,
                at: DateTime::UNIX_EPOCH,
                what: "Add".into(),
                took: Duration::ZERO,
            };
            past.step(step, |_| {});
        }
        past.batch_ended();
    }

    #[test]
    fn a_full_recording_has_the_steps_of_its_lines_and_says_there_was_more() {
        let mut past = Past::new("org.example.notes", DateTime::UNIX_EPOCH, &Rng::seeded(1));
        run(&mut past, 2);
        past.room = past.bytes + 5;
        assert!(!past.recording(Left::default()).has_more());
        run(&mut past, 3);
        run(&mut past, 1);
        assert!(past.is_full());
        assert_eq!(past.steps().len(), 2);
        let recording = past.recording(Left::default());
        let read = Recording::parse(&recording.text().unwrap()).unwrap();
        assert_eq!((read.batches().count(), read.steps(), read.has_more()), (1, 2, true));
    }
}
