// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's side of a stage: the platform its UI thread opens windows on,
//! and the presenter its render thread draws them through.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::PipeReader;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dukui_platform::capture::pretend::{Asked, Captures, End, Source};
use dukui_platform::capture::{Link, Reason, Told, Wants};
use dukui_platform::clipboard::Memory;
use dukui_platform::present::{LARGEST, stride_of};
use dukui_platform::terminal_pane::{self, State};
use dukui_platform::{
    Canvas, Claim, Clipboard, Commit, CursorShape, DragOut, DropEffect, Event, Frame, Held, Hints,
    Interest, Limits, Look, Offer, Placement, Platform, PlatformError, Presenter, Size, Stale,
    TextInputState, Wait, Waker, WindowId, WindowOptions,
};

use crate::desk::{Desk, Dress, Input, Shared};
use crate::server::Server;

/// How long one frame of a capture shows: the preview is a debug build, which
/// has other things to draw.
const SHOWS: Duration = Duration::from_millis(100);

/// The color that a person who points at one gets.
const POINTED_AT: [u8; 3] = [46, 139, 87];

/// How many captures an app has at once, each of which has two frames of
/// memory.
const CAPTURES_MOST: usize = 8;

/// What a pane of a preview is let go by: there is nothing behind it.
#[derive(Debug)]
struct Unheld;

impl terminal_pane::Link for Unheld {
    fn let_go(&self) {}
}

/// A window server inside the app's process, which the app's UI thread has
/// as its platform. Its [`Stage::desk`] is for whoever shows it.
pub struct Stage {
    shared: Arc<Shared>,
    clipboard: Arc<Copies>,
    captures: Captures,
    /// What the app is to be told of its captures.
    told: Vec<Event>,
    /// When their next frames show.
    next: Option<Instant>,
    /// The render thread has the presenter.
    taken: bool,
}

impl fmt::Debug for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stage").field("taken", &self.taken).finish_non_exhaustive()
    }
}

impl Stage {
    /// A stage in `dress` with no window yet, whose apps are told `look`.
    #[must_use]
    pub fn new(dress: Dress, look: Look) -> Stage {
        let shared = Shared::new(Server::new(dress, look));
        let clipboard = Copies {
            memory: Memory::default(),
            copied: Mutex::default(),
            shared: Arc::clone(&shared),
        };
        Stage {
            shared,
            clipboard: Arc::new(clipboard),
            captures: Captures::default(),
            told: Vec::new(),
            next: None,
            taken: false,
        }
    }

    fn tell_of_captures(&mut self, told: Vec<(u32, Told)>) {
        self.told.extend(told.into_iter().map(|(id, told)| Event::Capture { id, told }));
        self.next = (self.captures.running() > 0).then(|| Instant::now() + SHOWS);
    }

    /// The handle for whoever shows the stage.
    #[must_use]
    pub fn desk(&self) -> Desk {
        let clipboard = Arc::clone(&self.clipboard);
        Desk { shared: Arc::clone(&self.shared), clipboard }
    }
}

/// The clipboard of a stage: what the app copies goes to the desk, which
/// puts it on the clipboard of the developer's system, and what is copied
/// there is what the app pastes.
#[derive(Debug)]
pub(crate) struct Copies {
    memory: Memory,
    /// How often the app copied something, or took its copy back. It is held
    /// while the memory changes and the app and the desk are told, so that
    /// nobody puts there what an app's copy came after.
    copied: Mutex<u64>,
    shared: Arc<Shared>,
}

impl Copies {
    /// How often the app copied something.
    pub(crate) fn copied(&self) -> MutexGuard<'_, u64> {
        // A number is whole whatever panicked beside it.
        self.copied.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another program copied `offer`, when the app had copied `since`
    /// times. Returns whether that is still so, and the offer there.
    pub(crate) fn put(&self, offer: Offer, since: u64) -> bool {
        let copied = self.copied();
        let newest = *copied == since;
        if newest {
            self.memory.put(offer.clone());
            self.shared.with(|server| server.input(Input::Clipboard(offer)));
        }
        newest
    }
}

impl Clipboard for Copies {
    fn set(&self, offer: Offer) -> Result<(), PlatformError> {
        let mut copied = self.copied();
        self.memory.set(offer.clone())?;
        *copied += 1;
        self.shared.with(|server| server.copied(offer));
        Ok(())
    }

    fn clear(&self) {
        let mut copied = self.copied();
        let before = self.memory.contents();
        self.memory.clear();
        if self.memory.contents() != before {
            *copied += 1;
            self.shared.with(|server| server.copied(Offer::default()));
        }
    }

    fn is_own(&self) -> bool {
        self.memory.is_own()
    }

    fn kinds(&self) -> Vec<String> {
        self.memory.kinds()
    }

    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError> {
        self.memory.receive(mime)
    }
}

