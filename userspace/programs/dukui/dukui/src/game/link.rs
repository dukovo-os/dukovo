// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a game's view and its loop tell each other, across the UI thread
//! and the render thread.
//!
//! The view tells of each event as the UI thread reads it, before any
//! command of the batch runs, so a long `run` holds up no input. A loop that
//! draws a frame each refresh takes what it was told at each; one that rests
//! has its thread woken by the next thing told.
//!
//! A loop that is to go, with its view, its window or its thread, is asked to
//! leave ([`Link::ask_to_leave`]): it draws one last frame, in which it hands
//! its world over. Whoever ends the window waits for that.

use std::any::Any;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dukui_platform::Waker;

use super::frame::{FrameInput, InputEvent, Moment, RenderFrame};
use super::pointer_lock::PointerLock;
use super::replay::Writer;
use super::theme::GameTheme;
use super::{CanvasContent, Next, Redraw};
use crate::command::Route;
use crate::element::Act;
use crate::log;
use crate::render::Painter;
use crate::widget::{KeyEvent, KeySet};

/// The most events that wait for a loop. A loop that isn't shown takes none,
/// and the first of so many tell it nothing.
const MOST_EVENTS: usize = 4096;

/// A plain value on its way from one thread to the other.
pub(crate) type Plain = Box<dyn Any + Send>;

/// What is done with the plain values of one type of loop.
#[derive(Clone, Copy)]
struct Kind {
    /// Makes the loop from its input, on the thread that runs it.
    make: fn(&Plain) -> Option<Box<dyn AnyLoop>>,
    /// Copies its input.
    copy: fn(&Plain) -> Option<Plain>,
    /// A command it sent, on its way by the view's route.
    act: fn(Plain, Route) -> Option<Act>,
}

impl Kind {
    fn of<R: CanvasContent>() -> Kind {
        Kind {
            make: |input| {
                input
                    .downcast_ref()
                    .map(|input| -> Box<dyn AnyLoop> { Box::new(Content(R::new(input))) })
            },
            copy: |input| {
                let input: &R::Input = input.downcast_ref()?;
                Some(Box::new(input.clone()))
            },
            act: |command, route| {
                let command: Box<R::Command> = command.downcast().ok()?;
                Some(Act::new(Rc::new(*command), route))
            },
        }
    }
}

/// A loop of any type, as whoever runs it has it.
pub(crate) trait AnyLoop {
    /// Gives it `input`, a value of its `Input`.
    fn update(&mut self, input: Plain) -> Redraw;

    /// Draws `frame`, with its input and its moment, with `painter`, and adds
    /// what it sends to `sent`.
    fn render(
        &mut self,
        frame: (FrameInput, Moment),
        painter: &mut Painter<'_>,
        sent: &mut Vec<Plain>,
    ) -> Next;

    /// Its type, for what a debug build says of it.
    fn name(&self) -> &'static str;
}

struct Content<R>(R);

impl<R: CanvasContent> AnyLoop for Content<R> {
    fn update(&mut self, input: Plain) -> Redraw {
        input.downcast_ref::<R::Input>().map_or(Redraw::No, |input| self.0.update(input))
    }

    fn render(
        &mut self,
        (input, moment): (FrameInput, Moment),
        painter: &mut Painter<'_>,
        sent: &mut Vec<Plain>,
    ) -> Next {
        let mut frame = RenderFrame::new(input, moment);
        let next = self.0.render(&mut frame, painter);
        sent.extend(frame.into_sends().into_iter().map(|command| -> Plain { Box::new(command) }));
        next
    }

    fn name(&self) -> &'static str {
        std::any::type_name::<R>()
    }
}

thread_local! {
    /// How many games' views there are in the UI thread's windows, so that
    /// an app with none never looks for one.
    static VIEWS: Cell<usize> = const { Cell::new(0) };
}

/// A game's view was made.
pub(crate) fn shown() {
    VIEWS.set(VIEWS.get() + 1);
}

/// A game's view went.
pub(crate) fn gone() {
    VIEWS.set(VIEWS.get().saturating_sub(1));
}

/// Whether there is any game's view.
pub(crate) fn any() -> bool {
    VIEWS.get() > 0
}

