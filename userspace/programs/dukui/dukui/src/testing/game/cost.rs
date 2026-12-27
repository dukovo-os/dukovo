// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame of a game costs: the time it takes to step and to draw, and
//! how much of the view is drawn again.
//!
//! Each frame is drawn as a window draws it, only where it differs from the
//! one before: once on the test's own thread, for a time that other programs
//! don't change, and once on the threads that draw a window. A frame that
//! costs more than it should mostly draws more than it should: look at
//! [`FrameCost::redrawn`] first.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui_render::compose::{Composer, Mode};
use dukui_render::live::LiveScene;
use dukui_render::scene::Scene;
use dukui_render::tiles::{CallingThread, Order, PixelRect, Pixels, Renderer, TileWorkers};

use crate::layout::{Point, Rect, Size};
use crate::render::{FrameWorkers, Painter};

/// What a frame of a game's loop cost: [`FrameReport::costs`] has it once
/// [`TestFrame::measure`] was called.
///
/// [`FrameReport::costs`]: super::FrameReport::costs
/// [`TestFrame::measure`]: super::TestFrame::measure
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameCost {
    time: Duration,
    window_time: Duration,
    redrawn: f64,
}

impl FrameCost {
    /// That of a frame which took so many milliseconds and drew that share.
    #[cfg(test)]
    pub(super) fn of_a_test(millis: u32, redrawn: f64) -> FrameCost {
        let time = Duration::from_millis(millis.into());
        FrameCost { time, window_time: time, redrawn }
    }

    /// How long one thread works to step the loop and to draw its picture.
    /// It is the thread's own time, so other programs that run at the moment
    /// don't change it. A debug build takes many times as long as a release
    /// build.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }

    /// How long the same takes from its start to its end on the threads that
    /// draw a window, which share a large picture among them. This is what
    /// must be over before the display's next refresh, on a computer that
    /// does nothing else.
    #[must_use]
    pub fn window_time(&self) -> Duration {
        self.window_time
    }

    /// The share of the view's pixels that it drew again, from 0 to 1. It is
    /// the same on every computer, so a test can hold a game to it.
    #[must_use]
    pub fn redrawn(&self) -> f64 {
        self.redrawn
    }
}

/// The costs of many frames, to be printed or asked for the worst of them.
///
/// ```
/// # use std::time::Duration;
/// # use dukui::gpu::*;
/// # use dukui::prelude::*;
/// use dukui::testing::{FrameCosts, TestFrame};
///
/// # #[derive(Commands)]
/// # enum Play {}
/// # struct Runner(f64);
/// # impl CanvasContent for Runner {
/// #     type Input = ();
/// #     type Command = Play;
/// #     fn new(_: &()) -> Runner { Runner(0.0) }
/// #     fn update(&mut self, _: &()) -> Redraw { Redraw::No }
/// #     fn render(&mut self, frame: &mut RenderFrame<Play>, painter: &mut Painter) -> Next {
/// #         self.0 += 4.0;
/// #         painter.fill(&Circle::new(Point::new(self.0, 90.0), 8.0), Color::hex("#F2C14E"));
/// #         Next::Frame
/// #     }
/// # }
/// let mut game = TestFrame::<Runner>::new(&());
/// game.measure();
/// game.frame([], Duration::from_millis(16));
/// let costs: FrameCosts = game.frames(20, []).costs().iter().copied().collect();
/// assert!(costs.redrawn(0.99) < 0.01, "{costs}");
/// ```
#[derive(Clone, Debug, Default)]
pub struct FrameCosts {
    costs: Vec<FrameCost>,
}

impl FrameCosts {
    /// The [`FrameCost::time`] that `share` of the frames stay within: 0.5
    /// for the one in the middle, 0.99 for all but one of a hundred.
    #[must_use]
    pub fn time(&self, share: f64) -> Duration {
        self.within(share, FrameCost::time).unwrap_or_default()
    }

    /// The [`FrameCost::window_time`] that `share` of the frames stay within.
    #[must_use]
    pub fn window_time(&self, share: f64) -> Duration {
        self.within(share, FrameCost::window_time).unwrap_or_default()
    }

    /// The [`FrameCost::redrawn`] that `share` of the frames stay within.
    #[must_use]
    pub fn redrawn(&self, share: f64) -> f64 {
        self.within(share, FrameCost::redrawn).unwrap_or_default()
    }

    /// The least `of` them that `share` of the frames don't pass.
    fn within<T: PartialOrd>(&self, share: f64, of: impl Fn(&FrameCost) -> T) -> Option<T> {
        let mut all: Vec<T> = self.costs.iter().map(of).collect();
        all.sort_by(|one, other| one.partial_cmp(other).unwrap_or(std::cmp::Ordering::Equal));
        // From 0 to the length, so the cast is exact but for its fraction.
        #[expect(clippy::cast_possible_truncation, reason = "held within the length")]
        #[expect(clippy::cast_sign_loss, reason = "held above 0")]
        let place = (share.clamp(0.0, 1.0) * all.len() as f64).ceil() as usize;
        all.into_iter().nth(place.saturating_sub(1))
    }
}

