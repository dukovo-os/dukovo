// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;

use launchers::{Launcher, System};
use settings_file::desktop::{Edge, Labels};

use super::*;
use crate::text::Language;

/// The system's `terminal` and `help`, and the bundles' `a/x`, `b/x` and
/// `c/x`.
fn apps() -> Apps {
    let launcher = |id: &str, name: &str| Launcher {
        id: id.into(),
        name: name.into(),
        listed: true,
        icon: "icon.svg".into(),
        ..Launcher::default()
    };
    let system = |id, name| System {
        launcher: launcher(id, name),
        program: "/system/commands/x".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    };
    Apps::join(
        &[launcher("a/x", "Alpha"), launcher("b/x", "Beta"), launcher("c/x", "Gamma")],
        &[system("terminal", "Terminal"), system("help", "Help"), system("atlas", "Atlas")],
        &[],
        &Language::new("en"),
    )
}

/// A window of the launcher `app`, or of a program for one that starts
/// with "~", on [`SCREEN`].
fn window(id: u64, app: &str) -> Window {
    let program = app.strip_prefix('~');
    Window {
        id,
        launcher: program.is_none().then(|| app.to_owned()),
        program: program.unwrap_or_default().to_owned(),
        screen: Some(SCREEN),
        used: u32::try_from(id).unwrap(),
        ..Window::default()
    }
}

fn on(window: Window, bits: u32) -> Window {
    Window { state: window.state | bits, ..window }
}

/// The sizes of a button.
const SIZE: u32 = 36;
const SIZE_SMALL: u32 = 28;

/// The screen whose taskbar is asked for.
const SCREEN: ScreenId = ScreenId(1);

fn pins(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|&id| id.to_owned()).collect()
}

fn made(pins: &[String], windows: &[Window], history: &History) -> Vec<Button> {
    working(None, pins, windows, history)
}

/// The buttons while the work on files is as far as `work` says.
fn working(
    work: Option<(Progress, u32)>,
    pins: &[String],
    windows: &[Window],
    history: &History,
) -> Vec<Button> {
    let apps = apps();
    let inputs = Inputs { pins, apps: &apps, windows, history, work, administrator: true };
    buttons(&inputs, &[(SCREEN, 0)])
}

fn history(windows: &[Window]) -> History {
    let mut history = History::default();
    history.windows(windows, Instant::now());
    history
}

fn names(buttons: &[Button]) -> Vec<&str> {
    buttons.iter().map(|b| b.name.as_str()).collect()
}

#[test]
fn pins_come_first_and_running_apps_in_the_order_they_opened() {
    let windows = [window(1, "b/x"), window(2, "terminal"), window(3, "a/x")];
    let got = made(&pins(&["a/x", "gone/x", "help"]), &windows, &history(&windows));
    assert_eq!(names(&got), ["Alpha", "Help", "Beta", "Terminal"]);
    assert_eq!(got.iter().map(|b| b.pinned).collect::<Vec<_>>(), [true, true, false, false]);
    assert_eq!(got.iter().map(|b| b.number).collect::<Vec<_>>(), [1, 2, 3, 4].map(Some));
}

#[test]
fn a_window_that_changes_or_closes_moves_no_button() {
    let mut windows = vec![window(1, "a/x"), window(2, "b/x"), window(3, "a/x")];
    let mut history = history(&windows);
    windows.remove(0);
    windows[0].title = "another".into();
    windows[1] = on(windows[1].clone(), state::ACTIVE | state::ATTENTION);
    history.windows(&windows, Instant::now());
    assert_eq!(names(&made(&[], &windows, &history)), ["Alpha", "Beta"]);
}

#[test]
fn windows_are_grouped_by_launcher_else_program_and_elevated_apart() {
    let mut elevated = window(4, "terminal");
    elevated.elevated = true;
    let windows =
        [window(1, "terminal"), window(2, "~xeyes"), window(3, "~xeyes"), elevated, window(5, "~")];
    let got = made(&[], &windows, &history(&windows));
    let seen: Vec<_> = got.iter().map(|b| (b.name.as_str(), b.windows.len())).collect();
    assert_eq!(seen, [("Terminal", 1), ("xeyes", 2), ("Terminal", 1), ("", 1)]);
    assert!(got[2].key.elevated && !got[0].key.elevated);
}

