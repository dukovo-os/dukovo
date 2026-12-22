// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A drag of the app's on the platform with no screen, carried as windowd
//! carries one (ADR 0844): the app starts it from a window
//! ([`crate::Platform::start_drag`]), a test moves it over the app's
//! windows ([`Headless::drag_to`]) and off them ([`Headless::drag_off`]),
//! and lets it go ([`Headless::let_go_drag`]), which drops it where the
//! app said that a drop does something ([`crate::Platform::set_drop`]).
//! Escape, or the window it started from closing, cancels it
//! ([`Headless::cancel_drag`]).

use super::{Headless, refused};
use crate::{DragEvent, DropEffect, Event, PlatformError, WindowId};

/// The app's drag, while one runs.
#[derive(Debug)]
pub(super) struct Drag {
    /// The window it started from.
    from: WindowId,
    /// The window it is over and where on it, if it is over one.
    over: Option<(WindowId, f64, f64)>,
    /// What the app last said a drop there does.
    effect: Option<DropEffect>,
}

impl Headless {
    /// The window the app last brought forward, if it is open.
    pub fn active(&self) -> Option<WindowId> {
        self.active.filter(|window| self.windows.contains_key(window))
    }

    /// The window the app's drag started from, while one runs. One that
    /// windowd would refuse, as the press ended already, runs here.
    pub fn dragging(&self) -> Option<WindowId> {
        self.drag.as_ref().map(|drag| drag.from)
    }

    /// What the app last said a drop of its drag does where it is.
    pub fn drop_effect(&self) -> Option<DropEffect> {
        self.drag.as_ref()?.effect
    }

    /// The pointer carries the app's drag to (`x`, `y`) on its window
    /// `window`, which the app is told if a drag runs and that window is
    /// open: the drag comes onto it, after it left another, or moves.
    pub fn drag_to(&mut self, window: WindowId, (x, y): (f64, f64)) {
        if !self.windows.contains_key(&window) {
            return;
        }
        if self.drag.as_ref().is_some_and(|drag| drag.over.is_none_or(|(had, ..)| had != window)) {
            self.drag_off();
            self.events.push_back(Event::Drag { window, event: DragEvent::Enter { x, y } });
        } else if self.drag.is_some() {
            self.events.push_back(Event::Drag { window, event: DragEvent::Motion { x, y } });
        }
        if let Some(drag) = &mut self.drag {
            drag.over = Some((window, x, y));
        }
    }

    /// The pointer carries the app's drag off the window it is over, to
    /// none of the app's.
    pub fn drag_off(&mut self) {
        let Some(drag) = &mut self.drag else { return };
        drag.effect = None;
        if let Some((window, ..)) = drag.over.take() {
            self.events.push_back(Event::Drag { window, event: DragEvent::Leave });
        }
    }

    /// The person lets go of the app's drag: it is dropped where it is,
    /// if the app said that a drop there does something, and canceled
    /// otherwise.
    pub fn let_go_drag(&mut self) {
        let dropped = self.drag.as_mut().and_then(|drag| {
            drag.effect?;
            drag.over.take()
        });
        let Some((window, x, y)) = dropped else { return self.cancel_drag() };
        self.drag = None;
        self.events.push_back(Event::Drag { window, event: DragEvent::Drop { x, y } });
        self.events.push_back(Event::DragEnded { dropped: true });
    }

    /// The window server ends the app's drag, if one runs, with nothing
    /// dropped.
    pub fn cancel_drag(&mut self) {
        self.drag_off();
        if self.drag.take().is_some() {
            self.events.push_back(Event::DragEnded { dropped: false });
        }
    }

    /// The app starts a drag from `window`.
    pub(super) fn start_dragging(&mut self, window: WindowId) -> Result<(), PlatformError> {
        if !self.windows.contains_key(&window) {
            return Err(PlatformError::NoWindow(window));
        }
        if self.drag.is_some() {
            return Err(refused("a drag of the app's runs already"));
        }
        self.drag = Some(Drag { from: window, over: None, effect: None });
        Ok(())
    }

    /// The app says what a drop of its drag does where it is.
    pub(super) fn take_effect(&mut self, effect: Option<DropEffect>) {
        if let Some(drag) = self.drag.as_mut().filter(|drag| drag.over.is_some()) {
            drag.effect = effect;
        }
    }

