// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What opens over everything to show the windows: Alt+Tab's panel
//! ([`crate::switcher`]), Spread ([`crate::spread`]) and the desktops'
//! overview ([`crate::overview`]). All list the same [`Entry`] for each
//! window, read here from what the window server tells.

use dukui::layout::{Point, Rect, Size};
use settings_file::desktop::{Reach, Switcher as Rule};
use window_protocols::client::{ShellDesktops, ShellWindow};
use window_protocols::shell::{ScreenId, state};

use crate::apps::Apps;
use crate::overview::Overview;
use crate::spread::Spread;
use crate::switcher::Switcher;
use crate::taskbar::Key;
use crate::taskbar::measure::Free;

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
    /// It does not because the person paused its program.
    pub paused: bool,
    /// What it shows is not saved.
    pub edited: bool,
    /// It has the keyboard.
    pub active: bool,
    /// Larger the later it had the keyboard.
    pub used: u32,
    /// The place in its screen's row of the desktop it is on, where that is
    /// not the one that shows.
    pub elsewhere: Option<u32>,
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
        paused: window.is(state::PAUSED),
        edited: window.is(state::EDITED),
        active: window.active(),
        used: window.used,
        elsewhere: None,
    }
}

/// A screen as the views lay the windows out on it, in its points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// The screen.
    pub screen: ScreenId,
    /// Its corner among the screens.
    pub at: (i32, i32),
    /// Its size.
    pub size: (u32, u32),
    /// What its taskbar leaves of it, which the panel of a view fills.
    pub free: Free,
}

impl Area {
    /// How large the panel is in its lengths, at the text size `text` as a
    /// factor.
    #[must_use]
    pub fn room(&self, text: f64) -> Size {
        let (width, height) = self.free.size();
        Size::new(f64::from(width) / text, f64::from(height) / text)
    }

    /// Where on the screen `place` of the panel lies, which is in lengths.
    #[must_use]
    pub fn on_screen(&self, place: Rect, text: f64) -> Rect {
        let corner = Point::new(
            f64::from(self.free.left) + place.left() * text,
            f64::from(self.free.top) + place.top() * text,
        );
        Rect::new(corner, Size::new(place.width() * text, place.height() * text))
    }

    /// As [`Area::on_screen`], in whole points for the window server.
    #[must_use]
    pub fn target(&self, place: Rect, text: f64) -> (i32, i32, u32, u32) {
        let place = self.on_screen(place, text);
        (
            place.left().round() as i32,
            place.top().round() as i32,
            place.width().round() as u32,
            place.height().round() as u32,
        )
    }
}

/// The windows that `takes` has of those of `windows`, each with whether it
/// is on a desktop that shows: the last used first, and the minimized ones
/// after all others in the same order.
fn listed(
    windows: &[ShellWindow],
    desktops: &[ShellDesktops],
    apps: &Apps,
    takes: impl Fn(&ShellWindow, ScreenId, bool) -> bool,
) -> Vec<Entry> {
    let shown = |screen| desktops.iter().find(|d| d.screen == screen).map_or(0, |d| d.shown);
    let mut entries: Vec<Entry> = windows
        .iter()
        .take(WINDOWS_MOST)
        .filter_map(|window| {
            let screen = window.screen?;
            let here = window.desktop == shown(screen) || window.is(state::EVERYWHERE);
            takes(window, screen, here).then(|| Entry {
                elsewhere: (!here).then_some(window.desktop),
                ..entry(window, screen, apps)
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        (a.minimized.cmp(&b.minimized)).then(b.used.cmp(&a.used)).then(b.id.cmp(&a.id))
    });
    entries
}

/// The windows of the desktops that show, on every screen, as [`listed`]
/// orders them.
#[must_use]
pub fn entries(windows: &[ShellWindow], desktops: &[ShellDesktops], apps: &Apps) -> Vec<Entry> {
    listed(windows, desktops, apps, |_, _, here| here)
}

/// The windows that Alt+Tab's panel has by `rule` for a person on the screen
/// `on`, as [`listed`] orders them. A window that is everywhere is on each
/// desktop, and of the tabs of a frame the one that shows stands for all.
#[must_use]
pub fn switched(
    windows: &[ShellWindow],
    desktops: &[ShellDesktops],
    apps: &Apps,
    rule: &Rule,
    on: ScreenId,
) -> Vec<Entry> {
    listed(windows, desktops, apps, |window, screen, here| {
        (here || rule.desktops == Reach::All)
            && (screen == on || rule.screens == Reach::All)
            && (rule.minimized || !window.is(state::MINIMIZED))
            && !window.is(state::BEHIND)
    })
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
    use settings_file::desktop::Edge;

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

    /// The screen number `id` of the toolkit's tests, over the usual taskbar.
    pub(crate) fn area(id: u32) -> Area {
        let screen = dukui::testing::screen(id);
        let size = (screen.size.width, screen.size.height);
        let free = Free::of(size, Edge::Bottom, 40);
        Area { screen: screen.id, at: screen.place, size, free }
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
    fn alt_tab_has_the_windows_that_its_settings_say() {
        let mut windows: Vec<_> = (1..=4).map(|id| window(id, "a", id as u32)).collect();
        windows[1].desktop = 1;
        windows[2].screen = Some(ScreenId(2));
        windows[3].state = state::MINIMIZED;
        let listed = |rule: Rule, on| {
            let apps = Apps::default();
            switched(&windows, &[], &apps, &rule, ScreenId(on))
        };
        let built = Rule::default();
        assert_eq!(ids(&listed(built, 1)), [3, 1, 4]);
        let every = Rule { desktops: Reach::All, ..built };
        assert_eq!(ids(&listed(every, 1)), [3, 2, 1, 4]);
        let elsewhere: Vec<_> = listed(every, 1).iter().map(|entry| entry.elsewhere).collect();
        assert_eq!(elsewhere, [None, Some(1), None, None]);
        let own = Rule { screens: Reach::This, ..built };
        assert_eq!(ids(&listed(own, 1)), [1, 4]);
        assert_eq!(ids(&listed(own, 2)), [3]);
        let shown = Rule { minimized: false, ..built };
        assert_eq!(ids(&listed(shown, 1)), [3, 1]);
        // A tab behind another is in the overview, and its frame here.
        windows[2].state = state::BEHIND;
        assert_eq!(ids(&switched(&windows, &[], &Apps::default(), &built, ScreenId(1))), [1, 4]);
        assert_eq!(ids(&entries(&windows, &[], &Apps::default())), [3, 1, 4]);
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
