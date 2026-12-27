// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's loop tested by itself, with no window: a test gives it each
//! frame's events and time, and reads what it sent and drew.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::Look;
use dukui_render::backdrop::Backdrops;
use dukui_render::golden;
use dukui_render::kept::Kind;
use dukui_render::scene::Scene;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::cost::{Began, FrameCost, Pane};
use super::key_at;
use crate::game::frame::Moment;
use crate::game::replay::{Next as Written, Reader, Seen};
use crate::gpu::{
    CanvasContent, FrameInput, GameTheme, InputEvent, Next, PointerLock, Redraw, RenderFrame,
};
use crate::layout::{Point, Rect, Size, Vector};
use crate::render::Painter;
use crate::style::Scheme;
use crate::testing::app::REFRESH;
use crate::testing::pictures::{THREADS, golden};
use crate::testing::{Direction, KeyboardLayout};
use crate::time::FrameTime;
use crate::widget::{
    KeyCode, KeyEvent, KeySet, PointerButton, PointerEvent, PointerId, PointerKind, PointerPhase,
    PointerSample,
};

/// How large the loop's view is until the test says, as a test's window is.
const SIZE: Size = Size::new(640.0, 480.0);

/// A game's loop `R`, which a test drives a frame at a time.
///
/// ```
/// use std::time::Duration;
///
/// use dukui::gpu::*;
/// use dukui::prelude::*;
/// use dukui::testing::TestFrame;
///
/// #[derive(Commands)]
/// enum Play {
///     #[command(internal)]
///     Jumped,
/// }
///
/// struct Runner;
///
/// impl CanvasContent for Runner {
///     type Input = ();
///     type Command = Play;
///     fn new(_: &()) -> Runner { Runner }
///     fn update(&mut self, _: &()) -> Redraw { Redraw::No }
///     fn render(&mut self, frame: &mut RenderFrame<Play>, _: &mut Painter) -> Next {
///         if frame.input().keys_down().contains(KeyCode::Space) {
///             frame.send(Play::Jumped);
///         }
///         Next::Frame
///     }
/// }
///
/// let mut game = TestFrame::<Runner>::new(&());
/// let frame = game.frame([InputEvent::key_down(KeyCode::Space)], Duration::from_millis(16));
/// assert_eq!(frame.sends(), [Play::Jumped]);
/// ```
pub struct TestFrame<R: CanvasContent> {
    content: R,
    backdrops: Backdrops,
    keys: KeySet,
    size: Size,
    look: Look,
    direction: Direction,
    theme: GameTheme,
    lock: PointerLock,
    scale: f64,
    /// The file it is played from, if it is.
    played: Option<Reader>,
    /// What each frame is drawn into and measured with, if it is, once the
    /// first is drawn.
    pane: Option<Option<Pane>>,
    /// When the last frame showed.
    shown_at: FrameTime,
    late_for: Duration,
}

impl<R: CanvasContent> TestFrame<R> {
    /// The loop made from `input`, before its first frame, with the focus and
    /// in a view of 640 by 480.
    #[must_use]
    pub fn new(input: &R::Input) -> TestFrame<R> {
        let look = Look::default();
        TestFrame {
            content: R::new(input),
            backdrops: Backdrops::default(),
            keys: KeySet::default(),
            size: SIZE,
            theme: GameTheme::for_tests(&look),
            look,
            direction: Direction::LeftToRight,
            lock: PointerLock::Free,
            scale: 1.0,
            played: None,
            pane: None,
            shown_at: FrameTime::at(0),
            late_for: Duration::ZERO,
        }
    }

