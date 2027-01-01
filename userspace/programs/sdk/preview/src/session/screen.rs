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
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_watch::alive::{Ended, Heard};
use app_watch::previews::Program;
use dukui_host::game::Plays;
use dukui_host::shown::Shown;
use dukui_host::wire::{Say, Tell, Wants};
use dukui_host::{Input, Room};
use dukui_platform::{Modifiers, PointerKind, Size};

use self::past::Past;
use super::scene::{Errand, Scene, cut};

pub mod past;

/// How long a program has to write down what was done in it. One that takes
/// longer hangs, which may be what the change mends.
const SAVES_MOST: Duration = Duration::from_secs(2);
/// How long the next one has to do it again: a hundred times what the
/// longest recordings take.
const PLAYS_MOST: Duration = Duration::from_secs(20);
/// How long the last one has to end, more than it needs to be killed. Another
/// program that it started may hold its pipe, by which its end is heard, for
/// as long as that one runs.
const LEAVES_MOST: Duration = Duration::from_secs(4);
/// How long the next one has to show its first picture before it is said that
/// there is none. It may still come: nobody can tell a slow start from none.
const OPENS_MOST: Duration = Duration::from_secs(10);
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
pub trait Runs: Send + Sync + 'static {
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
    /// The program that showed ended by itself.
    Stopped(Ended),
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

/// Why nothing runs, or shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The program did not start: the system's words.
    NotStarted(String),
    /// It ended, and not well.
    Ended(Ended),
    /// It ended as an app does whose last window closed.
    Closed,
    /// It runs, and has shown nothing for so long that it may never do.
    Silent,
}

/// A program and what it shows.
struct Side<R> {
    number: u64,
    which: Which,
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

    /// The room of a picture with nothing but a window that is `size`
    /// large, in points.
    fn room_for(&self, size: Option<Size>) -> Option<Room> {
        let Some(Input::Room(whole)) = self.room else { return None };
        let Some(size) = size else { return Some(whole) };
        let pixels = |points: u32| pixels_of(points, whole.scale);
        Some(Room { width: pixels(size.width), height: pixels(size.height), ..whole })
    }

    fn all(&self) -> impl Iterator<Item = &Input> {
        [&self.room, &self.refresh, &self.seen, &self.focus, &self.read].into_iter().flatten()
    }
}

/// How many pixels `points` are, of which each has `scale`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a window is some thousand pixels large, and more is cut to what a u32 holds"
)]
fn pixels_of(points: u32, scale: f64) -> u32 {
    (f64::from(points) * scale).round() as u32
}

/// The picture in the middle of the window, and the programs behind it.
pub struct Screen<S: Starts> {
    /// The number of the last program started.
    last: u64,
    around: Around,
    /// The program that shows, or did until it ended.
    front: Option<Side<S::Runs>>,
    /// Whether what was done in it is written down.
    recorded: bool,
    next: Option<Next<S::Runs>>,
    /// What shows the app as it was.
    past: Past<S::Runs>,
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
    /// Dropped after the programs that it started, as it clears away what
    /// they leave, and one that still runs writes its files again.
    starts: S,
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
            past: Past::default(),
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

    /// The file of the program that shows.
    pub fn program(&self) -> Option<&Path> {
        self.front.as_ref().map(|front| front.which.program.path.as_path())
    }

    /// What of what was done before is in the program that shows, if it is
    /// not everything.
    pub fn kept(&self) -> Option<&Kept> {
        self.kept.as_ref()
    }