/// A game's view in a window.
#[derive(Clone, Debug)]
pub(crate) struct Game {
    /// The number of its widget.
    pub(crate) serial: u64,
    /// Where it is in the window's view.
    pub(crate) path: Vec<usize>,
    pub(crate) link: Arc<Link>,
}

/// What a view and its loop share.
pub(crate) struct Link {
    kind: Kind,
    route: Route,
    /// The folder in which the loop is written down, if it is.
    written: Option<(PathBuf, Writes)>,
    told: Mutex<Told>,
    /// Told of each loop that left or ended.
    left: Condvar,
    sent: Mutex<Vec<Plain>>,
}

/// A loop that was made.
pub(crate) struct Made {
    pub(crate) content: Box<dyn AnyLoop>,
    /// What it is written down with, if it is.
    pub(crate) written: Option<Writer>,
    /// The input it was made from as that has it.
    #[cfg(feature = "preview")]
    pub(crate) input: Option<serde_json::Value>,
}

/// How a loop's input is written down for a test to play it again; none that
/// can't be.
pub(crate) type Writes = fn(&Plain) -> Option<serde_json::Value>;

/// How far a loop is with its last frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leave {
    /// Nothing asks it to leave.
    No,
    Asked,
    /// It drew its last frame, and none since.
    Done,
}

/// What the view told its loop and the loop has not taken.
struct Told {
    /// Whether a loop runs.
    runs: bool,
    leave: Leave,
    /// The input the view gave last.
    input: Plain,
    /// Whether the loop is still to take it.
    fresh: bool,
    /// The theme around the view.
    theme: GameTheme,
    /// Whether the view has the pointer.
    lock: PointerLock,
    /// Whether the loop is still to draw by those two.
    turned: bool,
    events: Vec<InputEvent>,
    /// The keys held after them.
    keys: KeySet,
    /// When the last key went, which one canceled with the focus is stamped
    /// with.
    last_key: Duration,
    focused: bool,
    /// The most frames a second it draws, if the view says.
    rate: Option<u32>,
    /// The serial of the view, which what the loop sends goes to.
    view: u64,
    /// The view went.
    closed: bool,
    /// Whether the loop rests until it is told something.
    rests: bool,
    /// Wakes the loop's thread.
    waker: Option<Waker>,
}

/// What a loop takes at a frame.
pub(crate) struct News {
    pub(crate) input: Option<Plain>,
    pub(crate) theme: GameTheme,
    pub(crate) lock: PointerLock,
    /// Whether one of those two is another than at the last frame.
    pub(crate) turned: bool,
    pub(crate) events: Vec<InputEvent>,
    pub(crate) keys: KeySet,
    pub(crate) rate: Option<u32>,
    pub(crate) view: u64,
}

impl Link {
    /// A link to a loop `R` that is still to be made from `input`, that
    /// draws `rate` frames a second at most, and whose commands go by
    /// `route`. Its view is in `theme`.
    pub(crate) fn new<R: CanvasContent>(
        input: R::Input,
        rate: Option<u32>,
        route: Route,
        theme: GameTheme,
    ) -> Link {
        let told = Told {
            runs: false,
            leave: Leave::No,
            input: Box::new(input),
            fresh: false,
            theme,
            lock: PointerLock::Free,
            turned: false,
            events: Vec::new(),
            keys: KeySet::default(),
            last_key: Duration::ZERO,
            focused: false,
            rate,
            view: 0,
            closed: false,
            rests: false,
            waker: None,
        };
        let kind = Kind::of::<R>();
        Link {
            kind,
            route,
            written: None,
            told: Mutex::new(told),
            left: Condvar::new(),
            sent: Mutex::default(),
        }
    }

    /// The link, whose loop is written down with `writes` in `folder`.
    pub(crate) fn written_in(mut self, folder: PathBuf, writes: Writes) -> Link {
        self.written = Some((folder, writes));
        self
    }

    /// `input` as the loop's file has it, if it has one.
    pub(crate) fn written(&self, input: &Plain) -> Option<serde_json::Value> {
        self.written.as_ref().and_then(|(_, writes)| writes(input))
    }

    /// The view gives the loop `input`.
    pub(crate) fn give(&self, input: Plain) {
        self.tell(|told| (told.input, told.fresh) = (input, true));
    }

    /// The view has the loop draw `rate` frames a second at most.
    pub(crate) fn set_rate(&self, rate: Option<u32>) {
        lock(&self.told).rate = rate;
    }

