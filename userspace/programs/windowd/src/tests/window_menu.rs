// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's menu ([`crate::window_menu`]): its lines and what each does,
//! the menus that three of them open, and what it leaves on the window.

use input::abi::{
    BTN_LEFT, BTN_RIGHT, KEY_A, KEY_D, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESC, KEY_HOME, KEY_K,
    KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_M, KEY_P, KEY_RIGHT, KEY_S, KEY_SPACE, KEY_TAB,
    KEY_UP,
};
use settings_file::desktop::Whose;
use smithay::utils::{Logical, Rectangle};
use window_frame::menu::{Check, Choice, Icon};
use window_frame::panel::Entry;
use window_frame::{Bar, Look, Shape, Theme};
use window_protocols::shell::edge::{BOTTOM, LEFT, RIGHT};
use window_protocols::shell::{ScreenId, state};
use window_test::panels::{Ink, Layer, Lies};

use super::desks::{SUPER_CTRL, chord};
use super::desktopd::{Desktopd, titled};
use super::{Program, World, framed, look, wide};
use crate::manager::Showing;
use crate::panel::Row;
use crate::settings::Settings;

const SIZE: (u32, u32) = (320, 200);
const MS: u64 = 1_000_000;

/// The entries of the menu of a window on the only screen: those named in
/// `off` are dimmed and those in `on` ticked. The line of the full title
/// bar is there if `bar`.
pub(super) fn menu_of(off: &[&str], on: &[&str], bar: bool) -> Vec<Entry<'static>> {
    let line = |words: &'static str, key: &'static str, icon: Option<Icon>, opens: bool| {
        let check = if on.contains(&words) { Check::On } else { Check::None };
        Entry::Choice(Choice { words, key, icon, check, opens, off: off.contains(&words) })
    };
    let plain = |words| line(words, "", None, false);
    let mut entries = vec![
        plain("Restore"),
        plain("Move"),
        plain("Size"),
        line("Minimize", "Super+Down", None, false),
        line("Maximize", "Super+Up", None, false),
        Entry::Gap,
        line("Put it in a layout", "", Some(Icon::Layouts), true),
        line("Move to desktop", "", Some(Icon::Desktops), true),
        Entry::Gap,
        plain("Keep on top"),
        plain("Show on all desktops"),
        plain("Hide contents in previews"),
        plain("Keep out of recordings and sharing"),
    ];
    if bar {
        entries.push(plain("Full title bar for this app"));
    }
    entries.push(line("Take a picture of it", "Alt+Print", Some(Icon::Picture), false));
    entries.extend([Entry::Gap, line("Close", "Alt+F4", Some(Icon::Close), false)]);
    entries
}

/// A line of the menu that has the keys, as it shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Line {
    words: String,
    check: Check,
    pub(super) off: bool,
    chosen: bool,
    pub(super) at: Rectangle<i32, Logical>,
}

impl World {
    /// The lines of the window's menu that has the keys, and its name.
    fn menu_lines(&self) -> Option<(&'static str, Vec<Line>)> {
        let Some(Showing::Menu(panel, name, _)) = self.desktop.window_menu() else { return None };
        let lines = panel.rows().enumerate().filter_map(|(at, (row, area))| match row {
            Row::Choice { words, check, off, .. } => Some(Line {
                words: words.clone(),
                check: *check,
                off: *off,
                chosen: panel.chosen() == Some(at),
                at: area?,
            }),
            _ => None,
        });
        Some((name, lines.collect()))
    }

    pub(super) fn menu_line(&self, words: &str) -> Line {
        let (_, lines) = self.menu_lines().expect("no menu shows");
        let named = lines.iter().find(|line| line.words == words);
        named.unwrap_or_else(|| panic!("no line {words:?} in {lines:?}")).clone()
    }

    fn chosen_line(&self) -> Option<String> {
        let (_, lines) = self.menu_lines()?;
        lines.into_iter().find(|line| line.chosen).map(|line| line.words)
    }

    /// Opens the menu of the window with the keyboard.
    fn opens_menu(&mut self) {
        self.chord(KEY_LEFTALT, KEY_SPACE);
        self.settle();
    }

