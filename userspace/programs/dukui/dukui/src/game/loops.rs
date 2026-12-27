// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Running the loops of the games a window shows.
//!
//! A loop is found by its live scene in the scenes the window's frames bring,
//! and is made there and then. From then on it is given each frame the window
//! draws while a scene of the window's has it, at most one a refresh and no
//! more than its rate allows; it is paused while none has, and dropped once
//! its view went and it drew a last frame.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::Waker;
use dukui_render::backdrop::Backdrops;
use dukui_render::layer::{Change, LayerId};
use dukui_render::live::LiveScene;
use dukui_render::scene::Scene;

#[cfg(feature = "preview")]
use super::bar::{self, Bar, Seat, Turn};
use super::frame::{FrameInput, InputEvent, Moment};
use super::late::Late;
use super::link::{AnyLoop, Link, Made, News, Plain};
use super::replay::Writer;
use super::{Next, Redraw};
use crate::layout::{Point, Rect, Size};
use crate::render::pacing::Pacing;
use crate::render::{Frame, Painter};
use crate::time::FrameTime;
use crate::{Priority, pool};

/// The loops of one window.
#[derive(Debug, Default)]
pub(crate) struct Loops {
    /// The live scenes in the window's base.
    base: Vec<Shown>,
    /// Those in each of its layers that has one.
    layers: BTreeMap<LayerId, Vec<Shown>>,
    running: Vec<Running>,
    /// Wakes the thread they run on, for one that rests.
    waker: Option<Waker>,
    /// The bar over the games of an app that is previewed.
    #[cfg(feature = "preview")]
    bar: Option<Arc<Bar>>,
}

/// A live scene where a scene of the window's shows it.
#[derive(Clone, Debug)]
struct Shown {
    live: LiveScene,
    view: View,
}

/// How large a loop's view is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    pixels: (u16, u16),
    scale: f64,
}

impl View {
    /// Its size in logical pixels.
    fn size(self) -> Size {
        let (width, height) = self.pixels;
        Size::new(f64::from(width) / self.scale, f64::from(height) / self.scale)
    }
}

/// A loop, with what its next frame needs of its last.
struct Running {
    live: LiveScene,
    link: Arc<Link>,
    content: Box<dyn AnyLoop>,
    /// What it is written down with, if it is.
    written: Option<Writer>,
    backdrops: Backdrops,
    /// The scene before the one that shows, whose memory the next is
    /// recorded in.
    spare: Option<Scene>,
    /// The view its last frame was drawn for; none before the first.
    drawn: Option<View>,
    /// The refresh its last frame was drawn for.
    last: u64,
    /// Whether it rested or was paused since that frame, so that the next
    /// comes after one frame's time, however long the pause was.
    paused: bool,
    /// It asked for another frame, or one is owed to what it was told.
    wants: bool,
    rate: Option<u32>,
    /// How its frames have come of late.
    late: Late,
    /// A debug build said that its frames take long.
    told_slow: bool,
    /// Its place at the bar of an app that is previewed.
    #[cfg(feature = "preview")]
    seat: Option<Seat>,
}

/// The refresh a frame is drawn for, and what its loops are timed by.
pub(crate) struct Refresh {
    /// When it is, on the frames' clock.
    pub(crate) shows: u64,
    pub(crate) pacing: Pacing,
    /// On a test's clock, which stands until the test moves it: a loop that
    /// was told something draws again at the refresh it drew for, and its
    /// input is stamped with that time.
    #[cfg(feature = "testing")]
    pub(crate) in_test: bool,
}

/// What the loops did in a frame.
#[derive(Debug, Default)]
pub(crate) struct Ran {
    /// Whether one wants another frame.
    pub(crate) wants: bool,
    /// Whether one drew.
    pub(crate) drew: bool,
    /// The views whose loops sent commands.
    pub(crate) sent: Vec<u64>,
}