impl Extend<FrameCost> for FrameCosts {
    fn extend<I: IntoIterator<Item = FrameCost>>(&mut self, costs: I) {
        self.costs.extend(costs);
    }
}

impl FromIterator<FrameCost> for FrameCosts {
    fn from_iter<I: IntoIterator<Item = FrameCost>>(costs: I) -> FrameCosts {
        FrameCosts { costs: costs.into_iter().collect() }
    }
}

/// The frame in the middle, 99 of 100 and the worst, in a line for a table.
impl fmt::Display for FrameCosts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [middle, most, worst] = [0.5, 0.99, 1.0];
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        write!(
            formatter,
            "{:.2} | {:.2} | {:.2} ms, in a window {:.2} | {:.2} | {:.2} ms, \
             redrawn {:.1} | {:.1} | {:.1}%",
            ms(self.time(middle)),
            ms(self.time(most)),
            ms(self.time(worst)),
            ms(self.window_time(middle)),
            ms(self.window_time(most)),
            ms(self.window_time(worst)),
            self.redrawn(middle) * 100.0,
            self.redrawn(most) * 100.0,
            self.redrawn(worst) * 100.0,
        )
    }
}

/// How long the calling thread has worked, or the time where the system
/// doesn't tell that.
fn worked() -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    crate::pool::thread_cpu().unwrap_or_else(|| START.get_or_init(Instant::now).elapsed())
}

/// When something began, on both clocks.
#[derive(Clone, Copy)]
pub(super) struct Began {
    worked: Duration,
    at: Instant,
}

impl Began {
    pub(super) fn now() -> Began {
        Began { worked: worked(), at: Instant::now() }
    }

    /// How long the thread has worked since, and how long that is ago.
    pub(super) fn took(&self) -> (Duration, Duration) {
        (worked().saturating_sub(self.worked), self.at.elapsed())
    }
}

/// The pixels of a window that the view fills, which its frames are drawn
/// into.
pub(super) struct Pane {
    size: (u16, u16),
    live: LiveScene,
    composer: Composer,
    renderer: Renderer,
    pixels: Vec<u8>,
}

impl Pane {
    /// One for a view of `size` logical pixels at `scale`.
    pub(super) fn new(size: Size, scale: f64) -> Pane {
        let live = LiveScene::new(scale);
        let mut base = Scene::new(scale);
        let view = Rect::new(Point::new(0.0, 0.0), size);
        Painter::new(&mut base, view).live(&live, view);
        // Held to what a window may measure, so the casts are exact.
        #[expect(clippy::cast_possible_truncation, reason = "held far inside u16's range")]
        #[expect(clippy::cast_sign_loss, reason = "held above 0")]
        let whole = |length: f64| (length * scale).ceil().clamp(1.0, 16_384.0) as u16;
        let (width, height) = (whole(size.width), whole(size.height));
        Pane {
            size: (width, height),
            live,
            composer: Composer::new(width, height, Arc::new(base), height.into()),
            renderer: Renderer::new(),
            pixels: vec![0; usize::from(width) * usize::from(height) * 4],
        }
    }

    /// Draws `scene`, which the loop took so long to make as `ran` says on
    /// both clocks, where it differs from the one before.
    pub(super) fn draw(&mut self, scene: &Arc<Scene>, ran: (Duration, Duration)) -> FrameCost {
        let found = Began::now();
        self.composer.show_live(&self.live, Arc::clone(scene));
        let damage = self.composer.sample(0).rects();
        let found = found.took();
        let alone = self.fill(&damage, &CallingThread);
        let shared = self.fill(&damage, &FrameWorkers);
        let redrawn: u64 = damage.iter().map(PixelRect::area).sum();
        let whole = f64::from(self.size.0) * f64::from(self.size.1);
        FrameCost {
            time: ran.0 + found.0 + alone.0,
            window_time: ran.1 + found.1 + shared.1,
            redrawn: redrawn as f64 / whole,
        }
    }

    /// Draws the pixels of `damage` on `workers`.
    fn fill(&mut self, damage: &[PixelRect], workers: &dyn TileWorkers) -> (Duration, Duration) {
        let began = Began::now();
        let (width, height) = self.size;
        let pixels = Pixels::new(&mut self.pixels, width, height, usize::from(width) * 4);
        if let Some(pixels) = pixels {
            let mut pixels = pixels.with_order(Order::Bgra);
            self.composer.draw(&self.renderer, &mut pixels, damage, Mode::Layers, workers);
        }
        began.took()
    }
}