    /// Puts the pointer on the line that says `words`.
    fn points_at(&mut self, words: &str) {
        let at = self.menu_line(words).at;
        self.point(at.loc.x + at.size.w / 2, at.loc.y + at.size.h / 2);
        self.settle();
    }

    pub(super) fn clicks(&mut self, words: &str) {
        self.points_at(words);
        self.button(BTN_LEFT, true);
        self.button(BTN_LEFT, false);
        self.settle();
    }

    /// Opens the menu and clicks the line that says `words`.
    fn has_menu_do(&mut self, words: &str) {
        self.opens_menu();
        self.clicks(words);
    }

    /// Turns for `ms` milliseconds of the kernel's clock.
    pub(super) fn passes(&mut self, ms: u64) {
        for _ in 0..ms / 2 {
            self.turn();
        }
    }
}

/// A desktop on two screens of which the second has no window.
fn two_screens() -> World {
    World::new(&[Some((1024, 768)), Some((800, 600))], false)
}

fn words(world: &World) -> Vec<String> {
    world.menu_lines().expect("no menu shows").1.into_iter().map(|line| line.words).collect()
}

#[test]
fn the_same_menu_opens_from_the_title_bar_from_alt_space_and_from_the_desktop() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let (layout, (left, top)) = framed(SIZE);
    let menu = menu_of(&["Restore"], &[], false);
    let id = desktopd.window(&mut world, 0).id;
    world.point(left + 100, top + 15);
    world.button(BTN_RIGHT, true);
    world.button(BTN_RIGHT, false);
    world.settle();
    world.shows_menu(&menu, None, (left + 100, top + 15));
    world.tap(KEY_ESC);
    world.opens_menu();
    world.shows_menu(&menu, None, (left, top + layout.bar_rows()));
    world.tap(KEY_ESC);
    world.settle();
    // desktopd says where, from the corner of a screen, and has to have it
    // from the person.
    desktopd.windows.open_menu(id, &output, (200, 90), 0).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.menu_lines(), None);
    let serial = desktopd.serial(&mut world);
    desktopd.windows.open_menu(id, &output, (200, 90), serial).unwrap();
    desktopd.catches_up(&mut world);
    world.settle();
    world.shows_menu(&menu, None, (200, 90));
    // The keys are the menu's.
    world.tap(KEY_DOWN);
    assert_eq!(world.chosen_line().as_deref(), Some("Move"));
    world.tap(KEY_ESC);
    // At the screen's edge it is whole on the screen.
    let serial = desktopd.serial(&mut world);
    desktopd.windows.open_menu(id, &output, (5000, 5000), serial).unwrap();
    desktopd.catches_up(&mut world);
    world.settle();
    let size = window_frame::panel::place(&Theme::basic(), wide(&menu), &menu).size;
    world.shows_menu(&menu, None, (1024 - size.0, 768 - size.1));
}

#[test]
fn the_menu_names_the_keys_that_the_person_chose() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let changed = r#"{"keys": {"changed": {"snap_down": "Super+Alt+M", "close": "",
        "picture_window": "Super+F3"}}}"#;
    world.desktop.set(&crate::tests::laid::settings(changed)).unwrap();
    world.opens_menu();
    let menu = menu_of(&["Restore"], &[], false).into_iter().map(|entry| match entry {
        Entry::Choice(choice) => {
            let key = match choice.words {
                "Minimize" => "Super+Alt+M",
                "Take a picture of it" => "Super+F3",
                "Close" => "",
                _ => choice.key,
            };
            Entry::Choice(Choice { key, ..choice })
        }
        entry => entry,
    });
    let (layout, (left, top)) = framed(SIZE);
    world.shows_menu(&menu.collect::<Vec<_>>(), None, (left, top + layout.bar_rows()));
}

