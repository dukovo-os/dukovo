// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which buttons the bar has and how long they are, where an app has one
//! for all its windows or each window one of its own with its title
//! (`taskbar.labels`).

use settings_file::desktop::Labels;
use window_protocols::client::ShellWindow as Window;
use window_protocols::shell::state;

use super::measure::Measures;
use super::{Button, Row, Which, cut, fit, progress_of};

/// The room between two buttons, in points.
pub const GAP: u32 = 4;

/// The room before the first of them and after the last.
pub const BESIDE: f64 = 6.0;

/// A button on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The app's button, of which this has one window or all of them.
    pub button: Button,
    /// The window that it is alone for, if it is.
    pub window: Option<u64>,
    /// The words beside its icon.
    pub label: Option<String>,
    /// The place of its app among the apps, which is where one that is
    /// dropped on it goes.
    pub place: usize,
}

impl Slot {
    /// What tells it from the others.
    #[must_use]
    pub fn which(&self) -> Which {
        Which { key: self.button.key.clone(), window: self.window }
    }
}

/// The buttons, and which of them are on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    /// All of them.
    pub slots: Vec<Slot>,
    /// Those on the bar and those behind "more", by their place in `slots`,
    /// and how large each is.
    pub row: Row,
    /// How long one with words beside its icon is.
    pub long: u32,
}

impl Laid {
    /// The place among the slots of the button `which`, or of the first of
    /// its app where that is not there.
    #[must_use]
    pub fn at(&self, which: &Which) -> Option<usize> {
        let own = self.slots.iter().position(|slot| slot.which() == *which);
        own.or_else(|| self.slots.iter().position(|slot| slot.button.key == which.key))
    }

    /// How long the button `slot` of the bar `measures` is along it.
    #[must_use]
    pub fn length(&self, slot: &Slot, measures: &Measures) -> u32 {
        if slot.label.is_some() && !measures.is_side() { self.long } else { self.row.size }
    }

    /// Where the middle of the button at `at` of the slots lies along the
    /// bar, from its start; that of the "more" button for one that is in
    /// its list.
    #[must_use]
    pub fn middle(&self, at: usize, measures: &Measures) -> f64 {
        let length = |at: usize| self.slots.get(at).map_or(0, |slot| self.length(slot, measures));
        let before = self.row.shown.iter().take_while(|&&shown| shown != at);
        let start: u32 = before.map(|&at| length(at) + GAP).sum();
        let own = if self.row.shown.contains(&at) { length(at) } else { self.row.size };
        f64::from(measures.orb_place()) + BESIDE + f64::from(start) + f64::from(own) / 2.0
    }
}

/// Lays `buttons`, whose windows are among `windows`, in `room` points of a
/// bar of `measures` with `gap` between two.
#[must_use]
pub fn lay(
    buttons: &[Button],
    windows: &[Window],
    labels: Labels,
    (room, gap): (u32, u32),
    measures: &Measures,
) -> Laid {
    if labels != Labels::Never {
        let slots = by_window(buttons, windows, measures.is_wide());
        let laid = if measures.is_side() {
            in_column(slots, room, gap, measures)
        } else {
            in_row(slots, room, gap, measures)
        };
        // A button for each window is worth it only with whole titles, but
        // where the person always wants them.
        let whole = laid.row.more.is_empty() && laid.long >= long(measures);
        if labels == Labels::Always || whole {
            return laid;
        }
    }
    let whole = |(place, button): (usize, &Button)| {
        // A column that is wide has the room for the app's name.
        let label = measures.is_wide().then(|| button.name.clone());
        Slot { button: button.clone(), window: None, label, place }
    };
    in_column(buttons.iter().enumerate().map(whole).collect(), room, gap, measures)
}

/// How long a button with all of its title is.
fn long(measures: &Measures) -> u32 {
    measures.buttons()[0] + if measures.is_side() { 0 } else { measures.labels()[0] }
}

/// A button for each window of `buttons`, in the order they opened. An app
/// that is only pinned keeps its one, which has its name in a `wide` column
/// and no title elsewhere.
fn by_window(buttons: &[Button], windows: &[Window], wide: bool) -> Vec<Slot> {
    let mut slots = Vec::new();
    for (place, button) in buttons.iter().enumerate() {
        let mut own: Vec<&Window> =
            windows.iter().filter(|window| button.windows.contains(&window.id)).collect();
        own.sort_by_key(|window| window.id);
        if own.is_empty() {
            let label = wide.then(|| button.name.clone());
            slots.push(Slot { button: button.clone(), window: None, label, place });
        }
        for (nth, window) in own.into_iter().enumerate() {
            let title = cut(&window.title);
            let button = Button {
                active: button.active.filter(|active| *active == window.id),
                attention: window.is(state::ATTENTION),
                windows: vec![window.id],
                progress: progress_of(&[window]),
                badge: window.badge,
                // The number presses the app, whose first button shows it.
                number: button.number.filter(|_| nth == 0),
                ..button.clone()
            };
            let label = if title.is_empty() { button.name.clone() } else { title };
            slots.push(Slot { button, window: Some(window.id), label: Some(label), place });
        }
    }
    slots
}

fn active(slots: &[Slot]) -> Option<usize> {
    slots.iter().position(|slot| slot.button.active.is_some())
}

/// `slots` where each takes as much of the bar as its icon does.
fn in_column(slots: Vec<Slot>, room: u32, gap: u32, measures: &Measures) -> Laid {
    let row = fit(slots.len(), active(&slots), (room, gap), measures.buttons());
    Laid { row, long: long(measures), slots }
}

