// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar's buttons: the pinned apps and the running ones, what a
//! press on each does, which fit on the bar and where a dragged one goes.
//!
//! [`buttons`] is made anew from the list of windows each time it changes.
//! What the list does not say is kept in [`History`]: the order the apps
//! opened in, so that a window that closes or changes moves nothing, and
//! the apps that are starting. One [`History`] serves every screen.
//!
//! [`titles`] gives each window a button of its own where the person wants
//! that, [`measure`] says how large everything is, and [`ink`] how what is
//! on the bar's glass is read.

pub mod ink;
pub mod measure;
pub mod titles;

use std::time::{Duration, Instant};

use window_protocols::client::ShellWindow as Window;
use window_protocols::shell::{How, Progress, ScreenId, state};

use crate::apps::{App, Apps};
use crate::files::ATLAS;

/// How long a starting app's button fills in at the most.
pub const STARTING_FOR: Duration = Duration::from_secs(5);

/// The most windows looked at, twice what a search reads: no taskbar is of
/// use with more.
const WINDOWS_MOST: usize = 512;

/// The most apps that start at one time, far more than a person presses
/// within [`STARTING_FOR`].
const STARTING_MOST: usize = 16;

/// The most characters of a program's own name and of a window's title, as
/// long as a title bar has room for.
const NAME_MOST: usize = 64;

/// How many apps are pinned to the taskbar as it is built.
#[must_use]
pub fn pinned_as_built() -> usize {
    settings_file::desktop::Taskbar::default().pinned.len()
}

/// The most buttons that Super and a digit reach.
const NUMBERED: usize = 9;

/// Whose windows share a button.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    /// An app, by its launcher's ID.
    Launcher(String),
    /// A program with no launcher, by the application ID it gave itself.
    Program(String),
}

/// What tells the button of one app from that of another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    /// Whose it is.
    pub who: Who,
    /// Whether it runs as the administrator, which has a button apart.
    pub elevated: bool,
}

impl Key {
    pub(crate) fn of(window: &Window) -> Key {
        let who = match &window.launcher {
            Some(id) => Who::Launcher(id.clone()),
            None => Who::Program(window.program.clone()),
        };
        Key { who, elevated: window.elevated }
    }

    /// The launcher's ID, if it is an app's.
    #[must_use]
    pub fn launcher(&self) -> Option<&str> {
        match &self.who {
            Who::Launcher(id) => Some(id),
            Who::Program(_) => None,
        }
    }
}

/// A button on the bar: an app's, or that of one of its windows where each
/// window has its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Which {
    /// The app.
    pub key: Key,
    /// The window that the button is alone for, if it is.
    pub window: Option<u64>,
}

impl std::convert::From<Key> for Which {
    fn from(key: Key) -> Which {
        Which { key, window: None }
    }
}

#[derive(Debug)]
struct Starting {
    app: String,
    until: Instant,
    /// The highest window number there was: a later window is the one
    /// waited for.
    after: u64,
}

/// What the list of windows does not say of itself.
#[derive(Debug, Default)]
pub struct History {
    /// The running apps, in the order they opened.
    opened: Vec<Key>,
    starting: Vec<Starting>,
}

impl History {
    /// Takes in the windows of every screen at `now`, after each change of
    /// the list and when [`History::give_up_at`] is reached.
    pub fn windows(&mut self, windows: &[Window], now: Instant) {
        let windows = &windows[..windows.len().min(WINDOWS_MOST)];
        self.opened.retain(|key| windows.iter().any(|w| Key::of(w) == *key));
        let mut came: Vec<&Window> = windows.iter().collect();
        came.sort_by_key(|w| w.id);
        for window in came {
            let key = Key::of(window);
            if !self.opened.contains(&key) {
                self.opened.push(key);
            }
        }
        self.starting.retain(|s| {
            let shows = windows
                .iter()
                .any(|w| w.id > s.after && w.launcher.as_deref() == Some(s.app.as_str()));
            !shows && now < s.until
        });
    }