#[test]
fn the_menu_opens_over_the_desktop_s_panel_and_has_the_keyboard_from_it() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let lies = Lies { size: (0, 48), edges: BOTTOM | LEFT | RIGHT, margin: [0; 4], reserve: 48 };
    world.ask(&desktopd.program, move |client| {
        client.show_panel(0, Layer::Top, lies, Ink::Pattern(3)).unwrap();
    });
    let id = desktopd.window(&mut world, 0).id;
    // On the taskbar: the menu lies over it to the screen's edge.
    let serial = desktopd.serial(&mut world);
    desktopd.windows.open_menu(id, &output, (300, 750), serial).unwrap();
    desktopd.catches_up(&mut world);
    world.settle();
    let menu = menu_of(&["Restore"], &[], false);
    let rows = window_frame::panel::place(&Theme::basic(), wide(&menu), &menu).size.1;
    world.shows_menu(&menu, None, (300, 768 - rows));
    world.tap(KEY_END);
    assert_eq!(world.chosen_line().as_deref(), Some("Close"));
    // Beside the taskbar it stays off it.
    world.tap(KEY_ESC);
    let serial = desktopd.serial(&mut world);
    desktopd.windows.open_menu(id, &output, (300, 700), serial).unwrap();
    desktopd.catches_up(&mut world);
    world.settle();
    world.shows_menu(&menu, None, (300, 768 - 48 - rows));
}

#[test]
fn the_menu_of_a_minimized_window_can_bring_it_back_and_not_what_needs_it_to_show() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let id = desktopd.window(&mut world, 0).id;
    desktopd.windows.minimize(id).unwrap();
    let serial = desktopd.serial(&mut world);
    desktopd.windows.open_menu(id, &output, (100, 100), serial).unwrap();
    desktopd.catches_up(&mut world);
    world.settle();
    for words in ["Move", "Size", "Minimize", "Maximize", "Put it in a layout"] {
        assert!(world.menu_line(words).off, "{words}");
    }
    world.clicks("Restore");
    assert_eq!(desktopd.window(&mut world, 0).state, state::ACTIVE);
}

#[test]
fn the_keys_go_to_the_ends_and_to_the_next_line_of_a_letter() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.opens_menu();
    let mut after = |key| {
        world.tap(key);
        world.chosen_line().unwrap()
    };
    // Restore is off: the first that can be chosen is Move.
    assert_eq!(after(KEY_HOME), "Move");
    assert_eq!(after(KEY_END), "Close");
    assert_eq!(after(KEY_DOWN), "Move");
    assert_eq!(after(KEY_UP), "Close");
    assert_eq!(after(KEY_TAB), "Move");
    for words in ["Minimize", "Maximize", "Move to desktop", "Move"] {
        assert_eq!(after(KEY_M), words);
    }
    assert_eq!(after(KEY_S), "Size");
    assert_eq!(after(KEY_S), "Show on all desktops");
    assert_eq!(after(KEY_P), "Put it in a layout");
    // No line begins with an A.
    assert_eq!(after(KEY_A), "Put it in a layout");
    // Left has nothing to close.
    assert_eq!(after(KEY_LEFT), "Put it in a layout");
    world.tap(KEY_ESC);
    assert_eq!(world.menu_lines(), None);
}

#[test]
fn a_line_opens_its_menu_after_200_ms_under_the_pointer_and_another_line_closes_it() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.opens_menu();
    world.points_at("Move to desktop");
    world.passes(100);
    assert!(!world.desktop.window_menu_is_open_beside());
    world.passes(120);
    assert!(world.desktop.window_menu_is_open_beside());
    // The keys stay in the first menu until the pointer goes to the other.
    assert_eq!(world.menu_lines().unwrap().0, "Window menu");
    // The screen reader is told which line's is open.
    let read = world.desktop.window_menu();
    let Some(Showing::Menu(panel, _, Some(open))) = read else { panic!("{read:?}") };
    let (row, _) = panel.rows().nth(open).unwrap();
    assert!(matches!(row, Row::Choice { words, .. } if words == "Move to desktop"), "{row:?}");
    let parent = world.menu_line("Move to desktop").at;
    // Across another line on the way there, it stays.
    world.points_at("Keep on top");
    world.passes(60);
    let beside = (parent.loc.x + parent.size.w + 60, parent.loc.y + 15);
    world.point(beside.0, beside.1);
    world.settle();
    world.passes(300);
    let (name, lines) = world.menu_lines().unwrap();
    assert_eq!(name, "Move to desktop");
    assert_eq!(lines[0].words, "Desktop 1");
    assert_eq!((lines[0].check, lines[0].off), (Check::One, false));
    // Back on another line for long enough, it closes.
    let keep = (parent.loc.x + 100, parent.loc.y + parent.size.h + 9 + 12);
    world.point(keep.0, keep.1);
    world.settle();
    assert_eq!(world.chosen_line().as_deref(), Some("Keep on top"));
    world.passes(210);
    assert!(!world.desktop.window_menu_is_open_beside());
}