#[test]
fn only_this_screens_windows_on_the_shown_desktop_count() {
    let mut other_screen = window(1, "a/x");
    other_screen.screen = Some(ScreenId(2));
    let mut other_desktop = window(2, "b/x");
    other_desktop.desktop = 1;
    let mut everywhere = on(window(3, "c/x"), state::EVERYWHERE);
    everywhere.desktop = 1;
    let windows = [other_screen, other_desktop, everywhere];
    assert_eq!(names(&made(&[], &windows, &history(&windows))), ["Gamma"]);
}

#[test]
fn each_button_says_its_state_edges_and_windows_by_last_use() {
    for (count, edges) in [(0, 0), (1, 0), (2, 1), (3, 2), (7, 2)] {
        let windows: Vec<Window> = (1..=count).map(|id| window(id, "a/x")).collect();
        let got = made(&pins(&["a/x"]), &windows, &history(&windows));
        assert_eq!((got[0].edges(), got[0].open()), (edges, count > 0), "{count}");
    }
    let mut first = window(1, "a/x");
    first.used = 9;
    let windows = [on(first, state::ACTIVE), on(window(2, "a/x"), state::ATTENTION)];
    let got = made(&[], &windows, &history(&windows));
    assert_eq!(
        (got[0].windows.clone(), got[0].active, got[0].attention),
        (vec![1, 2], Some(1), true)
    );
    let windows = [on(window(1, "a/x"), state::ACTIVE | state::MINIMIZED)];
    assert_eq!(made(&[], &windows, &history(&windows))[0].active, None);
}

#[test]
fn starting_ends_after_five_seconds_or_when_a_new_window_shows() {
    let now = Instant::now();
    let old = [window(1, "a/x")];
    let mut history = history(&old);
    history.starting("a/x", &old, now);
    history.starting("b/x", &old, now);
    assert_eq!(history.give_up_at(), Some(now + STARTING_FOR));
    // The window that was there is not the one waited for.
    history.windows(&old, now);
    let shown = made(&pins(&["a/x", "b/x"]), &old, &history);
    assert!(shown.iter().all(|b| b.starting == Some(now + STARTING_FOR)));
    history.windows(&[window(1, "a/x"), window(2, "a/x")], now);
    let shown = made(&pins(&["a/x", "b/x"]), &old, &history);
    assert_eq!((shown[0].starting, shown[1].starting.is_some()), (None, true));
    history.windows(&old, now + STARTING_FOR);
    assert_eq!(history.give_up_at(), None);
    history.starting("b/x", &old, now);
    history.failed("b/x");
    assert_eq!(history.give_up_at(), None);
}

#[test]
fn a_button_says_the_worst_progress_of_its_windows_and_their_average_share() {
    let case = |list: &[(Progress, u32)]| {
        let windows: Vec<Window> = list
            .iter()
            .enumerate()
            .map(|(at, &progress)| Window { progress, ..window(at as u64 + 1, "a/x") })
            .collect();
        made(&[], &windows, &history(&windows))[0].progress
    };
    assert_eq!(case(&[(Progress::None, 0)]), None);
    let two = [(Progress::Normal, 200), (Progress::None, 900), (Progress::Normal, 600)];
    assert_eq!(case(&two), Some((Progress::Normal, 400)));
    let worse = [(Progress::Normal, 200), (Progress::Failed, 800)];
    assert_eq!(case(&worse), Some((Progress::Failed, 500)));
    let paused = [(Progress::Busy, 0), (Progress::Paused, 300)];
    assert_eq!(case(&paused), Some((Progress::Paused, 300)));
    assert_eq!(case(&[(Progress::Busy, 0)]), Some((Progress::Busy, 0)));
}

#[test]
fn a_button_says_the_most_that_waits_in_its_app() {
    let windows: Vec<Window> = [3, 120, 0]
        .into_iter()
        .enumerate()
        .map(|(at, badge)| Window { badge, ..window(at as u64 + 1, "a/x") })
        .collect();
    assert_eq!(made(&[], &windows, &history(&windows))[0].badge, 120);
}

#[test]
fn only_the_first_nine_buttons_have_a_number() {
    let windows: Vec<Window> = (1..=11).map(|id| window(id, &format!("~p{id}"))).collect();
    let got = made(&[], &windows, &history(&windows));
    assert_eq!((got[8].number, got[9].number, got[10].number), (Some(9), None, None));
}

