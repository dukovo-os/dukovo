// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program whose picture shows, and how the one of the next build takes
//! its place (ADR 1247).
//!
//! The next program starts beside the one that shows, whose picture stays
//! until the next one has a picture of its own. Between them go four steps
//! ([`Step`]): what the person did is written down, the next program does
//! it again, the last one ends, so that the files it kept are whole, and
//! the next one shows itself. What the person does meanwhile waits for it.
//!
//! A step that fails costs what was done and nothing else: the next program
//! then starts as the app does, and [`Kept`] says why.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use app_watch::alive::{Ended, Heard};
use app_watch::previews::Program;
use dukui_host::Input;
use dukui_host::shown::Shown;
use dukui_host::wire::{Say, Tell};
use dukui_platform::{Modifiers, PointerKind};

use super::scene::{Errand, Scene, cut};

/// How long a program has to write down what was done in it. One that takes
/// longer hangs, which may be what the change mends.
const SAVES_MOST: Duration = Duration::from_secs(2);
/// How long the next one has to do it again: a hundred times what the
/// longest recordings take.
const PLAYS_MOST: Duration = Duration::from_secs(20);
/// How much of what the person does waits for the next program.
const HELD_MOST: usize = 1000;

/// What is run.
#[derive(Clone, Debug)]
pub struct Which {
    /// The program, a test program for a preview.
    pub program: Program,
    /// The test that runs the preview, or none for the app itself.
    pub test: Option<String>,
}

/// Starts programs, and has files for them.
pub trait Starts {
    /// A program that runs, until this is dropped.
    type Runs: Runs;

    /// Starts `which`, whose words come back with `number`. With `fresh` it
    /// begins with no files, else with those of the program before it.
    ///
    /// # Errors
    ///
    /// When it does not start.
    fn start(&mut self, which: &Which, fresh: bool, number: u64) -> io::Result<Self::Runs>;

    /// The file what was done is written into, and read from.
    fn recording(&self) -> PathBuf;
}

/// A program that runs.
pub trait Runs {
    /// Tells it `tell`.
    fn tell(&self, tell: Tell);

    /// The last lines it wrote to its standard error.
    fn printed(&self) -> Vec<String>;
}

/// How far the next program is on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The one that shows writes down what was done in it.
    Saves,
    /// The next one does it again, and shows nothing.
    Plays,
    /// The one that shows ends.
    Leaves,
    /// The next one shows itself.
    Opens,
}

/// Why nothing of what was done is in the next program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lost {
    /// It could not be written down: the program's own words.
    NotSaved(String),
    /// The program that showed did not answer.
    Hangs,
    /// The next one ended as it did it again.
    Ended(Ended),
    /// It did not come to an end with it.
    Endless,
    /// The next one can do nothing of it: its words.
    Foreign(String),
}

/// What of what was done is in a program that took another's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// The steps up to one.
    UpTo {
        /// The last that was done again.
        step: u64,
        /// How many there were.
        steps: u64,
        /// Why the rest was not, in the program's words.
        why: Option<String>,
    },
    /// All steps, but after the one of this number the app is known to have
    /// gone another way than it did when the person took them.
    Otherwise {
        /// The step.
        after: u64,
    },
    /// Nothing.
    Nothing(Lost),
}

/// Why nothing runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The program did not start: the system's words.
    NotStarted(String),
    /// It ended, and not well.
    Ended(Ended),
    /// It ended as an app does whose last window closed.
    Closed,
}

/// A program and what it shows.
struct Side<R> {
    number: u64,
    /// The preview it runs, as [`Which::test`] has it.
    test: Option<String>,
    /// None once it is to end.
    runs: Option<R>,
    ended: bool,
    scene: Scene,
}

impl<R: Runs> Side<R> {
    fn tell(&self, tell: Tell) {
        if let Some(runs) = &self.runs {
            runs.tell(tell);
        }
    }
}

/// The program that is to show next.
struct Next<R> {
    side: Side<R>,
    which: Which,
    /// Whether it goes on where the one that shows is, with its files.
    goes_on: bool,
    step: Step,
    /// When the step takes too long.
    until: Option<Instant>,
    /// Whether it did what was done, and waits to take over.
    played: bool,
}

/// What every program is told as it starts, and again when it changes.
#[derive(Default)]
struct Around {
    shown: Shown,
    room: Option<Input>,
    refresh: Option<Input>,
    seen: Option<Input>,
    focus: Option<Input>,
    read: Option<Input>,
}