#[test]
fn a_press_and_right_and_enter_open_a_line_s_menu_at_once_and_left_and_escape_close_it() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.opens_menu();
    world.clicks("Move to desktop");
    assert!(world.desktop.window_menu_is_open_beside());
    world.tap(KEY_ESC);
    assert!(!world.desktop.window_menu_is_open_beside());
    for (opens, closes) in [(KEY_RIGHT, KEY_LEFT), (KEY_ENTER, KEY_ESC)] {
        world.tap(opens);
        assert_eq!(world.chosen_line().as_deref(), Some("Desktop 1"));
        world.tap(closes);
        assert_eq!(world.chosen_line().as_deref(), Some("Move to desktop"));
    }
    // Right on a line that opens nothing does nothing.
    world.tap(KEY_K);
    world.tap(KEY_RIGHT);
    assert_eq!(world.chosen_line().as_deref(), Some("Keep on top"));
    // A press beside both puts all away.
    world.clicks("Move to desktop");
    world.click(5, 760);
    assert_eq!(world.menu_lines(), None);
}

#[test]
fn a_menu_beside_shows_at_the_right_and_at_the_left_where_there_is_no_room() {
    for (x, at_left) in [(100, false), (650, true)] {
        let mut world = World::one_screen();
        let _program = titled(&mut world, "Letter");
        let desktopd = Desktopd::on(&mut world);
        let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
        let id = desktopd.window(&mut world, 0).id;
        let serial = desktopd.serial(&mut world);
        desktopd.windows.open_menu(id, &output, (x, 100), serial).unwrap();
        desktopd.catches_up(&mut world);
        world.settle();
        let opener = world.menu_line("Move to desktop").at;
        let ends = opener.loc.x + opener.size.w;
        world.clicks("Move to desktop");
        world.tap(KEY_RIGHT);
        world.tap(KEY_DOWN);
        world.settle();
        let line = world.menu_line("A new desktop").at;
        if at_left {
            assert!(line.loc.x + line.size.w <= x, "{line:?}");
        } else {
            assert!(line.loc.x >= ends, "{line:?}");
        }
        // Both are drawn: the line shows the light of a chosen one, and
        // the menu beside it is still there.
        let lit = Theme::basic().consent.row_hover_border;
        let edge = [lit.red, lit.green, lit.blue];
        // The line that opened it is still the chosen one of its menu.
        for line in [line, opener] {
            let middle = line.loc.x + line.size.w / 2;
            assert_eq!(world.colour(middle as u32, line.loc.y as u32), edge);
        }
    }
}

#[test]
fn a_window_moves_to_another_desktop_and_to_a_new_one_behind_the_last() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    world.has_menu_do("Move to desktop");
    world.tap(KEY_RIGHT);
    world.tap(KEY_DOWN);
    world.tap(KEY_ENTER);
    world.settle();
    let list = desktopd.list(&mut world);
    assert_eq!((list.desktops[0].count(), list.desktops[0].shown), (2, 0));
    assert_eq!((list.windows[0].desktop, list.windows[0].active()), (1, false));
    // There, and back to the first by its line.
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    world.settle();
    let (_, (left, top)) = framed(SIZE);
    world.click(left + 100, top + 15);
    world.has_menu_do("Move to desktop");
    world.tap(KEY_RIGHT);
    assert_eq!(words(&world), ["Desktop 1", "Desktop 2", "A new desktop"]);
    world.clicks("Desktop 1");
    assert_eq!(desktopd.window(&mut world, 0).desktop, 0);
}

