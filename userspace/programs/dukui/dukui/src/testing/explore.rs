// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Random commands (section 23.6 of the design): [`TestApp::explore`] does
//! what a person or a client could do, at random from a seed, and checks
//! the app after each step.
//!
//! `explore/steps.rs` finds what can be done now and does it,
//! `explore/client.rs` makes a client's commands and queries from the
//! commands folder,
//! `explore/checks.rs` holds the app to its rules and runs the work that
//! waits, and `explore/report.rs` shrinks a failure, prints it as a test and
//! leaves its recording. A failure's message names the step, the seed, the
//! steps to paste and the recording; `DUKUI_EXPLORE_SEED` runs that seed
//! again. `dukovo test --explore` runs these tests with one seed after
//! another: each says that it is one of them where `DUKUI_EXPLORED` names a
//! folder.

mod checks;
mod client;
mod report;
mod steps;

use std::collections::HashSet;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::rc::Rc;
use std::{env, io};

use dukui_render::kept::{EXPLORED, Explored};

pub use steps::Step;

use self::checks::{Baseline, Failure};
use self::steps::Chooser;
use super::{TestApp, left};
use crate::{App, Recording};

/// The seed of a run that sets none.
const DEFAULT_SEED: u64 = 1;

/// How often a step is a client's command, in percent, when none is set.
const DEFAULT_CLIENT: u32 = 20;

/// Restarting the app costs as much as many steps, so it follows each this
/// many of a client's commands, and the last step.
const RESTART_EVERY: usize = 25;

/// The app's own rules, as [`Explore::check`] takes them.
type Check = Box<dyn FnMut(&mut TestApp)>;

/// How [`TestApp::explore`] uses an app at random.
///
/// ```no_run
/// # use dukui::testing::{Explore, TestApp};
/// # fn notes_app() -> dukui::App { dukui::App::new("org.dukovo.notes") }
/// let mut app = TestApp::new(notes_app());
/// app.explore(Explore::steps(5_000).seed(7).fresh(notes_app).check(|app| {
///     app.expect_none(dukui::access::Role::Status, "The disk is full.");
/// }));
/// ```
#[must_use]
pub struct Explore {
    steps: usize,
    seed: u64,
    windows: usize,
    client: u32,
    skip: Vec<String>,
    check: Option<Check>,
    replay: Option<Vec<Step>>,
    fresh: Option<Rc<dyn Fn() -> App>>,
}

impl Explore {
    /// A run of `steps` steps.
    pub fn steps(steps: usize) -> Explore {
        Explore {
            steps,
            seed: DEFAULT_SEED,
            windows: 1,
            client: DEFAULT_CLIENT,
            skip: Vec::new(),
            check: None,
            replay: None,
            fresh: None,
        }
    }

    /// Chooses the steps from `seed`, which also seeds `cx.new_id()` and
    /// `cx.random()` of an app that has not started. The environment's
    /// `DUKUI_EXPLORE_SEED` takes its place.
    pub fn seed(self, seed: u64) -> Explore {
        Explore { seed, ..self }
    }

    /// Lets the run have up to `windows` windows open, one unless set.
    pub fn windows(self, windows: usize) -> Explore {
        Explore { windows: windows.max(1), ..self }
    }

    /// Makes `percent` of the steps a client's command, 20 unless set.
    pub fn client(self, percent: u32) -> Explore {
        Explore { client: percent.min(100), ..self }
    }

    /// Leaves out the command with the ID `id`.
    pub fn skip(mut self, id: &str) -> Explore {
        self.skip.push(id.to_owned());
        self
    }

    /// Checks the app's own rules with `check` after every step.
    pub fn check(self, check: impl FnMut(&mut TestApp) + 'static) -> Explore {
        Explore { check: Some(Box::new(check)), ..self }
    }

    /// Runs `steps` in place of random ones, as a failure prints them.
    pub fn replay(self, steps: impl IntoIterator<Item = Step>) -> Explore {
        Explore { replay: Some(steps.into_iter().collect()), ..self }
    }

    /// Makes the app anew with `app`, the function `main` builds it with.
    /// With it, a failure shrinks to the fewest steps that still fail, each
    /// try on a fresh app, and the run restarts the app after a client's
    /// commands. An [`App`] cannot be made again from the one the test
    /// holds, so without this a failure prints every step up to it and no
    /// restart happens.
    pub fn fresh(self, app: impl Fn() -> App + 'static) -> Explore {
        Explore { fresh: Some(Rc::new(app)), ..self }
    }
}

/// One run over one app: the steps it takes and what the checks keep.
struct Trial<'e> {
    explore: &'e mut Explore,
    chooser: Chooser,
    baseline: Baseline,
    done: Vec<Step>,
    clients: usize,
    /// Digests of the windows the screen reader's rules have judged.
    checked: HashSet<u64>,
}