    /// The app `app` was asked to start at `now`, while `windows` were
    /// there.
    pub fn starting(&mut self, app: &str, windows: &[Window], now: Instant) {
        self.starting.retain(|s| s.app != app);
        if self.starting.len() == STARTING_MOST {
            self.starting.remove(0);
        }
        let after = windows.iter().map(|w| w.id).max().unwrap_or(0);
        self.starting.push(Starting { app: app.to_owned(), until: now + STARTING_FOR, after });
    }

    /// The app `app` was not started.
    pub fn failed(&mut self, app: &str) {
        self.starting.retain(|s| s.app != app);
    }

    /// When the next app is to be given up as starting, for the program's
    /// poll.
    #[must_use]
    pub fn give_up_at(&self) -> Option<Instant> {
        self.starting.iter().map(|s| s.until).min()
    }
}

/// One button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    /// Whose it is.
    pub key: Key,
    /// What it is called; empty for a program that did not say.
    pub name: String,
    /// Whether the person pinned it.
    pub pinned: bool,
    /// The window of it that has the keyboard, if one has.
    pub active: Option<u64>,
    /// Whether a window of it asks to be looked at.
    pub attention: bool,
    /// While it starts, when it is given up.
    pub starting: Option<Instant>,
    /// The windows on this screen and desktop, the last used first.
    pub windows: Vec<u64>,
    /// Its number for Super and a digit, from 1 to 9.
    pub number: Option<u8>,
    /// Whether it can be started as the administrator.
    pub can_elevate: bool,
    /// How far something of its windows is, of
    /// [`WHOLE`](window_protocols::shell::WHOLE), and for Atlas the work on
    /// files; none while there is nothing to say.
    pub progress: Option<(Progress, u32)>,
    /// How much waits in its app, or 0.
    pub badge: u32,
}

impl Button {
    /// Whether it has a window here.
    #[must_use]
    pub fn open(&self) -> bool {
        !self.windows.is_empty()
    }

    /// How many edges are stacked behind it: none for one window or none,
    /// one for two, and two for three or more.
    #[must_use]
    pub fn edges(&self) -> u8 {
        match self.windows.len() {
            0 | 1 => 0,
            2 => 1,
            _ => 2,
        }
    }
}

/// What the buttons are made of.
#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a> {
    /// The pinned launchers' IDs, in order (`taskbar.pinned`).
    pub pins: &'a [String],
    /// Every app.
    pub apps: &'a Apps,
    /// The windows of every screen.
    pub windows: &'a [Window],
    /// What was kept of them.
    pub history: &'a History,
    /// How far the work on files is, while there is any.
    pub work: Option<(Progress, u32)>,
    /// Whether the person can run a program as the administrator.
    pub administrator: bool,
}

/// `words` as a program gave them, for a button: its own name, where it has
/// no launcher, or a window's title. Empty where it gave none.
fn cut(words: &str) -> String {
    words.chars().filter(|c| !c.is_control()).take(NAME_MOST).collect()
}