#[test]
fn a_screen_with_as_many_desktops_as_it_can_have_gets_no_new_one() {
    let mut world = World::one_screen();
    let program = world.program();
    for _ in 1..crate::windows::desks::MOST {
        chord(&mut world, &SUPER_CTRL, KEY_D);
    }
    world.show(&program, SIZE, 7);
    world.has_menu_do("Move to desktop");
    world.tap(KEY_RIGHT);
    let (_, lines) = world.menu_lines().unwrap();
    let last = lines.last().unwrap();
    assert_eq!((&*last.words, last.off), ("A new desktop", true));
}

#[test]
fn a_window_moves_to_another_screen_which_the_menu_names_only_where_there_is_one() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    world.opens_menu();
    assert!(!words(&world).contains(&"Move to screen".to_owned()));

    let mut world = two_screens();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let outputs = world.ask(&desktopd.program, |client| client.outputs());
    world.has_menu_do("Move to screen");
    world.tap(KEY_RIGHT);
    let (name, lines) = world.menu_lines().unwrap();
    assert_eq!((name, lines.len()), ("Move to screen", 1));
    world.tap(KEY_ENTER);
    world.settle();
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.screen, Some(ScreenId::from(&outputs[1])));
    assert!(window.active());
}

#[test]
fn the_layouts_open_beside_their_line_and_a_zone_of_one_has_the_window() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    // By the keys: the first layout's first zone.
    world.opens_menu();
    world.tap(KEY_P);
    world.tap(KEY_RIGHT);
    world.tap(KEY_ENTER);
    let window = desktopd.window(&mut world, 0);
    assert_ne!(window.state & state::SNAPPED, 0);
    chord(&mut world, &[KEY_LEFTMETA], KEY_DOWN);
    // Escape in the picker goes back to the menu.
    world.opens_menu();
    world.tap(KEY_P);
    world.tap(KEY_RIGHT);
    world.tap(KEY_ESC);
    assert_eq!(world.chosen_line().as_deref(), Some("Put it in a layout"));
    // By the pointer.
    world.clicks("Put it in a layout");
    let line = world.menu_line("Put it in a layout").at;
    let first = (line.loc.x + line.size.w + 40, line.loc.y + 60);
    world.click(first.0, first.1);
    world.settle();
    assert_ne!(desktopd.window(&mut world, 0).state & state::SNAPPED, 0);
}

/// Whether the window of the seed `seed`, of two of [`SIZE`] of which it
/// showed first or second, is in front.
fn in_front(world: &mut World, seed: u32) -> bool {
    let (left, top) = super::middle(SIZE);
    let at = if seed == 7 { 70 } else { 38 };
    world.colour(left + 70, top + 70) == display_pattern::pattern::colour(seed, at, at)
}

#[test]
fn a_window_kept_on_top_has_a_pin_whose_press_ends_it() {
    let mut world = World::one_screen();
    let kept = world.program();
    world.show(&kept, SIZE, 7);
    let (layout, (left, top)) = framed(SIZE);
    world.has_menu_do("Keep on top");
    world.point(5, 5);
    world.settle();
    let pinned = Look { kept: true, ..look(true) };
    world.shows_frame(&layout, (left, top), &pinned);
    world.opens_menu();
    assert_eq!(world.menu_line("Keep on top").check, Check::On);
    world.tap(KEY_ESC);
    let other = world.program();
    world.show(&other, SIZE, 8);
    world.settle();
    assert!(in_front(&mut world, 7));
    // Its name comes in a tip.
    let pin = layout.pin().unwrap();
    let at = (left + pin.x + pin.w / 2, top + pin.y + pin.h / 2);
    world.point(at.0, at.1);
    world.passes(440);
    assert!(!world.desktop.tip_shows());
    world.passes(100);
    assert!(world.desktop.tip_shows());
    world.click(at.0, at.1);
    world.settle();
    assert!(!world.desktop.tip_shows());
    other.ends(&mut world);
    world.point(5, 5);
    world.settle();
    world.shows_frame(&layout, (left, top), &look(true));
}