    /// Why nothing runs, or shows.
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
        let same = |front: &Side<S::Runs>| front.which.test == which.test;
        let goes_on = !anew && self.front.as_ref().is_some_and(same);
        // It is written down once: a second time would be into the file that
        // the next program reads.
        let is_saving = |next: &&Next<S::Runs>| next.step == Step::Saves;
        let saves = self.next.as_ref().filter(is_saving).and_then(|next| next.until);
        self.keeps = None;
        if !goes_on {
            self.recorded = false;
            self.held.clear();
        }
        self.begin(which, goes_on);
        let Some(next) = &mut self.next else { return };
        let Some(front) = self.front.as_ref().filter(|_| goes_on) else { return self.leave(now) };
        if self.recorded {
            self.play(now);
        } else if saves.is_some() {
            (next.step, next.until) = (Step::Saves, saves);
        } else if front.runs.is_some() {
            front.tell(Tell::Save(self.starts.recording()));
            (next.step, next.until) = (Step::Saves, Some(now + SAVES_MOST));
        } else {
            // Nothing was written down before the program was gone. The
            // person was done with one that they closed.
            let lost = match &self.trouble {
                Some(Trouble::Ended(ended)) => Some(Lost::Stopped(ended.clone())),
                Some(Trouble::NotStarted(why)) => Some(Lost::NotSaved(why.clone())),
                _ => None,
            };
            self.keeps = lost.map(Kept::Nothing);
            self.leave(now);
        }
    }

    /// Starts the next program, in the place of one that is on its way.
    fn begin(&mut self, which: Which, goes_on: bool) {
        self.next = None;
        self.past.end();
        self.last += 1;
        let runs = match self.starts.start(&which, !goes_on, self.last) {
            Ok(runs) => runs,
            Err(error) => return self.fail(Trouble::NotStarted(cut(&error.to_string()))),
        };
        for input in self.around.all() {
            runs.tell(Tell::Input(input.clone()));
        }
        let (number, scene) = (self.last, Scene::default());
        let side = Side { number, which, runs: Some(runs), ended: false, scene };
        let step = Step::Leaves;
        self.next = Some(Next { side, goes_on, step, until: None, played: false });
    }

    /// Ends what runs over `trouble`. The last picture stays, and so does
    /// what was written down, for the build after this one.
    fn fail(&mut self, trouble: Trouble) {
        self.next = None;
        self.past.end();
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
    fn leave(&mut self, now: Instant) {
        let Some(next) = &mut self.next else { return };
        (next.step, next.until) = (Step::Leaves, Some(now + LEAVES_MOST));
        let waits = self.front.as_mut().is_some_and(|front| {
            front.runs = None;
            next.goes_on && !front.ended
        });
        if !waits {
            self.open(now);
        }
    }

    /// Has the next program show itself.
    fn open(&mut self, now: Instant) {
        let Some(next) = &mut self.next else { return };
        next.side.tell(if next.played {
            Tell::TakeOver
        } else {
            Tell::Shown(Box::new(self.around.shown.clone()))
        });
        // There is room for its first picture.
        next.side.tell(Tell::Painted);
        (next.step, next.until) = (Step::Opens, Some(now + OPENS_MOST));
    }

    /// Has the next program begin as the app does, since what was done is
    /// `lost` for it.
    fn forget(&mut self, lost: Lost, now: Instant) {
        self.keeps = Some(Kept::Nothing(lost));
        self.leave(now);
    }

    /// Starts the next program again, which cannot do what was done.
    fn begin_again(&mut self, lost: Lost, now: Instant) {
        let Some(Next { side: Side { which, .. }, goes_on, .. }) = self.next.take() else {
            return;
        };
        self.begin(which, goes_on);
        self.forget(lost, now);
    }

    /// The next program has a picture, and is the one that shows.
    fn take_over(&mut self) {
        let Some(next) = self.next.take() else { return };
        let side = next.side;
        // The same game of another build is as slow as it was, and held if it
        // was.
        let game = self.front.as_ref().and_then(|front| front.scene.game.as_ref());
        if let Some(game) = game.filter(|_| next.goes_on) {
            side.tell(Tell::Game(Plays::Speed(game.speed)));
            if !game.plays {
                side.tell(Tell::Game(Plays::On(false)));
            }
        }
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
            self.hear_next(heard, now)
        } else if self.number() == Some(number) {
            self.hear_front(heard, now)
        } else {
            // It may have been to show, and is not any more.
            if let Some(told) = self.past.hear(number, heard) {
                self.tell_front(told);
            }
            self.start_past(now);
            None
        }
    }

    fn tell_front(&self, tell: Tell) {
        if let Some(front) = &self.front {
            front.tell(tell);
        }
    }

    /// The copies that show the app as it was.
    pub fn past(&self) -> &Past<S::Runs> {
        &self.past
    }

    /// The same, for their window.
    pub fn past_mut(&mut self) -> &mut Past<S::Runs> {
        &mut self.past
    }

    /// Starts the copy that the app asks for, unless one is on its way.
    fn start_past(&mut self, now: Instant) {
        let Some(front) = &self.front else { return };
        let Some(step) = self.past.wanted() else { return };
        self.last += 1;
        match self.starts.start(&front.which, false, self.last) {
            Ok(runs) => {
                let around = &self.around;
                let shown = Tell::Shown(Box::new(around.shown.clone()));
                let refresh = around.refresh.clone().map(Tell::Input);
                let first = around.room_for(front.scene.size);
                let told = refresh.into_iter().chain([shown]);
                self.past.comes((self.last, runs), step, told, first, now);
            }
            Err(error) => {
                let told = self.past.fail(&error.to_string());
                self.tell_front(told);
            }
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
                self.forget(Lost::NotSaved(cut(&why)), now);
            }
            // The app of the next build takes the place of this one.
            Heard::Said(Say::Past { file, step }) => {
                if self.next.is_none() {
                    self.past.ask(file, step);
                    self.start_past(now);
                }
            }
            Heard::Said(Say::PastEnd) => self.past.end(),
            Heard::Said(Say::Test { file, step }) => return Some(Errand::Test { file, step }),
            Heard::Said(said) => return front.scene.hear(said),
            Heard::Ended(ended) => {
                front.ended = true;
                // What it asked nobody can answer any more.
                front.scene.question = None;
                let by_itself = front.runs.take().is_some();
                match step {
                    Some(Step::Saves) => self.forget(Lost::Stopped(ended), now),
                    Some(Step::Leaves) => self.open(now),
                    Some(Step::Plays | Step::Opens) => {}
                    None if by_itself && ended.good => self.fail(Trouble::Closed),
                    None if by_itself => self.fail(Trouble::Ended(ended)),
                    None => {}
                }
            }
        }
        None
    }

    fn hear_next(&mut self, heard: Heard, now: Instant) -> Option<Errand> {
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
                self.leave(now);
            }
            Heard::Said(said) => return next.side.scene.hear(said),
            Heard::Ended(ended) if next.step == Step::Plays => {
                self.begin_again(Lost::Ended(ended), now);
            }
            // It showed nothing, however it ended.
            Heard::Ended(ended) => self.fail(Trouble::Ended(ended)),
        }
        None
    }

    /// When [`Screen::time`] is to be called, if nothing is heard before.
    pub fn wakes_at(&self) -> Option<Instant> {
        let next = self.next.as_ref().and_then(|next| next.until);
        next.into_iter().chain(self.past.wakes_at()).min()
    }

    /// Goes on without a program that takes longer than it may.
    pub fn time(&mut self, now: Instant) {
        if let Some(told) = self.past.time(now) {
            self.tell_front(told);
        }
        let Some(next) = &mut self.next else { return };
        if next.until.is_none_or(|until| now < until) {
            return;
        }
        match next.step {
            Step::Saves => self.forget(Lost::Hangs, now),
            Step::Plays => self.begin_again(Lost::Endless, now),
            Step::Leaves => self.open(now),
            Step::Opens => {
                next.until = None;
                self.trouble = Some(Trouble::Silent);
            }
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
        self.past.tell(&tell);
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

    /// The person has the game that shows do `plays`.
    pub fn game(&self, plays: Plays) {
        if let Some(front) = &self.front {
            front.tell(Tell::Game(plays));
        }
    }

    /// The person `wants` something of the element at this place of the
    /// picture, or of the one with the focus.
    pub fn element(&self, at: Option<(f64, f64)>, wants: Wants) {
        if let Some(front) = &self.front {
            front.tell(Tell::Element { at, wants });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