impl Platform for Stage {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        let any = !self.told.is_empty() || self.shared.with(|server| server.has_events());
        Ok(if any { Interest::Nothing } else { Interest::Read })
    }

    fn wait(&self) -> Wait<'_> {
        Wait::Waker
    }

    fn wake_with(&mut self, waker: Waker) {
        self.shared.with(|server| server.wake_app_with(waker));
    }

    fn deadline(&self) -> Option<Instant> {
        // The developer's system repeats a key that is held.
        self.next
    }

    fn ready(&mut self, _readable: bool, _writable: bool) -> Result<(), PlatformError> {
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        if self.next.is_some_and(|next| next <= Instant::now()) {
            let told = self.captures.go_on(sysapi::time::monotonic_ns(), true);
            self.tell_of_captures(told);
        }
        let mut events = self.shared.with(Server::take_events);
        events.append(&mut self.told);
        events
    }

    /// There is no screen here, nor another window to pick: the app gets a
    /// pattern that moves in place of the first kind it asks for. What it
    /// captured in the preview before this one is gone.
    fn capture(&mut self, id: u32, wants: &Wants) -> Result<Arc<dyn Link>, PlatformError> {
        let end = Arc::<End>::default();
        let asked = Asked { id, wants: wants.clone(), end: Arc::clone(&end) };
        let now = sysapi::time::monotonic_ns();
        let kind = match wants {
            Wants::Pick(asks) => asks.sources.first().copied(),
            Wants::Again { .. } => None,
        };
        let told = match kind {
            _ if self.captures.running() >= CAPTURES_MOST => {
                vec![(id, Told::Ended(Reason::NotNow))]
            }
            Some(kind) => self.captures.begin(asked, Source::new(kind, "Preview"), now),
            None => self.captures.again(asked, now),
        };
        self.tell_of_captures(told);
        Ok(end)
    }

    /// Every point of the screen that is not here has the same color.
    fn shows_terminals(&self) -> bool {
        true
    }

    /// The app draws in the place of a pane what stands there on Dukovo: no
    /// shell runs in a preview.
    fn open_pane(
        &mut self,
        pane: u32,
        _window: WindowId,
        _folder: &str,
        _open: &File,
    ) -> Result<Arc<dyn terminal_pane::Link>, PlatformError> {
        let told = |state| Event::Pane { pane, told: terminal_pane::Told::State(state) };
        self.told.extend([State::Opening, State::Shown].map(told));
        Ok(Arc::new(Unheld))
    }

    /// Every line is at the prompt, where nothing runs it.
    fn line_in_pane(&mut self, pane: u32, number: u32, _line: &str) -> Result<(), PlatformError> {
        let told = terminal_pane::Told::Answer(number, terminal_pane::Answer::There);
        self.told.push(Event::Pane { pane, told });
        Ok(())
    }

    fn picks_colors(&self) -> bool {
        true
    }

    fn pick_color(
        &mut self,
        id: u32,
        _window: WindowId,
        _reason: &str,
    ) -> Result<Arc<dyn Link>, PlatformError> {
        self.told.push(Event::ColorPicked { id, color: Ok(POINTED_AT) });
        Ok(Arc::<End>::default())
    }

    fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError> {
        self.shared.with(|server| server.open(options))
    }

    fn close(&mut self, window: WindowId) {
        self.shared.with(|server| server.close(window));
    }

    fn set_title(&mut self, window: WindowId, title: &str) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_title(window, title))
    }

    fn open_link(&mut self, url: &str) -> bool {
        self.shared.with(|server| server.open_link(url));
        true
    }

    fn resize(&mut self, window: WindowId, size: Size) -> Result<(), PlatformError> {
        self.shared.with(|server| server.resize(window, size))
    }

    fn reposition(&mut self, window: WindowId, placement: &Placement) -> Result<(), PlatformError> {
        self.shared.with(|server| server.reposition(window, placement))
    }

    fn set_cursor(&mut self, window: WindowId, shape: CursorShape) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_cursor(window, shape))
    }

    fn screen(&self) -> Option<Size> {
        self.shared.with(|server| server.screen())
    }

    fn window_most(&self) -> Option<Size> {
        self.shared.with(|server| server.window_most())
    }

    fn set_icon(&mut self, window: WindowId, icon: &str) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_icon(window, icon))
    }

    fn present(&mut self, _window: WindowId, _frame: &Frame<'_>) -> Result<bool, PlatformError> {
        // DukUI draws on its render thread alone.
        Err(PlatformError::PresenterTaken)
    }

    fn access(
        &mut self,
        window: WindowId,
        update: accesskit::TreeUpdate,
    ) -> Result<(), PlatformError> {
        self.shared.with(|server| server.access(window, update))
    }

    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::clone(&self.clipboard) as Arc<dyn Clipboard>
    }

    fn set_text_input(
        &mut self,
        window: WindowId,
        state: Option<&TextInputState>,
    ) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_field(window, state))
    }

    fn set_limits(&mut self, window: WindowId, limits: Limits) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_limits(window, limits))
    }

    fn set_above(&mut self, window: WindowId, above: bool) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_above(window, above))
    }

    fn set_hints(&mut self, window: WindowId, hints: Hints) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_hints(window, hints))
    }

    fn set_full_screen(&mut self, window: WindowId, full: bool) -> Result<(), PlatformError> {
        self.shared.with(|server| server.set_full_screen(window, full))
    }

    fn activate(&mut self, window: WindowId, claim: Claim) -> Result<(), PlatformError> {
        self.shared.with(|server| server.activate(window, &claim))
    }

    fn presenter(&mut self) -> Result<Box<dyn Presenter>, PlatformError> {
        if std::mem::replace(&mut self.taken, true) {
            return Err(PlatformError::PresenterTaken);
        }
        Ok(Box::new(Frames { shared: Arc::clone(&self.shared), drawn: BTreeMap::new() }))
    }

    /// What the drag offers other programs goes nowhere: this desktop has
    /// the windows of one app.
    fn start_drag(&mut self, window: WindowId, _out: DragOut) -> Result<(), PlatformError> {
        self.shared.with(|server| server.start_drag(window))
    }

    fn set_drop(&mut self, effect: Option<DropEffect>) {
        self.shared.with(|server| server.set_drop(effect));
    }

    fn end_drag(&mut self) {
        self.shared.with(|server| server.end_drag(false));
    }
}