/// `slots` beside each other: those with a title as long as there is room
/// for, and behind "more" what has none at the shortest.
fn in_row(slots: Vec<Slot>, room: u32, gap: u32, measures: &Measures) -> Laid {
    let [side, _] = measures.buttons();
    let least = side + measures.labels()[1];
    let count = |of: usize| u32::try_from(of).unwrap_or(u32::MAX);
    let titled = count(slots.iter().filter(|slot| slot.label.is_some()).count());
    let others = count(slots.len()) - titled;
    let taken = others.saturating_mul(side + gap).saturating_add(titled.saturating_mul(gap));
    let each = room.saturating_add(gap).saturating_sub(taken) / titled.max(1);
    let row = if titled == 0 || each < least {
        let row = fit(slots.len(), active(&slots), (room, gap), [least; 2]);
        Row { size: side, ..row }
    } else {
        Row { size: side, shown: (0..slots.len()).collect(), more: Vec::new() }
    };
    Laid { row, long: each.clamp(least, long(measures)), slots }
}

#[cfg(test)]
mod tests {
    use settings_file::desktop::{Edge, Taskbar};

    use super::*;
    use crate::taskbar::{Key, Who};

    /// Three apps: a pin that does not run, one with the windows 1 and 4,
    /// which is active, and one with the window 2.
    fn three() -> (Vec<Button>, Vec<Window>) {
        let button = |name: &str, windows: &[u64], number| Button {
            key: Key { who: Who::Launcher(name.to_lowercase()), elevated: false },
            name: name.into(),
            pinned: windows.is_empty(),
            active: windows.contains(&4).then_some(4),
            attention: false,
            starting: None,
            windows: windows.to_vec(),
            number: Some(number),
            can_elevate: false,
            progress: None,
            badge: 0,
        };
        let window = |id, title: &str| Window { id, title: title.into(), ..Window::default() };
        let buttons =
            vec![button("Pin", &[], 1), button("Mosaic", &[4, 1], 2), button("Notes", &[2], 3)];
        (buttons, vec![window(1, "Mosaic: medium"), window(2, "\u{7}"), window(4, "Mosaic: today")])
    }

    fn laid(labels: Labels, edge: Edge, room: u32) -> Laid {
        let (buttons, windows) = three();
        let bar = Taskbar { edge, labels, ..Taskbar::default() };
        lay(&buttons, &windows, labels, (room, 4), &Measures::of(&bar, 1.0))
    }

    fn labels(laid: &Laid) -> Vec<Option<&str>> {
        laid.slots.iter().map(|slot| slot.label.as_deref()).collect()
    }

    const TITLES: [Option<&str>; 4] =
        [None, Some("Mosaic: medium"), Some("Mosaic: today"), Some("Notes")];

    #[test]
    fn each_window_has_a_button_with_its_title_and_a_pin_only_its_icon() {
        let laid = laid(Labels::Always, Edge::Bottom, 1000);
        assert_eq!(labels(&laid), TITLES);
        assert_eq!((laid.long, laid.row.size), (150, 36));
        let of = |of: fn(&Slot) -> Option<u64>| laid.slots.iter().map(of).collect::<Vec<_>>();
        assert_eq!(of(|slot| slot.window), [None, Some(1), Some(4), Some(2)]);
        assert_eq!(of(|slot| slot.button.active), [None, None, Some(4), None]);
        assert_eq!(of(|slot| slot.button.number.map(u64::from)), [Some(1), Some(2), None, Some(3)]);
        assert_eq!(of(|slot| Some(slot.place as u64)), [0, 1, 1, 2].map(Some));
    }

    #[test]
    fn titles_show_while_all_of_them_fit_and_else_an_app_has_one_button() {
        // A pin, three titles and the gaps between them.
        let whole = 36 + 3 * 150 + 3 * 4;
        assert_eq!(labels(&laid(Labels::WhenRoom, Edge::Bottom, whole)), TITLES);
        let less = laid(Labels::WhenRoom, Edge::Bottom, whole - 1);
        assert_eq!(labels(&less), [None; 3]);
        assert_eq!(less.slots[1].button.windows, [4, 1]);
        assert_eq!(labels(&laid(Labels::Never, Edge::Bottom, whole)), [None; 3]);
    }

    #[test]
    fn titles_that_always_show_grow_shorter_and_then_go_behind_more() {
        let shorter = laid(Labels::Always, Edge::Bottom, 36 + 3 * 100 + 3 * 4);
        assert_eq!((shorter.long, shorter.row.more.len()), (100, 0));
        // Room for two of the shortest and "more"; the active one stays.
        let few = laid(Labels::Always, Edge::Bottom, 3 * 80 + 2 * 4);
        assert_eq!((few.long, few.row.shown, few.row.more), (80, vec![0, 2], vec![1, 3]));
    }

    #[test]
    fn a_wide_column_names_every_window_or_every_app() {
        let all = [Some("Pin"), TITLES[1], TITLES[2], TITLES[3]];
        assert_eq!(labels(&laid(Labels::WhenRoom, Edge::Left, 4 * 28 + 3 * 4)), all);
        let less = laid(Labels::WhenRoom, Edge::Left, 4 * 28);
        assert_eq!(labels(&less), [Some("Pin"), Some("Mosaic"), Some("Notes")]);
    }
}