impl Around {
    /// Where an input like `input` is kept, if it is about what is around
    /// the app and not something the person does.
    fn place(&mut self, input: &Input) -> Option<&mut Option<Input>> {
        Some(match input {
            Input::Room(_) => &mut self.room,
            Input::Refresh(_) => &mut self.refresh,
            Input::Seen(_) => &mut self.seen,
            Input::Focus(_) => &mut self.focus,
            Input::Read(_) => &mut self.read,
            _ => return None,
        })
    }

    fn all(&self) -> impl Iterator<Item = &Input> {
        [&self.room, &self.refresh, &self.seen, &self.focus, &self.read].into_iter().flatten()
    }
}

/// The picture in the middle of the window, and the programs behind it.
pub struct Screen<S: Starts> {
    starts: S,
    /// The number of the last program started.
    last: u64,
    around: Around,
    /// The program that shows, or did until it ended.
    front: Option<Side<S::Runs>>,
    /// Whether what was done in it is written down.
    recorded: bool,
    next: Option<Next<S::Runs>>,
    /// What the person did since it was written down.
    held: Vec<Input>,
    /// Where the pointer is over the picture.
    pointer: Option<(f64, f64, Modifiers)>,
    /// Whether the program waits to hear that its picture was shown.
    owes: bool,
    kept: Option<Kept>,
    /// What `kept` is once the next program shows.
    keeps: Option<Kept>,
    trouble: Option<Trouble>,
    /// Whether the picture is only looked at.
    still: bool,
}

impl<S: Starts> Screen<S> {
    /// A screen with nothing on it.
    pub fn new(starts: S) -> Screen<S> {
        Screen {
            starts,
            last: 0,
            around: Around::default(),
            front: None,
            recorded: false,
            next: None,
            held: Vec::new(),
            pointer: None,
            owes: false,
            kept: None,
            keeps: None,
            trouble: None,
            still: false,
        }
    }

    /// What shows. It stays when its program ends, until another shows.
    pub fn scene(&self) -> Option<&Scene> {
        self.front.as_ref().map(|front| &front.scene)
    }

    /// The number of the program that shows, which is another once the next
    /// took its place.
    pub fn number(&self) -> Option<u64> {
        self.front.as_ref().map(|front| front.number)
    }

    /// What of what was done before is in the program that shows, if it is
    /// not everything.
    pub fn kept(&self) -> Option<&Kept> {
        self.kept.as_ref()
    }

    /// Why nothing runs.
    pub fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    /// How far the next program is, if one is on its way.
    pub fn step(&self) -> Option<Step> {
        self.next.as_ref().map(|next| next.step)
    }

    /// The program that shows, or the one that will if none does.
    pub fn runs(&self) -> Option<&S::Runs> {
        let front = self.front.as_ref().and_then(|front| front.runs.as_ref());
        front.or_else(|| self.next.as_ref()?.side.runs.as_ref())
    }

    /// Shows `which` as soon as it has a picture. When it is a program of
    /// the preview that shows, it goes on from where that one is, unless it
    /// is to begin `anew`.
    pub fn show(&mut self, which: Which, anew: bool, now: Instant) {
        let same = |front: &Side<S::Runs>| front.test == which.test;
        let goes_on = !anew && self.front.as_ref().is_some_and(same);
        self.keeps = None;
        if !goes_on {
            self.held.clear();
        }
        self.begin(which, goes_on);
        let Some(next) = &mut self.next else { return };
        let Some(front) = self.front.as_ref().filter(|_| goes_on) else { return self.leave() };
        if self.recorded {
            self.play(now);
        } else if front.runs.is_some() {
            front.tell(Tell::Save(self.starts.recording()));
            (next.step, next.until) = (Step::Saves, Some(now + SAVES_MOST));
        } else {
            self.leave();
        }
    }

    /// Starts the next program, in the place of one that is on its way.
    fn begin(&mut self, which: Which, goes_on: bool) {
        self.next = None;
        self.last += 1;
        let runs = match self.starts.start(&which, !goes_on, self.last) {
            Ok(runs) => runs,
            Err(error) => return self.fail(Trouble::NotStarted(cut(&error.to_string()))),
        };
        for input in self.around.all() {
            runs.tell(Tell::Input(input.clone()));
        }
        let side = Side {
            number: self.last,
            test: which.test.clone(),
            runs: Some(runs),
            ended: false,
            scene: Scene::default(),
        };
        let step = Step::Leaves;
        self.next = Some(Next { side, which, goes_on, step, until: None, played: false });
    }

    /// Ends what runs over `trouble`. The last picture stays.
    fn fail(&mut self, trouble: Trouble) {
        self.next = None;
        self.recorded = false;
        self.held.clear();
        if let Some(front) = &mut self.front {
            front.runs = None;
        }
        self.trouble = Some(trouble);
    }

