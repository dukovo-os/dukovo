// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `resize` mode: the stand-in for Mail's window, resized through a
//! fixed sequence of sizes, and the time each resize took.
//!
//! The window is `dukui::testing::standin`, a column of rows beside a
//! pane of wrapped text and buttons, drawn through the render thread as
//! the `frames` mode draws its layer. It opens at half the screen's size
//! on each side, asks the window server for a size a step larger, and so
//! on until it has the screen's size, then back down, as a person's drag
//! of an edge outward and inward goes (design 44.1). Each size is asked
//! for after the frame of the one before was committed, so the steps
//! never overlap and each is timed alone.
//!
//! The time of a step is from the configure that gives the size to the
//! commit of the frame that answers it: the window's layout at the size,
//! its paint and the render thread's draw. The window server's own part,
//! from the request to the configure, is left out, as it is not DukUI's.
//! The lines are listed in the program's documentation.

use std::time::{Duration, Instant};

use dukui::testing::frames::{Frames, Heard};
use dukui::testing::standin::Standin;
use dukui_platform::{
    Event, EventLoop, Platform, PlatformError, Size, Wayland, WindowId, WindowOptions, WindowState,
};

use crate::frames::timeline_lines;
use crate::socket::Listening;
use crate::told::Told;
use crate::window::APP_ID;

/// How many sizes lie between the opening size and the screen's, and as
/// many between it and the opening size again. The two ways make 32 steps,
/// which draw more than the 30 frames a timeline needs to be kept.
const STEPS: u32 = 16;

/// How long a size may be waited for after it was asked for.
const PATIENCE: Duration = Duration::from_secs(5);

/// How often the timeline and the clock are looked at while a step waits.
const POLL: Duration = Duration::from_millis(20);

/// The size of the screen in points that the program assumes when its
/// command line names none.
pub const SCREEN: (u32, u32) = (1920, 1080);

/// The size the window opens at, in points: half the screen's on each
/// side.
pub fn opening(screen: (u32, u32)) -> (u32, u32) {
    (screen.0 / 2, screen.1 / 2)
}

/// The sizes the window is resized through after it opened, in points:
/// outward in equal steps to the screen's size, and inward to the opening
/// size again.
pub fn sequence(screen: (u32, u32)) -> Vec<(u32, u32)> {
    let (width, height) = opening(screen);
    let at = |step: u32| {
        let between = |from: u32, to: u32| from + (to - from) * step / STEPS;
        (between(width, screen.0), between(height, screen.1))
    };
    let outward = 1..=STEPS;
    let inward = (0..STEPS).rev();
    outward.chain(inward).map(at).collect()
}

/// What the steps took, in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The middle step: the lower of the two in the middle for an even
    /// number.
    pub median: u64,
    /// The step that 99 of 100 steps are as fast as or faster than, by
    /// the nearest rank.
    pub p99: u64,
    /// The slowest.
    pub worst: u64,
}

impl Summary {
    /// The summary of `micros`, which is not empty.
    pub fn of(micros: &[u64]) -> Summary {
        let mut sorted = micros.to_vec();
        sorted.sort_unstable();
        let rank = |per_hundred: usize| (sorted.len() * per_hundred).div_ceil(100).max(1) - 1;
        Summary {
            median: sorted[(sorted.len() - 1) / 2],
            p99: sorted[rank(99)],
            worst: sorted[sorted.len() - 1],
        }
    }
}

/// A frame handed over, whose commit a line waits for.
#[derive(Clone, Copy, Debug)]
struct Pending {
    /// The number of the newest frame before it, if there was one.
    after: Option<u64>,
    /// When the configure it answers came, in nanoseconds on the
    /// monotonic clock.
    started: u64,
    /// The step it is the end of, or none for the window's first frame.
    step: Option<usize>,
}

/// The window `name` and what it knows of itself.
pub struct ResizeWindow {
    name: String,
    id: WindowId,
    frames: Frames,
    standin: Standin,
    sizes: Vec<(u32, u32)>,
    /// The size the window server last gave, in points.
    size: Size,
    scale: f64,
    suspended: bool,
    pending: Option<Pending>,
    /// The step asked for and when, until its configure comes.
    asked: Option<(usize, Instant)>,
    micros: Vec<u64>,
    over: bool,
}

