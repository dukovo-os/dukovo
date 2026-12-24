// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings of the windows' views, of the desktops and of the taskbar's
//! end, each followed while the desktop runs.

use std::time::Duration;

use dukui::shell::SceneKind;

use super::overview::listed;
use super::*;

const WEB: &str = "Web, 2 windows";

/// Two windows of one app, the second of them minimized where `minimized`
/// says so.
fn two(minimized: bool) -> Vec<ShellWindow> {
    let of = |id, app: &str| ShellWindow { place: (40, 40, 800, 500), ..window(id, app) };
    let bits = if minimized { state::MINIMIZED } else { 0 };
    vec![of(1, "web"), with(of(2, "web"), bits)]
}

fn started(settings: &str, windows: Vec<ShellWindow>) -> Stage {
    let mut stage = Stage::with(settings);
    stage.windows(windows);
    stage.app.settle();
    stage.asked();
    stage
}

fn wait(stage: &mut Stage, millis: u64) {
    stage.app.advance(Duration::from_millis(millis));
    stage.app.settle();
}

fn key(stage: &mut Stage, kind: ShellKeyKind, phase: ShellKeyPhase) {
    let (number, screen) = (1, ScreenId(1));
    stage.app.tell_shell(ShellEvent::Key(ShellKey { kind, phase, number, screen }));
    stage.app.settle();
}

const PINS: &str = r#"{"taskbar": {"pinned": ["web"]}}"#;

