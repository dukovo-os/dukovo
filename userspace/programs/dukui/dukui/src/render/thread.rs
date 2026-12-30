// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render thread: it takes the UI thread's frames, draws and commits
//! them, and draws by itself while a motion moves (sections 35.4 and
//! 38.2).
//!
//! It waits in one poll on its presenter's connection, a wake from the UI
//! thread and the next window's due time, which the poll counts to the
//! nanosecond.

use std::collections::BTreeMap;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dukui_platform::{
    Event, EventLoop, Interest, PlatformError, Presenter, Source, Wait, WindowId,
};
use dukui_render::tiles::Renderer;

use super::Report;
use super::handover::{Frame, Handover, Note};
use super::timeline::{Record, Timeline};
use super::window::Window;
use crate::inspector::Weights;

/// Each window's timeline, which the render thread writes as it draws
/// and the UI thread reads.
pub(crate) type Timelines = Arc<Mutex<BTreeMap<WindowId, Timeline>>>;

/// The render thread, and how the UI thread reaches it.
#[derive(Debug)]
pub(crate) struct RenderThread {
    handover: Arc<Handover>,
    timelines: Timelines,
    thread: Option<JoinHandle<()>>,
}

impl RenderThread {
    /// Starts the render thread, presenting with `presenter`; `tell`
    /// hears what it reports, on the render thread.
    ///
    /// # Errors
    ///
    /// When the thread or its wake-up pipe cannot be made.
    pub(crate) fn start(
        mut presenter: Box<dyn Presenter>,
        tell: Box<dyn Fn(Report) + Send>,
    ) -> io::Result<Self> {
        measure!(crate::measure::connect());
        let event_loop = EventLoop::new()?;
        presenter.wake_with(event_loop.waker());
        let handover = Arc::new(Handover::new(event_loop.waker()));
        let timelines = Timelines::default();
        let thread = {
            let (handover, timelines) = (Arc::clone(&handover), Arc::clone(&timelines));
            std::thread::Builder::new().name("dukui-render".into()).spawn(move || {
                let drawing = || run(event_loop, presenter, &handover, &timelines, &*tell);
                // A panic leaves nothing half done that is read again:
                // the windows go with the thread, and the app ends.
                if panic::catch_unwind(AssertUnwindSafe(drawing)).is_err() {
                    tell(Report::Failed(None, "it panicked while it drew".into()));
                }
            })?
        };
        Ok(Self { handover, timelines, thread: Some(thread) })
    }

    /// Hands the UI thread's frame of `window` over. Returns whether it
    /// joined one that waited.
    pub(crate) fn put(&self, window: WindowId, frame: Frame) -> bool {
        self.handover.put(window, frame)
    }

    /// Hands over what the window server told the UI thread.
    pub(crate) fn note(&self, note: Note) {
        self.handover.note(note);
    }

    /// What wakes the render thread to look at its presenter again.
    pub(crate) fn waker(&self) -> dukui_platform::Waker {
        self.handover.waker()
    }

    /// Keeps to itself from now on how its frames went, for a test that
    /// sets the clock the UI thread reads: the frames go by the real one.
    #[cfg(test)]
    pub(crate) fn keeps_its_times(&mut self) {
        self.timelines = Timelines::default();
    }

    /// The recent frames of `window`, oldest first.
    pub(crate) fn timeline(&self, window: WindowId) -> Vec<Record> {
        let timelines = self.timelines.lock().unwrap_or_else(PoisonError::into_inner);
        timelines
            .get(&window)
            .map_or_else(Vec::new, |timeline| timeline.records().copied().collect())
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        self.handover.end();
        if let Some(thread) = self.thread.take() {
            // A render thread that panicked has said so on its own; the UI
            // thread ends regardless.
            let _ = thread.join();
        }
    }
}

