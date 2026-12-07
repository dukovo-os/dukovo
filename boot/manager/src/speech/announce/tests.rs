// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::string::String;
use alloc::vec::Vec;

use slots::state::{Slot, State};

use super::*;
use crate::menu::Chosen;
use crate::plan::tests::{World, state};
use crate::plan::{Attempt, Kind, Plan};
use crate::text::Stopped;

/// What `said` says: the texts of its clips, with `|` for a stop.
fn says(said: &[Said]) -> String {
    let words: Vec<&str> = said
        .iter()
        .map(|said| match said {
            Said::Word(clip) => clip.text(),
            Said::Stop => "|",
        })
        .collect();
    words.join(" ")
}

/// A plan whose menu shows for 5 seconds: Shift held at the start.
fn shown() -> Plan {
    let mut world = World::new();
    world.shift_held = true;
    world.plan()
}

fn scene<'a>(menu: &'a Menu<'a>) -> Scene<'a> {
    Scene { menu, starts: 1, notices: &[], stopped: None }
}

/// What a key says on `menu`, as the program asks.
fn key(menu: &mut Menu<'_>, key: Key) -> Option<String> {
    let on = menu.screen();
    let line = menu.edit_line().cloned();
    let effect = menu.key(key);
    of_effect(&scene(menu), &Cause::Key { key, on, line }, &effect).map(|said| says(&said))
}

#[test]
fn the_menu_says_its_name_the_chosen_entry_its_place_the_keys_and_the_countdown() {
    let plan = shown();
    let (menu, effect) = Menu::open_with(&plan, true);
    let said = of_effect(&scene(&menu), &Cause::Opened, &effect).unwrap();
    assert_eq!(
        says(&said),
        "Boot menu | Dukovo Server one point two point one | one of five | \
         Up and down choose. Enter starts. E edits. | Starts in ten seconds |"
    );
}

#[test]
fn the_menu_says_its_notices_before_its_entries() {
    let plan = shown();
    let (menu, _) = Menu::open_with(&plan, true);
    let notices = [String::from(Fixed::SettingsMissing.text())];
    let said = screen(&Scene { menu: &menu, starts: 1, notices: &notices, stopped: None });
    let said = says(&said);
    assert!(
        said.starts_with(
            "Boot menu | This computer's start settings are missing: Repair startup on an \
             install stick puts them back | Dukovo Server"
        ),
        "{said}"
    );
}

#[test]
fn the_sticks_menu_is_the_install_stick_with_its_own_keys() {
    let mut settings = World::new().settings;
    settings.kind = Kind::Live;
    settings.timeout = 10;
    let plan = crate::plan::decide(&crate::plan::Inputs {
        kind: Kind::Live,
        settings: Some(&settings),
        serial_console: None,
        memtest_console: "",
        manager_version: "1.2.1",
        copies: [None, None],
        trial: None,
        rescue_starts: None,
        grubenv_exists: false,
        saved_entry: None,
        once: None,
        slots: World::new().slots,
        rescue: None,
        image: None,
        windows: false,
        firmware_settings: false,
        secure_boot: false,
        shift_held: false,
    });
    let (menu, _) = Menu::open_with(&plan, true);
    let said = says(&screen(&scene(&menu)));
    assert!(said.starts_with("Install stick | Install Dukovo"), "{said}");
    assert!(said.contains("| Up and down choose. Enter starts. S, R or M start at once. |"));
}

#[test]
fn the_start_trouble_screen_says_what_happened_and_that_it_starts_normally() {
    let world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    let plan = world.plan();
    let (menu, _) = Menu::open_with(&plan, true);
    let said = says(&screen(&Scene { menu: &menu, starts: 2, notices: &[], stopped: None }));
    assert!(
        said.starts_with(
            "Startup trouble | Dukovo did not finish starting the last two times | \
             Nothing has been changed. Pick what to try: | Start normally | one of five |"
        ),
        "{said}"
    );
    assert!(said.ends_with("| Starts normally in ten seconds |"), "{said}");
}

#[test]
fn the_could_not_start_screen_says_why_and_what_starts_next_once() {
    let plan = shown();
    let next = plan.after_failure(Attempt::Slot(Slot::A));
    let (menu, effect) = Menu::failed_with(&plan, &next, true);
    let stopped = Stopped {
        title: "Dukovo Server 1.2.1",
        reason: "Security Violation",
        next: "Dukovo Server 1.2.0",
        previous: true,
    };
    let scene = Scene { menu: &menu, starts: 1, notices: &[], stopped: Some(&stopped) };
    let said = of_effect(&scene, &Cause::Opened, &effect).unwrap();
    assert_eq!(
        says(&said),
        "Dukovo Server one point two point one could not start | Security Violation | \
         Dukovo Server one point two point zero the previous version Starts in ten seconds | \
         Start Dukovo Server one point two point zero now | one of two |"
    );
}