    /// The app ends its drag, of which it is told nothing more.
    pub(super) fn end_dragging(&mut self) {
        self.drag = None;
        self.events.retain(|event| !matches!(event, Event::DragEnded { .. }));
    }

    /// The window `window` closed: a drag from it is canceled, and one
    /// over it is over no window.
    pub(super) fn drag_window_closed(&mut self, window: WindowId) {
        let Some(drag) = &mut self.drag else { return };
        if drag.over.is_some_and(|(over, ..)| over == window) {
            (drag.over, drag.effect) = (None, None);
        }
        if drag.from == window {
            self.cancel_drag();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Headless;
    use crate::{DragEvent, DropEffect, Event, Platform, Size, WindowId, WindowOptions};

    fn two_windows() -> (Headless, WindowId, WindowId) {
        let mut platform = Headless::default();
        let options = WindowOptions {
            title: "Notes".into(),
            app_id: "org.example.notes".into(),
            size: Size { width: 320, height: 200 },
            ..WindowOptions::default()
        };
        let first = platform.open(&options).unwrap();
        let second = platform.open(&options).unwrap();
        platform.events();
        (platform, first, second)
    }

    fn told(window: WindowId, event: DragEvent) -> Event {
        Event::Drag { window, event }
    }

    #[test]
    fn a_drag_is_told_over_each_window_and_dropped_where_the_app_takes_it() {
        let (mut platform, first, second) = two_windows();
        platform.drag_to(first, (1.0, 1.0));
        assert!(platform.events().is_empty(), "no drag runs");
        platform.start_drag(first).unwrap();
        assert_eq!(platform.dragging(), Some(first));
        platform.drag_to(first, (1.0, 1.0));
        platform.drag_to(second, (4.0, 5.0));
        platform.set_drop(Some(DropEffect::Copy));
        platform.let_go_drag();
        assert_eq!(platform.dragging(), None);
        assert_eq!(
            platform.events(),
            [
                told(first, DragEvent::Enter { x: 1.0, y: 1.0 }),
                told(first, DragEvent::Leave),
                told(second, DragEvent::Enter { x: 4.0, y: 5.0 }),
                told(second, DragEvent::Drop { x: 4.0, y: 5.0 }),
                Event::DragEnded { dropped: true },
            ]
        );
    }

    #[test]
    fn a_drag_let_go_where_a_drop_does_nothing_leaves_and_is_canceled() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first).unwrap();
        platform.drag_to(second, (4.0, 5.0));
        platform.set_drop(Some(DropEffect::Move));
        platform.set_drop(None);
        platform.events();
        platform.let_go_drag();
        let ended = [told(second, DragEvent::Leave), Event::DragEnded { dropped: false }];
        assert_eq!(platform.events(), ended);
        platform.cancel_drag();
        assert!(platform.events().is_empty(), "the drag ended already");
    }

    #[test]
    fn a_window_the_drag_comes_to_takes_nothing_until_the_app_says() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first).unwrap();
        platform.set_drop(Some(DropEffect::Copy));
        assert_eq!(platform.drop_effect(), None, "the drag is over no window");
        platform.drag_to(first, (1.0, 1.0));
        platform.set_drop(Some(DropEffect::Copy));
        platform.drag_to(first, (2.0, 1.0));
        assert_eq!(platform.drop_effect(), Some(DropEffect::Copy));
        platform.drag_to(second, (1.0, 1.0));
        assert_eq!(platform.drop_effect(), None);
    }

    #[test]
    fn a_drag_the_app_ends_is_told_nothing_more() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first).unwrap();
        platform.cancel_drag();
        platform.end_drag();
        platform.drag_to(second, (1.0, 1.0));
        assert_eq!(platform.dragging(), None);
        assert!(platform.events().is_empty());
    }

    #[test]
    fn a_drag_ends_with_nothing_dropped_when_its_window_closes() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(first).unwrap();
        platform.drag_to(second, (1.0, 1.0));
        platform.events();
        platform.close(second);
        assert_eq!(platform.dragging(), Some(first));
        platform.close(first);
        assert_eq!(platform.events(), [Event::DragEnded { dropped: false }]);
    }

    #[test]
    fn a_drag_from_a_closed_window_or_beside_another_is_refused() {
        let (mut platform, first, second) = two_windows();
        platform.start_drag(second).unwrap();
        assert!(platform.start_drag(second).is_err());
        platform.end_drag();
        platform.close(first);
        assert!(platform.start_drag(first).is_err());
        assert_eq!(platform.dragging(), None);
    }
}
