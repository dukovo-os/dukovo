// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What opens over everything to show the windows: Alt+Tab's panel
//! ([`crate::switcher`]), Spread ([`crate::spread`]) and the desktops'
//! overview ([`crate::overview`]). All list the same [`Entry`] for each
//! window, read here from what the window server tells.

use dukui::layout::{Point, Rect, Size};
use window_protocols::client::{ShellDesktops, ShellWindow};
use window_protocols::shell::{ScreenId, state};

use crate::apps::Apps;
use crate::overview::Overview;
use crate::spread::Spread;
use crate::switcher::Switcher;
use crate::taskbar::Key;

/// The most windows looked at, as for the taskbar: no list of them is of use
/// with more.
const WINDOWS_MOST: usize = 512;

/// The most characters of a window's title or a program's own name, as long
/// as any card or label has room for.
const TEXT_MOST: usize = 256;

/// What lies over everything.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    /// Alt+Tab's panel.
    Switcher(Switcher),
    /// Every window side by side.
    Spread(Spread),
    /// The desktop's windows over the row of desktops.
    Overview(Box<Overview>),
}

/// A window as the views show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The window server's number of it.
    pub id: u64,
    /// Its title.
    pub title: String,
    /// Its app's name; empty for a program that did not give one.
    pub app: String,
    /// Which app it is, as the taskbar tells apps apart.
    pub key: Key,
    /// Its screen.
    pub screen: ScreenId,
    /// Its place on that screen, in the screen's points.
    pub place: Rect,
    /// It is minimized.
    pub minimized: bool,
    /// Its contents are not to be shown.
    pub private: bool,
    /// It does not answer.
    pub stuck: bool,
    /// It has the keyboard.
    pub active: bool,
    /// Larger the later it had the keyboard.
    pub used: u32,
}

/// `text` without control characters, cut to [`TEXT_MOST`].
fn cleaned(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(TEXT_MOST).collect()
}

fn entry(window: &ShellWindow, screen: ScreenId, apps: &Apps) -> Entry {
    let launcher = window.launcher.as_deref();
    let app = launcher.and_then(|id| apps.get(id));
    let name = match app {
        Some(app) => app.launcher.name.clone(),
        None => cleaned(launcher.unwrap_or(&window.program)),
    };
    let (x, y, width, height) = window.place;
    Entry {
        id: window.id,
        title: cleaned(&window.title),
        app: name,
        key: Key::of(window),
        screen,
        place: Rect::new(
            Point::new(f64::from(x), f64::from(y)),
            Size::new(f64::from(width), f64::from(height)),
        ),
        minimized: window.is(state::MINIMIZED),
        private: window.is(state::PRIVATE),
        stuck: window.is(state::STUCK),
        active: window.active(),
        used: window.used,
    }
}

/// The windows of the desktops that show, on every screen: the last used
/// first, and the minimized ones after all others in the same order.
#[must_use]
pub fn entries(windows: &[ShellWindow], desktops: &[ShellDesktops], apps: &Apps) -> Vec<Entry> {
    let shown = |screen| desktops.iter().find(|d| d.screen == screen).map_or(0, |d| d.shown);
    let mut entries: Vec<Entry> = windows
        .iter()
        .take(WINDOWS_MOST)
        .filter_map(|window| {
            let screen = window.screen?;
            let here = window.desktop == shown(screen) || window.is(state::EVERYWHERE);
            here.then(|| entry(window, screen, apps))
        })
        .collect();
    entries.sort_by(|a, b| {
        (a.minimized.cmp(&b.minimized)).then(b.used.cmp(&a.used)).then(b.id.cmp(&a.id))
    });
    entries
}

/// The place of the window the person works in: the one with the keyboard,
/// or else the last used that shows.
#[must_use]
pub fn present(entries: &[Entry]) -> Option<usize> {
    let active = entries.iter().position(|entry| entry.active && !entry.minimized);
    active.or_else(|| (!entries.is_empty()).then_some(0))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The window `id` of `app` on screen 1, used at `used`, 400 by 300.
    pub(crate) fn window(id: u64, app: &str, used: u32) -> ShellWindow {
        ShellWindow {
            id,
            title: format!("{app} {id}"),
            launcher: Some(app.to_owned()),
            program: app.to_owned(),
            screen: Some(ScreenId(1)),
            used,
            place: (0, 0, 400, 300),
            ..ShellWindow::default()
        }
    }

    fn ids(entries: &[Entry]) -> Vec<u64> {
        entries.iter().map(|entry| entry.id).collect()
    }

    fn read(windows: &[ShellWindow]) -> Vec<Entry> {
        entries(windows, &[], &Apps::default())
    }

    #[test]
    fn the_last_used_come_first_and_minimized_ones_after_all_others() {
        let mut windows =
            vec![window(1, "a", 5), window(2, "a", 9), window(3, "b", 7), window(4, "b", 8)];
        windows[1].state = state::MINIMIZED;
        windows[2].state = state::MINIMIZED;
        assert_eq!(ids(&read(&windows)), [4, 1, 2, 3]);
    }

    #[test]
    fn only_windows_of_the_desktop_that_shows_are_listed_on_every_screen() {
        let mut windows = vec![window(1, "a", 1), window(2, "a", 2), window(3, "a", 3)];
        windows[0].desktop = 1;
        windows[1].screen = Some(ScreenId(2));
        windows[2].desktop = 2;
        windows[2].state = state::EVERYWHERE;
        let desktops = [ShellDesktops {
            screen: ScreenId(1),
            row: vec![1, 2],
            shown: 1,
            arranged: false,
            layouts: vec![],
        }];
        let listed = entries(&windows, &desktops, &Apps::default());
        assert_eq!(ids(&listed), [3, 2, 1]);
        windows[0].desktop = 0;
        assert_eq!(ids(&entries(&windows, &desktops, &Apps::default())), [3, 2]);
    }

    #[test]
    fn a_window_s_words_hold_no_control_character_and_are_cut() {
        let mut shown = window(1, "a", 1);
        shown.title = format!("a\n{}", "b".repeat(1000));
        let title = &read(&[shown])[0].title;
        assert_eq!(title.chars().count(), TEXT_MOST);
        assert!(!title.contains('\n'));
    }

    #[test]
    fn the_present_window_has_the_keyboard_or_was_used_last() {
        let mut windows = vec![window(1, "a", 1), window(2, "a", 2)];
        assert_eq!(present(&read(&windows)), Some(0));
        windows[0].state = state::ACTIVE;
        assert_eq!(present(&read(&windows)), Some(1));
        assert_eq!(present(&[]), None);
    }
}