impl Loops {
    /// Those of a window whose thread `waker` wakes.
    pub(crate) fn woken_by(waker: Waker) -> Loops {
        Loops {
            waker: Some(waker),
            #[cfg(feature = "preview")]
            bar: bar::of_this_app(),
            ..Loops::default()
        }
    }

    /// Has the loops made from here on be at `bar`.
    #[cfg(all(test, feature = "preview"))]
    pub(crate) fn have(&mut self, bar: Arc<Bar>) {
        self.bar = Some(bar);
    }

    /// The window drew `parts` again of its `whole` pixels for the frame that
    /// the loops ran in, which took `took` microseconds.
    #[cfg(feature = "preview")]
    pub(crate) fn drawn(
        &mut self,
        window: dukui_platform::WindowId,
        whole: u64,
        parts: &[dukui_platform::Rect],
        took: u64,
    ) {
        for seat in self.running.iter_mut().filter_map(|running| running.seat.as_mut()) {
            seat.drawn(window, whole, parts, took);
        }
    }

    /// Takes in which live scenes the window shows once it has `frame`, and
    /// makes the loops of those that are new.
    pub(crate) fn framed(&mut self, frame: &Frame) {
        if let Some((scene, _)) = &frame.base {
            self.base = lives(scene);
        }
        for change in &frame.changes {
            match change {
                Change::Set { layer, spec, .. } => {
                    let lives = lives(&spec.scene);
                    if lives.is_empty() {
                        self.layers.remove(layer);
                    } else {
                        self.layers.insert(*layer, lives);
                    }
                }
                Change::Remove(layer) => {
                    self.layers.remove(layer);
                }
                _ => {}
            }
        }
        for shown in self.base.iter().chain(self.layers.values().flatten()) {
            if !self.running.iter().any(|running| running.live.is(&shown.live)) {
                let found = Running::found(&shown.live, self);
                self.running.extend(found);
            }
        }
        for running in &mut self.running {
            running.paused |= self
                .base
                .iter()
                .chain(self.layers.values().flatten())
                .all(|shown| !shown.live.is(&running.live));
        }
    }

    /// Whether one that shows wants a frame, or was told something.
    pub(crate) fn want(&self) -> bool {
        self.due().next().is_some()
    }

    /// Has those that were asked to leave draw their last frame, for nobody
    /// to see, at `refresh`, and drops those whose views went. Returns the
    /// views whose loops sent commands in it.
    pub(crate) fn let_go(&mut self, refresh: &Refresh) -> Vec<u64> {
        let mut ran = Ran::default();
        for running in &mut self.running {
            if running.link.is_asked_to_leave() {
                running.leave(refresh, &mut ran);
            }
        }
        self.running.retain(|running| !running.link.is_over());
        ran.sent
    }

    /// Has every one of them draw its last frame, as the thread they run on
    /// ends.
    pub(crate) fn end(&mut self, refresh: &Refresh) -> Vec<u64> {
        for running in &self.running {
            running.link.ask_to_leave();
        }
        let sent = self.let_go(refresh);
        self.running.clear();
        sent
    }

    /// The refresh after which the first of those that want a frame may draw
    /// one: each keeps its own beat, whatever else the window drew since.
    pub(crate) fn after(&self, pacing: &Pacing) -> u64 {
        let after = |running: &Running| {
            running.drawn.map_or(0, |_| pacing.beat_after(running.last, running.rate))
        };
        self.due().map(after).min().unwrap_or(0)
    }

    /// Those that show and want a frame.
    fn due(&self) -> impl Iterator<Item = &Running> {
        self.running
            .iter()
            .filter(|running| self.view_of(&running.live).is_some_and(|view| running.is_due(view)))
    }

    /// The window could not be seen: the next frame of each comes after one
    /// frame's time.
    pub(crate) fn pause(&mut self) {
        for running in &mut self.running {
            running.paused = true;
        }
    }

    /// Gives back what the loops' drawing keeps, while the window is hidden.
    pub(crate) fn trim(&mut self) {
        for running in &mut self.running {
            running.backdrops = Backdrops::default();
            running.spare = None;
        }
    }

