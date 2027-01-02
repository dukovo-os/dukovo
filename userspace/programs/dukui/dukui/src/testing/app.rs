// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `TestApp`: an app run headless, with the real layout, text, drawing and
//! accessibility tree (section 23.2 of the design).
//!
//! A `TestApp` holds the app as `main` built it and starts it at the
//! first call that needs it running, so what a test sets before then
//! applies from the start. It runs the app's window through the window
//! host on the platform with no screen, as `launch` runs it on windowd:
//! the test's input goes in as the platform's events, and the host's
//! `turn` handles them, runs the commands, shows the views and builds
//! the frames. Nothing about the window is driven a second way.
//!
//! Two clocks run. The test's clock is what `cx.now()` reads; it stands
//! still until [`TestApp::set_now`] or [`TestApp::advance`] moves it. The
//! frames' clock is the monotonic clock, moved on by every wait a frame
//! would have made: where the host plans a frame for later, `TestApp`
//! moves the frames' clock to it rather than wait, so a test takes no
//! longer than its work, and each frame's building is timed as it ran.
//! Input carries its time, so [`TestApp::advance`], which moves it too,
//! sets two clicks or two typed letters apart.
//! [`TestApp::frames`] makes one that waits as a window on a screen does.
//! The animation clock is the third: element motions are drawn at its
//! whole 60 Hz refreshes, flat on the UI thread. Input leaves it where it
//! is, [`TestApp::advance`] moves it with the test's clock, and
//! [`TestApp::settle`] moves it alone to where every motion has ended.
//!
//! When `settle` gives up, its message says what was still running: a
//! task, commands that kept coming, or a frame.

#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use dukui_platform::shell::Screen;
use dukui_platform::{
    Area, Event, Headless, Look, Role as ShellRole, Size, WindowId, WindowOptions, WindowState,
};
use dukui_render::scene::Scene;

use crate::Verified;
use crate::app::{Begin, Folders};
use crate::document::Keep;
use crate::feedback::{Feedback, Haptic, Sound};
use crate::host::AppHost;
use crate::i18n::Catalog;
use crate::launch::Request;
use crate::recording::play::GoesOn;
use crate::recording::{COMPONENT_ID, Played};
use crate::render::Record;
use crate::rng::Rng;
use crate::style::Scheme;
use crate::system::Feature;
use crate::time::{HourCycle, Measurement, Temperature, TimeZone, settings};
use crate::web::{self, stand_in::TestWeb};
use crate::window_tree::env::Shared;
use crate::{App, Commands, Component, DateTime};
#[cfg(any(test, feature = "unstable-dynamic"))]
use crate::{
    CommandState, Origin,
    command::AnyCommand,
    dynamic::{self, SendError},
    ids::Address,
};
use dukui_platform::VerifyResult;

use super::capture::Captures;
use super::documents::TestVersions;
use super::service::Stand;
use super::terminal_pane::Terminals;
use super::{Direction, KeyboardLayout, SEED, TestFolder, fixed_clock};

/// The size a test's window asks for, in points, until the test sets one.
const DEFAULT_SIZE: (u32, u32) = (640, 480);

/// How long `settle` waits for the app's tasks before it gives up.
const SETTLE_MOST: Duration = Duration::from_secs(10);

/// For how long a task sends nothing before a preview takes it for one that
/// waits, such as for a server that does not answer.
const QUIET: Duration = Duration::from_secs(1);

/// The most batches `settle` runs: an app whose commands keep queueing
/// more never settles.
const BATCHES_MOST: usize = 10_000;

/// The most times `advance` stops at the app's timers, more than a day of
/// a clock that shows seconds.
const STOPS_MOST: usize = 100_000;
/// The messages of the crate under test, from its `i18n` folder, as the
/// app's bundle carries them. Cargo names the crate's folder to the test
/// it runs; a test started by hand has English alone.
fn messages() -> Catalog {
    static MESSAGES: LazyLock<Catalog> = LazyLock::new(|| {
        std::env::var_os("CARGO_MANIFEST_DIR")
            .map_or_else(Catalog::new, |folder| Catalog::read(Path::new(&folder)))
    });
    MESSAGES.clone()
}

/// The most turns a frame takes to be built: one to plan it, one to build
/// it once its time comes, and room for the configures and looks that
/// change it on the way.
const TURNS_MOST: usize = 64;

/// The most times `settle` moves the animation clock to where the running
/// motions end: a motion's end may start another, as a row that stops
/// growing moves the rows after it.
const MOTION_ROUNDS_MOST: usize = 64;

/// A refresh of the screen a [`TestApp::frames`] window is on: 60 Hz.
pub(super) const REFRESH: u64 = 16_666_667;

thread_local! {
    /// How far the frames' clock of the `TestApp` that runs now is ahead of
    /// the monotonic clock: the waits for frames it skipped. Each
    /// `TestApp` keeps its own, and sets it here before its host runs.
    static AHEAD: Cell<u64> = const { Cell::new(0) };
    /// What [`advanced`] reads.
    static ADVANCED: Cell<u64> = const { Cell::new(0) };
}

/// Gives how far [`TestApp::advance`] has moved the clock of the app that the
/// test started last on this thread, in nanoseconds. [`TestApp::set_now`] does
/// not move it, and no clock of the system is part of it, so a model that
/// counts spans on it is tested the same way at every run, also as the clock is
/// set. The app's windows count theirs on it: how long a tooltip or a submenu
/// waits.
#[must_use]
pub fn advanced() -> u64 {
    ADVANCED.with(Cell::get)
}

/// The frames' clock: the monotonic clock and the waits skipped.
fn frames_clock() -> u64 {
    sysapi::time::monotonic_ns().saturating_add(AHEAD.with(Cell::get))
}

/// An app run headless for a test: found, read and driven as a person and
/// the screen reader find, read and drive it.
///
/// ```no_run
/// # use dukui::prelude::*;
/// # use dukui::access::Role;
/// # use dukui::testing::TestApp;
/// # struct Counter;
/// # #[derive(Clone, Debug, PartialEq)] enum CounterCommand {}
/// # impl Commands for CounterCommand {
/// #     fn id(&self) -> &'static str { "" }
/// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new() }
/// # }
/// # impl Component for Counter {
/// #     type Command = CounterCommand;
/// #     fn view(&self) -> Element<CounterCommand> { Element::empty() }
/// #     fn run(&mut self, _: CounterCommand, _: &mut Cx<Self>) {}
/// # }
/// let mut app = TestApp::showing(Counter);
/// app.click(Role::Button, "Increment");
/// app.press("Ctrl+Up");
/// app.expect(Role::Heading, "Count: 2");
/// ```
pub struct TestApp {
    /// The app, until it starts.
    pub(super) waiting: Option<App>,
    /// Whether it stands still at the end of the recording it plays.
    #[cfg(test)]
    pub(super) stands: bool,
    /// As what it goes on after it.
    pub(crate) goes_on: GoesOn,
    /// What the app is to start with, for a test that opens files with it.
    pub(super) asked: Option<Request>,
    /// The keys of the streams the test drives, until the app starts.
    pub(super) streams: Vec<crate::key::ElementKey>,
    /// The administrator's work there is, until the app starts.
    pub(super) work: Vec<crate::AdministratorsWork>,
    pub(super) engine: Option<Engine>,
    /// The test's clock, which `cx.now()` reads.
    pub(super) clock: Rc<Cell<DateTime>>,
    /// The earlier versions of its documents.
    pub(super) versions: Arc<TestVersions>,
    /// The look the window is given: its scheme, text size and languages.
    pub(super) look: Look,
    /// The direction the test lays the window out in, over the one the
    /// person's languages give.
    pub(super) direction: Option<Direction>,
    /// The window's size in points.
    pub(super) size: (u32, u32),
    /// Whether the test said the size before the window opened.
    sized: bool,
    workers: Option<usize>,
    /// What was taken back before the app started.
    pub(super) taken_back: Vec<PathBuf>,
    /// How long `settle` waits for the app's tasks.
    pub(super) settle_most: Duration,
    /// For a preview, how many of its tasks only wait: what it shows
    /// meanwhile is a picture as good as any. A test has every task end.
    pub(super) idle: Option<usize>,
    /// The frames wait for their time and show at a 60 Hz screen's
    /// refreshes, as on a display.
    pub(super) real_frames: bool,
    /// The layout of the keyboard the test types on.
    pub(super) layout: KeyboardLayout,
    /// The app's data folder.
    pub(super) data: TestFolder,
    /// The seed of `cx.new_id()` and `cx.random()` from the app's start.
    pub(super) seed: u64,
    /// The stand-in for the service AI clients use the app through.
    pub(super) stand: Stand,
    /// The pages that its web views show.
    pub(super) web: Option<TestWeb>,
    /// The screens the desktop's app starts with.
    pub(super) screens: Vec<Screen>,
    /// Whether a button of the pointer is down.
    pub(super) button_down: bool,
    /// Pixels to a point.
    pub(super) scale: f64,
    /// The fonts, words, icons and pictures, for a preview, which has not
    /// a test's.
    pub(super) shared: Option<Shared>,
    /// What a preview sets before its first window opens.
    pub(super) ready: Option<Ready>,
}