#[test]
fn a_full_screen_window_covers_the_kept_ones_until_the_person_turns_to_one() {
    let mut world = World::one_screen();
    let kept = world.program();
    world.show(&kept, SIZE, 7);
    world.has_menu_do("Keep on top");
    let film = world.program();
    world.show(&film, SIZE, 8);
    world.settle();
    let (left, top) = super::middle(SIZE);
    world.click(left as i32 + 340, top as i32 + 200);
    world.ask(&film, |client| client.full(true, None).unwrap());
    let (size, _) = world.follow(&film, SIZE, 9);
    world.settle();
    assert_eq!(size, (1024, 768));
    let film_there = display_pattern::pattern::colour(9, left + 70, top + 70);
    assert_eq!(world.colour(left + 70, top + 70), film_there);
    // Alt+Tab to the kept window, and back.
    world.switch();
    world.settle();
    assert!(in_front(&mut world, 7));
    world.switch();
    world.settle();
    assert_eq!(world.colour(left + 70, top + 70), film_there);
    // It is over the film's window again once that is no longer full.
    world.ask(&film, |client| client.full(false, None).unwrap());
    world.follow(&film, SIZE, 8);
    world.settle();
    assert!(in_front(&mut world, 7));
}

#[test]
fn a_window_on_all_desktops_has_the_line_checked_and_none_to_be_moved_to() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    world.has_menu_do("Show on all desktops");
    assert_ne!(desktopd.window(&mut world, 0).state & state::EVERYWHERE, 0);
    world.opens_menu();
    assert_eq!(world.menu_line("Show on all desktops").check, Check::On);
    assert!(world.menu_line("Move to desktop").off);
    world.clicks("Show on all desktops");
    assert_eq!(desktopd.window(&mut world, 0).state & state::EVERYWHERE, 0);
}

#[test]
fn the_contents_of_an_app_s_windows_are_hidden_in_previews_and_that_is_kept() {
    let mut world = World::one_screen();
    let _first = titled(&mut world, "Letter");
    let _second = titled(&mut world, "Numbers");
    let desktopd = Desktopd::on(&mut world);
    let private = |world: &mut World| -> Vec<bool> {
        let list = desktopd.list(world);
        list.windows.iter().map(|window| window.state & state::PRIVATE != 0).collect()
    };
    assert_eq!(private(&mut world), [false, false]);
    world.has_menu_do("Hide contents in previews");
    assert_eq!(private(&mut world), [true, true]);
    let kept = world.desktop.chose();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name(), "previews.hidden.org.dukovo.window-test");
    assert_eq!(kept[0].value, serde_json::Value::Bool(true));
    world.has_menu_do("Hide contents in previews");
    assert_eq!(private(&mut world), [false, false]);
    assert_eq!(world.desktop.chose()[0].value, serde_json::Value::Bool(false));
    // The settings say it too, at the next sign-in.
    let mut settings = Settings::default();
    let text = r#"{"previews": {"hidden": {"org.dukovo.window-test": true}}}"#;
    assert_eq!(settings.lay("windowd.json", text, Whose::Person), Vec::<String>::new());
    world.desktop.set(&settings).unwrap();
    world.settle();
    world.has_menu_do("Show on all desktops");
    assert_eq!(private(&mut world), [true, true]);
}

#[test]
fn an_app_s_windows_are_kept_out_of_captures_and_that_is_kept() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let line = "Keep out of recordings and sharing";
    for on in [true, false] {
        world.has_menu_do(line);
        // desktopd hears it, which says no title of such a window to a client.
        assert_eq!(desktopd.window(&mut world, 0).state & state::KEPT_OUT != 0, on);
        let kept = world.desktop.chose();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].name(), "capture.kept_out.org.dukovo.window-test");
        assert_eq!(kept[0].value, serde_json::Value::Bool(on));
        world.opens_menu();
        assert_eq!(world.menu_line(line).check, if on { Check::On } else { Check::None });
        world.tap(KEY_ESC);
        world.settle();
    }
    // One that hides its contents is in no picture whatever the line says.
    world.has_menu_do("Hide contents in previews");
    world.opens_menu();
    let row = world.menu_line(line);
    assert!(row.off && row.check == Check::On);
}