    /// Runs those that want a frame at `refresh`, and has `show` show what
    /// each drew, which gives back what was shown before.
    pub(crate) fn run(
        &mut self,
        refresh: &Refresh,
        show: &mut dyn FnMut(&LiveScene, Arc<Scene>) -> Arc<Scene>,
    ) -> Ran {
        let mut ran = Ran::default();
        for index in 0..self.running.len() {
            let Some(view) = self.view_of(&self.running[index].live) else { continue };
            let running = &mut self.running[index];
            let may_draw = running.may_draw(refresh);
            #[cfg(feature = "testing")]
            let may_draw = may_draw || running.draws_again(view, refresh);
            if running.is_due(view) && may_draw {
                #[cfg(feature = "preview")]
                let draws = running.takes_turn(view, refresh, show, &mut ran);
                #[cfg(not(feature = "preview"))]
                let draws = true;
                if draws {
                    running.frame(view, refresh, show, &mut ran);
                }
                if !running.wants {
                    running.wants = running.link.rest();
                }
            }
            ran.wants |= running.is_due(view);
        }
        ran
    }

    /// The view that `live` shows in, if the window shows it.
    fn view_of(&self, live: &LiveScene) -> Option<View> {
        let mut all = self.base.iter().chain(self.layers.values().flatten());
        all.find(|shown| shown.live.is(live)).map(|shown| shown.view)
    }
}

/// The live scenes in `scene`.
fn lives(scene: &Scene) -> Vec<Shown> {
    let scale = scene.scale();
    let shown = |(live, pixels): (&LiveScene, _)| Shown {
        live: live.clone(),
        view: View { pixels, scale },
    };
    scene.lives().map(shown).collect()
}

impl Running {
    /// The loop that draws `live`, made now for `loops`, unless something else
    /// draws it or runs that loop.
    fn found(live: &LiveScene, loops: &Loops) -> Option<Running> {
        let link = Arc::clone(live.drawer()?).downcast::<Link>().ok()?;
        let made = link.claim(loops.waker.as_ref())?;
        #[cfg(feature = "preview")]
        let seat = loops.bar.clone();
        #[cfg(feature = "preview")]
        let seat = seat.map(|bar| Seat::new(bar, loops.waker.clone(), made.input.as_ref()));
        let Made { content, written, .. } = made;
        Some(Running {
            live: live.clone(),
            link,
            content,
            written,
            backdrops: Backdrops::default(),
            spare: None,
            drawn: None,
            last: 0,
            paused: true,
            wants: true,
            rate: None,
            late: Late::default(),
            told_slow: false,
            #[cfg(feature = "preview")]
            seat,
        })
    }

    /// Whether it wants a frame, now that its view is `view`.
    fn is_due(&self, view: View) -> bool {
        #[cfg(feature = "preview")]
        if let Some(is_due) = self.seat.as_ref().and_then(Seat::is_due) {
            return is_due || self.drawn != Some(view) || self.link.is_turned();
        }
        self.wants || self.drawn != Some(view) || self.link.has_news()
    }

    /// Whether its next frame may show at `refresh`: at a later one than its
    /// last, and as long after that as its rate has it.
    fn may_draw(&self, refresh: &Refresh) -> bool {
        let half = refresh.pacing.refresh() / 2;
        self.drawn.is_none() || refresh.shows + half >= self.last + refresh.pacing.beat(self.rate)
    }

    /// Whether it draws again at the refresh it drew for, as a test's clock
    /// stands until the test moves it: for what it was told, or for another
    /// size.
    #[cfg(feature = "testing")]
    fn draws_again(&self, view: View, refresh: &Refresh) -> bool {
        refresh.in_test && (self.drawn != Some(view) || self.link.has_news())
    }