#[test]
fn a_press_starts_shows_minimizes_or_opens_the_previews() {
    let start = |app: &str, how| Deed::Start { app: app.into(), how };
    // The windows by number and state, the press, and what it asks.
    type Case<'a> = (&'a [(u64, u32)], Press, Deed);
    let cases: [Case; 9] = [
        (&[], Press::Plain, start("terminal", How::Person)),
        (&[(1, 0)], Press::Plain, Deed::Show(1)),
        (&[(1, state::ACTIVE)], Press::Plain, Deed::Minimize(1)),
        (&[(1, 0), (2, 0)], Press::Plain, Deed::Previews),
        (&[(1, state::ACTIVE), (2, 0), (3, 0)], Press::Plain, Deed::Previews),
        (&[(1, 0), (2, 0), (3, state::ACTIVE)], Press::Plain, Deed::Previews),
        (&[(1, state::ACTIVE)], Press::Another, start("terminal", How::Person)),
        (&[(1, 0)], Press::Administrator, start("terminal", How::Administrator)),
        (&[], Press::Another, start("terminal", How::Person)),
    ];
    for (list, how, deed) in cases {
        let windows: Vec<Window> =
            list.iter().map(|&(id, bits)| on(window(id, "terminal"), bits)).collect();
        let got = made(&pins(&["terminal"]), &windows, &history(&windows));
        assert_eq!(press(&got[0], how), deed, "{list:?} {how:?}");
    }
}

#[test]
fn a_program_with_no_launcher_starts_nothing_and_a_bundle_does_not_elevate() {
    let windows = [window(1, "~xeyes"), window(2, "a/x")];
    let got = made(&[], &windows, &history(&windows));
    assert_eq!(press(&got[0], Press::Another), Deed::Nothing);
    assert_eq!(press(&got[1], Press::Administrator), Deed::Nothing);
    let mut elevated = window(1, "terminal");
    elevated.elevated = true;
    let windows = [elevated];
    let got = made(&[], &windows, &history(&windows));
    assert_eq!(
        press(&got[0], Press::Another),
        Deed::Start { app: "terminal".into(), how: How::Administrator }
    );
}

#[test]
fn buttons_shrink_and_then_go_to_more_with_the_active_one_on_the_bar() {
    let windows: Vec<Window> = (1..=5).map(|id| window(id, &format!("~p{id}"))).collect();
    let mut list = made(&[], &windows, &history(&windows));
    // Width, the active button, then size, shown and more.
    type Case = (u32, Option<usize>, u32, &'static [usize], &'static [usize]);
    let cases: [Case; 7] = [
        (188, None, 36, &[0, 1, 2, 3, 4], &[]),
        (187, None, 28, &[0, 1, 2, 3, 4], &[]),
        (148, None, 28, &[0, 1, 2, 3, 4], &[]),
        (147, None, 28, &[0, 1, 2], &[3, 4]),
        (147, Some(4), 28, &[0, 1, 4], &[2, 3]),
        (20, Some(3), 28, &[3], &[0, 1, 2, 4]),
        (20, None, 28, &[], &[0, 1, 2, 3, 4]),
    ];
    for (width, active, size, shown, more) in cases {
        for (at, button) in list.iter_mut().enumerate() {
            button.active = (active == Some(at)).then_some(1);
        }
        let active = list.iter().position(|b| b.active.is_some());
        let row = fit(list.len(), active, (width, 2), [SIZE, SIZE_SMALL]);
        assert_eq!((row.size, &row.shown[..], &row.more[..]), (size, shown, more), "{width}");
    }
}

#[test]
fn dragging_moves_pins_pins_a_running_app_and_takes_out_one_that_runs() {
    let windows = [window(1, "b/x"), window(2, "c/x")];
    // "gone/x" is not shown, and stays where it is.
    let all = pins(&["terminal", "gone/x", "b/x", "help"]);
    let list = made(&all, &windows, &history(&windows));
    assert_eq!(names(&list), ["Terminal", "Beta", "Help", "Gamma"]);
    let key = |at: usize| list[at].key.clone();
    let cases: [(usize, usize, Option<&[&str]>); 9] = [
        (0, 0, None),
        (0, 1, Some(&["gone/x", "b/x", "terminal", "help"])),
        (2, 0, Some(&["help", "terminal", "gone/x", "b/x"])),
        (1, 3, Some(&["terminal", "gone/x", "help"])),
        (0, 3, Some(&["gone/x", "b/x", "help", "terminal"])),
        (3, 0, Some(&["c/x", "terminal", "gone/x", "b/x", "help"])),
        (3, 1, Some(&["terminal", "gone/x", "c/x", "b/x", "help"])),
        (3, 3, None),
        (3, 4, None),
    ];
    for (from, place, want) in cases {
        let got = drop_at(&list, &key(from), From::Taskbar, place, &all);
        assert_eq!(got, want.map(pins), "{from} to {place}");
    }
    let windows = [window(1, "~xeyes")];
    let list = made(&[], &windows, &history(&windows));
    assert_eq!(drop_at(&list, &list[0].key, From::Taskbar, 0, &[]), None);
}