    /// Has the next program do what was done in the one that shows.
    fn play(&mut self, now: Instant) {
        let Some(next) = &mut self.next else { return };
        next.side.tell(Tell::Play(self.starts.recording()));
        next.side.tell(Tell::Shown(Box::new(self.around.shown.clone())));
        (next.step, next.until) = (Step::Plays, Some(now + PLAYS_MOST));
    }

    /// Has the program that shows end. The next one shows itself once it
    /// has, or at once if it takes nothing from it.
    fn leave(&mut self) {
        let Some(next) = &mut self.next else { return };
        (next.step, next.until) = (Step::Leaves, None);
        let waits = self.front.as_mut().is_some_and(|front| {
            front.runs = None;
            next.goes_on && !front.ended
        });
        if !waits {
            self.open();
        }
    }

    /// Has the next program show itself.
    fn open(&mut self) {
        let Some(next) = &mut self.next else { return };
        next.side.tell(if next.played {
            Tell::TakeOver
        } else {
            Tell::Shown(Box::new(self.around.shown.clone()))
        });
        // There is room for its first picture.
        next.side.tell(Tell::Painted);
        next.step = Step::Opens;
    }

    /// Has the next program begin as the app does, since what was done is
    /// `lost`.
    fn forget(&mut self, lost: Lost) {
        self.recorded = false;
        self.keeps = Some(Kept::Nothing(lost));
        self.leave();
    }

    /// Starts the next program again, which cannot do what was done.
    fn begin_again(&mut self, lost: Lost) {
        let Some(Next { which, goes_on, .. }) = self.next.take() else { return };
        self.begin(which, goes_on);
        self.forget(lost);
    }

    /// The next program has a picture, and is the one that shows.
    fn take_over(&mut self) {
        let Some(next) = self.next.take() else { return };
        let side = next.side;
        if let Some((x, y, modifiers)) = self.pointer {
            for kind in [PointerKind::Enter, PointerKind::Move] {
                side.tell(Tell::Input(Input::Pointer { kind, x, y, modifiers }));
            }
        }
        for input in self.held.drain(..) {
            side.tell(Tell::Input(input));
        }
        self.front = Some(side);
        self.recorded = false;
        self.kept = self.keeps.take();
        self.trouble = None;
    }

    /// Hears what the program `number` said at `now`, and gives what is to
    /// be done for it.
    pub fn hear(&mut self, number: u64, heard: Heard, now: Instant) -> Option<Errand> {
        if self.next.as_ref().is_some_and(|next| next.side.number == number) {
            self.hear_next(heard)
        } else if self.number() == Some(number) {
            self.hear_front(heard, now)
        } else {
            // It was to show, and is not any more.
            None
        }
    }

    fn hear_front(&mut self, heard: Heard, now: Instant) -> Option<Errand> {
        let front = self.front.as_mut()?;
        let step = self.next.as_ref().map(|next| next.step);
        match heard {
            Heard::Painted(painted) => {
                front.scene.paint(&painted);
                self.owes = true;
            }
            Heard::Said(Say::Saved { .. }) if step == Some(Step::Saves) => {
                self.recorded = true;
                self.play(now);
            }
            Heard::Said(Say::NotSaved(why)) if step == Some(Step::Saves) => {
                self.forget(Lost::NotSaved(cut(&why)));
            }
            Heard::Said(said) => return front.scene.hear(said),
            Heard::Ended(ended) => {
                front.ended = true;
                // What it asked nobody can answer any more.
                front.scene.question = None;
                let by_itself = front.runs.take().is_some();
                match step {
                    Some(Step::Saves) => self.forget(Lost::Ended(ended)),
                    Some(Step::Leaves) => self.open(),
                    Some(Step::Plays | Step::Opens) => {}
                    None if by_itself && ended.good => self.fail(Trouble::Closed),
                    None if by_itself => self.fail(Trouble::Ended(ended)),
                    None => {}
                }
            }
        }
        None
    }

    fn hear_next(&mut self, heard: Heard) -> Option<Errand> {
        let next = self.next.as_mut()?;
        match heard {
            Heard::Painted(painted) => {
                next.side.scene.paint(&painted);
                self.owes = true;
                if next.step == Step::Opens {
                    self.take_over();
                }
            }
            Heard::Said(Say::Played { kept, steps, stopped, differs })
                if next.step == Step::Plays =>
            {
                next.played = true;
                let why = stopped.map(|why| cut(&why));
                self.keeps = match (why, differs) {
                    (Some(why), _) if steps == 0 => Some(Kept::Nothing(Lost::Foreign(why))),
                    (why, _) if why.is_some() || kept < steps => {
                        Some(Kept::UpTo { step: kept, steps, why })
                    }
                    (_, differs) => differs.map(|after| Kept::Otherwise { after }),
                };
                self.leave();
            }
            Heard::Said(said) => return next.side.scene.hear(said),
            Heard::Ended(ended) if next.step == Step::Plays => {
                self.begin_again(Lost::Ended(ended));
            }
            // It showed nothing, however it ended.
            Heard::Ended(ended) => self.fail(Trouble::Ended(ended)),
        }
        None
    }

