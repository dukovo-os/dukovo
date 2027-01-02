// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window on the render thread: its composer, its pacing, and its
//! buffers while it is hidden, foretold to show, or resized (sections
//! 35.4, 35.5 and 39.4).

use std::sync::{Arc, Mutex, PoisonError};

use dukui_platform::{
    Canvas, Commit, FrameTiming, PlatformError, Presenter, Rect, Stale, Waker, WindowId,
    WindowState,
};
use dukui_render::compose::{Composer, Mode};
use dukui_render::damage::told;
use dukui_render::scene::Scene;
use dukui_render::tiles::{CallingThread, Order, PixelRect, Pixels, Renderer, TileWorkers};
use dukui_render::tuning::tuned;
use sysapi::memory::rows::RowWriter;

use super::handover::Frame;
use super::pacing::Pacing;
use super::thread::Timelines;
use super::timeline::{Record, Timeline};
use super::{Arrived, FrameWorkers, Report};
use crate::TrimLevel;
use crate::game::loops::{Loops, Refresh};
use crate::inspector::{Cache, Weight};

/// How long a hidden window keeps its layers, picture and spare buffer.
pub(crate) const KEPT_HIDDEN: u64 = 30_000_000_000;

/// How long a spare buffer made at a hint waits for its show.
const SPARE_WAITS: u64 = 2_000_000_000;

/// How long a third buffer stays after the last frame that needed it.
const THIRD_WAITS: u64 = 5_000_000_000;

/// How long after a draw that failed a game's loop tries again.
const TRIES_AGAIN: u64 = 1_000_000_000;

/// The rows of one piece of a copy fanned out over the CPU pool.
const COPY_ROWS: usize = 64;

/// A window on the render thread.
#[derive(Debug)]
pub(crate) struct Window {
    id: WindowId,
    composer: Option<Composer>,
    pacing: Pacing,
    timing: FrameTiming,
    /// The frames a second its motions show at most, but for a scroll's.
    rate: Option<u32>,
    state: WindowState,
    /// A frame from the UI thread not drawn yet.
    pending: Option<Frame>,
    /// The loops of the games it shows.
    loops: Loops,
    /// Whether a motion still moves or a loop wants another frame, so the
    /// render thread draws by itself.
    moving: bool,
    /// Whether the window server holds every buffer, so drawing waits for
    /// one to be free.
    starved: bool,
    /// When its last draw failed, if it did: what waits then waits on for the
    /// UI thread's next frame, so a failure that lasts does not spin. A
    /// game's loop, for which the UI thread may never draw one, waits
    /// [`TRIES_AGAIN`].
    failed: Option<u64>,
    /// Frames committed.
    number: u64,
    /// The refresh the last frame was drawn for.
    drawn_for: u64,
    /// The refresh after which its next motion frame shows.
    after: u64,
    /// While a motion moves, when its next frame starts and the refresh
    /// it is drawn for.
    planned: Option<(u64, u64)>,
    /// Since when it is hidden.
    hidden_since: Option<u64>,
    /// Whether its memory was given back while hidden.
    trimmed: bool,
    /// When the last hint that it will show came, while a spare waits.
    hint: Option<u64>,
    /// When a third buffer was needed last, while there is one: a window
    /// that rests does with two.
    third: Option<u64>,
    /// Whether it draws straight into its buffer, during a resize and for
    /// the configure that ends it.
    flat: bool,
    /// Whether layers or bands wait to be made between frames.
    layers_due: bool,
    /// Whether its pool holds a layer's memory, made at its first idle
    /// moment.
    pool_filled: bool,
    /// The scale of the UI thread's last frame, which the frames the render
    /// thread draws by itself keep.
    scale: f64,
    /// Every window's timeline, this one's among them.
    timelines: Timelines,
    /// The clock its work is timed by: the monotonic clock, but in tests
    /// that step time themselves.
    clock: fn() -> u64,
    /// The number of the newest frame of the UI thread's it took.
    taken: u64,
    /// The committed frames a measuring build has not told of yet.
    #[cfg(feature = "measure")]
    telling: crate::measure::Telling,
}

