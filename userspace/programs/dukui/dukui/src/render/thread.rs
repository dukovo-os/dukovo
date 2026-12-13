// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render thread: it takes the UI thread's frames, draws and commits
//! them, and draws by itself while a motion moves (sections 35.4 and
//! 38.2).
//!
//! It waits in one poll on its presenter's connection, a wake from the UI
//! thread and the next window's due time. poll counts whole milliseconds,
//! so the thread wakes up to a millisecond early and sleeps the rest.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dukui_platform::{Event, EventLoop, Interest, PlatformError, Presenter, Source, WindowId};
use dukui_render::tiles::Renderer;

use super::Report;
use super::handover::{Frame, Handover, Note};
use super::timeline::{Record, Timeline};
use super::window::Window;

/// How early poll may wake the thread, since it counts whole milliseconds.
const POLL_STEP: u64 = 1_000_000;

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
        presenter: Box<dyn Presenter>,
        tell: Box<dyn Fn(Report) + Send>,
    ) -> io::Result<Self> {
        let event_loop = EventLoop::new()?;
        let handover = Arc::new(Handover::new(event_loop.waker()));
        let timelines = Timelines::default();
        let thread = {
            let (handover, timelines) = (Arc::clone(&handover), Arc::clone(&timelines));
            std::thread::Builder::new()
                .name("dukui-render".into())
                .spawn(move || run(event_loop, presenter, &handover, &timelines, &*tell))?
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
    loop {
        let waiting = handover.take();
        if waiting.ending {
            return;
        }
        let now = sysapi::time::monotonic_ns();
        for note in waiting.notes {
            noted(&mut windows, timelines, note, now, &mut *presenter, &renderer, tell);
        }
        for (id, frame) in waiting.frames {
            windows
                .entry(id)
                .or_insert_with(|| Window::new(id, Arc::clone(timelines)))
                .frame(frame);
        }
        for event in presenter.events() {
            heard(&mut windows, &event);
        }
        let now = sysapi::time::monotonic_ns();
        // The window with the focus goes first: its frame is the one the person waits on.
        let mut order: Vec<WindowId> = windows.keys().copied().collect();
        order.sort_by_key(|id| !windows[id].active());
        for id in order {
            let Some(window) = windows.get_mut(&id) else { continue };
            if window.due(now).is_some_and(|due| due <= now)
                && let Err(error) = window.work(now, &mut *presenter, &renderer, tell)
            {
                if matches!(error, PlatformError::Gone) {
                    tell(Report::Gone);
                    return;
                }
                tell(Report::Failed(Some(id), error.to_string()));
            }
        }
        if let Err(error) = wait(&mut event_loop, &mut *presenter, &windows, handover) {
            tell(if matches!(error, PlatformError::Gone) {
                Report::Gone
            } else {
                Report::Failed(None, error.to_string())
            });
            return;
        }
    }
}

/// Acts on a note from the UI thread.
fn noted(
    windows: &mut BTreeMap<WindowId, Window>,
    timelines: &Timelines,
    note: Note,
    now: u64,
    presenter: &mut dyn Presenter,
    renderer: &Renderer,
    tell: &dyn Fn(Report),
) {
    let open = |windows: &mut BTreeMap<WindowId, Window>, id: WindowId| {
        windows.entry(id).or_insert_with(|| Window::new(id, Arc::clone(timelines)));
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
            if let Some(mut window) = windows.remove(&id) {
                window.close(presenter);
            }
        }
    }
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
    handover: &Handover,
) -> Result<(), PlatformError> {
    let interest = presenter.prepare()?;
    if interest == Interest::Nothing {
        return Ok(());
    }
    let now = sysapi::time::monotonic_ns();
    let due = windows.values().filter_map(|window| window.due(now)).min();
    let until = due.map(|due| {
        Instant::now() + Duration::from_nanos(due.saturating_sub(now).saturating_sub(POLL_STEP))
    });
    let (readable, writable) = {
        let mut sources: Vec<Source<'_>> = presenter
            .fd()
            .map(|fd| {
                if interest == Interest::ReadWrite {
                    Source::read_write(fd)
                } else {
                    Source::read(fd)
                }
            })
            .into_iter()
            .collect();
        event_loop.wait(&mut sources, until)?;
        sources.first().map_or((false, false), |source| (source.readable(), source.writable()))
    };
    presenter.ready(readable, writable)?;
    // Woken for nothing new, within a millisecond of the due time that
    // poll cannot wait to: the rest is slept.
    if let Some(due) = due
        && !readable
        && !handover.waiting()
    {
        let now = sysapi::time::monotonic_ns();
        if due > now && due - now <= POLL_STEP {
            std::thread::sleep(Duration::from_nanos(due - now));
        }
    }
    Ok(())
}