#[test]
fn up_and_down_say_the_entry_and_its_place() {
    let plan = shown();
    let (mut menu, _) = Menu::open_with(&plan, true);
    assert_eq!(
        key(&mut menu, Key::Down).unwrap(),
        "Dukovo Server one point two point zero previous version | December twenty | two of five |"
    );
    assert_eq!(
        key(&mut menu, Key::Up).unwrap(),
        "Dukovo Server one point two point one | one of five |"
    );
    assert_eq!(
        key(&mut menu, Key::Up).unwrap(),
        "Rescue | Dukovo one point two point one | five of five |"
    );
    // Home on the first entry changes nothing, and says nothing.
    key(&mut menu, Key::Home);
    assert_eq!(key(&mut menu, Key::Home), None);
}

#[test]
fn a_list_opened_or_closed_says_its_name_and_its_entry() {
    let plan = shown();
    let (mut menu, _) = Menu::open_with(&plan, true);
    while menu.rows()[menu.selected()].title != Fixed::Troubleshooting.text() {
        menu.key(Key::Down);
    }
    let into = key(&mut menu, Key::Right).unwrap();
    assert!(into.starts_with("Troubleshooting | Start with all of the kernel's messages | one of"));
    let out = key(&mut menu, Key::Esc).unwrap();
    assert!(out.starts_with("Boot menu | Troubleshooting | "), "{out}");
}

#[test]
fn the_countdown_says_five_seconds_once_and_a_key_that_stops_it_says_nothing() {
    let plan = shown();
    let (mut menu, _) = Menu::open_with(&plan, true);
    menu.announced();
    let mut heard = Vec::new();
    for _ in 0..600 {
        let effect = menu.tick(10);
        if let Some(said) = of_effect(&scene(&menu), &Cause::Tick, &effect) {
            heard.push(says(&said));
        }
        if menu.seconds_left() == Some(3) {
            break;
        }
    }
    assert_eq!(heard, ["five seconds |"]);
    assert_eq!(key(&mut menu, Key::Char('q')), None);
    assert_eq!(menu.seconds_left(), None);
}

#[test]
fn the_edit_line_is_named_and_each_character_typed_deleted_or_moved_onto_is_said() {
    let plan = shown();
    let (mut menu, _) = Menu::open_with(&plan, true);
    let opened = key(&mut menu, Key::Char('e')).unwrap();
    assert_eq!(
        opened,
        "Edit line | Dukovo Server one point two point one, for this start only. Nothing is \
         saved. | Left and right move. Enter starts once. Escape goes back. |"
            .replace("one,", "one")
    );
    assert_eq!(key(&mut menu, Key::Char('x')).unwrap(), "X");
    assert_eq!(key(&mut menu, Key::Char('=')).unwrap(), "equals");
    assert_eq!(key(&mut menu, Key::Char('2')).unwrap(), "two");
    assert_eq!(key(&mut menu, Key::Backspace).unwrap(), "two");
    assert_eq!(key(&mut menu, Key::Left).unwrap(), "equals");
    assert_eq!(key(&mut menu, Key::Delete).unwrap(), "equals");
    // At the end of the line there is nothing to say.
    assert_eq!(key(&mut menu, Key::Right), None);
    assert_eq!(key(&mut menu, Key::End), None);
    let back = key(&mut menu, Key::Esc).unwrap();
    assert!(back.starts_with("Boot menu | Dukovo Server one point two point one | one of five"));
}

#[test]
fn a_note_in_place_of_the_hints_is_said() {
    let mut world = World::new();
    world.shift_held = true;
    world.secure_boot = true;
    let plan = world.plan();
    let (mut menu, _) = Menu::open_with(&plan, true);
    assert_eq!(
        key(&mut menu, Key::Char('e')).unwrap(),
        "Start options cannot be changed while Secure Boot is on |"
    );
}

#[test]
fn a_hidden_menu_says_nothing_until_it_shows() {
    let plan = World::new().plan();
    let (mut menu, effect) = Menu::open(&plan);
    assert_eq!(of_effect(&scene(&menu), &Cause::Opened, &effect), None);
    let shown = key(&mut menu, Key::Esc).unwrap();
    assert!(shown.starts_with("Boot menu | Dukovo Server one point two point one | one of"));
    // The menu waits for a person now, so no countdown is said.
    assert!(shown.ends_with("Enter starts. E edits. |"), "{shown}");
}

#[test]
fn the_words_before_a_start_and_turning_speech_on_and_off() {
    assert_eq!(
        says(&starting("Dukovo Server 1.2.1")),
        "Starting Dukovo Server one point two point one"
    );
    assert_eq!(says(&speech_on(false)), "Speech on. |");
    assert_eq!(says(&speech_on(true)), "Speech on. | Speech stays on at each start. |");
    assert_eq!(says(&speech_off()), "Speech off. |");
}

#[test]
fn a_start_and_turning_speech_on_are_the_programs_to_say() {
    let plan = shown();
    let (mut menu, _) = Menu::open_with(&plan, true);
    let effect = menu.key(Key::Enter);
    assert!(matches!(effect, Effect::Start(Chosen::Entry(_))));
    let cause = Cause::Key { key: Key::Enter, on: Screen::Menu, line: None };
    assert_eq!(of_effect(&scene(&menu), &cause, &effect), None);
    let cause = Cause::Key { key: Key::Speech, on: Screen::Menu, line: None };
    assert_eq!(of_effect(&scene(&menu), &cause, &Effect::Speech), None);
}