/// The buttons of a taskbar that has the windows of the screens `shown`,
/// each with the desktop it shows: the pinned apps in the person's order,
/// then the running ones in the order they opened. While work on files
/// runs, Atlas is there with or without a window. A pin of an app that is
/// not there is not shown.
#[must_use]
pub fn buttons(inputs: &Inputs<'_>, shown: &[(ScreenId, u32)]) -> Vec<Button> {
    let shows = |window: &Window| {
        let mut screens = shown.iter().filter(|(screen, _)| window.screen == Some(*screen));
        screens.any(|(_, desktop)| window.desktop == *desktop || window.is(state::EVERYWHERE))
    };
    let here: Vec<&Window> =
        inputs.windows.iter().take(WINDOWS_MOST).filter(|w| shows(w)).collect();
    let pinned = inputs
        .pins
        .iter()
        .filter(|id| inputs.apps.get(id).is_some())
        .map(|id| (Key { who: Who::Launcher(id.clone()), elevated: false }, true));
    let pinned: Vec<(Key, bool)> = pinned.collect();
    let running = inputs
        .history
        .opened
        .iter()
        .filter(|key| !pinned.iter().any(|(pin, _)| pin == *key))
        .filter(|key| here.iter().any(|w| Key::of(w) == **key))
        .map(|key| (key.clone(), false));
    let atlas = Key { who: Who::Launcher(ATLAS.to_owned()), elevated: false };
    let mut keys: Vec<(Key, bool)> = pinned.iter().cloned().chain(running).collect();
    let works = inputs.work.is_some() && inputs.apps.get(ATLAS).is_some();
    if works && !keys.iter().any(|(key, _)| *key == atlas) {
        keys.push((atlas.clone(), false));
    }
    keys.into_iter()
        .enumerate()
        .map(|(at, (key, pinned))| {
            let mut windows: Vec<&Window> =
                here.iter().filter(|w| Key::of(w) == key).copied().collect();
            windows.sort_by(|a, b| b.used.cmp(&a.used).then(b.id.cmp(&a.id)));
            let app = key.launcher().and_then(|id| inputs.apps.get(id));
            let name = match (&key.who, app) {
                (_, Some(app)) => app.launcher.name.clone(),
                (Who::Launcher(id), None) => cut(id),
                (Who::Program(program), None) => cut(program),
            };
            let starting = key.launcher().filter(|_| !key.elevated).and_then(|id| {
                inputs.history.starting.iter().find(|s| s.app == id).map(|s| s.until)
            });
            Button {
                name,
                pinned,
                active: windows
                    .iter()
                    .find(|w| w.active() && !w.is(state::MINIMIZED))
                    .map(|w| w.id),
                attention: windows.iter().any(|w| w.is(state::ATTENTION)),
                starting,
                windows: windows.iter().map(|w| w.id).collect(),
                number: u8::try_from(at + 1).ok().filter(|_| at < NUMBERED),
                can_elevate: inputs.administrator && app.is_some_and(App::elevates),
                progress: inputs.work.filter(|_| key == atlas).or_else(|| progress_of(&windows)),
                badge: windows.iter().map(|w| w.badge).max().unwrap_or(0),
                key,
            }
        })
        .collect()
}

/// The progress of a button with the windows `windows`: the worst kind among
/// them, and the average share of those that have a share. Failed is worse
/// than paused, which is worse than normal; busy has no share.
fn progress_of(windows: &[&Window]) -> Option<(Progress, u32)> {
    let worst = [Progress::Failed, Progress::Paused, Progress::Normal, Progress::Busy];
    let kind = worst.into_iter().find(|&kind| windows.iter().any(|w| w.progress.0 == kind))?;
    let shares = windows
        .iter()
        .filter(|w| !matches!(w.progress.0, Progress::None | Progress::Busy))
        .map(|w| w.progress.1);
    let (sum, count) =
        shares.fold((0_u64, 0_u64), |(sum, count), share| (sum + u64::from(share), count + 1));
    Some((kind, sum.checked_div(count).unwrap_or(0) as u32))
}

/// How a button was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A press, Enter, or Super and its number.
    Plain,
    /// The middle button, Shift, or Super, Shift and its number.
    Another,
    /// Ctrl and Shift.
    Administrator,
}

/// What a press asks to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Start the app, or a window more of it.
    Start {
        /// Its launcher's ID.
        app: String,
        /// As whom.
        how: How,
    },
    /// Show this window.
    Show(u64),
    /// Minimize this window.
    Minimize(u64),
    /// Open the previews of the button's windows.
    Previews,
    /// Nothing can be done.
    Nothing,
}

/// What the press `how` on `button` does. With several windows a press
/// opens their previews.
#[must_use]
pub fn press(button: &Button, how: Press) -> Deed {
    let start = |how| match button.key.launcher() {
        Some(app) => Deed::Start { app: app.to_owned(), how },
        None => Deed::Nothing,
    };
    // A window more of an elevated app is elevated too.
    let own = if button.key.elevated { How::Administrator } else { How::Person };
    match how {
        Press::Another => start(own),
        Press::Administrator if button.can_elevate => start(How::Administrator),
        Press::Administrator => Deed::Nothing,
        Press::Plain => match (button.windows.as_slice(), button.active) {
            // The second press of a double click, or one of an impatient
            // person: the app is on its way.
            ([], _) if button.starting.is_some() => Deed::Nothing,
            ([], _) => start(own),
            (&[one], Some(active)) if one == active => Deed::Minimize(one),
            (&[one], _) => Deed::Show(one),
            _ => Deed::Previews,
        },
    }
}