/// What is done to the app before its first window opens.
pub(super) type Ready = Box<dyn FnOnce(&mut AppHost<Headless>)>;

impl Engine {
    /// The driven window's ID on the platform.
    pub(super) fn window(&self) -> WindowId {
        self.host.shown().window()
    }
}

/// The running app.
pub(super) struct Engine {
    pub(super) host: AppHost<Headless>,
    /// What the app captures of the screen.
    pub(super) captures: Captures,
    /// The system's Terminals in its windows.
    pub(super) terminals: Terminals,
    /// How far the frames' clock is ahead of the monotonic clock.
    ahead: u64,
    /// The frames' clock as the app started, which the times of the person's
    /// input are counted from.
    began: u64,
    /// How far the test has moved this app's clock since then.
    pub(super) advanced: u64,
    /// The scene of the last frame built, by which a new one is counted.
    seen: Option<Arc<Scene>>,
    /// The refresh at which the screen last showed what it was handed.
    beat: u64,
    /// The animation clock, in nanoseconds, which element motions are
    /// drawn at, sampled at its last whole refresh.
    pub(super) animation: u64,
    /// While `frame_times` runs: when each frame built started and
    /// finished being built, in order.
    pub(super) builds: Option<Vec<(u64, u64)>>,
    /// While `frame_times` runs: the frames the render thread recorded,
    /// by number, kept as they come, since its timeline keeps the recent
    /// ones only.
    pub(super) recording: Option<BTreeMap<u64, Record>>,
    /// How the recording went that the app started with.
    pub(super) played: Option<Played>,
}

impl TestApp {
    /// A test of `app`, as `main` builds it, without `launch`. The app
    /// starts at the first call that needs it running.
    #[must_use]
    pub fn new(app: App) -> TestApp {
        crate::file::service::leave_the_persons_alone();
        let clock = Rc::new(Cell::new(fixed_clock()));
        TestApp {
            waiting: Some(app),
            #[cfg(test)]
            stands: false,
            goes_on: GoesOn::InTest,
            asked: None,
            streams: Vec::new(),
            work: Vec::new(),
            engine: None,
            data: TestFolder::new(Rc::clone(&clock)),
            versions: Arc::new(TestVersions::new(clock.get())),
            clock,
            look: Look { text_size: 100, ..Look::default() },
            direction: None,
            size: DEFAULT_SIZE,
            sized: false,
            workers: None,
            taken_back: Vec::new(),
            settle_most: SETTLE_MOST,
            idle: None,
            real_frames: false,
            layout: KeyboardLayout::default(),
            seed: SEED,
            stand: Stand::default(),
            web: None,
            screens: vec![super::shell::screen(1)],
            button_down: false,
            scale: 1.0,
            shared: None,
            ready: None,
        }
    }

    /// A test of an app of one window, which shows `component`.
    ///
    /// # Panics
    ///
    /// When the app's window is made twice, which an app of one window
    /// never asks.
    #[must_use]
    pub fn showing<C: Component>(component: C) -> TestApp {
        TestApp::new(TestApp::showing_as_app(component))
    }

    /// The app of one window that shows `component`.
    pub(super) fn showing_as_app<C: Component>(component: C) -> App {
        let held = Cell::new(Some(component));
        App::new(COMPONENT_ID).window(move || {
            held.take().expect("an app made by `TestApp::showing` opens one window")
        })
    }

    /// This test app with its frames drawn on the render thread and shown
    /// at a 60 Hz screen's refreshes, each when its time comes, as on a
    /// display, so [`TestApp::frame_times`] reports drawing and missed
    /// refreshes as well as building.
    #[must_use]
    pub fn frames(mut self) -> TestApp {
        self.real_frames = true;
        self
    }

    /// The `cx.verify_person` requests that wait, each with the reason the
    /// prompt shows and the milliseconds a yes may be old.
    pub fn verifications(&mut self) -> Vec<(String, u32)> {
        let waiting = self.engine_mut().host.platform_mut().verifications();
        waiting.iter().map(|(_, _, why, within)| (why.clone(), *within)).collect()
    }

    /// Answers the oldest `cx.verify_person` that waits, as the person at
    /// the system's prompt does.
    ///
    /// # Panics
    ///
    /// If the app asked nothing.
    #[track_caller]
    #[allow(clippy::needless_pass_by_value, reason = "the design passes the answer itself")]
    pub fn answer_verify(&mut self, said: Verified) {
        let result = match said {
            Verified::Yes => VerifyResult::Yes,
            Verified::Canceled => VerifyResult::Canceled,
            Verified::Unavailable(_) => VerifyResult::Unavailable(String::new()),
        };
        let platform = self.engine_mut().host.platform_mut();
        let id = platform.take_verification().expect("the app asked to confirm nothing");
        if matches!(said, Verified::Unavailable(_)) {
            // The window server tells a reason as words of its own, and a
            // test's reason reaches the app as the test made it.
            self.engine_mut().host.runtime_mut().verified(id, said);
        } else {
            platform.push(Event::Verified { id, result });
        }
        self.settle();
    }

    /// Runs the app until nothing is left to do: the commands its input
    /// and tasks send, the tasks those start, the frames that show what
    /// they changed, and its elements' motions and the numbers that count to
    /// their ends, on the animation clock. The test's clock does not move, so `cx.now()`
    /// reads the same and no timer fires. A game's loop that asks for frames
    /// draws one, so what it sends of what was done arrives, and goes on with
    /// [`TestApp::advance`].
    ///
    /// # Panics
    ///
    /// When a task is still running after ten seconds, the app's commands
    /// keep queueing more, or its motions keep starting others: the
    /// message says which.
    pub fn settle(&mut self) {
        if let Err(why) = self.try_settle() {
            panic!("the app did not settle: {why}");
        }
    }

