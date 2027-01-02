// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app did while its inspector was open: each command, how it came
//! and how long it ran, and each view built again, with why (sections 8.6
//! and 24.1 of the design).
//!
//! The runtime holds a [`Recorder`] only while an inspector is open, so an
//! app nobody inspects keeps no record and measures nothing. It is bounded,
//! and leaves out the inspector's own window, whose views would otherwise
//! be news of themselves. A command is kept as its `Debug` text, cut short,
//! and never as a value, so the record holds on to nothing of the app; a
//! `Secret` prints as `Secret(..)`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::{self, Write as _};
use std::time::Duration;

use super::changes::{Field, changes};
use crate::command::AnyCommand;
use crate::ids::{InstanceId, ModelId};
use crate::stored::encode::Tree;
use crate::{DateTime, Origin, Text};

/// How many of each kind of thing are kept.
const COMMANDS: usize = 500;
const VIEWS: usize = 1_000;
const FRAMES: usize = 256;

/// How many types are named of the components a batch left alone.
const RESTED: usize = 4;

/// The longest the app's thread may work to write a stored model down after
/// each of its commands: more would be felt in the app.
const STATE_TAKES: Duration = Duration::from_millis(4);

/// How many times in a row a model takes longer before it is passed over:
/// one time may be the machine's doing, which was busy with something else.
const SLOW_TIMES: u8 = 3;

/// How long the text of a command may be, in bytes.
const LONGEST: usize = 400;