#[test]
fn an_app_that_is_not_on_this_taskbar_is_pinned_where_it_is_dropped() {
    let all = pins(&["terminal"]);
    let windows = [window(1, "b/x")];
    let list = made(&all, &windows, &history(&windows));
    let app = |id: &str| Key { who: Who::Launcher(id.into()), elevated: false };
    // Past the pins, one that another screen's taskbar has stays unpinned.
    for (from, place, want) in [
        (From::Taskbar, 0, Some(&["c/x", "terminal"][..])),
        (From::Taskbar, 1, Some(&["terminal", "c/x"][..])),
        (From::Taskbar, 2, None),
        (From::SuperMenu, 2, Some(&["terminal", "c/x"][..])),
    ] {
        assert_eq!(
            drop_at(&list, &app("c/x"), from, place, &all),
            want.map(pins),
            "{from:?} {place}"
        );
    }
}

#[test]
fn a_second_press_while_an_app_starts_does_nothing() {
    let mut history = History::default();
    history.starting("terminal", &[], Instant::now());
    let got = made(&pins(&["terminal"]), &[], &history);
    assert_eq!(press(&got[0], Press::Plain), Deed::Nothing);
    let another = Deed::Start { app: "terminal".into(), how: How::Person };
    assert_eq!(press(&got[0], Press::Another), another);
}

#[test]
fn a_pin_is_put_at_its_place_among_those_that_show() {
    // "gone" is pinned and does not show, so it is not counted.
    let all = pins(&["a", "gone", "b", "c"]);
    let shown = ["a", "b", "c"];
    for (id, place, want) in [
        ("c", 0, Some(&["c", "a", "gone", "b"][..])),
        ("c", 1, Some(&["a", "gone", "c", "b"][..])),
        ("new", 3, Some(&["a", "gone", "b", "c", "new"][..])),
        ("a", 9, Some(&["gone", "b", "c", "a"][..])),
        ("c", 2, None),
    ] {
        assert_eq!(put(&all, &shown, id, place), want.map(pins), "{id} to {place}");
    }
}

#[test]
fn atlas_shows_the_work_on_files_with_or_without_a_window() {
    let half = Some((Progress::Normal, 500));
    let history = History::default();
    for (pinned, names_then) in
        [(vec!["help", "atlas"], ["Help", "Atlas"]), (vec!["help"], ["Help", "Atlas"])]
    {
        let got = working(half, &pins(&pinned), &[], &history);
        assert_eq!(names(&got), names_then);
        assert_eq!((got[0].progress, got[1].progress), (None, half));
    }
    assert_eq!(names(&made(&pins(&["help"]), &[], &history)), ["Help"]);
    let windows = [window(1, "atlas"), window(2, "a/x")];
    let got = working(half, &[], &windows, &self::history(&windows));
    assert_eq!((names(&got), got[0].progress), (vec!["Atlas", "Alpha"], half));
}

#[test]
fn a_pinned_app_that_does_not_run_has_its_name_in_a_wide_column() {
    let buttons = made(&pins(&["terminal"]), &[], &history(&[]));
    for (labels, label) in
        [(Labels::Always, true), (Labels::WhenRoom, true), (Labels::Never, false)]
    {
        let bar = settings_file::desktop::Taskbar {
            edge: Edge::Left,
            labels,
            ..settings_file::desktop::Taskbar::default()
        };
        let measures = measure::Measures::of(&bar, 1.0);
        let laid = titles::lay(&buttons, &[], labels, (800, 2), &measures);
        let shown = laid.slots[0].label.as_deref();
        assert_eq!(shown, label.then_some("Terminal"), "{labels:?}");
    }
}