    /// Settles the app as [`TestApp::settle`] does.
    ///
    /// # Errors
    ///
    /// What still went on, when it does not settle.
    pub(super) fn try_settle(&mut self) -> Result<(), String> {
        self.try_settle_work()?;
        let mut played = false;
        for _ in 0..MOTION_ROUNDS_MOST {
            let engine = self.engine_mut();
            if engine.host.settle_widgets() {
                self.try_settle_work()?;
            }
            let engine = self.engine_mut();
            let Some(end) = engine.host.motions_end(REFRESH) else {
                if played || !engine.host.wants_loop_frames() {
                    return Ok(());
                }
                played = true;
                engine.animation = (engine.animation / REFRESH + 1) * REFRESH;
                engine.host.shown_mut().set_motion_clock(engine.animation);
                engine.run_loops();
                self.try_settle_work()?;
                continue;
            };
            engine.animation = engine.animation.max(end.div_ceil(REFRESH) * REFRESH);
            engine.host.shown_mut().set_motion_clock(engine.animation);
            self.try_settle_work()?;
        }
        Err(format!("its elements' motions kept starting others after {MOTION_ROUNDS_MOST} rounds"))
    }

    /// Runs the app's work as [`TestApp::settle`] does, and leaves its
    /// motions where the animation clock has them, as input does.
    pub(crate) fn settle_work(&mut self) {
        if let Err(why) = self.try_settle_work() {
            panic!("the app did not settle: {why}");
        }
    }

    /// Runs the app's work as [`TestApp::settle_work`] does.
    ///
    /// # Errors
    ///
    /// What still went on, when it does not end.
    fn try_settle_work(&mut self) -> Result<(), String> {
        self.start();
        self.versions.set_now(self.clock.get());
        let deadline = Instant::now() + self.settle_most;
        self.engine_mut().host.runtime_mut().look_at_watched();
        let mut last_ran = (self.engine().host.batches(), Instant::now());
        for _ in 0..BATCHES_MOST {
            self.show();
            let idle = self.idle.unwrap_or_default();
            let engine = self.engine_mut();
            if engine.host.batches() != last_ran.0 {
                last_ran = (engine.host.batches(), Instant::now());
            }
            // An app whose windows are gone waits for its writes, which
            // may be the test's to end.
            if !engine.host.is_running() || engine.host.is_leaving() {
                self.let_writes_end();
                return Ok(());
            }
            if engine.host.runtime().has_input() {
                continue;
            }
            engine.host.runtime_mut().lock_dropped_page();
            // A task that waits for the test's administrator has done its part.
            let waits = engine.host.runtime().asks_awaited();
            let left = engine.host.tasks_left();
            let tasks = left.saturating_sub(idle + waits);
            if tasks == 0 && engine.host.runtime().has_arrivals() {
                continue;
            }
            // One that was canceled and waited for the page to be locked lets
            // go of that on another thread.
            if tasks == 0 && (waits <= left || Instant::now() >= deadline) {
                if self.pass_to_call()
                    || self.restore_captures()
                    || self.engine_mut().play_terminals()
                {
                    continue;
                }
                self.check_chains();
                self.check_focus();
                self.show_on_screen(deadline);
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                if let Some(idle) = &mut self.idle
                    && now.duration_since(last_ran.1) >= QUIET
                {
                    *idle += tasks;
                    continue;
                }
                let most = self.settle_most;
                return Err(format!("{tasks} of its tasks were still running after {most:?}"));
            }
            let until = deadline.min(now + Duration::from_millis(10));
            let engine = self.engine_mut();
            if let Err(error) = engine.host.wait(until) {
                panic!("the test's loop could not wait for the app's tasks: {error}");
            }
        }
        Err(format!(
            "its commands kept coming after {BATCHES_MOST} batches; a command that sends or \
             queues another without end never lets it"
        ))
    }

    /// The names of the window's undo steps, the next to undo first, as
    /// the Undo item names them ("Undo Rename Note"), as a person reads
    /// them.
    pub fn undo_names(&mut self) -> Vec<String> {
        self.start();
        self.engine_mut()
            .host
            .undo_names(false)
            .iter()
            .map(|name| super::found::as_read(name))
            .collect()
    }

    /// The names of the window's redo steps, the next to redo first.
    pub fn redo_names(&mut self) -> Vec<String> {
        self.start();
        self.engine_mut()
            .host
            .undo_names(true)
            .iter()
            .map(|name| super::found::as_read(name))
            .collect()
    }

    /// The sounds the app played so far, in order: what `cx.play_sound`
    /// was given, after the frame that showed the command's change.
    pub fn sounds(&mut self) -> Vec<Sound> {
        self.settle_work();
        let feedback = self.engine().host.feedback();
        feedback
            .iter()
            .filter_map(|given| match given {
                Feedback::Sound(sound) => Some(sound.clone()),
                Feedback::Haptic(_) => None,
            })
            .collect()
    }

    /// The haptic taps the app gave so far, in order: what `cx.haptic`
    /// was given.
    pub fn haptics(&mut self) -> Vec<Haptic> {
        self.settle_work();
        let feedback = self.engine().host.feedback();
        feedback
            .iter()
            .filter_map(|given| match given {
                Feedback::Haptic(haptic) => Some(*haptic),
                Feedback::Sound(_) => None,
            })
            .collect()
    }

    /// Sets the clock to `when`, which `cx.now()` then gives, as a person
    /// sets a machine's: no time passes, `system::events` tells of it, and
    /// each `every` fires once and counts on from `when`.
    pub fn set_now(&mut self, when: DateTime) {
        self.clock.set(when);
        if let Some(engine) = &mut self.engine {
            engine.host.runtime_mut().clock_was_set();
        }
        self.settle_if_started();
    }

    /// Sets the person's languages (BCP 47 tags, the first preferred), and
    /// the locale numbers and dates are written in, which is the first
    /// language's unless `formats` names another; every view is built again
    /// as it is on any change of language. The extensions of `formats` say
    /// what the person has of the clock, the week and the order of a date,
    /// as in `en-US-u-hc-h12-fw-sun` (dukovo-look(7)). Until a test calls it,
    /// they are those of English in the United States, whose week starts on
    /// Sunday, with a clock of 24 hours. The app reads in the first of
    /// them it is translated into, by the files of the crate's own `i18n`
    /// folder, else in English.
    pub fn set_languages(&mut self, languages: &[&str], formats: &str) {
        self.look.languages = languages.iter().map(|tag| (*tag).to_owned()).collect();
        formats.clone_into(&mut self.look.formats);
        self.apply_look();
    }

    /// Sets the person's time zone, which `date()`, `time()`, `Date::at`
    /// and `system::today()` read, and has every view built again.
    pub fn set_time_zone(&mut self, zone: TimeZone) {
        settings::set_zone_for_test(zone);
        self.settle_if_started();
    }

    /// Sets the person's hour cycle, which `format::time` follows, and
    /// has every view built again.
    pub fn set_hour_cycle(&mut self, hour_cycle: HourCycle) {
        settings::set_hour_cycle_for_test(hour_cycle);
        self.settle_if_started();
    }

    /// Sets the units the person measures in and reads temperatures in, which
    /// `format::measure` follows, and has every view built again.
    pub fn set_units(&mut self, measurement: Measurement, temperature: Temperature) {
        settings::set_units_for_test(measurement, temperature);
        self.settle_if_started();
    }

    /// Sets whether the person counts sizes of data in steps of 1,024, which
    /// `format::bytes` and `format::file_size` follow, and has every view
    /// built again.
    pub fn set_binary_sizes(&mut self, binary: bool) {
        settings::set_binary_sizes_for_test(binary);
        self.settle_if_started();
    }

