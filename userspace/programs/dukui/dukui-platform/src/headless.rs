// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The platform with no screen, for tests and for DukUI's own
//! `TestApp`.
//!
//! A window opens configured at once, as asked, active and at a scale of
//! 1 or the one [`Headless::with_scale`] names. A frame is kept, with
//! its damage, and shows at the next [`Headless::tick`], which is the
//! screen's refresh. What the window server would tell the app, a test
//! pushes with [`Headless::push`]. Nothing here reads a clock or starts
//! a thread, so a test of an app is the same each time it runs.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

use crate::{
    CursorShape, Event, Frame, Interest, Platform, PlatformError, Rect, WindowId, WindowOptions,
    WindowState,
};

/// A frame the platform was handed, as the screen would have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The frame's number.
    pub number: u64,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its pixels, row by row.
    pub pixels: Vec<u32>,
    /// What changed since the frame before, or nothing for all of it.
    pub damage: Vec<Rect>,
}

/// A window with no screen to be on.
#[derive(Debug)]
struct Screenless {
    title: String,
    cursor: CursorShape,
    shown: Option<Shown>,
    /// The number of the frame that shows at the next tick.
    waiting: Option<u64>,
}

/// The platform with no screen.
#[derive(Debug)]
pub struct Headless {
    windows: BTreeMap<WindowId, Screenless>,
    events: VecDeque<Event>,
    scale: f64,
    next_window: u32,
}

impl Default for Headless {
    /// A platform whose windows are at a scale of 1.
    fn default() -> Headless {
        Headless::with_scale(1.0)
    }
}

impl Headless {
    /// A platform whose windows are configured at `scale` pixels to a
    /// point.
    pub fn with_scale(scale: f64) -> Headless {
        Headless { windows: BTreeMap::new(), events: VecDeque::new(), scale, next_window: 1 }
    }

    /// Has the app be told `event`, after what it was told already.
    pub fn push(&mut self, event: Event) {
        self.events.push_back(event);
    }

    /// The screen refreshes at `time` on the monotonic clock: each
    /// frame handed over since the last refresh shows, and the app is
    /// told that it did.
    pub fn tick(&mut self, time: Duration) {
        for (window, screenless) in &mut self.windows {
            if let Some(frame) = screenless.waiting.take() {
                let window = *window;
                self.events.push_back(Event::Presented { window, frame, time, refresh: None });
            }
        }
    }

    /// The last frame the window was handed, which is what its screen
    /// shows from the next tick.
    pub fn shown(&self, window: WindowId) -> Option<&Shown> {
        self.windows.get(&window)?.shown.as_ref()
    }

    /// The window's title, if it is open.
    pub fn title(&self, window: WindowId) -> Option<&str> {
        self.windows.get(&window).map(|screenless| screenless.title.as_str())
    }

    /// The shape the window has the pointer show, if it is open.
    pub fn cursor(&self, window: WindowId) -> Option<CursorShape> {
        self.windows.get(&window).map(|screenless| screenless.cursor)
    }

    fn window_mut(&mut self, window: WindowId) -> Result<&mut Screenless, PlatformError> {
        self.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))
    }
}