    /// Does what the bar of the preview has it do at `refresh`. Returns
    /// whether it is to draw a frame now.
    #[cfg(feature = "preview")]
    fn takes_turn(
        &mut self,
        view: View,
        refresh: &Refresh,
        show: &mut dyn FnMut(&LiveScene, Arc<Scene>) -> Arc<Scene>,
        ran: &mut Ran,
    ) -> bool {
        let Some(seat) = &mut self.seat else { return true };
        let resized = self.drawn != Some(view);
        let beat = refresh.pacing.beat(self.rate);
        match seat.turn(refresh.shows, beat, resized, self.link.is_turned()) {
            Turn::Stays => return false,
            Turn::Draws { surely } => self.wants |= surely,
            Turn::Again => {
                if let Some(Made { content, written, input }) = self.link.make_again() {
                    (self.content, self.written) = (content, written);
                    self.backdrops = Backdrops::default();
                    (self.wants, self.paused, self.drawn) = (true, true, None);
                    if let Some(input) = &input {
                        seat.hears(input);
                    }
                }
            }
            Turn::Shows(scene) => {
                show(&self.live, scene);
                (self.last, ran.drew) = (refresh.shows, true);
                return false;
            }
        }
        true
    }

    /// Takes what it was told, and draws a frame of `view` at `refresh` if it
    /// has to.
    fn frame(
        &mut self,
        view: View,
        refresh: &Refresh,
        show: &mut dyn FnMut(&LiveScene, Arc<Scene>) -> Arc<Scene>,
        ran: &mut Ran,
    ) {
        let News { input, theme, lock, turned, events, keys, rate, view: serial } =
            self.link.take();
        let taken_at = sysapi::time::monotonic_ns();
        #[cfg(feature = "testing")]
        let taken_at = if refresh.in_test { refresh.shows } else { taken_at };
        self.rate = rate;
        let changed = input.map(|input| self.update(input)) == Some(Redraw::Yes);
        let changed = changed || turned || self.drawn != Some(view);
        if !(self.wants || changed || !events.is_empty()) {
            return;
        }
        #[cfg(feature = "testing")]
        let events = if refresh.in_test {
            let now = Duration::from_nanos(refresh.shows);
            events.into_iter().map(|event| event.stamped(now)).collect()
        } else {
            events
        };
        let beat = refresh.pacing.beat(rate);
        let since_last = if self.paused {
            beat
        } else {
            let since = refresh.shows.saturating_sub(self.last);
            // A test's clock goes on by as much as the test says.
            #[cfg(feature = "testing")]
            let beat = if refresh.in_test { since } else { beat };
            self.late.frame(since, beat);
            since
        };
        let shown_at = refresh.shows;
        #[cfg(feature = "preview")]
        let (shown_at, taken_at, since_last, events) = match &mut self.seat {
            Some(seat) => {
                let times = seat.times(shown_at, taken_at, since_last, beat);
                let events = events.into_iter().map(|event| event.timed(|at| times.of(at)));
                (times.shows, times.taken, times.since, events.collect())
            }
            None => (shown_at, taken_at, since_last, events),
        };
        let moment = Moment {
            shown_at: FrameTime::at(shown_at),
            taken_at: FrameTime::at(taken_at),
            since_last: Duration::from_nanos(since_last),
            late_for: self.late.time(),
            size: view.size(),
            scale: view.scale,
            theme,
        };
        let mut sent = Vec::new();
        let next =
            self.draw((FrameInput::new(events, keys, lock), moment), refresh, show, &mut sent);
        self.drawn = Some(view);
        self.last = refresh.shows;
        // A backdrop that is made aside shows in a frame of its own.
        self.wants = next == Next::Frame || self.backdrops.is_making();
        self.paused = next == Next::Idle;
        ran.drew = true;
        if !sent.is_empty() {
            self.link.send(sent);
            ran.sent.push(serial);
        }
    }