    /// Moves the test's clock on by `by`, and with it the time the next
    /// input comes at and every wait of the app's, such as the one for a
    /// save, so a test sets two clicks apart, and the animation clock, so
    /// a test can take a golden image part-way through a motion. Motions
    /// are drawn at whole 60 Hz refreshes of the animation clock.
    ///
    /// The clock stops on the way at each moment a timer of the app is due,
    /// at each of the person's midnights, and at each refresh while the app
    /// draws an animation by `frames` or a game's loop does, and the app
    /// settles there, so what they send comes as often as it would on a
    /// machine. To jump over a long time, use [`TestApp::set_now`].
    ///
    /// # Panics
    ///
    /// When the clock would pass the last instant it can hold, or stops
    /// more than 100,000 times.
    pub fn advance(&mut self, by: Duration) {
        self.move_captures();
        let end = self.clock.get().checked_add(by);
        let end = end.expect("the test's clock moves on within the instants it holds");
        for _ in 0..STOPS_MOST {
            let stop = self.next_stop().map_or(end, |stop| stop.min(end));
            if let Err(why) = self.try_move_on(stop.since(self.clock.get())) {
                panic!("the app did not settle: {why}");
            }
            if stop == end {
                return;
            }
        }
        panic!(
            "the app's timers stopped the clock {STOPS_MOST} times on its way {by:?} on; \
             TestApp::set_now jumps there"
        );
    }

    /// The next moment something of the app comes by itself: a timer, the
    /// person's midnight, a frame of an animation the app draws, or a step
    /// of a drag that rests or scrolls what is under it.
    fn next_stop(&mut self) -> Option<DateTime> {
        let now = self.clock.get();
        let engine = self.engine.as_mut()?;
        let step = engine.host.drag_wakes_in().and_then(|step| now.checked_add(step));
        let wakes = engine.host.runtime_mut().wakes_at();
        let wakes = step.map_or(wakes, |step| step.min(wakes));
        if !(engine.host.wants_frames() || engine.host.wants_loop_frames()) {
            return Some(wakes);
        }
        let refresh = Duration::from_nanos(REFRESH - engine.animation % REFRESH);
        Some(self.clock.get().checked_add(refresh).map_or(wakes, |frame| frame.min(wakes)))
    }

    /// Settles the app as [`TestApp::try_settle`] does, and moves the clocks
    /// on until it draws no animation by `frames`, for `most` of its time.
    ///
    /// # Errors
    ///
    /// What still went on then.
    #[cfg(feature = "preview")]
    pub(super) fn settle_and_play_out(&mut self, most: Duration) -> Result<(), String> {
        let refresh = Duration::from_nanos(REFRESH);
        let mut played = Duration::ZERO;
        self.try_settle()?;
        while self.engine().host.wants_frames() {
            if played >= most {
                return Err(format!("it still drew an animation by `frames` after {most:?}"));
            }
            self.try_move_on(refresh)?;
            played += refresh;
            if !self.engine().host.wants_frames() {
                self.try_settle()?;
            }
        }
        Ok(())
    }

    /// Moves every clock on by `by`, with no stop on the way, and settles.
    ///
    /// # Errors
    ///
    /// What still went on, when the app does not settle.
    fn try_move_on(&mut self, by: Duration) -> Result<(), String> {
        if self.engine.is_some() {
            // A display shows what was built in the time that goes by, however
            // long the render thread takes for it here.
            self.show_on_screen(Instant::now() + self.settle_most);
        }
        let later = self.clock.get().checked_add(by);
        self.clock.set(later.expect("it is no later than the end of the way"));
        let way = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
        ADVANCED.set(ADVANCED.get().saturating_add(way));
        if let Some(engine) = &mut self.engine {
            let nanos = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
            let last = engine.animation / REFRESH;
            engine.animation = engine.animation.saturating_add(nanos);
            engine.advanced = engine.advanced.saturating_add(nanos);
            engine.pass(nanos);
            let frame = engine.animation / REFRESH;
            engine.host.shown_mut().set_motion_clock(frame * REFRESH);
            if frame != last {
                engine.host.queue_frames(frame, REFRESH);
                engine.run_loops();
            }
            self.try_settle_work()?;
        }
        Ok(())
    }

    /// Shows the window in `scheme`.
    pub fn set_scheme(&mut self, scheme: Scheme) {
        self.look.scheme = scheme;
        self.apply_look();
    }