impl Platform for Headless {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        Ok(if self.events.is_empty() { Interest::Read } else { Interest::Nothing })
    }

    fn fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }

    fn deadline(&self) -> Option<Instant> {
        None
    }

    fn ready(&mut self, _readable: bool, _writable: bool) -> Result<(), PlatformError> {
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError> {
        let window = WindowId(self.next_window);
        self.next_window += 1;
        let screenless = Screenless {
            title: options.title.clone(),
            cursor: CursorShape::default(),
            shown: None,
            waiting: None,
        };
        self.windows.insert(window, screenless);
        let state = WindowState { active: true, ..WindowState::default() };
        let (size, scale) = (Some(options.size), self.scale);
        self.events.push_back(Event::Configure { window, size, state, scale });
        Ok(window)
    }

    fn close(&mut self, window: WindowId) {
        self.windows.remove(&window);
    }

    fn set_title(&mut self, window: WindowId, title: &str) -> Result<(), PlatformError> {
        title.clone_into(&mut self.window_mut(window)?.title);
        Ok(())
    }

    fn set_cursor(&mut self, window: WindowId, shape: CursorShape) -> Result<(), PlatformError> {
        self.window_mut(window)?.cursor = shape;
        Ok(())
    }

    fn present(&mut self, window: WindowId, frame: &Frame<'_>) -> Result<bool, PlatformError> {
        let whole = (frame.width as usize).checked_mul(frame.height as usize);
        if frame.width == 0 || frame.height == 0 || whole != Some(frame.pixels.len()) {
            let why = "the frame's pixels are not as many as its size says";
            return Err(PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why)));
        }
        let screenless = self.window_mut(window)?;
        // A frame that never showed is replaced by this one.
        let replaced = screenless.waiting.replace(frame.number);
        screenless.shown = Some(Shown {
            number: frame.number,
            width: frame.width,
            height: frame.height,
            pixels: frame.pixels.to_vec(),
            damage: frame.damage.to_vec(),
        });
        if let Some(number) = replaced {
            self.events.push_back(Event::Discarded { window, frame: number });
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventLoop, Size};

    fn options() -> WindowOptions {
        WindowOptions {
            title: "Notes".into(),
            app_id: "org.example.notes".into(),
            size: Size { width: 320, height: 200 },
            min_size: None,
        }
    }

    fn frame<'a>(number: u64, pixels: &'a [u32], damage: &'a [Rect]) -> Frame<'a> {
        Frame { number, width: 2, height: 2, pixels, damage }
    }

    #[test]
    fn a_window_is_configured_at_once_as_asked_active_and_unscaled() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        let state = WindowState { active: true, ..WindowState::default() };
        let size = Some(Size { width: 320, height: 200 });
        assert_eq!(platform.events(), [Event::Configure { window, size, state, scale: 1.0 }]);
        assert!(platform.events().is_empty());
        let scaled = Headless::with_scale(1.5).open_and_events();
        assert!(matches!(scaled[..], [Event::Configure { scale, .. }] if scale == 1.5));
    }

    impl Headless {
        fn open_and_events(mut self) -> Vec<Event> {
            self.open(&options()).unwrap();
            self.events()
        }
    }

    #[test]
    fn windows_are_numbered_in_turn_and_never_again() {
        let mut platform = Headless::default();
        let first = platform.open(&options()).unwrap();
        let second = platform.open(&options()).unwrap();
        platform.close(first);
        let third = platform.open(&options()).unwrap();
        assert_eq!((first, second, third), (WindowId(1), WindowId(2), WindowId(3)));
        // Closing one that is not open does nothing.
        platform.close(first);
    }

    #[test]
    fn a_frame_is_kept_and_shows_at_the_next_tick() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        let damage = [Rect { x: 0, y: 1, width: 2, height: 1 }];
        assert_eq!(platform.shown(window), None);
        assert!(platform.present(window, &frame(7, &[1, 2, 3, 4], &damage)).unwrap());
        let shown = platform.shown(window).unwrap();
        assert_eq!((shown.number, shown.pixels.as_slice()), (7, [1, 2, 3, 4].as_slice()));
        assert_eq!((shown.width, shown.height, shown.damage.as_slice()), (2, 2, damage.as_slice()));
        assert!(platform.events().is_empty());
        platform.tick(Duration::from_millis(16));
        let time = Duration::from_millis(16);
        assert_eq!(platform.events(), [Event::Presented { window, frame: 7, time, refresh: None }]);
        // A tick with nothing handed over shows nothing, and the pixels stay.
        platform.tick(Duration::from_millis(33));
        assert!(platform.events().is_empty());
        assert_eq!(platform.shown(window).unwrap().number, 7);
    }

    #[test]
    fn a_frame_that_never_showed_is_discarded_when_another_takes_its_place() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        platform.present(window, &frame(1, &[0; 4], &[])).unwrap();
        platform.present(window, &frame(2, &[9; 4], &[])).unwrap();
        assert_eq!(platform.events(), [Event::Discarded { window, frame: 1 }]);
        platform.tick(Duration::from_secs(1));
        let time = Duration::from_secs(1);
        assert_eq!(platform.events(), [Event::Presented { window, frame: 2, time, refresh: None }]);
        assert_eq!(platform.shown(window).unwrap().pixels, [9; 4]);
    }

    #[test]
    fn a_frame_of_another_size_than_its_pixels_or_for_no_window_is_refused() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        let short = Frame { number: 1, width: 3, height: 2, pixels: &[0; 4], damage: &[] };
        assert!(matches!(platform.present(window, &short), Err(PlatformError::Io(_))));
        let lost = platform.present(WindowId(9), &frame(1, &[0; 4], &[]));
        assert!(matches!(lost, Err(PlatformError::NoWindow(WindowId(9)))));
        assert_eq!(platform.shown(window), None);
    }

    #[test]
    fn a_frame_of_no_pixels_is_refused_as_the_window_server_would_refuse_it() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        for (width, height) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Frame { number: 1, width, height, pixels: &[], damage: &[] };
            assert!(matches!(platform.present(window, &empty), Err(PlatformError::Io(_))));
        }
        assert_eq!(platform.shown(window), None);
    }

    #[test]
    fn a_title_and_a_cursor_are_kept_and_read_back() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        assert_eq!(
            (platform.title(window), platform.cursor(window)),
            (Some("Notes"), Some(CursorShape::Default))
        );
        platform.set_title(window, "Notes - draft").unwrap();
        platform.set_cursor(window, CursorShape::Text).unwrap();
        assert_eq!(platform.title(window), Some("Notes - draft"));
        assert_eq!(platform.cursor(window), Some(CursorShape::Text));
        assert!(matches!(platform.set_title(WindowId(5), "x"), Err(PlatformError::NoWindow(_))));
        assert!(matches!(
            platform.set_cursor(WindowId(5), CursorShape::Wait),
            Err(PlatformError::NoWindow(_))
        ));
        platform.close(window);
        assert_eq!((platform.title(window), platform.cursor(window)), (None, None));
    }

    #[test]
    fn a_test_pushes_the_events_the_window_server_would_tell_in_their_order() {
        let mut platform = Headless::default();
        let window = platform.open(&options()).unwrap();
        platform.events();
        platform.push(Event::Focus { window, focused: true });
        platform.push(Event::Close(window));
        platform.push(Event::Free(window));
        assert_eq!(
            platform.events(),
            [Event::Focus { window, focused: true }, Event::Close(window), Event::Free(window)]
        );
    }

    #[test]
    fn the_loop_does_not_wait_for_a_platform_that_holds_events_and_has_no_descriptor() {
        let mut waits = EventLoop::new().unwrap();
        let mut platform = Headless::default();
        platform.open(&options()).unwrap();
        assert_eq!(platform.fd().map(|_| ()), None);
        assert_eq!(platform.deadline(), None);
        waits.wait_with(&mut platform, &mut []).unwrap();
        assert!(matches!(platform.events()[..], [Event::Configure { .. }]));
        // With nothing to wait for the loop ends at the wake the test sends.
        let waker = waits.waker();
        waker.wake();
        assert!(waits.wait_with(&mut platform, &mut []).unwrap().woken);
    }
}