/// The render thread's loop, until the UI thread ends it or the window
/// server goes.
fn run(
    mut event_loop: EventLoop,
    mut presenter: Box<dyn Presenter>,
    handover: &Handover,
    timelines: &Timelines,
    tell: &dyn Fn(Report),
) {
    let renderer = Renderer::new();
    let mut windows: BTreeMap<WindowId, Window> = BTreeMap::new();
    let new = |id| Window::new(id, Arc::clone(timelines)).woken_by(handover.waker());
    loop {
        let waiting = handover.take();
        for window in windows.values_mut() {
            window.let_loops_go(waiting.ending, tell);
        }
        if waiting.ending {
            return;
        }
        let now = sysapi::time::monotonic_ns();
        for note in waiting.notes {
            noted(&mut windows, &new, note, now, &mut *presenter, &renderer, tell);
        }
        for (id, frame) in waiting.frames {
            windows.entry(id).or_insert_with(|| new(id)).frame(frame);
        }
        for event in presenter.events() {
            heard(&mut windows, &event);
        }
        let now = sysapi::time::monotonic_ns();
        for window in windows.values_mut() {
            window.heed(now);
        }
        for id in in_order(&windows, now) {
            let Some(window) = windows.get_mut(&id) else { continue };
            if window.due(now).is_some_and(|due| due <= now)
                && let Err(error) = window.work(now, &mut *presenter, &renderer, tell)
            {
                if matches!(error, PlatformError::Gone) {
                    server_gone(&mut windows, tell);
                    return;
                }
                tell(Report::Failed(Some(id), error.to_string()));
            }
        }
        if let Err(error) = wait(&mut event_loop, &mut *presenter, &windows) {
            if matches!(error, PlatformError::Gone) {
                server_gone(&mut windows, tell);
            } else {
                tell(Report::Failed(None, error.to_string()));
            }
            return;
        }
    }
}

/// The window server went, and the thread ends: another starts once there is
/// one again. The games' loops hand their worlds over first, which go on in
/// the loops that thread makes.
fn server_gone(windows: &mut BTreeMap<WindowId, Window>, tell: &dyn Fn(Report)) {
    for window in windows.values_mut() {
        window.let_loops_go(true, tell);
    }
    tell(Report::Gone);
}

/// Acts on a note from the UI thread; `new` makes a window it is the first
/// to name.
fn noted(
    windows: &mut BTreeMap<WindowId, Window>,
    new: &dyn Fn(WindowId) -> Window,
    note: Note,
    now: u64,
    presenter: &mut dyn Presenter,
    renderer: &Renderer,
    tell: &dyn Fn(Report),
) {
    let open = |windows: &mut BTreeMap<WindowId, Window>, id: WindowId| {
        windows.entry(id).or_insert_with(|| new(id));
    };
    match note {
        Note::Timing(id, timing) => {
            open(windows, id);
            if let Some(window) = windows.get_mut(&id) {
                window.timed(timing);
            }
        }
        Note::State(id, state, serial) => {
            open(windows, id);
            if let Some(window) = windows.get_mut(&id)
                && let Err(error) = window.state(state, serial, now, presenter)
            {
                tell(Report::Failed(Some(id), error.to_string()));
            }
        }
        Note::Rate(id, most) => {
            open(windows, id);
            if let Some(window) = windows.get_mut(&id) {
                window.set_rate(most);
            }
        }
        Note::Trim(level) => {
            for window in windows.values_mut() {
                window.trim(level, presenter);
            }
            renderer.trim();
        }
        Note::Weigh => tell(Report::Weighed(Weights {
            glyphs: renderer.glyph_bytes(),
            windows: windows.iter().map(|(id, window)| (*id, window.weigh(presenter))).collect(),
        })),
        Note::AboutToShow(id) => {
            open(windows, id);
            let Some(window) = windows.get_mut(&id) else { return };
            if let Err(error) = window.about_to_show(now, presenter, renderer, tell) {
                tell(Report::Failed(Some(id), error.to_string()));
            }
        }
        Note::ShowCanceled(id) => {
            if let Some(window) = windows.get_mut(&id) {
                window.show_canceled(presenter, tell);
            }
        }
        Note::Closed(id) => {
            if let Some(window) = windows.remove(&id) {
                window.close(presenter);
            }
        }
    }
}