    /// Has the person reduce motion, or not.
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.look.reduce_motion = reduce;
        self.apply_look();
    }

    /// Has the person reduce transparency, or not.
    pub fn set_reduce_transparency(&mut self, reduce: bool) {
        self.look.reduce_transparency = reduce;
        self.apply_look();
    }

    /// Has the person ask for `factor` times the time DukUI gives what goes
    /// by itself (`system::accessibility().timeout(..)`); 1 is no asking.
    pub fn set_more_time(&mut self, factor: f64) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a percent")]
        let percent = (factor * 100.0).round() as u32;
        self.look.reading_time = percent;
        self.apply_look();
    }

    /// Has Left and Right move the text cursor through the text's order,
    /// as the person may choose, or the way the arrow points.
    pub fn set_logical_cursor(&mut self, logical: bool) {
        self.look.logical_cursor = logical;
        self.apply_look();
    }

    /// Sets the person's text size, in percent: 100, 125, 150 or 200.
    pub fn set_text_size(&mut self, percent: u32) {
        self.look.text_size = percent;
        self.apply_look();
    }

    /// Has the person give the command `command`, by its ID, the keys
    /// `keys` in place of the ones it has, or none for an empty list, as
    /// Settings does (dukovo-look(7)). A key the desktop has never comes:
    /// the window server passes it over.
    pub fn set_command_keys(&mut self, command: &str, keys: &[&str]) {
        self.look.app_keys.retain(|(id, _)| id != command);
        let keys = keys.iter().map(|key| (*key).to_owned()).collect();
        self.look.app_keys.push((command.to_owned(), keys));
        self.apply_look();
    }

    /// Has the person use the machine as `idiom`: the couch shows text at
    /// 175 percent.
    pub fn set_idiom(&mut self, idiom: crate::Idiom) {
        crate::system::choose_idiom(idiom);
        self.look.text_size = if idiom == crate::Idiom::Couch { 175 } else { 100 };
        self.apply_look();
    }

    /// Lays the window out in `direction`, whatever the person's languages
    /// read in.
    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = Some(direction);
        self.apply_look();
    }

    /// Has the window server make the window `width` by `height` points.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        self.sized = self.engine.is_none();
        self.apply_look();
    }

    /// Has the keyboard on the screen cover `height` points at the foot of
    /// the window, or leave it with 0, as the window server says it.
    pub fn set_keyboard_inset(&mut self, height: u32) {
        let (width, full) = self.size;
        let engine = self.engine_mut();
        let window = engine.window();
        let height = height.min(full);
        let area = if height == 0 {
            Area::default()
        } else {
            let y = i32::try_from(full - height).unwrap_or(i32::MAX);
            Area { x: 0, y, width, height }
        };
        engine.host.platform_mut().push(Event::Covered { window, area });
        self.settle();
    }

    /// Has the screen the window is on be `width` by `height` points, with
    /// the window's corner `left` and `top` points from the screen's: a
    /// popup that would cross the screen's edge is flipped or slid to
    /// stay on it, as on a Dukovo. Popups open already keep their place.
    pub fn set_screen(&mut self, left: i32, top: i32, width: u32, height: u32) {
        self.start();
        let screen = dukui_platform::Area { x: -left, y: -top, width, height };
        self.engine_mut().host.platform_mut().set_screen(screen);
    }

    /// Has the window server say, before the next size it gives the window,
    /// that the window shows whole on its screen beside the taskbar where it
    /// is no larger than `width` by `height` points.
    pub(crate) fn set_room(&mut self, width: u32, height: u32) {
        self.start();
        let engine = self.engine_mut();
        let room = Event::Room { window: engine.window(), size: Size { width, height } };
        engine.host.platform_mut().push(room);
    }

    /// Has the person let the app share its windows' title bars, as they do
    /// unless they turned that off, or not, as a test starts. The content
    /// of `.title_bar(..)` is then in a bar 36 points high, over the
    /// window's top rows, and the frame goes on under `.extend_glass()`.
    pub fn share_title_bars(&mut self, shared: bool) {
        let bar = dukui_platform::BarRoom { height: 36, left: 30, right: 226 };
        self.show();
        self.engine_mut().host.platform_mut().set_title_bars(shared.then_some(bar));
        self.settle();
    }

    /// The popups and dialogs the window's widgets show, in the order
    /// they opened: each one's window and where the window server put it
    /// against its parent, if it is a popup.
    #[cfg(test)]
    pub(crate) fn surfaces(&mut self) -> Vec<(WindowId, Option<dukui_platform::Area>)> {
        self.show();
        let host = &self.engine().host;
        let windows = host.shown().surface_windows();
        windows.into_iter().map(|window| (window, host.platform().place(window))).collect()
    }

    /// The size the popup or dialog `window` was last configured to, in
    /// points: its width and height.
    #[cfg(test)]
    pub(crate) fn surface_size(&mut self, window: WindowId) -> Option<(u32, u32)> {
        self.show();
        let size = self.engine().host.shown().surface_size(window)?;
        Some((size.width, size.height))
    }

    /// Where the caret of the focused text control is in the window, in
    /// logical pixels.
    #[cfg(test)]
    pub(crate) fn caret(&mut self) -> Option<dukui_render::geometry::Rect> {
        self.start();
        self.engine().host.shown().tree().focused_caret()
    }

    /// The person presses in another program: the popups that grab are
    /// dismissed by the window server.
    #[cfg(test)]
    pub(crate) fn press_elsewhere(&mut self) {
        self.start();
        self.engine_mut().host.platform_mut().press_elsewhere();
        self.show();
    }

    /// Runs the app's work on a CPU pool of `workers`, so a test gives the
    /// same result on a machine of any size (section 18.5).
    pub fn set_workers(&mut self, workers: usize) {
        self.workers = Some(workers.max(1));
    }

    /// Runs the app, from now on, on this thread, as an app built against
    /// DukUI `version` (`"0.2"`), so a test shows the behavior before a
    /// gated change (section 40.3).
    ///
    /// # Panics
    ///
    /// If `version` is not `major.minor`.
    pub fn set_built_against(&mut self, version: &str) {
        let version = version.parse().unwrap_or_else(|why| panic!("{why}"));
        crate::gates::BUILT_AGAINST.with(|slot| slot.set(Some(version)));
        self.settle_if_started();
    }

    /// Makes `system::supports(feature)` answer `value`, from now on, on
    /// this thread, so a test shows both answers.
    pub fn set_supports(&mut self, feature: Feature, value: bool) {
        crate::system::TEST_ANSWERS.with(|answers| answers.borrow_mut().set(feature, value));
        self.settle_if_started();
    }

    /// How many windows the app has open.
    #[must_use]
    pub fn windows(&mut self) -> usize {
        self.start();
        self.show();
        self.engine().host.windows().len()
    }

    /// The app's open window `n`, counting from 0 in the order the
    /// windows opened, which the test drives from now on: the clicks, the
    /// keys and what is found go to it.
    ///
    /// # Panics
    ///
    /// When the app has no such window.
    pub fn window(&mut self, n: usize) -> TestWindow<'_> {
        self.start();
        self.show();
        let open = self.engine().host.windows().len();
        let windows = if open == 1 { "window" } else { "windows" };
        assert!(n < open, "the app has {open} {windows} open, so there is no window {n}");
        self.engine_mut().host.select(n);
        TestWindow { app: self }
    }

    /// The open window of the component `C` opened with the `.unique` key
    /// `key`, which the test drives from now on, if one is open.
    pub fn window_of<C: Component>(
        &mut self,
        key: &impl crate::WindowKey,
    ) -> Option<TestWindow<'_>> {
        self.start();
        self.show();
        let unique = crate::window::UniqueKey::new(key.clone());
        let id = crate::context::unique_window(std::any::TypeId::of::<C>(), &unique)?;
        let windows = self.engine().host.windows();
        let n = windows.iter().position(|window| window.public() == id)?;
        self.engine_mut().host.select(n);
        Some(TestWindow { app: self })
    }

    /// The count the app shows on its taskbar button (`cx.set_badge`), if
    /// any.
    #[must_use]
    pub fn badge(&self) -> Option<u32> {
        crate::context::taskbar().0
    }

    /// Whether the app's taskbar button asks for attention
    /// (`cx.request_attention`), as it does until the person comes to one
    /// of the app's windows.
    #[must_use]
    pub fn attention(&self) -> bool {
        crate::context::taskbar().1
    }

    /// Runs `command` as the person would send it, without the input that
    /// sends it: to the window's component when it is of the component's
    /// group, or else to the app's model of its group.
    ///
    /// # Panics
    ///
    /// When neither the window's component nor a model of the app takes
    /// commands of the group, when the value the command carries is outside
    /// its `range`, and when `command_state` refuses the command, naming
    /// the reason: no sender's command is run then.
    pub fn run<C: Commands>(&mut self, command: C) {
        self.run_from(crate::Origin::Person, command);
    }

    /// Runs `command` in `model`, as [`TestApp::run`] does in the app's one
    /// model of a group: for a document, or for a model of which a window
    /// has its own. A model that the test made before the app ran is the app's
    /// from here on, with its `start` and its subscriptions.
    ///
    /// # Panics
    ///
    /// When the value the command carries is outside its `range`, and when
    /// `command_state` refuses it, naming the reason.
    pub fn run_in<M: crate::Model>(&mut self, model: &crate::Shared<M>, command: M::Command) {
        self.start();
        self.engine_mut().host.runtime_mut().has_model(&model.untyped());
        self.run_at(Address::Model(model.id()), crate::Origin::Person, command);
    }

    /// As [`TestApp::run`], for a command that the app sends by itself, as
    /// when another program told it something: a panel that opens from it is
    /// not given the keyboard.
    ///
    /// # Panics
    ///
    /// As [`TestApp::run`].
    #[cfg(any(test, feature = "shell"))]
    pub fn run_unasked<C: Commands>(&mut self, command: C) {
        self.run_from(crate::Origin::App, command);
    }

    /// Runs the standard command `standard` as the person does from a menu:
    /// what is nearest the focus and handles it runs it, or DukUI does for
    /// its own, as those of the Window group.
    ///
    /// # Panics
    ///
    /// When nothing in the window handles it, and when it cannot run now,
    /// naming the reason.
    pub fn run_standard(&mut self, standard: crate::Standard) {
        self.start();
        self.show();
        if let Err(why) = self.engine_mut().host.run_standard(standard) {
            panic!("{} does not run: {why}", Commands::id(&standard));
        }
        self.settle();
    }

    fn run_from<C: Commands>(&mut self, origin: crate::Origin, command: C) {
        self.start();
        let engine = self.engine_mut();
        let root = engine.host.shown().root();
        let runtime = engine.host.runtime_mut();
        let Some(to) = runtime.owner_of(root, std::any::TypeId::of::<C>()) else {
            panic!(
                "{} has no owner here: neither the window's component nor a model of the app \
                 runs commands of {}",
                command.id(),
                std::any::type_name::<C>()
            );
        };
        self.run_at(to, origin, command);
    }

    /// Runs `command` in `to` as `origin` sends it.
    fn run_at<C: Commands>(&mut self, to: Address, origin: crate::Origin, command: C) {
        assert!(command.in_range(), "{}", super::out_of_range(command.id()));
        let engine = self.engine_mut();
        let attributes = command.attributes();
        if !attributes.internal {
            let runtime = engine.host.runtime_mut();
            let state =
                runtime.state_at(to, &command).unwrap_or_else(crate::CommandState::available);
            if !state.is_available() {
                let reason =
                    state.reason().map(|reason| engine.host.shown().tree().env().text(reason));
                panic!(
                    "{} is refused by command_state, so it is not run: {}",
                    command.id(),
                    reason.as_deref().unwrap_or("it gave no reason")
                );
            }
        }
        engine.host.runtime_mut().send(to, Box::new(command), origin);
        self.show();
    }

    /// What the app answers now for `command`, given by its ID, as
    /// `command_state` does for one of its own: asked of the window's
    /// component when its group has the command, or else of the app's
    /// model whose group does. Whether a client may send it at all only
    /// [`send_dynamic`](TestApp::send_dynamic) tells.
    ///
    /// # Errors
    ///
    /// When neither has the command, or its arguments are not the command's.
    #[cfg(any(test, feature = "unstable-dynamic"))]
    pub fn dynamic_state(&mut self, command: &dynamic::Command) -> Result<CommandState, SendError> {
        self.read_dynamic(command).map(|(_, _, state)| state)
    }

    /// Runs `command`, given by its ID, as `origin` sends it: a script or a
    /// client, or the person through a program that knows only the commands
    /// folder.
    ///
    /// # Errors
    ///
    /// When no part of the app has the command, its arguments are not the
    /// command's, or the app refuses it: `command_state` does, or a client
    /// does not reach it.
    #[cfg(any(test, feature = "unstable-dynamic"))]
    pub fn send_dynamic(
        &mut self,
        command: &dynamic::Command,
        origin: Origin,
    ) -> Result<(), SendError> {
        let (to, command, _) = self.read_dynamic(command)?;
        let chain = self.engine_mut().host.runtime_mut().send(to, command, origin);
        self.show();
        let refused = chain.seen().refused.take();
        refused.map_or(Ok(()), |reason| {
            let env = self.engine_mut().host.shown().tree().env();
            Err(SendError::Refused(env.text(&reason)))
        })
    }

    /// `command` as one of the app's own, with where it goes and what is
    /// answered for it now.
    #[cfg(any(test, feature = "unstable-dynamic"))]
    fn read_dynamic(
        &mut self,
        command: &dynamic::Command,
    ) -> Result<(Address, Box<dyn AnyCommand>, CommandState), SendError> {
        self.start();
        let engine = self.engine_mut();
        let root = engine.host.shown().root();
        let runtime = engine.host.runtime_mut();
        let (to, read) = runtime.read_command(root, command).ok_or(SendError::NoSuchCommand)?;
        let command = read.map_err(SendError::Arguments)?;
        let state = if command.in_range() {
            runtime.state_at(to, &*command).unwrap_or_else(CommandState::available)
        } else {
            CommandState::unavailable(crate::runtime::out_of_range())
        };
        Ok((to, command, state))
    }

    /// Whether the app runs: it stops when its last window closes.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.engine.as_ref().is_none_or(|engine| engine.host.is_running())
    }

    /// Starts the app, if it has not started: its runtime, its window, the
    /// look the test set, and the screen reader listening.
    pub(super) fn start(&mut self) {
        let Some(mut app) = self.waiting.take() else { return };
        let panels = std::mem::take(&mut app.panels);
        let recording = match &app.begin {
            Begin::Played(recording, _) => Some(recording.clone()),
            _ => None,
        };
        if panels.is_empty() && recording.is_none() {
            app.begin = Begin::Recorded;
        }
        let clock = Rc::clone(&self.clock);
        let folders = Folders::in_data(self.data_folder());
        let (id, mut runtime, windows) =
            app.start_with_window(Box::new(move || clock.get()), Rng::seeded(self.seed), folders);
        assert!(
            windows.is_some() || !panels.is_empty(),
            "{id} has no window to show: `App::window` names the function that makes it"
        );
        let (width, height) = self.size;
        let options = WindowOptions {
            title: id.clone(),
            app_id: id,
            size: Size { width, height },
            ..WindowOptions::default()
        };
        if let Some(desk) = crate::context::desk() {
            desk.keep_by(Some(Arc::clone(&self.versions) as Arc<dyn Keep>));
        }
        runtime.use_test_permissions();
        runtime.asks_for_test = Some(Vec::new());
        runtime.work_for_test = std::mem::take(&mut self.work);
        for path in self.taken_back.drain(..) {
            runtime.back_double().takes(path);
        }
        runtime.look_by_hand();
        for key in self.streams.drain(..) {
            runtime.stand_in(key);
        }
        AHEAD.set(0);
        ADVANCED.set(0);
        web::engine::set_of_test(self.web.as_ref().map(TestWeb::engine));
        let platform = if panels.is_empty() {
            Headless::with_scale(self.scale)
        } else {
            Headless::desktop(self.screens.clone())
        };
        let mut host = AppHost::start(
            platform,
            runtime,
            self.shared.take().unwrap_or_else(|| Shared::for_tests_of(messages())),
            options,
            frames_clock,
        )
        .unwrap_or_else(|error| panic!("the test's app could not start: {error}"));
        // Only the test's own clock moves what a window measures.
        host.runtime_mut().measure_by(advanced);
        // Element motions run on the test's animation clock, flat on the
        // UI thread, so a snapshot draws them where that clock has them.
        host.platform_mut().push(Event::Look(self.look.clone()));
        host.platform_mut().push(Event::KeyPrints(self.layout.prints()));
        if let Some(ready) = self.ready.take() {
            ready(&mut host);
        }
        let mut played = None;
        let opened = match windows {
            #[cfg(test)]
            Some(windows)
                if self.stands
                    && let Some(recording) = &recording =>
            {
                let rehearsed = host.play(windows, recording);
                played = Some(rehearsed.played.clone());
                host.show_past(rehearsed)
            }
            Some(windows) if let Some(recording) = &recording => {
                let rehearsed = host.play(windows, recording);
                host.take_over(rehearsed, self.goes_on).map(|how| played = Some(how))
            }
            Some(windows) if panels.is_empty() => {
                host.open_first(windows, self.asked.take().unwrap_or_default()).map(drop)
            }
            _ => {
                host.start_motion_clock();
                host.be_desktop(panels);
                // It hears of its screens, and puts its panels on them.
                host.turn()
            }
        };
        opened.unwrap_or_else(|error| panic!("the test's window could not be opened: {error}"));
        let window = host.shown().window();
        host.start_motion_clock();
        host.platform_mut().listen(window, true);
        // Middle-click paste is off on a new desktop.
        host.platform_mut().set_middle_click_paste(false);
        if let Some(direction) = self.direction {
            host.set_direction(Some(direction));
        }
        self.stand.connect(host.play_service());
        self.engine = Some(Engine {
            host,
            captures: Captures::default(),
            terminals: Terminals::default(),
            ahead: 0,
            began: frames_clock(),
            advanced: 0,
            seen: None,
            beat: 0,
            animation: 0,
            builds: None,
            recording: None,
            played,
        });
        if self.sized {
            // The window opened at the size that the app gives it.
            self.give_look();
        }
        self.show();
    }

    /// The running app.
    pub(super) fn engine(&self) -> &Engine {
        self.engine.as_ref().expect("the test app has started")
    }

    /// Sends `command` to the window's component that answers it, in a
    /// new chain of `origin`, as a timer, a task or a client would, and
    /// settles.
    #[cfg(test)]
    pub(crate) fn send_as<C: crate::Commands>(&mut self, command: C, origin: crate::Origin) {
        self.start();
        let engine = self.engine_mut();
        let root = engine.host.shown().root();
        let runtime = engine.host.runtime_mut();
        let to = runtime
            .owner_of(root, std::any::TypeId::of::<C>())
            .expect("a component of the window answers the command");
        runtime.send(to, Box::new(command), origin);
        self.settle_work();
    }

    /// Has the window draw the next frame that is due, if one is or what
    /// was sent to it asks for one, for a test of what each frame does.
    /// Returns whether another follows.
    #[cfg(test)]
    pub(crate) fn next_frame(&mut self) -> bool {
        self.turn();
        let engine = self.engine_mut();
        let now = engine.now();
        if let Some(due) = engine.host.due() {
            engine.pass(due.saturating_sub(now));
            return true;
        }
        engine.host.behind()
    }

    /// The layers the window's lists draw into, painted as the next
    /// frame would paint them, for a test of what the render thread is
    /// given.
    #[cfg(test)]
    pub(crate) fn scroll_layers(&mut self) -> Vec<crate::render::ScrollLayer> {
        self.show();
        let tree = self.engine_mut().host.shown_mut().tree_mut();
        tree.set_layered(true);
        // The scene is the window's; the test reads only the layers.
        drop(tree.paint());
        tree.take_scroll_layers()
    }

    /// The games' views in the window.
    #[cfg(test)]
    pub(crate) fn games(&mut self) -> Vec<crate::game::link::Game> {
        self.engine_mut().host.shown_mut().tree_mut().games()
    }

    /// The pictures of the window and of the layers its lists draw into,
    /// first as the next frame would draw them and then with everything
    /// drawn anew, which look alike.
    #[cfg(test)]
    pub(crate) fn drawn_twice(&mut self) -> [Vec<dukui_render::golden::Picture>; 2] {
        use dukui_render::{golden, tiles::CallingThread};

        let (_, window) = self.scene();
        let tree = self.engine_mut().host.shown_mut().tree_mut();
        tree.set_layered(true);
        let renderer = golden::scalar_renderer();
        [false, true].map(|anew| {
            let scene = if anew { tree.paint_anew() } else { tree.paint() };
            let layers = tree.take_scroll_layers();
            let layers = layers.iter().map(|layer| {
                let size = (f64::from(layer.size.0), layer.recorded.len() as f64);
                (&*layer.content, size)
            });
            let scale = scene.scale();
            std::iter::once((&scene, (window.0 * scale, window.1 * scale)))
                .chain(layers)
                .map(|(scene, (width, height))| {
                    let (width, height) = (width / scene.scale(), height / scene.scale());
                    golden::draw(scene, width, height, &renderer, &CallingThread)
                })
                .collect()
        })
    }

    /// The running app.
    pub(super) fn engine_mut(&mut self) -> &mut Engine {
        self.engine.as_mut().expect("the test app has started")
    }

    /// Turns the window's host until no frame is due: what the platform
    /// told is handled, the commands it sent run, and the frames that
    /// show them are built and described to the screen reader.
    ///
    /// # Panics
    ///
    /// When the window's frames never stop coming.
    pub(super) fn show(&mut self) {
        self.start();
        for _ in 0..TURNS_MOST {
            self.turn();
            let real_frames = self.real_frames;
            let engine = self.engine_mut();
            // A window that just opened has its size to hear.
            if engine.host.behind()
                || engine.host.platform().has_said()
                || engine.host.runtime().has_first_ticks()
                || engine.host.has_widget_due()
            {
                continue;
            }
            if std::mem::take(&mut self.stand.said) {
                continue;
            }
            if self.web.as_ref().is_some_and(|web| web.world().turn()) {
                continue;
            }
            // What a page tells comes by a stream, and what the person does
            // next is to find the page as it is then.
            let has_web = self.web.is_some();
            let engine = self.engine_mut();
            let runtime = engine.host.runtime();
            if has_web && (runtime.has_waking_streams() || runtime.has_arrivals()) {
                let soon = Instant::now() + Duration::from_millis(50);
                if let Err(error) = engine.host.wait(soon) {
                    panic!("the test's loop could not wait for a page: {error}");
                }
                continue;
            }
            let Some(due) = engine.host.due() else {
                // What a game's loop was told, it answers at once.
                if engine.run_loops() {
                    continue;
                }
                return;
            };
            let now = engine.now();
            if due <= now {
                continue;
            }
            if real_frames {
                engine.wait_on_screen(Some(due));
            } else {
                engine.pass(due - now);
            }
        }
        panic!("the window still wanted a frame after {TURNS_MOST} turns: its look never settles");
    }

    /// One turn of the window's host, on the test's CPU pool.
    pub(super) fn turn(&mut self) {
        let workers = self.workers;
        let web = self.web.as_ref().map(TestWeb::engine);
        let engine = self.engine_mut();
        AHEAD.set(engine.ahead);
        web::engine::set_of_test(web);
        // The screen reader listens to each of the app's windows and their
        // dialogs, as the desktop's reader listens to every window: from
        // the turn after one opened, which tells the host so.
        let listened: Vec<WindowId> = engine
            .host
            .windows()
            .iter()
            .flat_map(|window| {
                let dialogs = window.surface_windows().into_iter().filter(|surface| {
                    matches!(engine.host.platform().role(*surface), Some(ShellRole::Dialog { .. }))
                });
                std::iter::once(window.window()).chain(dialogs)
            })
            .collect();
        for window in listened {
            engine.host.platform_mut().listen(window, true);
        }
        let turned = match workers {
            Some(workers) => crate::pool::with_workers(workers, || engine.host.turn()),
            None => engine.host.turn(),
        };
        if let Err(error) = turned {
            panic!("the test's window could not go on: {error}");
        }
        engine.heard_frames();
        self.play();
    }

    /// For a test app with real frames, waits until the screen has shown
    /// the last frame built of each window, as a display would at its
    /// refreshes.
    fn show_on_screen(&mut self, deadline: Instant) {
        if !self.real_frames {
            return;
        }
        let most = self.settle_most;
        loop {
            self.turn();
            let engine = self.engine_mut();
            if engine.all_shown() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the window's last frame had not shown after {most:?}"
            );
            engine.wait_on_screen(None);
        }
    }

    pub(super) fn settle_if_started(&mut self) {
        if self.engine.is_some() {
            self.settle_work();
        }
    }

    /// Gives the running window the look, the direction and the size the
    /// test set, as the system's change would, and settles.
    pub(super) fn apply_look(&mut self) {
        self.give_look();
        self.settle_if_started();
    }

    /// Tells the running app what the keys of its layout print.
    pub(super) fn give_prints(&mut self) {
        let prints = self.layout.prints();
        if let Some(engine) = &mut self.engine {
            engine.host.platform_mut().push(Event::KeyPrints(prints));
        }
    }

    /// Gives the running window what [`TestApp::apply_look`] does, which the
    /// app then has to answer.
    pub(super) fn give_look(&mut self) {
        let look = self.look.clone();
        let direction = self.direction;
        let (width, height) = self.size;
        let Some(engine) = &mut self.engine else { return };
        let window = engine.window();
        engine.host.platform_mut().push(Event::Look(look));
        engine.host.set_direction(direction);
        let size = Size { width, height };
        // A panel has the size its place gives it.
        if !engine.host.is_desktop() {
            engine.host.platform_mut().set_size(window, size);
        }
    }

    /// How many points a logical pixel of the window takes: the person's
    /// text size.
    pub(super) fn text_size(&mut self) -> f64 {
        self.start();
        self.engine_mut().host.shown().tree().env().text_size
    }
}