    /// When [`Screen::time`] is to be called, if nothing is heard before.
    pub fn wakes_at(&self) -> Option<Instant> {
        self.next.as_ref()?.until
    }

    /// Goes on without a program that takes longer than it may.
    pub fn time(&mut self, now: Instant) {
        let Some(next) = &self.next else { return };
        if next.until.is_none_or(|until| now < until) {
            return;
        }
        match next.step {
            Step::Saves => self.forget(Lost::Hangs),
            Step::Plays => self.begin_again(Lost::Endless),
            Step::Leaves | Step::Opens => {}
        }
    }

    /// Whether the program waits to hear that its picture was shown.
    pub fn owes(&self) -> bool {
        self.owes
    }

    /// The picture was shown, and there is room for the next.
    pub fn presented(&mut self) {
        if std::mem::take(&mut self.owes)
            && let Some(front) = &self.front
        {
            front.tell(Tell::Painted);
        }
    }

    /// Whether the picture is only looked at from now on, as that of code
    /// that is not there any more: the app is given nothing that the person
    /// does.
    pub fn still(&mut self, still: bool) {
        if std::mem::replace(&mut self.still, still) != still
            && self.around.focus == Some(Input::Focus(true))
        {
            // It lets go of the keys that are held.
            self.tell_all(&Tell::Input(Input::Focus(!still)));
        }
    }

    /// The person did `input` in the picture, or something changed around
    /// it.
    pub fn input(&mut self, input: Input) {
        if let Some(place) = self.around.place(&input) {
            *place = Some(input.clone());
            if !(self.still && input == Input::Focus(true)) {
                self.tell_all(&Tell::Input(input));
            }
            return;
        }
        if self.still {
            return;
        }
        if let Input::Pointer { kind, x, y, modifiers } = &input {
            self.pointer = (*kind != PointerKind::Leave).then_some((*x, *y, *modifiers));
        }
        match &self.next {
            None => {
                if let Some(front) = &self.front {
                    front.tell(Tell::Input(input));
                }
            }
            Some(next) if next.goes_on => self.hold(input),
            // It was meant for the preview that goes.
            Some(_) => {}
        }
    }

    fn hold(&mut self, input: Input) {
        if let Some(last) = self.held.last_mut()
            && input.replaces(last)
        {
            *last = input;
        } else if self.held.len() < HELD_MOST {
            self.held.push(input);
        }
    }

    /// Tells every program that runs.
    fn tell_all(&self, tell: &Tell) {
        let next = self.next.as_ref().map(|next| &next.side);
        for side in self.front.iter().chain(next) {
            side.tell(tell.clone());
        }
    }

    /// Shows the preview with `shown` from now on.
    pub fn show_with(&mut self, shown: Shown) {
        if self.around.shown == shown {
            return;
        }
        self.around.shown = shown;
        let tell = Tell::Shown(Box::new(self.around.shown.clone()));
        match &self.next {
            // It was told, and is told again.
            Some(next) if matches!(next.step, Step::Plays | Step::Opens) || next.played => {
                next.side.tell(tell);
            }
            // It is told once it begins.
            Some(_) => {}
            None => {
                if let Some(front) = &self.front {
                    front.tell(tell);
                }
            }
        }
    }

    /// Has the app read these files of its project again.
    pub fn read_again(&self, files: Vec<PathBuf>) {
        self.tell_all(&Tell::Reread(files));
    }

    /// Answers the question that is open.
    pub fn answer(&mut self, allow: bool, once: bool) {
        let Some(front) = &mut self.front else { return };
        if let Some(question) = front.scene.question.take() {
            front.tell(Tell::Answer { question: question.number, allow, once });
        }
    }

    /// Presses the notification `id`, or its button of that number, which
    /// takes it away as it does on Dukovo.
    pub fn press(&mut self, id: &str, button: Option<usize>) {
        let Some(front) = &mut self.front else { return };
        front.scene.notices.retain(|notice| notice.id != id);
        front.tell(Tell::Pressed { id: id.to_owned(), button });
    }
}

#[cfg(test)]
pub(crate) mod tests;