impl Window {
    /// A window the UI thread opened.
    pub(crate) fn new(id: WindowId, timelines: Timelines) -> Self {
        lock(&timelines).insert(id, Timeline::default());
        Self {
            id,
            composer: None,
            pacing: Pacing::default(),
            timing: FrameTiming::default(),
            rate: None,
            state: WindowState::default(),
            pending: None,
            loops: Loops::default(),
            moving: false,
            starved: false,
            failed: None,
            number: 0,
            drawn_for: 0,
            after: 0,
            planned: None,
            hidden_since: None,
            trimmed: false,
            hint: None,
            third: None,
            flat: false,
            layers_due: false,
            pool_filled: false,
            scale: 1.0,
            timelines,
            clock: sysapi::time::monotonic_ns,
            taken: 0,
            #[cfg(feature = "measure")]
            telling: crate::measure::Telling::default(),
        }
    }

    /// It, whose thread `waker` wakes for what a loop that rests is told.
    pub(crate) fn woken_by(mut self, waker: Waker) -> Self {
        self.loops = Loops::woken_by(waker);
        self
    }

    /// It, its work timed by `clock`.
    #[cfg(test)]
    pub(crate) fn with_clock(mut self, clock: fn() -> u64) -> Self {
        self.clock = clock;
        self
    }

    /// It, whose games are at `bar`.
    #[cfg(all(test, feature = "preview"))]
    pub(crate) fn at_bar(mut self, bar: Arc<crate::game::bar::Bar>) -> Self {
        self.loops.have(bar);
        self
    }

    /// Whether it has the focus.
    pub(crate) fn active(&self) -> bool {
        self.state.active
    }

    /// The next time after `now` by which its frame must be committed.
    pub(crate) fn latch(&self, now: u64) -> u64 {
        self.pacing.latch(now)
    }

    /// Does `change` to its timeline.
    fn timeline(&self, change: impl FnOnce(&mut Timeline)) {
        if let Some(timeline) = lock(&self.timelines).get_mut(&self.id) {
            change(timeline);
        }
    }

    /// The UI thread's frame, joined to one that waits.
    pub(crate) fn frame(&mut self, frame: Frame) {
        self.pacing.built(frame.built.1.saturating_sub(frame.built.0));
        self.failed = None;
        match &mut self.pending {
            Some(older) => older.join(frame),
            None => self.pending = Some(frame),
        }
    }

    /// How its frames are timed.
    pub(crate) fn timed(&mut self, timing: FrameTiming) {
        self.pacing.timed(&timing);
        if let (Some(composer), Some((_, height))) = (&mut self.composer, timing.screen) {
            composer.set_reach(height);
        }
        self.timing = timing;
    }

    /// Has its motions show at most `most` frames a second from the next
    /// one on, but for a scroll's.
    pub(crate) fn set_rate(&mut self, most: Option<u32>) {
        self.rate = most;
    }