    /// Has the view be `size`, in logical pixels, from the next frame on.
    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.pane = self.pane.take().map(|_| None);
    }

    /// Has the view be on a display with `scale` pixels to a logical one from
    /// the next frame on, as [`RenderFrame::scale`] says; it is 1 until then.
    /// What a game puts between two pixels shows at 1.25, and a frame has
    /// four times the pixels at 2.
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
        self.pane = self.pane.take().map(|_| None);
    }

    /// Has each frame from the next one on be drawn as a window draws it and
    /// measured: [`FrameReport::costs`] says what it took. The first one, and
    /// the first of another size or scale, draws all of the view.
    pub fn measure(&mut self) {
        self.pane = Some(None);
    }

    /// Has the frames from the next one on come as if they had been late for
    /// `time` ([`RenderFrame::late_for`]), which a test's never are, however
    /// far apart it has them.
    pub fn set_late_for(&mut self, time: Duration) {
        self.late_for = time;
    }

    /// Has the view show in `scheme` from the next frame on.
    pub fn set_scheme(&mut self, scheme: Scheme) {
        self.look.scheme = scheme;
        self.show_look();
    }

    /// Has the person reduce motion from the next frame on, or not.
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.look.reduce_motion = reduce;
        self.show_look();
    }

    /// Has the text around the view run in `direction` from the next frame
    /// on.
    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
        self.show_look();
    }

    fn show_look(&mut self) {
        self.theme = GameTheme::for_tests(&self.look).running(self.direction);
    }

    /// Has the pointer be `lock` for the view from the next frame on. While
    /// it is held, a test moves the mouse with
    /// [`InputEvent::pointer_moved_by`].
    pub fn set_pointer_lock(&mut self, lock: PointerLock) {
        self.lock = lock;
    }

    /// Gives the loop `input`, as another view does.
    pub fn update(&mut self, input: &R::Input) -> Redraw {
        self.content.update(input)
    }

    /// The loop, to read its world.
    #[must_use]
    pub fn content(&self) -> &R {
        &self.content
    }

    /// Runs a frame that shows `after` the last one, or after the start, with
    /// `events` between the two: each at the time [`InputEvent::after`] gives
    /// it, and at the last frame's without. A key pressed is held in every
    /// frame until its release.
    pub fn frame(
        &mut self,
        events: impl IntoIterator<Item = InputEvent>,
        after: Duration,
    ) -> FrameReport<R::Command> {
        let since = self.shown_at - FrameTime::at(0);
        let events = events.into_iter().map(|event| {
            event.hold(&mut self.keys);
            let at = event.time().map_or(Duration::ZERO, |time| time - FrameTime::at(0));
            let mut event = event.holding(&self.keys).stamped(since + at.min(after));
            if let InputEvent::Pointer(pointer) = &mut event {
                pointer.is_for(self.size, self.direction);
            }
            event
        });
        let events: Vec<InputEvent> = events.collect();
        self.shown_at = self.shown_at + after;
        let moment = Moment {
            shown_at: self.shown_at,
            taken_at: self.shown_at,
            since_last: after,
            late_for: self.late_for,
            size: self.size,
            scale: self.scale,
            theme: self.theme.clone(),
        };
        self.draw(events, moment)
    }

    /// Has the loop draw the frame of `events` at `moment`.
    fn draw(&mut self, events: Vec<InputEvent>, moment: Moment) -> FrameReport<R::Command> {
        let scale = moment.scale;
        let mut scene = Scene::in_gray(scale);
        let visible = Rect::new(Point::new(0.0, 0.0), self.size);
        let mut painter = Painter::new(&mut scene, visible).keeping(&mut self.backdrops);
        let input = FrameInput::new(events, self.keys.clone(), self.lock);
        let mut frame = RenderFrame::new(input, moment);
        let began = Began::now();
        let next = self.content.render(&mut frame, &mut painter);
        let ran = began.took();
        let scene = Arc::new(scene);
        let pane = self.pane.as_mut();
        let pane = pane.map(|pane| pane.get_or_insert_with(|| Pane::new(self.size, scale)));
        let costs = pane.map(|pane| pane.draw(&scene, ran)).into_iter().collect();
        FrameReport { sends: frame.into_sends(), next, scene, size: self.size, costs }
    }

    /// The loop of a game that was written down in `file` as it was played
    /// ([`GameCanvas::recorded`](crate::GameCanvas::recorded)), before its
    /// first frame. [`TestFrame::replay_frame`] plays it on.
    ///
    /// ```no_run
    /// # use dukui::gpu::*;
    /// # use dukui::prelude::*;
    /// # use dukui::testing::TestFrame;
    /// # #[derive(Commands)]
    /// # enum Play {}
    /// # struct Field;
    /// # impl Field {
    /// #     fn ball_is_in_a_wall(&self) -> bool { false }
    /// # }
    /// # impl CanvasContent for Field {
    /// #     type Input = u64;
    /// #     type Command = Play;
    /// #     fn new(_: &u64) -> Field { Field }
    /// #     fn update(&mut self, _: &u64) -> Redraw { Redraw::Yes }
    /// #     fn render(&mut self, _: &mut RenderFrame<Play>, _: &mut Painter) -> Next { Next::Idle }
    /// # }
    /// let mut game = TestFrame::<Field>::replay("tests/plays/fast-corner.jsonl");
    /// while game.replay_frame().is_some() {
    ///     assert!(!game.content().ball_is_in_a_wall());
    /// }
    /// ```
    ///
    /// Each frame has the size, the scale and the times that it had, so the
    /// loop does in it what it did. Its text is in the fonts of a test, and a
    /// key types what it does on a keyboard for the United States.
    ///
    /// # Panics
    ///
    /// When `file` can't be read, or is of another loop or another input.
    #[must_use]
    pub fn replay(file: impl AsRef<Path>) -> TestFrame<R>
    where
        R::Input: DeserializeOwned,
    {
        let file = file.as_ref();
        let (played, input) = Reader::open(file, std::any::type_name::<R>())
            .unwrap_or_else(|why| panic!("{} can't be played: {why}", file.display()));
        TestFrame { played: Some(played), ..TestFrame::new(&input_of::<R>(input)) }
    }

    /// Plays the next frame of the game that [`TestFrame::replay`] took up,
    /// with the input the view gave before it. None once all of it was
    /// played: from there a test goes on with [`TestFrame::frame`].
    pub fn replay_frame(&mut self) -> Option<FrameReport<R::Command>>
    where
        R::Input: DeserializeOwned,
    {
        loop {
            match self.played.as_mut()?.next()? {
                Written::Input(input) => {
                    self.content.update(&input_of::<R>(input));
                }
                Written::View(Seen { size, scale, look, direction, lock }) => {
                    self.resize(size);
                    self.set_scale(scale);
                    self.lock = lock;
                    (self.look, self.direction) = (look, direction);
                    self.show_look();
                }
                Written::Frame(shown_at, taken_at, since_last, events) => {
                    self.keys = self.played.as_ref()?.keys.clone();
                    self.shown_at = shown_at;
                    let theme = self.theme.clone();
                    let (size, scale, late_for) = (self.size, self.scale, self.late_for);
                    let moment =
                        Moment { shown_at, taken_at, since_last, late_for, size, scale, theme };
                    return Some(self.draw(events, moment));
                }
            }
        }
    }

    /// Runs `count` frames of a 60 Hz screen, or none, `events` before the
    /// first. What they sent and cost is reported together, with the last
    /// one's picture.
    ///
    /// # Panics
    ///
    /// When `count` is 0.
    pub fn frames(
        &mut self,
        count: usize,
        events: impl IntoIterator<Item = InputEvent>,
    ) -> FrameReport<R::Command> {
        assert!(count > 0, "a report is of one frame or more");
        let refresh = Duration::from_nanos(REFRESH);
        let mut report = self.frame(events, refresh);
        for _ in 1..count {
            let mut next = self.frame([], refresh);
            report.sends.append(&mut next.sends);
            report.costs.append(&mut next.costs);
            report = FrameReport { sends: report.sends, costs: report.costs, ..next };
        }
        report
    }
}

