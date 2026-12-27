// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of Atlas that the desktop has open by itself, for a drive or a
//! phone that was plugged in. A window that no press or key asked for opens
//! behind the one the person works in, so that nothing takes their typing.
//! Its button in the taskbar then calls for them until they go to it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui::shell::ShellList;
use window_protocols::shell::state;

use super::ATLAS;

/// How long Atlas has to open its window. One that comes later is taken for
/// the person's own.
const COMES_WITHIN: Duration = Duration::from_secs(15);

/// A window that was asked for and is not there yet.
#[derive(Clone, Debug)]
struct Awaited {
    /// The numbers of the windows that it is not.
    others: Vec<u64>,
    until: Instant,
}

/// The windows that opened by themselves and that the person did not go to.
#[derive(Debug, Default)]
pub struct ByItself {
    awaited: Vec<Awaited>,
    calling: Vec<u64>,
}

impl ByItself {
    /// Atlas is asked at `now` to open a window beside those of `list`.
    pub fn starts(&mut self, list: &ShellList, now: Instant) {
        let others = list.windows.iter().map(|window| window.id).collect();
        self.awaited.push(Awaited { others, until: now + COMES_WITHIN });
    }

    /// `list` at `now`, in which those of its windows call for the person that
    /// opened by themselves and that they did not go to yet.
    #[must_use]
    pub fn calls(&mut self, mut list: Arc<ShellList>, now: Instant) -> Arc<ShellList> {
        self.awaited.retain(|awaited| now < awaited.until);
        for window in list.windows.iter().filter(|w| w.launcher.as_deref() == Some(ATLAS)) {
            let is_it = |awaited: &Awaited| !awaited.others.contains(&window.id);
            if let Some(at) = self.awaited.iter().position(is_it) {
                self.awaited.remove(at);
                self.awaited.iter_mut().for_each(|left| left.others.push(window.id));
                self.calling.push(window.id);
            }
        }
        self.calling.retain(|id| {
            list.windows.iter().any(|window| window.id == *id && !window.is(state::ACTIVE))
        });
        if !self.calling.is_empty() {
            for window in &mut Arc::make_mut(&mut list).windows {
                if self.calling.contains(&window.id) {
                    window.state |= state::ATTENTION;
                }
            }
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use dukui::shell::ShellWindow;

    use super::*;

    fn window(id: u64, launcher: &str, state: u32) -> ShellWindow {
        ShellWindow { id, launcher: Some(launcher.to_owned()), state, ..ShellWindow::default() }
    }

    const NONE: [u64; 0] = [];

    /// The numbers of the windows of `windows` that call at `now`.
    fn calling(by_itself: &mut ByItself, windows: Vec<ShellWindow>, now: Instant) -> Vec<u64> {
        let list = Arc::new(ShellList { windows, ..ShellList::default() });
        let list = by_itself.calls(list, now);
        let calls = list.windows.iter().filter(|window| window.is(state::ATTENTION));
        calls.map(|window| window.id).collect()
    }

    #[test]
    fn a_window_that_opened_by_itself_calls_until_the_person_goes_to_it() {
        let (mut by_itself, now) = (ByItself::default(), Instant::now());
        let before = vec![window(3, ATLAS, 0), window(5, "web", state::ACTIVE)];
        by_itself.starts(&ShellList { windows: before.clone(), ..ShellList::default() }, now);
        assert_eq!(calling(&mut by_itself, before.clone(), now), NONE);
        let with = |more: ShellWindow| [before.clone(), vec![more]].concat();
        assert_eq!(calling(&mut by_itself, with(window(6, "terminal", 0)), now), NONE);
        assert_eq!(calling(&mut by_itself, with(window(7, ATLAS, 0)), now), [7]);
        assert_eq!(calling(&mut by_itself, with(window(7, ATLAS, 0)), now), [7]);
        assert_eq!(calling(&mut by_itself, with(window(7, ATLAS, state::ACTIVE)), now), NONE);
        assert_eq!(calling(&mut by_itself, with(window(7, ATLAS, 0)), now), NONE);
    }

    #[test]
    fn a_window_that_nothing_covers_or_that_the_person_opened_does_not_call() {
        let (mut by_itself, now) = (ByItself::default(), Instant::now());
        by_itself.starts(&ShellList::default(), now);
        assert_eq!(calling(&mut by_itself, vec![window(1, ATLAS, state::ACTIVE)], now), NONE);
        assert_eq!(calling(&mut by_itself, vec![window(2, ATLAS, 0)], now), NONE);
        by_itself.starts(&ShellList::default(), now);
        let late = now + COMES_WITHIN;
        assert_eq!(calling(&mut by_itself, vec![window(3, ATLAS, 0)], late), NONE);
    }

    #[test]
    fn two_drives_that_came_together_have_a_window_each_that_calls() {
        let (mut by_itself, now) = (ByItself::default(), Instant::now());
        by_itself.starts(&ShellList::default(), now);
        by_itself.starts(&ShellList::default(), now);
        let one = window(1, ATLAS, 0);
        assert_eq!(calling(&mut by_itself, vec![one.clone()], now), [1]);
        assert_eq!(calling(&mut by_itself, vec![one, window(2, ATLAS, 0)], now), [1, 2]);
    }
}
