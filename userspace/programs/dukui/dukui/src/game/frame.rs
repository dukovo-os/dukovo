// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame of a game's loop, as `render` gets it: the input since the last
//! one, the time it shows at, the view's size, and the way back to the
//! component.

use std::sync::Arc;
use std::time::Duration;

use super::pointer_lock::PointerLock;
use super::theme::GameTheme;
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::style::Color;
use crate::time::FrameTime;
use crate::widget::{KeyEvent, KeyPhase, KeySet, PointerEvent, ScrollDelta, TextLayout};
use crate::{Text, TextStyle};

/// One thing that happened to a game's view while it had the focus.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[expect(
    clippy::large_enum_variant,
    reason = "a pointer's moves are most of the events, and a box would allocate for each"
)]
pub enum InputEvent {
    /// A key went down, repeated or went up, by its place.
    Key(KeyEvent),
    /// The mouse, a pen or a finger did something, with its place in the
    /// view. A press or a finger that began in the view goes on to it
    /// outside it.
    Pointer(PointerEvent),
    /// A wheel or a touchpad scrolled over the view.
    Scroll(ScrollDelta),
    /// The view got the keyboard.
    FocusGained,
    /// The view lost the keyboard: the person went to another window or
    /// another control, or a dialog opened over it. Each key held was
    /// canceled before this, and a game pauses.
    FocusLost,
    /// This is the loop's last frame: its view goes, or its window closes,
    /// or the app ends or starts again. No time passes in it and nobody sees
    /// it. What the loop sends in it still reaches the component, before the
    /// window's components end and before stored models are written, so a
    /// game sends its world here and comes back to it another day.
    ///
    /// Frames come after it only when the person calls a sign-out off.
    Leaving,
}

impl InputEvent {
    /// When it happened, on the clock that [`RenderFrame::shown_at`] reads;
    /// none for a change of the focus and for the end, which no device
    /// reports.
    #[must_use]
    pub fn time(&self) -> Option<FrameTime> {
        let since = match self {
            InputEvent::Key(key) => key.time(),
            InputEvent::Pointer(pointer) => Duration::from_micros(pointer.time()),
            InputEvent::Scroll(scroll) => scroll.time(),
            InputEvent::FocusGained | InputEvent::FocusLost | InputEvent::Leaving => return None,
        };
        Some(FrameTime::at(0) + since)
    }

    /// Changes `keys`, those held before it, to those held after it.
    pub(crate) fn hold(&self, keys: &mut KeySet) {
        match self {
            InputEvent::Key(key) => match key.phase() {
                KeyPhase::Down | KeyPhase::Repeat => keys.press(key.code()),
                KeyPhase::Up | KeyPhase::Cancel => keys.release(key.code()),
            },
            InputEvent::FocusLost => *keys = KeySet::default(),
            _ => {}
        }
    }

    /// Changes `keys`, those held after it, to those held before it. The loss
    /// of the focus changes none: a cancel for each key held comes before it.
    pub(super) fn undo(&self, keys: &mut KeySet) {
        if let InputEvent::Key(key) = self {
            match key.phase() {
                KeyPhase::Down => keys.release(key.code()),
                KeyPhase::Repeat | KeyPhase::Up | KeyPhase::Cancel => keys.press(key.code()),
            }
        }
    }

    /// It, as if it happened at `time`: a test's clock is another than the
    /// one its events are stamped by.
    #[cfg(feature = "testing")]
    pub(crate) fn stamped(self, time: Duration) -> InputEvent {
        match self {
            InputEvent::Key(key) => InputEvent::Key(key.stamped(time)),
            InputEvent::Pointer(pointer) => InputEvent::Pointer(pointer.stamped(time)),
            InputEvent::Scroll(scroll) => InputEvent::Scroll(scroll.stamped(time)),
            event => event,
        }
    }