#[test]
fn the_menu_goes_with_its_window() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.opens_menu();
    world.clicks("Move to desktop");
    program.ends(&mut world);
    world.settle();
    assert_eq!(world.menu_lines(), None);
}

/// Drags the window by its title bar and shakes it.
fn shakes(world: &mut World) {
    let (_, (left, top)) = framed(SIZE);
    world.point(left + 60, top + 15);
    world.button(BTN_LEFT, true);
    for x in [120, 60, 120, 60] {
        world.kernel.borrow_mut().pass(40 * MS);
        world.point(left + x, top + 15);
    }
    world.button(BTN_LEFT, false);
    world.settle();
}

#[test]
fn a_shaken_window_minimizes_the_others_and_brings_them_back_if_that_is_on() {
    for on in [false, true] {
        let mut world = World::one_screen();
        let _other = titled(&mut world, "Letter");
        let shaken = world.program();
        world.show(&shaken, SIZE, 8);
        world.click(5, 5);
        // The first is under the second, which is a step down and right of
        // it: its bar shows.
        let desktopd = Desktopd::on(&mut world);
        if on {
            let mut settings = Settings::default();
            settings.lay("windowd.json", r#"{"windows": {"shake": true}}"#, Whose::Person);
            world.desktop.set(&settings).unwrap();
        }
        let minimized = |world: &mut World| -> Vec<bool> {
            let list = desktopd.list(world);
            list.windows.iter().map(|window| window.state & state::MINIMIZED != 0).collect()
        };
        shakes(&mut world);
        assert_eq!(minimized(&mut world), [false, on]);
        shakes(&mut world);
        assert_eq!(minimized(&mut world), [false, false]);
    }
}

#[test]
fn the_pin_is_on_a_shared_title_bar_beside_what_the_program_draws() {
    let theme = Theme::basic();
    let region = window_frame::Rect::new(0, 0, 4000, 36);
    let layout =
        window_frame::Layout::of(&theme, (640, 200), Shape::Normal, Bar::Shared, Some(region));
    assert!(layout.pin().unwrap().x > layout.region.unwrap().right());
}

#[test]
fn what_is_kept_on_top_and_on_all_desktops_is_so_at_the_next_sign_in() {
    let file = super::kept::file("on-top");
    let screens = [Some((1024, 768))];
    let mut world = super::kept::world_on(&file, &screens);
    let program = world.program();
    super::kept::opens(&mut world, &program, "main", SIZE, 7);
    world.has_menu_do("Keep on top");
    world.has_menu_do("Show on all desktops");
    world.passes(1100);
    world.passes(1100);
    drop((program, world));
    let mut world = super::kept::world_on(&file, &screens);
    let program: Program = world.program();
    super::kept::opens(&mut world, &program, "main", SIZE, 7);
    world.opens_menu();
    for words in ["Keep on top", "Show on all desktops"] {
        assert_eq!(world.menu_line(words).check, Check::On, "{words}");
    }
}

#[cfg(feature = "test-input")]
#[test]
fn a_program_that_drives_the_desktop_takes_no_picture_from_the_menu() {
    use super::test_input::{send, with_window};

    let (mut world, _program, tester) = with_window();
    world.opens_menu();
    let at = world.menu_line("Take a picture of it").at;
    let (x, y) = (at.loc.x + at.size.w / 2, at.loc.y + at.size.h / 2);
    let done = send(&mut world, &tester, move |driver| {
        driver.input().pointer_to(x.into(), y.into()).unwrap();
        for down in [true, false] {
            driver.input().button(BTN_LEFT.into(), down).unwrap();
        }
    });
    done.unwrap();
    world.takes_nothing();
    // The person takes it there.
    world.has_menu_do("Take a picture of it");
    world.picture();
}