impl ResizeWindow {
    /// Opens the window called `name` on `platform` at the opening size
    /// for `screen`, which is drawn when the window server first
    /// configures it. The render thread calls `wake` when it has
    /// something to tell.
    ///
    /// # Errors
    ///
    /// When the platform cannot open a window or give its presenter, or
    /// the render thread cannot start.
    pub fn open(
        platform: &mut impl Platform,
        name: &str,
        screen: (u32, u32),
        standin: Standin,
        wake: impl Fn() + Send + 'static,
    ) -> Result<ResizeWindow, String> {
        let (width, height) = opening(screen);
        let size = Size { width, height };
        let options = WindowOptions {
            title: format!("DukUI test {name}"),
            app_id: APP_ID.to_owned(),
            size,
            ..WindowOptions::default()
        };
        let id = platform.open(&options).map_err(|why| why.to_string())?;
        let presenter = platform.presenter().map_err(|why| why.to_string())?;
        let frames = Frames::start(presenter, wake)
            .map_err(|why| format!("the render thread did not start: {why}"))?;
        Ok(ResizeWindow {
            name: name.to_owned(),
            id,
            frames,
            standin,
            sizes: sequence(screen),
            size,
            scale: 1.0,
            suspended: false,
            pending: None,
            asked: None,
            micros: Vec::new(),
            over: false,
        })
    }

    /// Whether the window is closed and the program ends.
    pub fn over(&self) -> bool {
        self.over
    }

    /// Whether a frame or a configure is waited for, so that the clock
    /// and the timeline are to be looked at before long.
    pub fn waiting(&self) -> bool {
        self.pending.is_some() || self.asked.is_some()
    }

    /// The window's size in pixels, as the render thread takes it.
    fn pixels(&self) -> (u16, u16) {
        let Size { width, height } = self.size.pixels(self.scale);
        (u16::try_from(width).unwrap_or(u16::MAX), u16::try_from(height).unwrap_or(u16::MAX))
    }

    /// The number of the newest frame in the timeline, if it holds one.
    fn newest(&self) -> Option<u64> {
        self.frames.timeline(self.id).iter().map(|record| record.number).max()
    }

    /// What the window server said, as this window hears it. Returns the
    /// lines to say.
    pub fn heard(&mut self, platform: &mut impl Platform, event: &Event) -> Vec<String> {
        self.frames.told(event);
        match event {
            Event::Configure { window, size, state, scale, serial } if *window == self.id => {
                self.configure(*size, *state, *scale, *serial);
            }
            Event::Close(window) if *window == self.id => return self.close(platform),
            _ => {}
        }
        Vec::new()
    }

    /// The window server configured the window: the frame that answers
    /// `serial` is drawn for the size and scale, unless the window is
    /// suspended, which draws nothing and which the render thread answers
    /// itself.
    fn configure(
        &mut self,
        size: Option<Size>,
        state: WindowState,
        scale: f64,
        serial: Option<u32>,
    ) {
        (self.size, self.scale) = (size.unwrap_or(self.size), scale);
        self.suspended = state.suspended;
        if self.suspended {
            return;
        }
        // A configure that answers none of the steps asked for, one that
        // only changes the window's state or gives another size, is drawn
        // and not timed: the step waits for its own size.
        let step = self.asked.map(|(step, _)| step).filter(|&step| {
            let (width, height) = self.sizes[step];
            size == Some(Size { width, height })
        });
        if step.is_some() {
            self.asked = None;
        }
        let first = self.pending.is_none() && self.micros.is_empty() && step.is_none();
        let started = sysapi::time::monotonic_ns();
        let after = self.newest();
        let scene =
            self.standin.frame(f64::from(self.size.width), f64::from(self.size.height), self.scale);
        self.frames.frame(self.id, (self.pixels(), self.scale), Some(scene), Vec::new(), serial);
        if step.is_some() || first {
            self.pending = Some(Pending { after, started, step });
        }
    }

    /// What the render thread did, as this window hears it.
    ///
    /// # Errors
    ///
    /// When the window server is gone, which ends the render thread.
    pub fn render_heard(&mut self) -> Result<Vec<String>, String> {
        let mut said = Vec::new();
        for heard in self.frames.heard() {
            match heard {
                Heard::Failed(Some(window), why) if window == self.id => {
                    said.push(format!("failed {} {why}", self.name));
                }
                Heard::Failed(None, why) => return Err(format!("the render thread ended: {why}")),
                Heard::Gone => return Err("the window server is gone".to_owned()),
                _ => {}
            }
        }
        Ok(said)
    }