    /// Has it draw its last frame, at the time of its last but one and for
    /// the same view. One that never drew has nothing to hand over.
    fn leave(&mut self, refresh: &Refresh, ran: &mut Ran) {
        if let Some(view) = self.drawn {
            let News { input, theme, lock, mut events, keys, view: serial, .. } = self.link.take();
            if let Some(input) = input {
                self.update(input);
            }
            events.push(InputEvent::Leaving);
            let shown_at = self.last;
            #[cfg(feature = "preview")]
            let shown_at = self.seat.as_ref().map_or(shown_at, Seat::now);
            let shown_at = FrameTime::at(shown_at);
            let moment = Moment {
                shown_at,
                taken_at: shown_at,
                since_last: Duration::ZERO,
                late_for: self.late.time(),
                size: view.size(),
                scale: view.scale,
                theme,
            };
            let mut sent = Vec::new();
            let input = FrameInput::new(events, keys, lock);
            #[cfg(feature = "preview")]
            {
                // Nobody sees it, and nobody can go back to it.
                self.seat = None;
            }
            self.draw((input, moment), refresh, &mut |_, drawn| drawn, &mut sent);
            if !sent.is_empty() {
                self.link.send(sent);
                ran.sent.push(serial);
            }
        }
        self.link.has_left();
    }

    /// Gives the loop `input`.
    fn update(&mut self, input: Plain) -> Redraw {
        if let Some(writer) = &mut self.written
            && let Some(input) = self.link.written(&input)
        {
            #[cfg(feature = "preview")]
            if let Some(seat) = &mut self.seat {
                seat.hears(&input);
            }
            writer.input(input);
        }
        self.content.update(input)
    }

    /// Has the loop draw, and `show` what it drew.
    fn draw(
        &mut self,
        (input, moment): (FrameInput, Moment),
        refresh: &Refresh,
        show: &mut dyn FnMut(&LiveScene, Arc<Scene>) -> Arc<Scene>,
        sent: &mut Vec<Plain>,
    ) -> Next {
        if let Some(writer) = &mut self.written {
            writer.frame(&input, &moment);
        }
        let mut scene = self.spare.take().unwrap_or_else(|| Scene::in_gray(moment.scale));
        scene.clear(moment.scale);
        let visible = Rect::new(Point::new(0.0, 0.0), moment.size);
        // In a test and in a preview each frame shows what it is to show,
        // however long that takes.
        let aside = true;
        #[cfg(feature = "testing")]
        let aside = aside && !refresh.in_test;
        #[cfg(feature = "preview")]
        let aside = aside && self.seat.is_none();
        if aside {
            self.backdrops.made_aside(|work| {
                pool::pools().cpu.push(Priority::UserInitiated, (), false, work);
            });
        }
        let mut painter = Painter::new(&mut scene, visible).keeping(&mut self.backdrops);
        let began = sysapi::time::monotonic_ns();
        let next = self.content.render((input, moment), &mut painter, sent);
        let took = sysapi::time::monotonic_ns().saturating_sub(began);
        #[cfg(feature = "testing")]
        let took = if refresh.in_test { 0 } else { took };
        self.time(took, refresh);
        let scene = Arc::new(scene);
        #[cfg(feature = "preview")]
        if let Some(seat) = &mut self.seat {
            seat.drew(&scene);
        }
        // Nothing else holds the last one, but while a frame of it is drawn.
        self.spare = Arc::into_inner(show(&self.live, scene));
        next
    }

    /// Has a debug build say, once, that the loop's own work took more than a
    /// quarter of the time between two refreshes: `took` nanoseconds. The
    /// window's frame waits for it.
    fn time(&mut self, took: u64, refresh: &Refresh) {
        if cfg!(debug_assertions) && !self.told_slow && took > refresh.pacing.refresh() / 4 {
            self.told_slow = true;
            crate::log::debug(format_args!(
                "a frame of {} took {} ms to step and draw, more than a quarter of the time \
                 there is for one; a release build is faster",
                self.content.name(),
                took / 1_000_000
            ));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.link.ended();
    }
}

impl std::fmt::Debug for Running {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Running")
            .field("content", &self.content.name())
            .field("last", &self.last)
            .field("wants", &self.wants)
            .finish_non_exhaustive()
    }
}