    /// Its state became `state` at `now`, as the configure `serial` said
    /// if one did: a hidden window answers it at once, as nothing is
    /// drawn for it.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    pub(crate) fn state(
        &mut self,
        state: WindowState,
        serial: Option<u32>,
        now: u64,
        presenter: &mut dyn Presenter,
    ) -> Result<(), PlatformError> {
        if let Some(serial) = serial.filter(|_| state.suspended) {
            presenter.configured(self.id, serial)?;
        }
        let was = std::mem::replace(&mut self.state, state);
        if state.resizing && !was.resizing {
            presenter.reserve(self.id, self.timing.screen);
            if let Some(composer) = &mut self.composer {
                composer.flatten();
            }
            self.flat = true;
            self.layers_due = false;
        } else if !state.resizing && was.resizing {
            presenter.reserve(self.id, None);
        }
        if state.suspended && !was.suspended {
            self.hidden_since = Some(now);
        } else if !state.suspended && was.suspended {
            self.hidden_since = None;
            self.hint = None;
            self.loops.pause();
            if std::mem::take(&mut self.trimmed) {
                // Its layers were given back: the show draws flat, and they
                // come again between frames.
                self.flat = true;
                self.pool_filled = false;
            }
        }
        Ok(())
    }

    /// The window server foretold its show: the spare buffer is made now
    /// and filled with the shown frame, so the show draws only what
    /// changed.
    ///
    /// # Errors
    ///
    /// When the window server is gone, or memory cannot be had.
    pub(crate) fn about_to_show(
        &mut self,
        now: u64,
        presenter: &mut dyn Presenter,
        renderer: &Renderer,
        tell: &dyn Fn(Report),
    ) -> Result<(), PlatformError> {
        if !self.state.suspended {
            return Ok(());
        }
        if self.hint.is_some() {
            // The spare is made: the hint only waits longer.
            self.hint = Some(now);
            return Ok(());
        }
        // None when a free buffer of the frame's size is kept already, which
        // the show then draws into.
        let Some(mut canvas) = presenter.spare(self.id)? else { return Ok(()) };
        if canvas.last.is_some() {
            copy_shown(&mut canvas, &FrameWorkers);
        } else if let Some(composer) = &mut self.composer {
            // No shown frame kept to copy: the frame is drawn whole, without layers.
            let (width, height) = composer.size();
            let pixels = Pixels::new(canvas.pixels, width, height, canvas.stride)
                .ok_or_else(|| unfit(width, height))?;
            let all = [PixelRect::sized(width, height)];
            composer.draw(
                renderer,
                &mut pixels.with_order(Order::Bgra),
                &all,
                Mode::Flat,
                &FrameWorkers,
            );
        }
        presenter.caught_up(self.id)?;
        self.hint = Some(now);
        tell(Report::Spare(self.id, true));
        Ok(())
    }

    /// The show foretold will not come: the spare goes.
    pub(crate) fn show_canceled(&mut self, presenter: &mut dyn Presenter, tell: &dyn Fn(Report)) {
        if self.hint.take().is_some() {
            presenter.free_spare(self.id);
            tell(Report::Spare(self.id, false));
        }
    }

    /// The window server let a buffer go.
    pub(crate) fn free(&mut self) {
        self.starved = false;
    }

    /// The frame `number` showed at `time`.
    pub(crate) fn presented(
        &mut self,
        number: u64,
        time: u64,
        refresh: Option<std::time::Duration>,
    ) {
        self.pacing.presented(time, refresh);
        self.timeline(|timeline| {
            if let Some(record) = timeline.presented(number, time) {
                crate::marks::shown(self.id, record, refresh);
            }
        });
        measure!(self.tell_of(number));
    }

    /// The frame `number` never showed.
    pub(crate) fn discarded(&mut self, number: u64) {
        self.timeline(|timeline| {
            if let Some(record) = timeline.discarded(number) {
                crate::marks::shown(self.id, record, None);
            }
        });
        measure!(self.tell_of(number));
    }

    /// Tells the measuring program what became of the frame `number`.
    #[cfg(feature = "measure")]
    fn tell_of(&mut self, number: u64) {
        let record = lock(&self.timelines).get(&self.id).and_then(|timeline| {
            timeline.records().rev().find(|record| record.number == number).copied()
        });
        if let Some(record) = record {
            self.telling.told(self.id.0, &record);
        }
    }

    /// Has the loops that are to leave draw their last frames, and all of
    /// them if the thread is `ending`.
    pub(crate) fn let_loops_go(&mut self, ending: bool, tell: &dyn Fn(Report)) {
        let refresh = Refresh {
            shows: 0,
            pacing: self.pacing,
            #[cfg(feature = "testing")]
            in_test: false,
        };
        let sent = if ending { self.loops.end(&refresh) } else { self.loops.let_go(&refresh) };
        if !sent.is_empty() {
            tell(Report::Sent(self.id, sent));
        }
    }

    /// Plans a frame at the soonest refresh it can make from `now` for a loop
    /// that wants one, where none is planned as soon: one that was told
    /// something while it rested.
    pub(crate) fn heed(&mut self, now: u64) {
        if self.state.suspended || !self.loops.want() {
            return;
        }
        if self.failed.is_some_and(|failed| now < failed + TRIES_AGAIN) {
            return;
        }
        self.failed = None;
        let after = self.loops.after(&self.pacing).max(self.drawn_for);
        let next = self.pacing.render_frame(now, after);
        if !self.moving || self.planned.is_none_or(|(_, shows)| next.1 < shows) {
            (self.moving, self.planned) = (true, Some(next));
        }
    }

    /// When it next needs the render thread after `now`: at once to draw
    /// a frame or make layers, at a motion frame's start, or at a hidden
    /// window's next step; none while it waits for the UI thread or a
    /// free buffer.
    pub(crate) fn due(&self, now: u64) -> Option<u64> {
        if self.state.suspended {
            let trim = (!self.trimmed).then(|| self.hidden_since.map(|since| since + KEPT_HIDDEN));
            let spare = self.hint.map(|hint| hint + SPARE_WAITS);
            return trim.flatten().into_iter().chain(spare).min();
        }
        if self.starved {
            return None;
        }
        if let Some(failed) = self.failed {
            return self.loops.want().then_some(failed + TRIES_AGAIN);
        }
        if self.pending.is_some() {
            return Some(now);
        }
        let between = self.layers_due || (!self.pool_filled && self.composer.is_some());
        if self.moving {
            let start = self.planned.map_or(now, |(start, _)| start);
            // Work between frames goes in the gap when it fits there.
            return Some(if between && self.pacing.room(now, start) { now } else { start });
        }
        if between { Some(now) } else { self.third.map(|needed| needed + THIRD_WAITS) }
    }

    /// Does what is due at `now`: the hidden window's steps, a frame, or
    /// else one layer's pixels.
    ///
    /// # Errors
    ///
    /// When the window server is gone, or memory cannot be had.
    pub(crate) fn work(
        &mut self,
        now: u64,
        presenter: &mut dyn Presenter,
        renderer: &Renderer,
        tell: &dyn Fn(Report),
    ) -> Result<(), PlatformError> {
        if self.state.suspended {
            self.hidden(now, presenter, tell);
            return Ok(());
        }
        if self.starved || self.failed.is_some() {
            return Ok(());
        }
        let motion_due = self.moving && self.planned.is_none_or(|(start, _)| start <= now);
        if self.pending.is_some() || motion_due {
            let drawn = self.draw(now, presenter, renderer, tell);
            if drawn.is_err() {
                self.failed = Some(now);
                (self.moving, self.planned, self.layers_due) = (false, None, false);
            }
            return drawn;
        }
        if self.third.is_some_and(|needed| now >= needed + THIRD_WAITS) {
            self.third = None;
            presenter.free_third(self.id);
            return Ok(());
        }
        let workers: &dyn TileWorkers =
            if self.state.active { &FrameWorkers } else { &CallingThread };
        let Some(composer) = &mut self.composer else { return Ok(()) };
        let began = (self.clock)();
        if self.layers_due {
            self.layers_due = composer.make_next(renderer, workers);
        } else if !self.pool_filled {
            composer.fill_pool();
            self.pool_filled = true;
        }
        self.pacing.pieced((self.clock)().saturating_sub(began));
        Ok(())
    }

    /// The hidden window's steps due at `now`: the spare goes 2 seconds
    /// after the last hint, and all but the shown buffer 30 seconds after
    /// it hid.
    fn hidden(&mut self, now: u64, presenter: &mut dyn Presenter, tell: &dyn Fn(Report)) {
        if self.hint.is_some_and(|hint| now >= hint + SPARE_WAITS) {
            self.hint = None;
            presenter.free_spare(self.id);
            tell(Report::Spare(self.id, false));
        }
        if !self.trimmed && self.hidden_since.is_some_and(|since| now >= since + KEPT_HIDDEN) {
            self.trim(TrimLevel::Hidden, presenter);
        }
    }

    /// Gives memory back as `level` asks: a hidden window all but the
    /// buffer it shows, and one that shows, when memory is low, its spare
    /// buffers and the layers nothing shows of.
    pub(crate) fn trim(&mut self, level: TrimLevel, presenter: &mut dyn Presenter) {
        if self.state.suspended {
            self.trimmed = true;
            self.layers_due = false;
            self.hint = None;
            presenter.trim(self.id);
            self.loops.trim();
            if let Some(composer) = &mut self.composer {
                composer.trim();
            }
        } else if level >= TrimLevel::Low {
            presenter.free_spare(self.id);
            if let Some(composer) = &mut self.composer {
                composer.trim_unseen();
            }
        }
    }

    /// What the window holds in memory, and what [`Window::trim`] would
    /// free of it now.
    pub(crate) fn weigh(&self, presenter: &dyn Presenter) -> Weight {
        let hidden = self.state.suspended;
        let held = presenter.held(self.id);
        let bytes = |bytes: u64| usize::try_from(bytes).unwrap_or(usize::MAX);
        let (layers, unseen) = self
            .composer
            .as_ref()
            .map_or((0, 0), |composer| (composer.bytes(), composer.unseen_bytes()));
        Weight {
            buffers: Cache::of_window(
                bytes(held.bytes),
                hidden.then(|| bytes(held.free + held.picture)),
                bytes(held.free),
            ),
            layers: Cache::of_window(layers, hidden.then_some(layers), unseen),
        }
    }

    /// Draws a frame at `now`: the UI thread's that waits, with every
    /// motion sampled at the refresh it will show at, and commits it.
    fn draw(
        &mut self,
        now: u64,
        presenter: &mut dyn Presenter,
        renderer: &Renderer,
        tell: &dyn Fn(Report),
    ) -> Result<(), PlatformError> {
        let size = match (&self.pending, &self.composer) {
            (Some(frame), _) => frame.size,
            (None, Some(composer)) => composer.size(),
            (None, None) => return Ok(()),
        };
        let began = (self.clock)();
        let _marked = crate::marks::draw(self.id, self.number + 1);
        let held = presenter.held(self.id).buffers;
        let Some(mut canvas) = presenter.canvas(self.id, u32::from(size.0), u32::from(size.1))?
        else {
            self.starved = true;
            return Ok(());
        };
        let frame = self.pending.take();
        let shows = match (&frame, self.planned) {
            (Some(_), _) => self.pacing.drawn_now(now),
            // A motion frame woken a little late is still drawn for its refresh while it can make it.
            (None, Some((_, shows))) if self.pacing.makes(now, shows) => shows,
            (None, _) => self.pacing.render_frame(now, self.after).1,
        };
        self.drawn_for = shows;
        if let Some(frame) = &frame {
            self.scale = frame.scale;
        }
        let scale = self.scale;
        let composer = self.composer.get_or_insert_with(|| {
            let empty = Arc::new(Scene::new(scale));
            let reach = self.timing.screen.map_or(u32::from(size.1), |(_, height)| height);
            Composer::new(size.0, size.1, empty, reach)
        });
        if composer.size() != size {
            composer.resize(size.0, size.1);
        }
        if let Some(frame) = &frame {
            if let Some((scene, damage)) = &frame.base {
                composer.set_base(Arc::clone(scene), damage.as_ref());
            }
            for change in frame.changes.iter().cloned() {
                composer.apply(change, shows);
            }
            self.taken = frame.serial;
            self.loops.framed(frame);
        }
        let refresh = Refresh {
            shows,
            pacing: self.pacing,
            #[cfg(feature = "testing")]
            in_test: false,
        };
        let ran = self.loops.run(&refresh, &mut |live, scene| composer.show_live(live, scene));
        // Told now, as they stand though this frame fails.
        if !ran.sent.is_empty() {
            tell(Report::Sent(self.id, ran.sent));
        }
        let sampled = composer.sample(shows);
        let arrived: Vec<Arrived> = sampled
            .arrived
            .iter()
            .filter_map(|&(layer, property)| {
                let value = composer.value(layer, property)?;
                Some(Arrived { layer, property, value })
            })
            .collect();
        let mut damage = sampled.rects();
        let mut rects: Vec<Rect> = damage.iter().copied().map(platform_rect).collect();
        let configure = frame.as_ref().and_then(|frame| frame.configure);
        let panes = frame.as_ref().map_or(&[][..], |frame| &frame.panes);
        let committed = !damage.is_empty() || configure.is_some() || !panes.is_empty();
        // A frame the UI thread built is recorded though it commits
        // nothing, as one that never shows: the UI thread plans its next
        // frame after this one has shown or never will (`Planner::heard`).
        let recorded = committed || frame.is_some();
        if recorded {
            self.number += 1;
        }
        if committed {
            // What the frame draws itself needs no copy.
            if !canvas.catch_up(&rects) {
                // Nothing kept to copy what is behind from: it is drawn.
                let behind = canvas.behind.rows();
                let (top, bottom) = (i64::from(behind.start), i64::from(behind.end));
                damage.push(PixelRect::spanning(0, top, i64::from(size.0), bottom));
                rects.extend(damage.last().copied().map(platform_rect));
            }
            let mode = if self.flat { Mode::Flat } else { Mode::Layers };
            let workers: &dyn TileWorkers =
                if self.state.active { &FrameWorkers } else { &CallingThread };
            let pixels = Pixels::new(canvas.pixels, size.0, size.1, canvas.stride);
            let drawn = pixels.ok_or_else(|| unfit(size.0, size.1)).map(|pixels| {
                let pixels = &mut pixels.with_order(Order::Bgra);
                composer.draw(renderer, pixels, &damage, mode, workers);
            });
            if damage == [PixelRect::sized(size.0, size.1)] {
                rects.clear();
            } else {
                rects = told(&damage, size).into_iter().map(platform_rect).collect();
            }
            let covers = composer.covers();
            let commit =
                Commit { number: self.number, damage: &rects, configure, scale, covers, panes };
            if let Err(error) = drawn.and_then(|()| presenter.commit(self.id, &commit)) {
                // The composer has what changed; the next frame draws all
                // of it, and answers the configure.
                composer.resize(size.0, size.1);
                self.pending =
                    frame.map(|frame| Frame { base: None, changes: Vec::new(), ..frame });
                return Err(error);
            }
        }
        let took = (self.clock)().saturating_sub(began);
        self.pacing.rendered(took);
        let holds = presenter.held(self.id);
        let made = holds.buffers.saturating_sub(held);
        // With none free the window server has all three.
        if holds.buffers < 3 {
            self.third = None;
        } else if holds.free == 0 || self.third.is_none() {
            self.third = Some(now);
        }
        let pixels: u64 = damage.iter().map(PixelRect::area).sum();
        #[cfg(feature = "preview")]
        {
            let parts: Vec<Rect> = damage.iter().copied().map(platform_rect).collect();
            let whole = u64::from(size.0) * u64::from(size.1);
            self.loops.drawn(self.id, whole, &parts, took / 1000);
        }
        let record = recorded.then(|| Record {
            number: self.number,
            input: frame.as_ref().and_then(|frame| frame.input),
            build: frame.as_ref().map(|frame| frame.built),
            marks: frame.as_ref().is_some_and(|frame| frame.marks),
            render: now,
            commit: now + took,
            predicted: shows,
            presented: None,
            discarded: !committed,
            damage: pixels,
            configured: frame.as_ref().and_then(|frame| frame.configured),
            made: u32::try_from(made).unwrap_or(u32::MAX),
            layers: u32::try_from(composer.made()).unwrap_or(u32::MAX),
        });
        if self.flat && !self.state.resizing {
            // The configure that ends the resize, or the show after a trim,
            // is drawn: layers are made now, between frames.
            self.flat = false;
        }
        self.layers_due = !self.flat && composer.lacking();
        if let Some(record) = record {
            self.timeline(|timeline| timeline.push(record));
            measure!(self.telling.committed(self.id.0, &record));
        }
        self.moving = !sampled.settled || ran.wants;
        // A scroll keeps the display's rate, since lag there is felt, and a
        // loop its own, which is the game's to choose.
        let motions = self.rate.filter(|_| !sampled.scrolls);
        let motions = self.pacing.beat_after(self.drawn_for, motions);
        let loops = self.loops.after(&self.pacing).max(self.drawn_for);
        self.after = match (sampled.settled, ran.wants) {
            (_, false) => motions,
            (true, true) => loops,
            (false, true) => motions.min(loops),
        };
        self.planned = self.moving.then(|| self.pacing.render_frame(now + took, self.after));
        if !arrived.is_empty() {
            tell(Report::Settled { window: self.id, frame: self.taken, arrived });
        }
        if !sampled.wants.is_empty() {
            tell(Report::Wants(self.id, sampled.wants));
        }
        if frame.is_some_and(|frame| frame.tells) {
            tell(Report::Drawn(self.id, self.taken));
        }
        Ok(())
    }

    /// Forgets it: the UI thread closed it.
    pub(crate) fn close(self, presenter: &mut dyn Presenter) {
        presenter.forget(self.id);
    }

    /// The frame that waits to be drawn, as one that never shows.
    fn undrawn(&self) -> Option<Record> {
        let built = self.pending.as_ref().filter(|_| !self.state.suspended)?.built;
        Some(Record {
            number: self.number + 1,
            build: Some(built),
            render: built.1,
            commit: built.1,
            discarded: true,
            ..Record::default()
        })
    }
}