    /// Reads the timeline for the frame a step waits for, and asks for
    /// the next size when it is there. Returns the lines to say.
    ///
    /// # Errors
    ///
    /// When the window server does not take a request for a size, or does
    /// not answer one within `PATIENCE`.
    pub fn progressed(&mut self, platform: &mut impl Platform) -> Result<Vec<String>, String> {
        if let Some((step, since)) = self.asked
            && since.elapsed() > PATIENCE
        {
            return Err(format!(
                "no configure came within {} seconds of asking for step {} of {}",
                PATIENCE.as_secs(),
                step + 1,
                self.sizes.len()
            ));
        }
        let Some(pending) = self.pending else { return Ok(Vec::new()) };
        let records = self.frames.timeline(self.id);
        let answered = |number: u64| pending.after.is_none_or(|after| number > after);
        let Some(record) =
            records.iter().find(|record| answered(record.number) && record.commit > 0)
        else {
            return Ok(Vec::new());
        };
        let micros = record.commit.saturating_sub(pending.started) / 1_000;
        self.pending = None;
        let (width, height) = self.pixels();
        let mut said = Vec::new();
        let next = match pending.step {
            None => {
                said.push(format!("shown {} {width}x{height}", self.name));
                0
            }
            Some(step) => {
                self.micros.push(micros);
                let of = self.sizes.len();
                said.push(format!(
                    "step {} {} of {of} {width}x{height} us {micros}",
                    self.name,
                    step + 1
                ));
                step + 1
            }
        };
        if next == self.sizes.len() {
            said.extend(self.finish(platform));
        } else {
            self.ask(platform, next)?;
        }
        Ok(said)
    }

    /// Asks the window server for the size of step `step`.
    fn ask(&mut self, platform: &mut impl Platform, step: usize) -> Result<(), String> {
        let (width, height) = self.sizes[step];
        platform.resize(self.id, Size { width, height }).map_err(|why: PlatformError| {
            format!("the window server was asked for a size: {why}")
        })?;
        self.asked = Some((step, Instant::now()));
        Ok(())
    }

    /// The steps are done: says what they took, and closes the window.
    fn finish(&mut self, platform: &mut impl Platform) -> Vec<String> {
        let Summary { median, p99, worst } = Summary::of(&self.micros);
        let mut said = timeline_lines(&self.name, &self.frames.timeline(self.id));
        said.push(format!(
            "resized {} steps {} median_us {median} p99_us {p99} worst_us {worst} scale {}",
            self.name,
            self.micros.len(),
            self.scale
        ));
        said.extend(self.close(platform));
        said
    }

    /// What a test told the window on its socket. Returns the lines to
    /// say.
    pub fn told(&mut self, platform: &mut impl Platform, told: Told) -> Vec<String> {
        match told {
            // The window of this mode has colors of its own and copies nothing.
            Told::Color(_) | Told::Secret => Vec::new(),
            Told::Timeline => timeline_lines(&self.name, &self.frames.timeline(self.id)),
            Told::Quit => self.close(platform),
        }
    }

    /// Closes the window. Returns the line that says so.
    fn close(&mut self, platform: &mut impl Platform) -> Vec<String> {
        self.frames.closed(self.id);
        platform.close(self.id);
        self.over = true;
        vec![format!("closed {}", self.name)]
    }
}