/// An input of the loop `R` that was written down.
fn input_of<R: CanvasContent>(input: Value) -> R::Input
where
    R::Input: DeserializeOwned,
{
    serde_json::from_value(input)
        .unwrap_or_else(|why| panic!("the input is another than the game had: {why}"))
}

/// What a loop did in a frame, or in several.
#[derive(Debug)]
pub struct FrameReport<C> {
    sends: Vec<C>,
    next: Next,
    scene: Arc<Scene>,
    size: Size,
    costs: Vec<FrameCost>,
}

impl<C> FrameReport<C> {
    /// The commands it sent, in order.
    #[must_use]
    pub fn sends(&self) -> &[C] {
        &self.sends
    }

    /// Whether it asked for another frame.
    #[must_use]
    pub fn next(&self) -> Next {
        self.next
    }

    /// What each frame cost, in order; nothing unless [`TestFrame::measure`]
    /// was called before.
    #[must_use]
    pub fn costs(&self) -> &[FrameCost] {
        &self.costs
    }

    /// Compares what it drew, on nothing, with `tests/golden/<name>.png`.
    ///
    /// # Panics
    ///
    /// When it drew other pixels than the image, naming both files;
    /// `DUKUI_BLESS=1` writes the image instead.
    pub fn snapshot(&self, name: &str) {
        let mut golden = golden(Kind::Golden);
        golden.check_with(name, THREADS, |renderer, workers| {
            golden::draw(&self.scene, self.size.width, self.size.height, renderer, workers)
        });
        golden.finish();
    }
}