/// How a command came to the component or the model that ran it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Via {
    /// The app sent it, in no way that is named below.
    #[default]
    App,
    /// A control of this kind, or an element that offers it.
    Control(&'static str),
    /// A key, by the command's shortcut or the standard command's.
    Shortcut,
    /// A menu.
    Menu,
    /// The command palette.
    Palette,
    /// The screen reader, a switch or a voice.
    Reader,
    /// Something dropped.
    Drop,
    /// The window's own Close.
    Window,
    /// A component's or a model's `start`.
    Start,
    /// A timer.
    Timer,
    /// A change of the system's.
    System,
    /// The next frame of an animation.
    Frame,
    /// An item of a subscription's stream.
    Stream,
    /// A task, with its result, an item or its end.
    Task,
    /// A change of the model of this type, which it follows.
    Change(&'static str),
    /// The answer to this command, which it sent with `.then`.
    Answer(&'static str),
    /// This command's `run`.
    Sent(&'static str),
    /// An undo.
    Undo,
    /// A redo.
    Redo,
}

/// How a command ended.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ended {
    /// It ran.
    Ran,
    /// It ran and said that it failed, and why.
    Failed(Text),
    /// It did not run, and why.
    Refused(Text),
}

/// A command that came.
#[derive(Clone, Debug)]
pub(crate) struct Ran {
    /// Its number, counted from 1 since the inspector opened.
    pub(crate) number: u64,
    /// The batch that ran it, whose views it shares.
    pub(crate) batch: u64,
    pub(crate) at: DateTime,
    pub(crate) id: &'static str,
    /// The command as the app's code writes it, with its arguments.
    pub(crate) what: String,
    /// The type of the component or the model it was for.
    pub(crate) to: &'static str,
    pub(crate) via: Via,
    pub(crate) by: Origin,
    /// How long its `run` took.
    pub(crate) took: Duration,
    /// The commands that undo it, which it recorded into the undo step.
    pub(crate) undo: Vec<String>,
    pub(crate) ended: Ended,
    /// Its number among the app's steps, while the app's past is kept.
    pub(crate) step: Option<usize>,
    /// What it changed in the stored model that ran it.
    pub(crate) changes: Vec<Field>,
}

/// Where the command that built a view again ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// In the component itself.
    Here,
    /// In this part inside it.
    Inside(&'static str),
    /// In this component, which holds it.
    Around(&'static str),
}

/// A value of the system's, or of the app's as a whole, that changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SystemValue {
    /// The languages, the formats, the text's direction, or what the
    /// person asks of motion and transparency.
    Look,
    /// The clock, the time zone, the day or the hour cycle.
    Time,
    Clipboard,
    Power,
    Network,
    Permission,
    /// What there is of the Terminals in the app's windows.
    Terminal,
    /// Memory was given back.
    Memory,
    /// The windows that are open.
    Windows,
    /// Whether a stored model is saved.
    Stored,
    /// The window's size class or idiom, or whether it is full screen.
    SizeClass,
    /// The room a view builds for changed.
    Room,
}

/// Why a view was built again, by the rule of section 8.6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Because {
    /// The command of this number ran.
    Ran { command: u64, id: &'static str, place: Place },
    /// The model of this type, which its last view read, was changed by
    /// the command of this number.
    Model { model: &'static str, command: u64, id: &'static str },
    /// A value it may have read changed.
    System(SystemValue),
    /// It shows again, after its holder's last view left it out.
    Back,
}

/// A view that was built.
#[derive(Clone, Debug)]
pub(crate) struct Viewed {
    /// Its number, counted from 1 since the inspector opened.
    pub(crate) number: u64,
    pub(crate) batch: u64,
    /// The type of the component.
    pub(crate) component: &'static str,
    /// Why; empty for the first view of a component.
    pub(crate) because: Vec<Because>,
    pub(crate) took: Duration,
}

/// A frame the UI thread built, by the frames' clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Built {
    /// The window's root.
    pub(crate) window: InstanceId,
    /// When it was begun and handed over, by which the render thread's
    /// record of it is found.
    pub(crate) build: (u64, u64),
    /// When its layout was done.
    pub(crate) laid_out: u64,
    /// How long the views took that it shows.
    pub(crate) views: Duration,
}

/// The components of the app that a batch which ran a command left alone:
/// their views were not built again.
#[derive(Clone, Debug)]
pub(crate) struct Rested {
    pub(crate) batch: u64,
    /// The types of some of them, and how many more types there are.
    pub(crate) some: Vec<&'static str>,
    pub(crate) more: usize,
}

/// A stored model as it was written down after its last command.
#[derive(Debug, Default)]
struct Written {
    /// What it held, or none once it is passed over.
    state: Option<Tree>,
    /// How many times in a row that took too long.
    slow: u8,
}

/// What is recorded while an inspector is open.
#[derive(Debug)]
pub(crate) struct Recorder {
    /// The root of the inspector's own window.
    own: InstanceId,
    commands: VecDeque<Ran>,
    views: VecDeque<Viewed>,
    frames: VecDeque<Built>,
    rested: VecDeque<Rested>,
    /// The stored models, as each was after its last command.
    states: HashMap<ModelId, Written>,
    /// How many commands came, views were built and batches ran.
    came: u64,
    built: u64,
    batch: u64,
    /// The command that is running, by its number and its ID.
    running: Option<(u64, &'static str)>,
    /// How long the views took since the last frame of their window.
    unframed: Vec<(InstanceId, Duration)>,
    /// How many things were recorded, by which the inspector knows that
    /// there is news.
    news: u64,
}

impl Recorder {
    /// An empty record that leaves out the window whose root is `own`.
    pub(crate) fn new(own: InstanceId) -> Recorder {
        Recorder {
            own,
            commands: VecDeque::new(),
            views: VecDeque::new(),
            frames: VecDeque::new(),
            rested: VecDeque::new(),
            states: HashMap::new(),
            came: 0,
            built: 0,
            batch: 0,
            running: None,
            unframed: Vec::new(),
            news: 0,
        }
    }

    /// Whether what happens in `window` is recorded; nothing of the
    /// inspector's own is.
    pub(crate) fn takes(&self, window: Option<InstanceId>) -> bool {
        window != Some(self.own)
    }

    /// The commands, the oldest first.
    pub(crate) fn commands(&self) -> &VecDeque<Ran> {
        &self.commands
    }

    /// The views built, the oldest first.
    pub(crate) fn views(&self) -> &VecDeque<Viewed> {
        &self.views
    }

    /// The components that the batch of this number left alone.
    pub(crate) fn rested(&self, batch: u64) -> Option<&Rested> {
        self.rested.iter().find(|rested| rested.batch == batch)
    }

    /// Whether what the stored model `model` holds is to be compared from
    /// one command to the next, and is not known yet.
    pub(crate) fn wants_state(&self, model: ModelId) -> bool {
        !self.states.contains_key(&model)
    }

    /// The stored model `model`, of the type `kind`, holds `state` now, which
    /// took `took` to write down. Returns what became of its fields since it
    /// was last told.
    pub(crate) fn holds(
        &mut self,
        model: ModelId,
        kind: &str,
        (state, took): (Tree, Duration),
    ) -> Vec<Field> {
        let written = self.states.entry(model).or_default();
        let changes = match &written.state {
            Some(was) => changes(&short(kind), was, &state),
            None => Vec::new(),
        };
        written.slow = if took > STATE_TAKES { written.slow + 1 } else { 0 };
        written.state = (written.slow < SLOW_TIMES).then_some(state);
        changes
    }

    /// Whether what `model` holds takes too long to write down.
    pub(crate) fn passes_over(&self, model: ModelId) -> bool {
        self.states.get(&model).is_some_and(|written| written.state.is_none())
    }

    /// The batch under way ends. `alive` is the types of the components in
    /// the app's windows.
    pub(crate) fn batch_ended(&mut self, alive: impl Iterator<Item = &'static str>) {
        if self.commands.back().is_none_or(|last| last.batch != self.batch) {
            return;
        }
        let views = self.views.iter().rev().take_while(|view| view.batch == self.batch);
        let built: HashSet<&str> = views.map(|view| view.component).collect();
        let mut some: Vec<&'static str> = alive.filter(|kind| !built.contains(kind)).collect();
        some.sort_unstable();
        some.dedup();
        let more = some.len().saturating_sub(RESTED);
        some.truncate(RESTED);
        keep(&mut self.rested, Rested { batch: self.batch, some, more }, COMMANDS);
    }

    /// The frames built, the oldest first.
    pub(crate) fn frames(&self) -> &VecDeque<Built> {
        &self.frames
    }

    /// How many things were recorded.
    pub(crate) fn news(&self) -> u64 {
        self.news
    }

    /// Forgets the commands and the views, and goes on counting.
    pub(crate) fn clear(&mut self) {
        self.commands.clear();
        self.views.clear();
        self.rested.clear();
        self.news += 1;
    }

    pub(crate) fn batch_began(&mut self) {
        self.batch += 1;
    }

    /// A command came, and is about to run: what follows, until it ended,
    /// is because of it.
    pub(crate) fn began(&mut self, id: &'static str) {
        self.came += 1;
        self.running = Some((self.came, id));
    }

    /// Why a view is built again that the command running now is why,
    /// which ran in `place`.
    pub(crate) fn because_ran(&self, place: Place) -> Option<Because> {
        self.running.map(|(command, id)| Because::Ran { command, id, place })
    }

    /// Why a view is built again that read the model of the type `model`,
    /// which the command running now changed.
    pub(crate) fn because_model(&self, model: &'static str) -> Option<Because> {
        self.running.map(|(command, id)| Because::Model { model, command, id })
    }

    /// The command that began has ended as `ran` says, whose number and
    /// batch are filled in here.
    pub(crate) fn ended(&mut self, ran: Ran) {
        let Some((number, _)) = self.running.take() else { return };
        let ran = Ran { number, batch: self.batch, ..ran };
        keep(&mut self.commands, ran, COMMANDS);
        self.news += 1;
    }

    /// A command of the inspector's own ended, or one that nothing
    /// received.
    pub(crate) fn passed(&mut self) {
        self.running = None;
    }

    /// A view of `component`, in the window whose root is `window`, was
    /// built in `took`.
    pub(crate) fn viewed(
        &mut self,
        window: InstanceId,
        component: &'static str,
        because: Vec<Because>,
        took: Duration,
    ) {
        if !self.takes(Some(window)) {
            return;
        }
        match self.unframed.iter_mut().find(|(of, _)| *of == window) {
            Some((_, views)) => *views += took,
            None => self.unframed.push((window, took)),
        }
        self.built += 1;
        let viewed = Viewed { number: self.built, batch: self.batch, component, because, took };
        keep(&mut self.views, viewed, VIEWS);
        self.news += 1;
    }

    /// The window whose root is `window` built the frame it began and
    /// handed over at `build`, laid out by `laid_out`.
    pub(crate) fn framed(&mut self, window: InstanceId, build: (u64, u64), laid_out: u64) {
        if !self.takes(Some(window)) {
            return;
        }
        let at = self.unframed.iter().position(|(of, _)| *of == window);
        let views = at.map_or(Duration::ZERO, |at| self.unframed.swap_remove(at).1);
        keep(&mut self.frames, Built { window, build, laid_out, views }, FRAMES);
        self.news += 1;
    }
}

/// Adds `item` to `kept`, which holds at most `most`.
fn keep<T>(kept: &mut VecDeque<T>, item: T, most: usize) {
    if kept.len() == most {
        kept.pop_front();
    }
    kept.push_back(item);
}

/// `command` as the app's code writes it, cut after [`LONGEST`] bytes: a
/// command may carry a whole document.
pub(crate) fn written(command: &dyn AnyCommand) -> String {
    cut(format_args!("{command:?}"))
}

/// What `args` writes, up to [`LONGEST`] bytes, and an ellipsis when there
/// was more.
pub(crate) fn cut(args: fmt::Arguments<'_>) -> String {
    cut_to(LONGEST, args)
}

/// What `args` writes, up to `most` bytes, and an ellipsis when there was
/// more.
pub(crate) fn cut_to(most: usize, args: fmt::Arguments<'_>) -> String {
    /// Takes the text until it is full, and then ends the writing, so that
    /// no more of a long value is written than is shown.
    struct Cut {
        text: String,
        most: usize,
    }

    impl fmt::Write for Cut {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            let left = self.most - self.text.len();
            if text.len() <= left {
                self.text.push_str(text);
                return Ok(());
            }
            self.text.push_str(&text[..text.floor_char_boundary(left)]);
            Err(fmt::Error)
        }
    }

    let mut out = Cut { text: String::new(), most };
    let whole = out.write_fmt(args).is_ok();
    let mut text = out.text;
    if !whole {
        text.push('…');
    }
    text
}

/// The name of the type `name` without the modules it is in, and those of
/// its arguments: `Shared<Library>` of
/// `dukui::model::Shared<notes::library::Library>`.
pub(crate) fn short(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    // Where the name being read began in `out`: a `::` drops what of it is
    // its module.
    let mut began = 0;
    let mut rest = name.chars().peekable();
    while let Some(next) = rest.next() {
        if next == ':' && rest.peek() == Some(&':') {
            rest.next();
            out.truncate(began);
        } else {
            out.push(next);
            if !next.is_alphanumeric() && !matches!(next, '_' | '{' | '}' | '#') {
                began = out.len();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_s_name_is_shown_without_its_modules() {
        assert_eq!(short("notes::window::NotesWindow"), "NotesWindow");
        assert_eq!(
            short("dukui::model::Shared<notes::Library, (a::B, c::d::E)>"),
            "Shared<Library, (B, E)>"
        );
        assert_eq!(short("u32"), "u32");
        // A type in a function's body has the function's braces around it.
        assert_eq!(short("notes::tests::opens::{{closure}}::Window"), "Window");
    }

    #[test]
    fn a_long_value_is_cut_at_a_whole_character() {
        assert_eq!(cut(format_args!("{}", "a")), "a");
        let long = "é".repeat(LONGEST);
        let cut = cut(format_args!("x{long}"));
        assert_eq!(cut.len(), 1 + (LONGEST - 2) + '…'.len_utf8());
        assert!(cut.ends_with("é…"));
    }

    #[test]
    fn the_record_holds_the_latest() {
        let mut kept = VecDeque::new();
        for n in 0..5 {
            keep(&mut kept, n, 3);
        }
        assert_eq!(kept, [2, 3, 4]);
    }

    #[test]
    fn a_model_is_passed_over_once_it_takes_too_long_each_time() {
        let mut record = Recorder::new(InstanceId::new());
        let model = ModelId::new();
        let mut told = |state: &str, takes: u64| {
            let state = (Tree::Digits(state.to_owned()), Duration::from_millis(takes));
            let changes = record.holds(model, "Notes", state);
            (changes.len(), record.passes_over(model))
        };
        assert_eq!(told("one", 1), (0, false), "nothing is known of before");
        assert_eq!(told("two", 9), (1, false), "the machine was busy");
        assert_eq!(told("three", 9), (1, false));
        assert_eq!(told("four", 1), (1, false));
        assert_eq!(told("five", 9), (1, false));
        assert_eq!(told("six", 9), (1, false));
        assert_eq!(told("seven", 9), (1, true), "three times in a row");
    }

    #[test]
    fn a_frame_shows_the_views_of_its_own_window_since_the_last() {
        let (own, one, other) = (InstanceId::new(), InstanceId::new(), InstanceId::new());
        let mut record = Recorder::new(own);
        let ms = Duration::from_millis;
        record.viewed(one, "One", Vec::new(), ms(2));
        record.viewed(own, "Inspector", Vec::new(), ms(9));
        record.viewed(other, "Other", Vec::new(), ms(4));
        record.viewed(one, "Part", Vec::new(), ms(1));
        record.framed(one, (10, 30), 20);
        record.framed(one, (40, 50), 45);
        record.framed(own, (40, 50), 45);
        let frames: Vec<_> = record.frames().iter().map(|frame| frame.views).collect();
        assert_eq!(frames, [ms(3), Duration::ZERO]);
        assert_eq!(record.views().len(), 3);
    }

    #[derive(serde::Serialize)]
    struct Counter {
        count: u32,
    }

    #[test]
    fn a_model_is_passed_over_once_it_is_slow_time_after_time() {
        let mut record = Recorder::new(InstanceId::new());
        let model = ModelId::new();
        let ms = Duration::from_millis;
        let mut holds = |count: u32, took: Duration| {
            let state = Tree::of(&Counter { count }).unwrap();
            let changes = record.holds(model, "Counter", (state, took));
            (changes.len(), record.passes_over(model))
        };
        assert_eq!(holds(1, ms(9)), (0, false), "nothing was known before it");
        assert_eq!(holds(2, ms(9)), (1, false));
        assert_eq!(holds(3, ms(1)), (1, false), "it counts from the start again");
        assert_eq!(holds(4, ms(9)), (1, false));
        assert_eq!(holds(5, ms(9)), (1, false));
        assert_eq!(holds(6, ms(9)), (1, true));
    }
}