    /// The same event at what `time` makes of its time, both in nanoseconds
    /// on a clock of the frames.
    #[cfg(feature = "preview")]
    pub(crate) fn timed(self, time: impl FnOnce(u64) -> u64) -> InputEvent {
        let Some(at) = self.time() else { return self };
        let at = u64::try_from((at - FrameTime::at(0)).as_nanos()).unwrap_or(u64::MAX);
        self.stamped(Duration::from_nanos(time(at)))
    }
}

/// What happened to a game's view since the loop's last frame.
///
/// It borrows nothing of the frame, so a loop reads the events and sends
/// commands for them as it goes.
#[derive(Clone, Debug, Default)]
pub struct FrameInput {
    events: Arc<[InputEvent]>,
    keys: Arc<KeySet>,
    lock: PointerLock,
}

impl FrameInput {
    /// `events`, in order, after which `keys` are held and the pointer is
    /// `lock`.
    pub(crate) fn new(events: Vec<InputEvent>, keys: KeySet, lock: PointerLock) -> FrameInput {
        FrameInput { events: events.into(), keys: Arc::new(keys), lock }
    }

    /// The events, in the order they happened.
    #[must_use]
    pub fn events(&self) -> &[InputEvent] {
        &self.events
    }

    /// The keys held at the end of them, by their places: what a loop
    /// steers by that needs no events. A key pressed and let go between two
    /// frames is in the events alone.
    #[must_use]
    pub fn keys_down(&self) -> &KeySet {
        &self.keys
    }

    /// Whether the pointer is held for the view at the end of them, which
    /// says what a move of the mouse means: how far it went, or where it is.
    #[must_use]
    pub fn pointer_lock(&self) -> PointerLock {
        self.lock
    }
}

/// When a frame shows, and the view it is of.
#[derive(Clone, Debug)]
pub(crate) struct Moment {
    /// When it shows, on the frames' clock.
    pub(crate) shown_at: FrameTime,
    /// When its input was taken.
    pub(crate) taken_at: FrameTime,
    /// How long after the frame before it that is.
    pub(crate) since_last: Duration,
    /// For how long the loop's frames have come late.
    pub(crate) late_for: Duration,
    /// The view's size in logical pixels.
    pub(crate) size: Size,
    /// The device pixels a logical pixel.
    pub(crate) scale: f64,
    /// The theme around it.
    pub(crate) theme: GameTheme,
}

/// One frame of a game's loop. `C` is the loop's command group.
#[derive(Debug)]
pub struct RenderFrame<C> {
    input: FrameInput,
    moment: Moment,
    sends: Vec<C>,
}

impl<C> RenderFrame<C> {
    pub(crate) fn new(input: FrameInput, moment: Moment) -> RenderFrame<C> {
        RenderFrame { input, moment, sends: Vec::new() }
    }

    /// What it sent, in order.
    pub(crate) fn into_sends(self) -> Vec<C> {
        self.sends
    }

    /// What happened to the view since the last frame. It is the frame's own
    /// copy, which costs nothing to take.
    #[must_use]
    pub fn input(&self) -> FrameInput {
        self.input.clone()
    }

    /// When this frame will be on the screen, which what moves is drawn for,
    /// so that it moves evenly at any refresh rate.
    #[must_use]
    pub fn shown_at(&self) -> FrameTime {
        self.moment.shown_at
    }

    /// When its input was taken, for the steps that share it out.
    pub(crate) fn taken_at(&self) -> FrameTime {
        self.moment.taken_at
    }

    /// How long after the frame before that is: how far to step the world.
    /// [`FixedStep`](crate::gpu::FixedStep) makes steps of one length of it.
    /// For the first frame, and the first after a rest or while the window
    /// could not be seen, it is one frame's time.
    #[must_use]
    pub fn since_last(&self) -> Duration {
        self.moment.since_last
    }

    /// For how long the loop's frames have come late, each a refresh or more
    /// after it was due: the time that those took which were late, less that
    /// of those which were not. It grows as long as most of the time goes to
    /// late frames, and is zero in a game whose frames come when they should,
    /// whatever its rate.
    ///
    /// A game whose world moves in steps of one length plays the same then,
    /// but no longer looks smooth. After a few seconds of it a game leaves out
    /// what it can do without, and says so.
    #[must_use]
    pub fn late_for(&self) -> Duration {
        self.moment.late_for
    }