    /// The view is the widget numbered `serial`, and is drawn in `theme`.
    pub(crate) fn shown_by(&self, serial: u64, theme: GameTheme) {
        self.tell(|told| {
            told.view = serial;
            if told.theme != theme {
                (told.theme, told.turned) = (theme, true);
            }
        });
    }

    /// The window server says whether the view has the pointer.
    pub(crate) fn lock_is(&self, lock: PointerLock) {
        self.tell(|told| told.turned |= std::mem::replace(&mut told.lock, lock) != lock);
    }

    /// `event` happened to the view. It is left out while the view does not
    /// have the focus.
    pub(crate) fn hear(&self, event: InputEvent) {
        self.tell(|told| {
            if told.focused {
                told.add(event);
            }
        });
    }

    /// The view has the focus or not. The keys held when it loses it are
    /// canceled first.
    pub(crate) fn focus(&self, focused: bool) {
        self.tell(|told| {
            if std::mem::replace(&mut told.focused, focused) == focused {
                return;
            }
            if focused {
                told.add(InputEvent::FocusGained);
            } else {
                told.cancel_keys();
                told.add(InputEvent::FocusLost);
            }
        });
    }

    /// Whether the view has the focus.
    pub(crate) fn is_focused(&self) -> bool {
        lock(&self.told).focused
    }

    /// The view went, and the loop goes with it, after its last frame.
    pub(crate) fn close(&self) {
        // In one turn with the lock: a thread that finds the view gone finds
        // its loop asked too, or drops it with no last frame.
        let mut told = lock(&self.told);
        told.closed = true;
        told.ask_to_leave();
        told.wake();
    }

    /// Asks the loop for its last frame. Returns whether one is to come:
    /// none of a loop that does not run, or that was told nothing since its
    /// last.
    pub(crate) fn ask_to_leave(&self) -> bool {
        let mut told = lock(&self.told);
        let asked = told.ask_to_leave();
        if asked {
            told.wake();
        }
        asked
    }

    /// Whether the loop is to draw its last frame.
    pub(crate) fn is_asked_to_leave(&self) -> bool {
        lock(&self.told).leave == Leave::Asked
    }

    /// The loop drew its last frame, and sent what it had to.
    pub(crate) fn has_left(&self) {
        lock(&self.told).leave = Leave::Done;
        self.left.notify_all();
    }

    /// Waits until `latest` for the last frame of a loop that was asked to
    /// leave. Returns whether it came.
    pub(crate) fn wait_for_it_to_leave(&self, latest: Instant) -> bool {
        let told = lock(&self.told);
        let left = latest.saturating_duration_since(Instant::now());
        let waits = |told: &mut Told| told.leave == Leave::Asked;
        let waited = self.left.wait_timeout_while(told, left, waits);
        let (told, _) = waited.unwrap_or_else(PoisonError::into_inner);
        told.leave != Leave::Asked
    }

    /// The loop ended, with its thread or its view.
    pub(crate) fn ended(&self) {
        {
            let mut told = lock(&self.told);
            (told.runs, told.leave, told.waker) = (false, Leave::No, None);
        }
        self.left.notify_all();
    }

    /// Does `change` to what the loop is told, and wakes its thread if that
    /// is news to a loop that rests.
    fn tell(&self, change: impl FnOnce(&mut Told)) {
        let mut told = lock(&self.told);
        change(&mut told);
        if told.is_news() && std::mem::take(&mut told.rests) {
            told.wake();
        }
    }

    /// The commands the loop sent that were not taken, in order.
    pub(crate) fn take_sent(&self) -> Vec<Act> {
        let sent = std::mem::take(&mut *lock(&self.sent));
        sent.into_iter().filter_map(|command| (self.kind.act)(command, self.route)).collect()
    }

    /// Makes the loop, unless one runs, for whoever asks: it runs it from
    /// then on, on the thread `waker` wakes, until it says that it
    /// [`ended`](Link::ended). With it comes what it is written down with, if
    /// it is.
    pub(crate) fn claim(&self, waker: Option<&Waker>) -> Option<Made> {
        let mut told = lock(&self.told);
        if told.runs || told.closed {
            return None;
        }
        (told.runs, told.waker) = (true, waker.cloned());
        self.make(told)
    }