/// The events a test gives a loop. Each is at the time of the frame before,
/// unless [`InputEvent::after`] says when.
impl InputEvent {
    /// The key at `code` went down.
    #[must_use]
    pub fn key_down(code: KeyCode) -> InputEvent {
        let key = key_at(code, KeyboardLayout::Us);
        InputEvent::Key(KeyEvent::new(&key, KeySet::default()))
    }

    /// The key at `code` went up.
    #[must_use]
    pub fn key_up(code: KeyCode) -> InputEvent {
        let key = key_at(code, KeyboardLayout::Us);
        let key = dukui_platform::KeyEvent { pressed: false, ..key };
        InputEvent::Key(KeyEvent::new(&key, KeySet::default()))
    }

    /// The mouse moved to `at` in the view.
    #[must_use]
    pub fn pointer_moved(at: Point) -> InputEvent {
        let moved = pointer(PointerPhase::Move, at);
        let sample = PointerSample::new(at, moved.time());
        InputEvent::Pointer(moved.with_samples(vec![sample], Vec::new()))
    }

    /// The mouse went `by` while the view holds the pointer
    /// ([`TestFrame::set_pointer_lock`]): right and down.
    #[must_use]
    pub fn pointer_moved_by(by: Vector) -> InputEvent {
        let held = pointer(PointerPhase::Move, Point::new(0.0, 0.0));
        let sample = PointerSample::new(held.position(), held.time()).moved(by);
        InputEvent::Pointer(held.with_movement(by, by).with_samples(vec![sample], Vec::new()))
    }

    /// The mouse's primary button went down at `at` in the view.
    #[must_use]
    pub fn pointer_down(at: Point) -> InputEvent {
        let held = [PointerButton::Primary];
        let pointer = pointer(PointerPhase::Down, at).of_button(PointerButton::Primary, &held);
        InputEvent::Pointer(pointer)
    }

    /// Another button of the mouse than the primary one went down at `at` in
    /// the view, as for a menu or a second way to act.
    #[must_use]
    pub fn button_down(button: PointerButton, at: Point) -> InputEvent {
        InputEvent::Pointer(pointer(PointerPhase::Down, at).of_button(button, &[button]))
    }

    /// The mouse's primary button went up at `at` in the view.
    #[must_use]
    pub fn pointer_up(at: Point) -> InputEvent {
        let pointer = pointer(PointerPhase::Up, at).of_button(PointerButton::Primary, &[]);
        InputEvent::Pointer(pointer)
    }

    /// The mouse's event as one of a finger on a touch screen: the one that
    /// `finger` numbers, from its touch to its lift. Another event stays as
    /// it is.
    ///
    /// ```
    /// use dukui::gpu::*;
    /// use dukui::prelude::*;
    /// use dukui::widget::PointerKind;
    ///
    /// let touch = InputEvent::pointer_down(Point::new(40.0, 60.0)).by_finger(1);
    /// let InputEvent::Pointer(pointer) = touch else { unreachable!() };
    /// assert_eq!(pointer.kind(), PointerKind::Touch);
    /// ```
    #[must_use]
    pub fn by_finger(self, finger: u64) -> InputEvent {
        let InputEvent::Pointer(mouse) = self else { return self };
        let (at, time) = (mouse.position(), Duration::from_micros(mouse.time()));
        let touch = PointerEvent::builder(PointerKind::Touch, mouse.phase(), at, time);
        InputEvent::Pointer(touch.of_pointer(PointerId::contact(finger)))
    }

    /// The event `by` later than the frame before, and no later than its own
    /// frame, for a loop that goes by when each thing happened.
    #[must_use]
    pub fn after(self, by: Duration) -> InputEvent {
        self.stamped(by)
    }

    /// It with the keys held after it.
    fn holding(self, keys: &KeySet) -> InputEvent {
        match self {
            InputEvent::Key(key) => InputEvent::Key(key.holding(keys.clone())),
            event => event,
        }
    }
}

/// The mouse's event at `at`.
fn pointer(phase: PointerPhase, at: Point) -> PointerEvent {
    PointerEvent::builder(PointerKind::Mouse, phase, at, Duration::ZERO)
}