/// It closed, or the app ends. The app's trace has its last frames all the
/// same: the window server has not said yet what became of them, and a slow
/// step right before the end is found by its frame.
impl Drop for Window {
    fn drop(&mut self) {
        let Some(timeline) = lock(&self.timelines).remove(&self.id) else { return };
        for record in timeline.unheard().chain(&self.undrawn()) {
            crate::marks::shown(self.id, record, None);
        }
    }
}

/// The timelines, whole after any panic: each change to one cannot unwind
/// part way.
fn lock(
    timelines: &Timelines,
) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<WindowId, Timeline>> {
    timelines.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The error of a canvas that cannot hold a frame of `width` by `height`.
fn unfit(width: u16, height: u16) -> PlatformError {
    PlatformError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("the canvas does not hold a frame of {width} by {height}"),
    ))
}

/// A rectangle of pixels as the platform's.
fn platform_rect(rect: PixelRect) -> Rect {
    Rect {
        x: u32::from(rect.x),
        y: u32::from(rect.y),
        width: u32::from(rect.width),
        height: u32::from(rect.height),
    }
}

/// The row write for a copy of `bytes` in all. A measuring build may be told
/// from how many KiB on it is to write past the cache.
fn writer(bytes: usize) -> RowWriter {
    match tuned("past", u64::MAX) {
        u64::MAX => RowWriter::for_pass(bytes),
        least if bytes as u64 >= least << 10 => RowWriter::for_pass(usize::MAX),
        _ => RowWriter::for_pass(0),
    }
}

/// Copies every row of the shown frame into `canvas` with the row write,
/// in pieces over `workers`.
fn copy_shown(canvas: &mut Canvas<'_>, workers: &dyn TileWorkers) {
    let Some(last) = canvas.last else { return };
    let piece = canvas.stride * COPY_ROWS;
    if piece == 0 {
        return;
    }
    let bytes = canvas.pixels.len().min(last.len());
    let pieces: Vec<Mutex<(&mut [u8], &[u8])>> = canvas.pixels[..bytes]
        .chunks_mut(piece)
        .zip(last[..bytes].chunks(piece))
        .map(Mutex::new)
        .collect();
    workers.run(pieces.len(), &|at| {
        let mut piece = pieces[at].lock().unwrap_or_else(PoisonError::into_inner);
        let (to, from) = &mut *piece;
        // One writer for each piece's thread, sized by the whole copy, so a
        // copy past the cache streams on every thread alike.
        writer(bytes).write(to, from);
    });
    canvas.behind = Stale::default();
    measure!(crate::measure::copied(bytes));
}