    /// The view's size in logical pixels: what the painter draws within.
    #[must_use]
    pub fn size(&self) -> Size {
        self.moment.size
    }

    /// The device pixels a logical pixel is.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.moment.scale
    }

    /// The theme around the view, for what the loop draws in the theme's
    /// colors: `frame.theme().color(Token::Text)`. It is the frame's own copy,
    /// which costs nothing to take. A loop that rests draws again when it
    /// changes.
    #[must_use]
    pub fn theme(&self) -> GameTheme {
        self.moment.theme.clone()
    }

    /// What `text`, such as a `t!(..)`, says in the person's language, with
    /// numbers as they write them: for what a loop knows before its component
    /// does, such as the points that rise from what was hit.
    ///
    /// ```no_run
    /// # use dukui::gpu::RenderFrame;
    /// # use dukui::prelude::*;
    /// # fn hit<C>(frame: &RenderFrame<C>, points: u32) -> String {
    /// frame.words(&format::number(points))
    /// # }
    /// ```
    ///
    /// The first call after the person took another language reads the app's
    /// messages in it, which can take a millisecond or two.
    #[must_use]
    pub fn words(&self, text: &Text) -> String {
        self.moment.theme.words(text)
    }

    /// `text` laid out in `style` in the app's fonts, wrapped at `width` when
    /// there is one: measured before it is drawn, so that it can be centered.
    ///
    /// Text laid out before is found again, so a loop asks for it in each
    /// frame. [`words`](RenderFrame::words) gives the person's words for a
    /// message.
    #[must_use]
    pub fn layout_text(&self, text: &str, style: &TextStyle, width: Option<f64>) -> TextLayout {
        self.moment.theme.layout_text(text, style, width, self.moment.scale)
    }

    /// Draws `layout` with its top left corner at `at`, in `color`.
    pub fn draw_text(
        &self,
        painter: &mut Painter<'_>,
        layout: &TextLayout,
        at: Point,
        color: Color,
    ) {
        layout.paint(painter, at, color);
    }

    /// Lays out `text` on one line in `style` and draws it with its top left
    /// corner at `at`, in `color`.
    pub fn text(
        &self,
        painter: &mut Painter<'_>,
        text: &str,
        style: &TextStyle,
        at: Point,
        color: Color,
    ) {
        self.layout_text(text, style, None).paint(painter, at, color);
    }

    /// Sends `command` to the component. Those of one frame arrive together
    /// in its `run`, in order, once the frame is drawn, and the loop doesn't
    /// wait for them.
    pub fn send(&mut self, command: C) {
        self.sends.push(command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::KeyCode;

    #[test]
    fn a_key_is_held_from_its_press_to_its_release_or_the_loss_of_the_focus() {
        let mut keys = KeySet::default();
        for (event, held) in [
            (InputEvent::key_down(KeyCode::KeyW), vec![KeyCode::KeyW]),
            (InputEvent::key_down(KeyCode::Space), vec![KeyCode::KeyW, KeyCode::Space]),
            (InputEvent::key_up(KeyCode::KeyW), vec![KeyCode::Space]),
            (InputEvent::FocusGained, vec![KeyCode::Space]),
            (InputEvent::FocusLost, vec![]),
        ] {
            event.hold(&mut keys);
            assert!(held.iter().all(|key| keys.contains(*key)), "{event:?}");
            assert_eq!(keys.iter().count(), held.len(), "{event:?}");
        }
    }

    #[test]
    fn an_event_s_time_is_on_the_frames_clock() {
        let time = Duration::from_millis(40);
        let event = InputEvent::key_down(KeyCode::KeyW).stamped(time);
        assert_eq!(event.time(), Some(FrameTime::at(40_000_000)));
        assert_eq!(InputEvent::FocusLost.stamped(time).time(), None);
    }
}