impl Engine {
    /// The frames' clock of this app now.
    pub(super) fn now(&self) -> u64 {
        sysapi::time::monotonic_ns().saturating_add(self.ahead)
    }

    /// When what the person does now comes, on the frames' clock: later than
    /// what they did before by as much as the test moved the clock between,
    /// however long the machine took for it.
    pub(super) fn input_time(&self) -> u64 {
        self.began.saturating_add(self.advanced)
    }

    /// Moves the frames' clock on by `nanos`.
    pub(super) fn pass(&mut self, nanos: u64) {
        self.ahead = self.ahead.saturating_add(nanos);
        AHEAD.set(self.ahead);
    }

    /// Runs the games' loops that want a frame at the refresh the animation
    /// clock is at, and those that were told something once more. Returns
    /// whether one drew.
    fn run_loops(&mut self) -> bool {
        self.host.run_loops(self.animation / REFRESH * REFRESH)
    }

    /// Counts a frame the host built since the last look, and records
    /// what was built and drawn while `frame_times` runs.
    fn heard_frames(&mut self) {
        let scene = self.host.shown().scene();
        let fresh = scene
            .is_some_and(|scene| self.seen.as_ref().is_none_or(|seen| !Arc::ptr_eq(seen, scene)));
        if fresh {
            self.seen = scene.cloned();
            if let (Some(builds), Some(built)) = (&mut self.builds, self.host.shown().last_built())
            {
                builds.push(built);
            }
        }
        if let Some(recording) = &mut self.recording {
            for record in self.host.timeline() {
                recording.insert(record.number, record);
            }
        }
    }