/// Opens the window `name` and runs until it closes.
///
/// # Errors
///
/// What kept the window from opening or from going on, in words for the
/// test's author.
pub fn run(name: &str, screen: (u32, u32)) -> Result<(), String> {
    let mut listening = Listening::start(name)?;
    let mut platform = Wayland::connect().map_err(|why| format!("no window: {why}"))?;
    let mut waits = EventLoop::new().map_err(|why| format!("the event loop: {why}"))?;
    let waker = waits.waker();
    let mut window =
        ResizeWindow::open(&mut platform, name, screen, Standin::system(), move || waker.wake())?;
    while !window.over() {
        let timer = window.waiting().then(|| waits.at(Instant::now() + POLL));
        let waited = listening.wait(&mut waits, &mut platform);
        if let Some(timer) = timer {
            waits.cancel(timer);
        }
        waited.map_err(|why| why.to_string())?;
        let mut said = Vec::new();
        for event in platform.events() {
            said.extend(window.heard(&mut platform, &event));
        }
        said.extend(window.render_heard()?);
        let progressed = window.progressed(&mut platform);
        // What was said before a step failed is still said.
        for line in &said {
            println!("{line}");
        }
        for line in progressed? {
            println!("{line}");
        }
        for told in listening.told() {
            for line in window.told(&mut platform, told) {
                println!("{line}");
            }
        }
    }
    // The render thread ends first, as the `frames` mode's does, so that
    // the last prepare finds no thread reading the connection.
    drop(window);
    match platform.prepare() {
        Ok(_) | Err(PlatformError::Gone) => Ok(()),
        Err(why) => Err(why.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use dukui_platform::Headless;

    use super::*;

    #[test]
    fn the_window_opens_at_half_the_screen_on_each_side() {
        assert_eq!(opening((1920, 1080)), (960, 540));
        assert_eq!(opening((1281, 801)), (640, 400));
    }

    #[test]
    fn the_sequence_goes_out_to_the_screen_in_equal_steps_and_back() {
        let sizes = sequence((1920, 1080));
        assert_eq!(sizes.len(), 2 * STEPS as usize);
        assert_eq!(sizes[0], (960 + 960 / STEPS, 540 + 540 / STEPS));
        assert_eq!(sizes[STEPS as usize - 1], (1920, 1080));
        assert_eq!(*sizes.last().unwrap(), (960, 540));
        let out = &sizes[..STEPS as usize];
        assert!(out.windows(2).all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1));
        let back = &sizes[STEPS as usize - 1..];
        assert!(back.windows(2).all(|pair| pair[0].0 > pair[1].0 && pair[0].1 > pair[1].1));
    }

    #[test]
    fn the_sequence_is_the_same_each_time_and_never_leaves_the_screen() {
        assert_eq!(sequence((3840, 2160)), sequence((3840, 2160)));
        for (width, height) in sequence((1366, 768)) {
            assert!((683..=1366).contains(&width) && (384..=768).contains(&height));
        }
    }

    #[test]
    fn the_summary_names_the_middle_the_99th_and_the_slowest_step() {
        let micros: Vec<u64> = (1..=100).rev().collect();
        assert_eq!(Summary::of(&micros), Summary { median: 50, p99: 99, worst: 100 });
        assert_eq!(Summary::of(&[7]), Summary { median: 7, p99: 7, worst: 7 });
        assert_eq!(Summary::of(&[9, 3, 5]), Summary { median: 5, p99: 9, worst: 9 });
    }

    /// Runs the window on a platform with no screen until it ends or five
    /// seconds have passed. Returns every line it said.
    fn run_until_over(platform: &mut Headless, window: &mut ResizeWindow) -> Vec<String> {
        let mut said = Vec::new();
        for _ in 0..5_000 {
            platform.tick(Duration::from_nanos(sysapi::time::monotonic_ns()));
            for event in platform.events() {
                said.extend(window.heard(platform, &event));
            }
            said.extend(window.render_heard().unwrap());
            said.extend(window.progressed(platform).unwrap());
            if window.over() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        said
    }

    #[test]
    fn a_window_is_resized_through_the_whole_sequence_and_says_each_step_and_the_summary() {
        let mut platform = Headless::with_scale(2.0);
        let screen = (400, 300);
        let mut window =
            ResizeWindow::open(&mut platform, "r0", screen, Standin::for_tests(), || {}).unwrap();
        let said = run_until_over(&mut platform, &mut window);
        assert!(window.over(), "{said:?}");
        assert_eq!(said[0], "shown r0 400x300", "the opening size, in pixels at scale 2");
        let steps: Vec<&String> = said.iter().filter(|line| line.starts_with("step r0 ")).collect();
        let sizes = sequence(screen);
        assert_eq!(steps.len(), sizes.len(), "{said:?}");
        for (number, (line, (width, height))) in steps.iter().zip(&sizes).enumerate() {
            let start = format!(
                "step r0 {} of {} {}x{} us ",
                number + 1,
                sizes.len(),
                width * 2,
                height * 2
            );
            assert!(line.starts_with(&start), "{line} does not start {start}");
        }
        let summary = said.iter().find(|line| line.starts_with("resized r0 ")).unwrap();
        assert!(summary.starts_with("resized r0 steps 32 median_us "), "{summary}");
        assert!(summary.ends_with(" scale 2"), "{summary}");
        assert!(said.iter().any(|line| line.starts_with("timeline r0 frames ")), "{said:?}");
        assert_eq!(said.last().unwrap(), "closed r0");
    }

    #[test]
    fn a_configure_of_another_size_while_a_step_is_asked_is_not_that_step() {
        let mut platform = Headless::with_scale(1.0);
        let screen = (400, 300);
        let mut window =
            ResizeWindow::open(&mut platform, "r2", screen, Standin::for_tests(), || {}).unwrap();
        let mut said = Vec::new();
        for _ in 0..5_000 {
            platform.tick(Duration::from_nanos(sysapi::time::monotonic_ns()));
            for event in platform.events() {
                said.extend(window.heard(&mut platform, &event));
            }
            said.extend(window.progressed(&mut platform).unwrap());
            if window.asked.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(window.asked.is_some(), "the first step was never asked for: {said:?}");
        // The window server says the window is active, at the size it has,
        // before it gives the size asked for.
        let asked = platform.events();
        let (width, height) = opening(screen);
        let state = WindowState { active: true, ..WindowState::default() };
        let size = Some(Size { width, height });
        let configure =
            Event::Configure { window: window.id, size, state, scale: 1.0, serial: None };
        said.extend(window.heard(&mut platform, &configure));
        assert!(window.asked.is_some(), "the step still waits for its size");
        for event in asked {
            platform.push(event);
        }
        said.extend(run_until_over(&mut platform, &mut window));
        let first = said.iter().find(|line| line.starts_with("step r2 1 ")).unwrap();
        let (width, height) = sequence(screen)[0];
        assert!(first.starts_with(&format!("step r2 1 of 32 {width}x{height} us ")), "{first}");
    }

    #[test]
    fn a_platform_that_cannot_ask_for_a_size_ends_the_run_with_the_reason() {
        /// A screen that takes no request for a size.
        struct Deaf(Headless);
        impl Platform for Deaf {
            fn prepare(&mut self) -> Result<dukui_platform::Interest, PlatformError> {
                self.0.prepare()
            }
            fn fd(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
                self.0.fd()
            }
            fn deadline(&self) -> Option<Instant> {
                self.0.deadline()
            }
            fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
                self.0.ready(readable, writable)
            }
            fn events(&mut self) -> Vec<Event> {
                self.0.events()
            }
            fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError> {
                self.0.open(options)
            }
            fn close(&mut self, window: WindowId) {
                self.0.close(window);
            }
            fn set_title(&mut self, window: WindowId, title: &str) -> Result<(), PlatformError> {
                self.0.set_title(window, title)
            }
            fn set_cursor(
                &mut self,
                window: WindowId,
                shape: dukui_platform::CursorShape,
            ) -> Result<(), PlatformError> {
                self.0.set_cursor(window, shape)
            }
            fn present(
                &mut self,
                window: WindowId,
                frame: &dukui_platform::Frame<'_>,
            ) -> Result<bool, PlatformError> {
                self.0.present(window, frame)
            }
            fn access(
                &mut self,
                window: WindowId,
                update: accesskit::TreeUpdate,
            ) -> Result<(), PlatformError> {
                self.0.access(window, update)
            }
            fn presenter(&mut self) -> Result<Box<dyn dukui_platform::Presenter>, PlatformError> {
                self.0.presenter()
            }
        }

        let mut platform = Deaf(Headless::with_scale(1.0));
        let mut window =
            ResizeWindow::open(&mut platform, "r1", (400, 300), Standin::for_tests(), || {})
                .unwrap();
        let mut failed = None;
        for _ in 0..5_000 {
            platform.0.tick(Duration::from_nanos(sysapi::time::monotonic_ns()));
            for event in platform.events() {
                window.heard(&mut platform, &event);
            }
            if let Err(why) = window.progressed(&mut platform) {
                failed = Some(why);
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let why = failed.expect("the first request for a size fails");
        assert!(why.contains("the window server lacks a request for a window's size"), "{why}");
    }

    #[test]
    fn quit_closes_the_window_and_a_color_is_not_taken() {
        let mut platform = Headless::with_scale(1.0);
        let mut window =
            ResizeWindow::open(&mut platform, "r2", (400, 300), Standin::for_tests(), || {})
                .unwrap();
        assert!(window.told(&mut platform, Told::Color(0xff_ffff)).is_empty());
        assert_eq!(window.told(&mut platform, Told::Quit), ["closed r2"]);
        assert!(window.over());
    }
}