#[test]
fn previews_that_are_off_open_for_a_press_and_not_for_a_resting_pointer() {
    let mut stage = started(PINS, two(false));
    stage.app.hover(Role::Button, WEB);
    wait(&mut stage, 200);
    // Turned off while the pointer rests.
    stage.set(r#"{"taskbar": {"pinned": ["web"]}, "previews": {"show": false}}"#);
    wait(&mut stage, 1000);
    assert_eq!(stage.open(), 2);
    stage.app.hover(Role::Button, "Volume 60%");
    stage.app.hover(Role::Button, WEB);
    wait(&mut stage, 1000);
    assert_eq!(stage.open(), 2);
    stage.app.click(Role::Button, WEB);
    assert_eq!(stage.open(), 3);
}

#[test]
fn previews_open_after_the_wait_that_is_set() {
    let mut stage = started(PINS, two(false));
    stage.set(r#"{"taskbar": {"pinned": ["web"]}, "previews": {"wait_ms": 1500}}"#);
    stage.app.hover(Role::Button, WEB);
    wait(&mut stage, 1499);
    assert_eq!(stage.open(), 2);
    wait(&mut stage, 1);
    assert_eq!(stage.open(), 3);
}

#[test]
fn a_peek_that_is_turned_off_ends_and_no_other_begins() {
    let mut stage = started(PINS, two(false));
    stage.app.click(Role::Button, WEB);
    stage.app.window(2);
    stage.app.hover(Role::ListItem, "web 1, Web");
    wait(&mut stage, 500);
    assert!(matches!(stage.asked()[..], [ShellRequest::Peek(1, true)]));
    stage.set(r#"{"taskbar": {"pinned": ["web"]}, "previews": {"peek": false}}"#);
    assert!(matches!(stage.asked()[..], [ShellRequest::Peek(1, false)]));
    stage.app.hover(Role::ListItem, "web 2, Web");
    wait(&mut stage, 1000);
    assert!(stage.asked().is_empty());
}

#[test]
fn a_preview_is_as_large_as_is_set() {
    let width = |size: &str| {
        let settings =
            format!(r#"{{"taskbar": {{"pinned": ["web"]}}, "previews": {{"size": "{size}"}}}}"#);
        let mut stage = started(&settings, two(false));
        stage.app.click(Role::Button, WEB);
        stage.app.window(2);
        stage.app.find(Role::ListItem, "web 1, Web").place().expect("it shows")[2]
    };
    assert_eq!([width("small"), width("medium"), width("large")], [136, 176, 257]);
}

#[test]
fn large_previews_are_drawn() {
    let settings = r#"{"taskbar": {"pinned": ["web"]}, "previews": {"size": "large"}}"#;
    let mut stage = started(settings, two(false));
    stage.app.click(Role::Button, WEB);
    stage.app.window(2);
    stage.app.snapshot("previews-large");
}

/// A window on the desktop that shows and one on the second, "Work".
fn two_desktops(settings: &str) -> Stage {
    let mut stage = Stage::with(settings);
    let windows = vec![window(1, "web"), ShellWindow { desktop: 1, ..window(2, "notes") }];
    listed(&mut stage, windows, 2, 0);
    stage.app.settle();
    stage.asked();
    stage
}

const NAMED: &str = r#""desktops": {"DP-1": [{}, {"name": "Work"}]}"#;

#[test]
fn alt_tab_names_the_desktop_of_a_window_that_is_not_on_the_one_that_shows() {
    let mut stage = two_desktops(&format!("{{{NAMED}}}"));
    key(&mut stage, ShellKeyKind::Switch, ShellKeyPhase::Held);
    stage.app.window(2);
    stage.app.expect_none(Role::ListItem, "notes 2, Notes, Work");
    stage.set(&format!(r#"{{{NAMED}, "switcher": {{"desktops": "all"}}}}"#));
    stage.app.expect(Role::ListItem, "notes 2, Notes, Work");
    stage.app.expect(Role::ListItem, "web 1, Web");
    stage.app.snapshot("switcher-other-desktop");
    // And it goes again.
    stage.set(&format!("{{{NAMED}}}"));
    stage.app.expect_none(Role::ListItem, "notes 2, Notes, Work");
}

#[test]
fn spread_has_minimized_windows_dimmed_where_that_is_set_and_titles_unless_not() {
    let mut stage = started("{}", two(true));
    key(&mut stage, ShellKeyKind::Spread, ShellKeyPhase::Pressed);
    let strengths = |asked: Vec<ShellRequest>| {
        let of = |request| match request {
            ShellRequest::Scene(_, SceneKind::Spread, step) => {
                Some(step.targets.iter().map(|to| (to.window, to.strength)).collect::<Vec<_>>())
            }
            _ => None,
        };
        asked.into_iter().filter_map(of).next_back()
    };
    assert_eq!(strengths(stage.asked()), Some(vec![(1, 1000)]));
    stage.set(r#"{"spread": {"minimized": true}}"#);
    assert_eq!(strengths(stage.asked()), Some(vec![(1, 1000), (2, 600)]));
    stage.app.tell_shell(ShellEvent::Scene(ScreenId(1), dukui::shell::SceneTold::Arrived));
    stage.app.settle();
    stage.app.window(2);
    stage.app.expect(Role::Label, "web 1");
    stage.set(r#"{"spread": {"minimized": true, "titles": false}}"#);
    stage.app.expect_none(Role::Label, "web 1");
    stage.app.click(Role::ListItem, "web 2, Web, minimized");
    assert!(stage.asked().iter().any(|asked| matches!(asked, ShellRequest::Activate(2))));
}

/// A desktop with `count` desktops whose button is as `button` says.
fn desktops_button(button: &str, count: u32) -> Stage {
    let settings = format!(r#"{{"taskbar": {{"desktops_button": "{button}"}}}}"#);
    let mut stage = Stage::with(&settings);
    listed(&mut stage, Vec::new(), count, 0);
    stage.app.settle();
    stage
}

#[test]
fn the_desktops_button_shows_as_is_set() {
    let mut stage = desktops_button("always", 1);
    stage.app.expect(Role::Button, "Desktop 1, Super+Tab");
    stage.app.snapshot("taskbar-one-desktop");
    stage.set(r#"{"taskbar": {"desktops_button": "when-used"}}"#);
    stage.app.expect_none(Role::Button, "Desktop 1, Super+Tab");
    // One app at a time runs on a thread.
    drop(stage);
    let mut stage = desktops_button("never", 3);
    stage.app.expect_none(Role::Button, "Desktop 1, Super+Tab");
}

#[test]
fn the_strip_goes_when_it_is_turned_off_and_resting_looks_through_only_when_set() {
    let mut stage = started(PINS, two(false));
    stage.app.hover(Role::Button, "Show the desktop");
    wait(&mut stage, 1000);
    assert!(stage.asked().is_empty(), "as built resting does nothing");
    stage.set(r#"{"taskbar": {"pinned": ["web"], "look_through": true}}"#);
    stage.app.hover(Role::Button, "Volume 60%");
    stage.app.hover(Role::Button, "Show the desktop");
    wait(&mut stage, 500);
    assert!(matches!(stage.asked()[..], [ShellRequest::LookThrough(_, true)]));
    stage.set(r#"{"taskbar": {"pinned": ["web"], "show_desktop": false}}"#);
    assert!(matches!(stage.asked()[..], [ShellRequest::LookThrough(_, false)]));
    stage.app.expect_none(Role::Button, "Show the desktop");
}

#[test]
fn the_strip_s_menu_turns_looking_through_on() {
    let mut stage = started(PINS, Vec::new());
    stage.app.right_click(Role::Button, "Show the desktop");
    stage.app.settle();
    stage.app.expect(Role::MenuItem, "Desktop settings");
    stage.app.click(Role::CheckMenuItem, "Rest here to look through");
    assert_eq!(stage.settings()["taskbar"]["look_through"], true);
}

#[test]
fn a_desktop_s_menu_in_the_overview_leads_to_the_page_of_the_wallpaper() {
    let mut stage = two_desktops("{}");
    key(&mut stage, ShellKeyKind::Overview, ShellKeyPhase::Pressed);
    stage.app.window(2);
    stage.app.right_click(Role::ListItem, "Desktop 1, 1 window, present");
    stage.app.click(Role::MenuItem, "Change its wallpaper...");
    stage.app.settle();
    let started: Vec<_> = launches(stage.asked());
    assert_eq!(started, [launch("settings")]);
}

/// The colors given for each desktop as the screen comes to show `shown`.
fn turned(stage: &mut Stage, shown: u32) -> Vec<(u32, u32, u32)> {
    listed(stage, Vec::new(), 7, shown);
    hung(stage)
}

#[test]
fn a_desktop_s_own_picture_is_read_when_it_first_shows_and_the_last_four_are_kept() {
    let own: Vec<String> =
        (2..=7).map(|number| format!(r##""{number}": "#0000{number}0""##)).collect();
    let settings = format!(
        r#"{{"wallpaper": {{"screens": {{"DP-1": {{"desktops": {{{}}}}}}}}}}}"#,
        own.join(",")
    );
    let mut stage = Stage::with(&settings);
    assert_eq!(hung(&mut stage), [(EVERY_DESKTOP, 0x10_2a4c, 400)]);
    for place in 1..=4 {
        let color = (place + 1) << 4;
        assert_eq!(turned(&mut stage, place), [(place, color, 200)]);
    }
    // It is held still.
    assert_eq!(turned(&mut stage, 1), []);
    // The one that showed longest ago is given that of every desktop, which
    // the window server holds once.
    assert_eq!(turned(&mut stage, 5), [(2, 0x10_2a4c, 200), (5, 0x60, 200)]);
    assert_eq!(turned(&mut stage, 2), [(2, 0x30, 200), (3, 0x10_2a4c, 200)]);
}