    /// Whether the screen has shown the last frame built of each window in
    /// sight, or passed over it. The render thread joins a frame into one
    /// still waiting to be drawn, so the last frame is the newest record
    /// built since it started.
    fn all_shown(&self) -> bool {
        self.host.windows().iter().filter(|window| window.is_in_sight()).all(|window| {
            let Some((start, _)) = window.last_built() else { return true };
            let timeline = self.host.timeline_of(window.window());
            let last = timeline.iter().rev().find(|record| record.build.is_some());
            last.is_some_and(|last| {
                last.build.is_some_and(|(began, _)| began >= start)
                    && (last.presented.is_some() || last.discarded)
            })
        })
    }

    /// Waits, as a window on a 60 Hz screen does, until the frames' clock
    /// reaches `until` or the next refresh, whichever is first; at a
    /// refresh, the screen shows what it was handed.
    fn wait_on_screen(&mut self, until: Option<u64>) {
        let now = self.now();
        let next_beat = (now / REFRESH + 1) * REFRESH;
        let end = until.map_or(next_beat, |until| until.min(next_beat));
        let left = Duration::from_nanos(end.saturating_sub(now));
        if let Err(error) = self.host.wait(Instant::now() + left) {
            panic!("the test's loop could not wait for the window's frame: {error}");
        }
        let now = self.now();
        let beat = now - now % REFRESH;
        if beat > self.beat {
            self.beat = beat;
            self.host.platform_mut().tick(Duration::from_nanos(beat));
            self.host.wake_render();
        }
    }
}