impl Trial<'_> {
    /// Runs `steps`, or random ones when there are none, and the checks
    /// that follow the last.
    fn run(&mut self, app: &mut TestApp, steps: Option<&[Step]>) -> Result<(), Failure> {
        caught(|| self.begin(app))?;
        let count = steps.map_or(self.explore.steps, <[Step]>::len);
        for at in 0..count {
            if !app.is_running() && !self.start_again(app)? {
                break;
            }
            let step = match steps {
                Some(steps) => steps[at].clone(),
                None => match caught(|| Ok(self.chooser.choose(app, self.explore)))? {
                    Some(step) => step,
                    None => break,
                },
            };
            self.done.push(step.clone());
            caught(|| self.step(app, &step))?;
        }
        caught(|| self.end(app))
    }

    fn begin(&mut self, app: &mut TestApp) -> Result<(), Failure> {
        checks::watch(app);
        self.chooser.check_skipped(&self.explore.skip)?;
        app.settle();
        self.baseline = Baseline::of(app);
        Ok(())
    }

    fn step(&mut self, app: &mut TestApp, step: &Step) -> Result<(), Failure> {
        let before = checks::Before::of(app);
        let done = steps::perform(app, step)?;
        if !done {
            return Ok(());
        }
        let ran = self.chooser.hear(app);
        checks::after(app, step, &before, &ran, &mut self.checked)?;
        self.baseline.follow(app, step, &before, &ran)?;
        // A yes to a card lets work go on, as a client's command does.
        if matches!(step, Step::Client { .. } | Step::Answer(_)) && app.is_running() {
            self.clients += 1;
            let restart = self.clients.is_multiple_of(RESTART_EVERY);
            self.waiting_work(app, restart)?;
        }
        if let Some(check) = &mut self.explore.check
            && app.is_running()
        {
            check(app);
        }
        Ok(())
    }

    /// Starts an app that a step quit, when one can be made, and says
    /// whether it did.
    fn start_again(&mut self, app: &mut TestApp) -> Result<bool, Failure> {
        let Some(fresh) = self.explore.fresh.clone() else { return Ok(false) };
        caught(|| {
            checks::restart(app, fresh());
            self.chooser.restarted();
            self.baseline = Baseline::of(app);
            Ok(true)
        })
    }

    /// The work that waits for its time, after a client's command.
    fn waiting_work(&mut self, app: &mut TestApp, restart: bool) -> Result<(), Failure> {
        checks::waiting_work(app);
        if restart && let Some(fresh) = &self.explore.fresh {
            self.baseline.check(app)?;
            checks::restart(app, fresh());
            self.chooser.restarted();
        }
        self.chooser.hear(app);
        self.baseline = Baseline::of(app);
        Ok(())
    }

    fn end(&mut self, app: &mut TestApp) -> Result<(), Failure> {
        if !app.is_running() {
            return Ok(());
        }
        self.baseline.check(app)?;
        if self.clients > 0 && self.explore.fresh.is_some() {
            self.waiting_work(app, true)?;
        }
        Ok(())
    }
}

/// Runs `work`, taking a panic of the app's or of DukUI's as a failure.
fn caught<T>(work: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("a panic with no message");
        Err(Failure::panic(message))
    })
}

impl TestApp {
    /// Uses the app at random as `explore` says, and checks after each step
    /// that nothing broke (section 23.6 of the design): no panic and no
    /// debug build's warning, the screen reader's rules, that a command
    /// said to be available runs and one said not to is refused, that an
    /// Undo and a Redo leave the window as it was and undoing every step
    /// brings it back, that every chain uses only what its first command
    /// declares, and the test's own check.
    ///
    /// # Panics
    ///
    /// When a check fails, with the seed, the steps to paste into a test
    /// and the file with the recording of them, and when `explore` leaves
    /// out an ID no command has.
    pub fn explore(&mut self, mut explore: Explore) {
        // Steps that are given are the same with every seed.
        if let Some(folder) = env::var_os(EXPLORED).filter(|_| explore.replay.is_none()) {
            say_so(folder.as_ref()).unwrap_or_else(|why| {
                panic!("the test cannot say in {} that it explores: {why}", folder.display())
            });
        }
        if let Ok(seed) = env::var("DUKUI_EXPLORE_SEED") {
            explore.seed = seed
                .parse()
                .unwrap_or_else(|_| panic!("DUKUI_EXPLORE_SEED is {seed:?}, not a number"));
        }
        if self.engine.is_none() {
            self.seed = explore.seed;
        }
        let replay = explore.replay.take();
        let (result, done) = trial(&mut explore, self, replay.as_deref());
        if let Err(failure) = result {
            // One app runs on a thread at a time, so this one ends before
            // another is made to shrink the steps. Ending a broken app may
            // panic again, which says nothing more.
            drop(panic::catch_unwind(AssertUnwindSafe(|| drop(self.engine.take()))));
            let report = report::failure(&mut explore, failure, done);
            panic!("{report}");
        }
    }
}

/// Says in `folder` that the test which runs uses its app at random.
fn say_so(folder: &Path) -> io::Result<()> {
    Explored { program: env::current_exe()?, test: left::test() }.write(folder)
}

/// Runs `explore` on `app` without shrinking, for DukUI's own tests of it:
/// how it failed, if it did, and the steps it took.
#[cfg(test)]
pub(super) fn steps_of(app: &mut TestApp, mut explore: Explore) -> (Option<String>, Vec<Step>) {
    app.seed = explore.seed;
    let replayed = explore.replay.take();
    let (result, done) = trial(&mut explore, app, replayed.as_deref());
    (result.err().map(|failure| failure.message), done)
}

/// Runs one trial of `explore` on `app`, and gives the steps it took.
fn trial(
    explore: &mut Explore,
    app: &mut TestApp,
    steps: Option<&[Step]>,
) -> (Result<(), Failure>, Vec<Step>) {
    let chooser = Chooser::new(explore.seed);
    let mut trial = Trial {
        explore,
        chooser,
        baseline: Baseline::default(),
        done: Vec::new(),
        clients: 0,
        checked: HashSet::new(),
    };
    let result = trial.run(app, steps);
    let result = result.map_err(|failure| Failure { recording: recording_of(app), ..failure });
    (result, trial.done)
}

/// What entered `app`, which may be broken.
fn recording_of(app: &TestApp) -> Option<Recording> {
    let recording = || app.engine.as_ref()?.host.runtime().recording_of_broken();
    panic::catch_unwind(AssertUnwindSafe(recording)).ok().flatten()
}
