// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers of the app's windows, by which clients name them: from 1,
//! in the order the windows were first seen, and never one of a window
//! that closed. The service hears which there are whenever that changes,
//! the one used last first. A private window has no number, and the app
//! host names none here.

use dukui_actions_protocol::{FromApp, Window};

use crate::window::WindowId;

/// The windows clients may name.
#[derive(Debug, Default)]
pub(crate) struct Windows {
    /// The open ones, each with its number.
    numbers: Vec<(WindowId, u32)>,
    /// The last number given.
    last: u32,
    /// What the service was told last.
    told: Vec<Window>,
}

impl Windows {
    /// The number of `window`, its own from the first time it is asked for.
    pub(crate) fn number(&mut self, window: WindowId) -> u32 {
        if let Some((_, number)) = self.numbers.iter().find(|(had, _)| *had == window) {
            return *number;
        }
        self.last += 1;
        self.numbers.push((window, self.last));
        self.last
    }

    /// Lets the numbers go of the windows that `is_open` says are closed.
    pub(crate) fn keep(&mut self, is_open: impl Fn(WindowId) -> bool) {
        self.numbers.retain(|(window, _)| is_open(*window));
    }

    /// The first message to a service that connected names `windows`.
    pub(crate) fn greeted(&mut self, windows: Vec<Window>) -> Vec<Window> {
        self.told.clone_from(&windows);
        windows
    }

    /// What the service is told when `windows` are not those it knows of.
    pub(crate) fn tell(&mut self, windows: Vec<Window>) -> Option<FromApp> {
        if windows == self.told {
            return None;
        }
        self.told.clone_from(&windows);
        Some(FromApp::Windows { windows })
    }
}

#[cfg(test)]
mod tests {
    use dukui_actions_protocol::{FromApp, Window};

    use super::Windows;
    use crate::window::WindowId;

    fn listed(numbers: &[u32]) -> Vec<Window> {
        numbers.iter().map(|&number| Window { number, surface: 10 + number }).collect()
    }

    #[test]
    fn a_window_keeps_its_number_and_a_closed_one_s_is_not_given_again() {
        let mut windows = Windows::default();
        let (first, second, third) = (WindowId::new(), WindowId::new(), WindowId::new());
        assert_eq!((windows.number(first), windows.number(second)), (1, 2));
        assert_eq!(windows.number(first), 1);

        windows.keep(|window| window == first);
        assert_eq!((windows.number(third), windows.number(first)), (3, 1));
    }

    #[test]
    fn the_service_is_told_of_the_windows_only_when_they_or_their_order_change() {
        let mut windows = Windows::default();
        windows.greeted(listed(&[1, 2]));
        assert_eq!(windows.tell(listed(&[1, 2])), None);
        let other_way = Some(FromApp::Windows { windows: listed(&[2, 1]) });
        assert_eq!(windows.tell(listed(&[2, 1])), other_way);
        assert_eq!(windows.tell(listed(&[2, 1])), None);
        assert_eq!(windows.tell(Vec::new()), Some(FromApp::Windows { windows: Vec::new() }));
    }
}