/// A window's picture, which its frames are drawn into.
struct Drawn {
    size: (u32, u32),
    pixels: Vec<u8>,
    /// No frame of this size was committed yet, so all of it is drawn.
    fresh: bool,
}

/// The render thread's side. Each window has one picture, whose changed
/// rows a commit copies into the stage, and no frame is drawn before the
/// last was painted.
struct Frames {
    shared: Arc<Shared>,
    drawn: BTreeMap<WindowId, Drawn>,
}

impl Presenter for Frames {
    fn wake_with(&mut self, waker: Waker) {
        self.shared.with(|server| server.wake_frames_with(waker));
    }

    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        let any = self.shared.with(|server| server.has_presented());
        Ok(if any { Interest::Nothing } else { Interest::Read })
    }

    fn wait(&self) -> Wait<'_> {
        Wait::Waker
    }

    fn ready(&mut self, _readable: bool, _writable: bool) -> Result<(), PlatformError> {
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        self.shared.with(Server::take_presented)
    }

    fn canvas(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
    ) -> Result<Option<Canvas<'_>>, PlatformError> {
        if !self.shared.with(|server| server.free(window))? {
            return Ok(None);
        }
        let size = (width, height);
        if width == 0 || height == 0 || width.max(height) > LARGEST {
            return Err(PlatformError::Lacks("a window of this size"));
        }
        let drawn = self.drawn.entry(window).or_insert_with(|| Drawn {
            size: (0, 0),
            pixels: Vec::new(),
            fresh: true,
        });
        let stride = stride_of(width);
        if drawn.size != size {
            *drawn = Drawn { size, pixels: vec![0; stride * height as usize], fresh: true };
        }
        Ok(Some(Canvas {
            width,
            height,
            stride,
            pixels: &mut drawn.pixels,
            behind: if drawn.fresh { Stale::all(size) } else { Stale::nothing(size) },
            last: None,
            direct: false,
        }))
    }

    fn commit(&mut self, window: WindowId, commit: &Commit<'_>) -> Result<(), PlatformError> {
        let drawn = self.drawn.get_mut(&window).ok_or(PlatformError::NoWindow(window))?;
        // All of a new picture is another, whatever the frame says.
        let whole = Commit { damage: &[], ..*commit };
        let commit = if drawn.fresh { &whole } else { commit };
        drawn.fresh = false;
        self.shared.with(|server| server.commit(window, drawn.size, &drawn.pixels, commit))
    }

    fn commit_color(
        &mut self,
        _window: WindowId,
        _argb: u32,
        _size: (u32, u32),
        _commit: &Commit<'_>,
    ) -> Result<bool, PlatformError> {
        Ok(false)
    }

    fn configured(&mut self, _window: WindowId, _serial: u32) -> Result<(), PlatformError> {
        Ok(())
    }

    fn spare(&mut self, _window: WindowId) -> Result<Option<Canvas<'_>>, PlatformError> {
        Ok(None)
    }

    fn caught_up(&mut self, _window: WindowId) -> Result<(), PlatformError> {
        Ok(())
    }

    fn free_spare(&mut self, _window: WindowId) {}

    fn free_third(&mut self, _window: WindowId) {}

    fn trim(&mut self, _window: WindowId) {}

    fn reserve(&mut self, _window: WindowId, _screen: Option<(u32, u32)>) {}

    fn held(&self, window: WindowId) -> Held {
        let bytes = self.drawn.get(&window).map_or(0, |drawn| drawn.pixels.len() as u64);
        // The stage's own copy, and the picture.
        Held { buffers: usize::from(bytes > 0), bytes: 2 * bytes, free: 0, picture: bytes }
    }

    fn forget(&mut self, window: WindowId) {
        self.drawn.remove(&window);
    }
}

#[cfg(test)]
mod tests;