/// Which buttons are on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The size of each.
    pub size: u32,
    /// The buttons on the bar, by their place in the list, in order.
    pub shown: Vec<usize>,
    /// The buttons in the "more" list, which has a button of its own at the
    /// end of the bar when this is not empty.
    pub more: Vec<usize>,
}

/// How `count` buttons lie in `width` points with `gap` between two: at the
/// first of `sizes` that they all fit at, or else at the last. The one of
/// the active window, number `active` of them, is always on the bar.
#[must_use]
pub fn fit(count: usize, active: Option<usize>, (width, gap): (u32, u32), sizes: [u32; 2]) -> Row {
    let all: Vec<usize> = (0..count).collect();
    let holds = |size: u32| {
        let pitch = size.saturating_add(gap).max(1);
        usize::try_from(width.saturating_add(gap) / pitch).unwrap_or(usize::MAX)
    };
    for size in sizes {
        if count <= holds(size) {
            return Row { size, shown: all, more: Vec::new() };
        }
    }
    let [_, small] = sizes;
    // The "more" button takes a place.
    let places = holds(small).saturating_sub(1).max(usize::from(active.is_some()));
    let mut shown: Vec<usize> = (0..places.min(count)).collect();
    if let (Some(active), Some(last)) = (active, shown.last_mut())
        && active >= places
    {
        *last = active;
    }
    let more = all.into_iter().filter(|at| !shown.contains(at)).collect();
    Row { size: small, shown, more }
}

/// Where an app was dragged from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// A taskbar, which can be another screen's.
    Taskbar,
    /// The Super menu.
    SuperMenu,
}

/// The pins once the app of `button` is dragged from `from` to `place`, the
/// place it is to have among `buttons`; none when that changes nothing.
/// `pins` are all of the person's, those not shown included, which stay
/// where they are.
///
/// A pin moves among the pins. A running app dropped among them is pinned,
/// and an app from the Super menu wherever it is dropped. A pin dropped
/// beyond them is taken out if the app runs, and stays on the bar where it
/// runs; one that does not run has nowhere else to be, and goes to the end
/// of the pins.
#[must_use]
pub fn drop_at(
    buttons: &[Button],
    button: &Key,
    from: From,
    place: usize,
    pins: &[String],
) -> Option<Vec<String>> {
    let id = button.launcher().filter(|_| !button.elevated)?;
    let shown: Vec<&str> =
        buttons.iter().filter(|b| b.pinned).filter_map(|b| b.key.launcher()).collect();
    let there = buttons.iter().position(|b| b.key == *button);
    let pinned = pins.iter().any(|pin| pin == id);
    if there == Some(place) || (from == From::Taskbar && !pinned && place > shown.len()) {
        return None;
    }
    if let Some(at) = there
        && pinned
        && buttons[at].open()
        && place >= shown.len()
    {
        return Some(pins.iter().filter(|pin| *pin != id).cloned().collect());
    }
    put(pins, &shown, id, place)
}

/// `pins` once `id` has the place `place` among `shown`, those of them that
/// show; none when that changes nothing. The others keep their order.
#[must_use]
pub fn put(pins: &[String], shown: &[&str], id: &str, place: usize) -> Option<Vec<String>> {
    let mut new: Vec<String> = pins.iter().filter(|pin| *pin != id).cloned().collect();
    let next = shown.iter().filter(|&&pin| pin != id).nth(place);
    let at = next.and_then(|next| new.iter().position(|pin| pin == next));
    new.insert(at.unwrap_or(new.len()), id.to_owned());
    (new != pins).then_some(new)
}

#[cfg(test)]
mod tests;