/// Reads and finds in one of a test app's windows.
pub struct TestWindow<'a> {
    pub(super) app: &'a mut TestApp,
}

impl TestWindow<'_> {
    /// The title its title bar and taskbar button show.
    #[must_use]
    pub fn title(&self) -> String {
        let engine = self.app.engine();
        engine.host.platform().title(engine.window()).unwrap_or_default().to_owned()
    }

    /// Puts it out of sight, as minimizing it or another workspace does:
    /// it draws nothing, and the timers of its components wait.
    pub fn hide(&mut self) {
        self.set_hidden(true);
    }

    /// Puts it in sight again.
    pub fn show(&mut self) {
        self.set_hidden(false);
    }

    /// Closes the window as the person does with its close button: a window
    /// with a Close command hears that, and decides.
    pub fn close(&mut self) {
        let engine = self.app.engine_mut();
        let window = engine.window();
        engine.host.platform_mut().push(Event::Close(window));
        self.app.settle();
    }

    /// Presses its title in the title bar, below which the window of a
    /// document shows the sheet with its name and folder. The window server
    /// tells of it, so it does nothing in a window whose title opens nothing.
    pub fn press_title(&mut self) {
        let engine = self.app.engine_mut();
        let window = engine.window();
        let opens = engine.host.platform().hints(window).is_some_and(|hints| hints.opens);
        if opens {
            let at = Area { x: 34, y: -26, width: 90, height: 20 };
            engine.host.platform_mut().push(Event::TitlePressed { window, at });
        }
        self.app.settle();
    }

    /// Gives it the keyboard, or takes the keyboard from it, as the person
    /// does by going to another program's window and back.
    pub fn set_focused(&mut self, focused: bool) {
        let engine = self.app.engine_mut();
        let window = engine.window();
        engine.host.platform_mut().push(Event::Focus { window, focused });
        self.app.settle_work();
    }

    fn set_hidden(&mut self, suspended: bool) {
        let scale = self.app.scale;
        let engine = self.app.engine_mut();
        let window = engine.window();
        let state = WindowState { suspended, active: !suspended, ..WindowState::default() };
        let configure = Event::Configure { window, size: None, state, scale, serial: None };
        engine.host.platform_mut().push(configure);
        self.app.settle_work();
    }

    /// Its size in points, as the window server made it: width, height.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        let Size { width, height } = self.app.engine().host.shown().size();
        (width, height)
    }

    /// Whether it shows full screen.
    #[must_use]
    pub fn is_full_screen(&self) -> bool {
        let engine = self.app.engine();
        engine.host.platform().is_full_screen(engine.window())
    }

    /// Whether it stays above the other windows (`.keep_above`, or the
    /// window menu's Keep on top).
    #[must_use]
    pub fn is_above(&self) -> bool {
        let engine = self.app.engine();
        engine.host.platform().is_above(engine.window())
    }

    /// The windows that share its frame as tabs, in the order of their tabs,
    /// each by the number [`TestApp::window`] has it by. A window with a
    /// frame of its own gives itself alone.
    #[must_use]
    pub fn tabs(&self) -> Vec<usize> {
        let engine = self.app.engine();
        let windows = engine.host.windows();
        let place = |id| windows.iter().position(|window| window.window() == id);
        engine.host.platform().tabs(engine.window()).into_iter().filter_map(place).collect()
    }

    /// Whether a game's view in it holds the pointer
    /// ([`GameCanvas::pointer_lock`](crate::GameCanvas::pointer_lock)).
    #[must_use]
    pub fn pointer_locked(&self) -> bool {
        let engine = self.app.engine();
        engine.host.platform().pointer_holder() == Some(engine.window())
    }

    /// Whether its title bar shows that it has changes not saved
    /// (`.edited`).
    #[must_use]
    pub fn is_edited(&self) -> bool {
        let engine = self.app.engine();
        engine.host.platform().hints(engine.window()).is_some_and(|hints| hints.edited)
    }

    /// The progress its taskbar button shows (`.taskbar_progress`), from 0
    /// to 1, if any.
    #[must_use]
    pub fn taskbar_progress(&self) -> Option<f64> {
        let engine = self.app.engine();
        engine.host.platform().on_taskbar(engine.window()).0
    }

    /// The size limits and the shape it keeps, as the window server was
    /// told them (`.min_size`, `.max_size`, `.aspect_ratio`).
    #[must_use]
    pub fn limits(&self) -> dukui_platform::Limits {
        let engine = self.app.engine();
        engine.host.platform().limits(engine.window()).unwrap_or_default()
    }

    /// Whether it is open: a window closed by the person, by its app or
    /// with its owner is not.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.app.engine().host.shown().is_open()
    }
}