/// The windows in the order they are drawn at `now`: the soonest latch
/// first, so that a long frame in one window does not make another, on
/// another display, miss its latch. Of windows on one display, whose
/// latches are the same to the millisecond, the one with the focus goes
/// first, as its frame is the one the person waits on.
fn in_order(windows: &BTreeMap<WindowId, Window>, now: u64) -> Vec<WindowId> {
    let mut order: Vec<WindowId> = windows.keys().copied().collect();
    order.sort_by_key(|id| {
        let window = &windows[id];
        (window.latch(now) / 1_000_000, !window.active())
    });
    order
}

/// Passes what the window server said of the frames to their windows.
fn heard(windows: &mut BTreeMap<WindowId, Window>, event: &Event) {
    let nanos = |time: Duration| u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
    match event {
        Event::Presented { window, frame, time, refresh } => {
            if let Some(window) = windows.get_mut(window) {
                window.presented(*frame, nanos(*time), *refresh);
            }
        }
        Event::Discarded { window, frame } => {
            if let Some(window) = windows.get_mut(window) {
                window.discarded(*frame);
            }
        }
        Event::Free(window) => {
            if let Some(window) = windows.get_mut(window) {
                window.free();
            }
        }
        _ => {}
    }
}

/// Waits for the presenter, a wake, or the soonest window's due time. A
/// window due already only has the presenter read what has come, so
/// that the read the presenter prepared ends before anything is drawn:
/// one left open would hold up the UI thread's reads.
fn wait(
    event_loop: &mut EventLoop,
    presenter: &mut dyn Presenter,
    windows: &BTreeMap<WindowId, Window>,
) -> Result<(), PlatformError> {
    let interest = presenter.prepare()?;
    if interest == Interest::Nothing {
        return Ok(());
    }
    let now = sysapi::time::monotonic_ns();
    let due = windows.values().filter_map(|window| window.due(now)).min();
    let until = due.map(|due| Instant::now() + Duration::from_nanos(due.saturating_sub(now)));
    let (readable, writable) = {
        let mut source = match presenter.wait() {
            Wait::For(fd) if interest == Interest::ReadWrite => Some(Source::read_write(fd)),
            Wait::For(fd) => Some(Source::read(fd)),
            Wait::Waker => None,
        };
        event_loop.wait(source.as_mut_slice(), until)?;
        source.map_or((false, false), |source| (source.readable(), source.writable()))
    };
    presenter.ready(readable, writable)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use dukui_platform::{FrameTiming, Platform, Size, WindowOptions, WindowState};

    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn the_soonest_latch_is_drawn_first_and_on_one_display_the_window_with_the_focus() {
        let mut platform = dukui_platform::Headless::default();
        let size = Size { width: 100, height: 100 };
        let mut open = || {
            let options = WindowOptions { size, ..WindowOptions::default() };
            platform.open(&options).unwrap()
        };
        let [left, right, other] = [open(), open(), open()];
        let mut presenter = platform.presenter().unwrap();
        let timelines = Timelines::default();
        // Two windows on a display that refreshed at 100 ms, the second
        // with the focus, and one on a display that refreshes at 105 ms.
        let mut windows = BTreeMap::new();
        for (id, shown, active) in [(left, 100, false), (right, 100, true), (other, 95, false)] {
            let mut window = Window::new(id, Arc::clone(&timelines));
            window.timed(FrameTiming {
                refresh: Some(Duration::from_millis(10)),
                lead: Duration::from_millis(2),
                variable: false,
                screen: None,
            });
            window.presented(1, shown * MS, None);
            let state = WindowState { active, ..WindowState::default() };
            window.state(state, None, 0, &mut *presenter).unwrap();
            windows.insert(id, window);
        }
        // The other display latches at 103 ms, this one at 108 ms.
        assert_eq!(in_order(&windows, 101 * MS), [other, right, left]);
        // Past 103 ms, its next latch is at 113 ms.
        assert_eq!(in_order(&windows, 104 * MS), [right, left, other]);
    }
}