    /// Makes the loop that runs anew, from the input that its view gives it
    /// now. It hears that its view has the focus, if that is so, and nothing
    /// of what was told before.
    #[cfg(feature = "preview")]
    pub(crate) fn make_again(&self) -> Option<Made> {
        let mut told = lock(&self.told);
        told.events.clear();
        if told.focused {
            told.events.push(InputEvent::FocusGained);
        }
        self.make(told)
    }

    /// Makes the loop from the input in `told`.
    fn make(&self, mut told: MutexGuard<'_, Told>) -> Option<Made> {
        // The next frame takes nothing it was made from again.
        told.fresh = false;
        let input = (self.kind.copy)(&told.input)?;
        // A game may take its time to begin, and the UI thread tells it more
        // meanwhile.
        drop(told);
        let content = (self.kind.make)(&input)?;
        let input = self.written(&input);
        let written = self.written.as_ref().and_then(|(folder, _)| {
            let begun = Writer::begin(folder, content.name(), input.clone()?);
            begun.inspect_err(|why| log::debug(format_args!("no game is written down: {why}"))).ok()
        });
        Some(Made {
            content,
            written,
            #[cfg(feature = "preview")]
            input,
        })
    }

    pub(crate) fn is_closed(&self) -> bool {
        lock(&self.told).closed
    }

    /// Whether its view went and the loop has no last frame to draw.
    pub(crate) fn is_over(&self) -> bool {
        let told = lock(&self.told);
        told.closed && told.leave != Leave::Asked
    }

    /// Whether a loop runs.
    pub(crate) fn runs(&self) -> bool {
        lock(&self.told).runs
    }

    /// Whether the loop was told something it has not taken.
    pub(crate) fn has_news(&self) -> bool {
        lock(&self.told).is_news()
    }

    /// Whether the loop is still to draw by another theme or pointer lock.
    #[cfg(feature = "preview")]
    pub(crate) fn is_turned(&self) -> bool {
        lock(&self.told).turned
    }

    /// Takes what the loop was told.
    pub(crate) fn take(&self) -> News {
        let mut told = lock(&self.told);
        if told.leave == Leave::Done {
            told.leave = Leave::No;
        }
        let fresh = std::mem::take(&mut told.fresh);
        let turned = std::mem::take(&mut told.turned);
        News {
            input: fresh.then(|| (self.kind.copy)(&told.input)).flatten(),
            theme: told.theme.clone(),
            lock: told.lock,
            turned,
            events: std::mem::take(&mut told.events),
            keys: told.keys.clone(),
            rate: told.rate,
            view: told.view,
        }
    }

    /// The loop rests until it is told something, for which its thread is
    /// woken. Returns whether it was told something already.
    pub(crate) fn rest(&self) -> bool {
        let mut told = lock(&self.told);
        let news = told.is_news();
        told.rests = !news;
        news
    }

    /// The loop sent `commands`, in order.
    pub(crate) fn send(&self, commands: Vec<Plain>) {
        lock(&self.sent).extend(commands);
    }
}

impl std::fmt::Debug for Link {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Link").field("view", &lock(&self.told).view).finish_non_exhaustive()
    }
}

impl Told {
    /// Has each key held end with a cancel, as nothing will tell of its
    /// release.
    fn cancel_keys(&mut self) {
        let mut held = self.keys.clone();
        for code in self.keys.clone().iter() {
            held.release(code);
            self.add(InputEvent::Key(KeyEvent::cancel(code, held.clone(), self.last_key)));
        }
    }

    /// Asks a loop that runs for its last frame, unless it was told nothing
    /// since that. Returns whether one is to come.
    fn ask_to_leave(&mut self) -> bool {
        let asked = self.runs && (self.leave != Leave::Done || self.is_news());
        if asked {
            self.leave = Leave::Asked;
        }
        asked
    }

    fn add(&mut self, event: InputEvent) {
        event.hold(&mut self.keys);
        if let InputEvent::Key(key) = &event {
            self.last_key = key.time();
        }
        if self.events.len() == MOST_EVENTS {
            self.events.drain(..MOST_EVENTS / 2);
        }
        self.events.push(event);
    }

    fn is_news(&self) -> bool {
        self.fresh || self.turned || !self.events.is_empty()
    }

    fn wake(&self) {
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }
}

/// What the two share, whole after any panic: no change to it can unwind
/// part way.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
