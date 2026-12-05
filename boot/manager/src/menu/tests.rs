// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::string::String;
use alloc::vec::Vec;

use slots::state::{Slot, State};

use super::*;
use crate::plan::tests::{World, state};
use crate::plan::{Attempt, Kind, Show};

/// A plan whose menu shows for 5 seconds: Shift held at the start.
fn shown() -> Plan {
    let mut world = World::new();
    world.shift_held = true;
    world.windows = true;
    world.plan()
}

fn id_of(effect: &Effect<'_>) -> &'static str {
    match effect {
        Effect::Start(Chosen::Entry(entry)) => entry.id,
        other => panic!("not a start: {other:?}"),
    }
}

fn press<'a>(menu: &mut Menu<'a>, keys: &[Key]) -> Effect<'a> {
    let mut last = Effect::Nothing;
    for key in keys {
        last = menu.key(*key);
    }
    last
}

#[test]
fn the_menu_opens_on_the_default_with_its_countdown() {
    let plan = shown();
    let (menu, effect) = Menu::open(&plan);
    assert_eq!(effect, Effect::Open(Screen::Menu));
    assert_eq!(menu.screen(), Screen::Menu);
    assert_eq!(menu.selected(), plan.default);
    assert_eq!(menu.seconds_left(), Some(5));
    assert_eq!(menu.hint(), Some(Hint::Menu));
    assert_eq!(menu.rows().len(), plan.entries.len());
    assert!(menu.rows()[4].opens_list);
    assert_eq!(menu.rows()[0].title, "Dukovo Server 1.2.1");
}

#[test]
fn a_hidden_second_draws_nothing_and_then_starts_the_default() {
    let plan = World::new().plan();
    let (mut menu, effect) = Menu::open(&plan);
    assert_eq!((effect, menu.screen()), (Effect::Nothing, Screen::Hidden));
    assert_eq!(menu.tick(400), Effect::Nothing);
    assert_eq!(menu.tick(500), Effect::Nothing);
    assert_eq!(id_of(&menu.tick(100)), "dukovo");
    // A key that is not Esc, F4 or Shift changes nothing.
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Enter), Effect::Nothing);
    assert_eq!(menu.key(Key::Char('x')), Effect::Nothing);
    assert_eq!(menu.screen(), Screen::Hidden);
}

#[test]
fn esc_f4_or_shift_in_the_hidden_second_show_the_menu_and_wait_for_a_person() {
    let plan = World::new().plan();
    for key in [Key::Esc, Key::F4, Key::ShiftHeld] {
        let (mut menu, _) = Menu::open(&plan);
        assert_eq!(menu.key(key), Effect::Open(Screen::Menu), "{key:?}");
        assert_eq!(menu.screen(), Screen::Menu);
        assert_eq!(menu.seconds_left(), None);
        assert_eq!(menu.tick(5000), Effect::Nothing);
    }
}

#[test]
fn no_wait_starts_the_default_at_once() {
    let mut world = World::new();
    world.settings.timeout = 0;
    let plan = world.plan();
    assert_eq!(plan.show, Show::Now);
    let (_, effect) = Menu::open(&plan);
    assert_eq!(id_of(&effect), "dukovo");
}

#[test]
fn the_countdown_shows_each_second_and_ends_in_the_start() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.tick(500), Effect::Nothing);
    assert_eq!(menu.seconds_left(), Some(5));
    assert_eq!(menu.tick(600), Effect::Redraw(Redraw::Footer));
    assert_eq!(menu.seconds_left(), Some(4));
    assert_eq!(menu.tick(2900), Effect::Redraw(Redraw::Footer));
    assert_eq!(menu.seconds_left(), Some(1));
    assert_eq!(id_of(&menu.tick(1000)), "dukovo");
    assert_eq!(menu.seconds_left(), None);
}

#[test]
fn the_countdown_starts_the_default_even_when_it_is_not_first() {
    let mut world = World::new();
    world.shift_held = true;
    world.windows = true;
    world.saved_entry = Some(crate::plan::SavedEntry::Windows);
    let plan = world.plan();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.selected(), 2);
    assert_eq!(id_of(&menu.tick(6000)), "windows");
}

#[test]
fn any_key_stops_the_countdown() {
    let plan = shown();
    for key in [Key::Char('x'), Key::F4, Key::Esc, Key::Down, Key::Backspace] {
        let (mut menu, _) = Menu::open(&plan);
        let effect = menu.key(key);
        assert_eq!(menu.seconds_left(), None, "{key:?}");
        assert!(matches!(effect, Effect::Redraw(_)), "{key:?}: {effect:?}");
        assert_eq!(menu.tick(10_000), Effect::Nothing);
    }
}

#[test]
fn up_and_down_move_the_choice_and_wrap() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    let count = menu.rows().len();
    assert_eq!(menu.key(Key::Down), Effect::Redraw(Redraw::All));
    assert_eq!(menu.selected(), 1);
    assert_eq!(menu.key(Key::Down), Effect::Redraw(Redraw::Rows { was: 1, now: 2 }));
    assert_eq!(menu.key(Key::Up), Effect::Redraw(Redraw::Rows { was: 2, now: 1 }));
    press(&mut menu, &[Key::Up, Key::Up]);
    assert_eq!(menu.selected(), count - 1);
    press(&mut menu, &[Key::Down]);
    assert_eq!(menu.selected(), 0);
}

#[test]
fn home_and_end_choose_the_first_and_last() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    menu.key(Key::End);
    assert_eq!(menu.selected(), plan.entries.len() - 1);
    assert_eq!(menu.key(Key::End), Effect::Nothing);
    menu.key(Key::Home);
    assert_eq!(menu.selected(), 0);
}

#[test]
fn enter_starts_the_chosen_entry() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    press(&mut menu, &[Key::Down]);
    assert_eq!(id_of(&menu.key(Key::Enter)), "dukovo-previous");
}

#[test]
fn right_opens_troubleshooting_and_left_or_esc_leave_it() {
    let plan = shown();
    for leave in [Key::Left, Key::Esc] {
        let (mut menu, _) = Menu::open(&plan);
        press(&mut menu, &[Key::Char('5')]);
        assert_eq!(menu.screen(), Screen::Troubleshooting);
        let (mut menu, _) = Menu::open(&plan);
        menu.key(Key::End);
        menu.key(Key::Up);
        assert_eq!(menu.key(Key::Right), Effect::Open(Screen::Troubleshooting));
        assert_eq!(menu.rows()[0].title, "Start with all of the kernel's messages");
        assert_eq!(menu.selected(), 0);
        assert_eq!(menu.hint(), Some(Hint::Troubleshooting));
        assert_eq!(menu.key(leave), Effect::Open(Screen::Menu));
        assert_eq!(menu.selected(), 4);
        assert_eq!(menu.parent(), 4);
    }
}

#[test]
fn right_on_an_entry_that_opens_nothing_does_nothing() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    menu.wait_ms = None;
    assert_eq!(menu.key(Key::Right), Effect::Nothing);
    assert_eq!(menu.screen(), Screen::Menu);
}

#[test]
fn enter_on_troubleshooting_opens_it_and_an_entry_there_starts() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    press(&mut menu, &[Key::End, Key::Up]);
    assert_eq!(menu.key(Key::Enter), Effect::Open(Screen::Troubleshooting));
    assert_eq!(id_of(&menu.key(Key::Char('3'))), "no-desktop");
}

#[test]
fn esc_on_the_top_level_only_stops_the_countdown() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Esc), Effect::Redraw(Redraw::Footer));
    assert_eq!(menu.screen(), Screen::Menu);
    assert_eq!(menu.key(Key::Esc), Effect::Nothing);
}

#[test]
fn digits_choose_and_start() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(id_of(&menu.key(Key::Char('2'))), "dukovo-previous");
    assert_eq!(menu.selected(), 1);
    assert_eq!(id_of(&menu.key(Key::Char('1'))), "dukovo");
    assert_eq!(id_of(&menu.key(Key::Char('6'))), "rescue");
    // There is no seventh entry, and 0 is not an entry.
    let before = menu.selected();
    assert_eq!(menu.key(Key::Char('9')), Effect::Nothing);
    assert_eq!(menu.key(Key::Char('0')), Effect::Nothing);
    assert_eq!(menu.selected(), before);
}

#[test]
fn the_sticks_hotkeys_start_at_once() {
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
    for (key, id) in [('s', "install-speech"), ('R', "repair-startup"), ('m', "memory-test")] {
        let (mut menu, _) = Menu::open(&plan);
        assert_eq!(menu.hint(), Some(Hint::Stick));
        assert_eq!(id_of(&menu.key(Key::Char(key))), id, "{key}");
    }
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Char('q')), Effect::Redraw(Redraw::Footer));
}

#[test]
fn e_opens_the_edit_line_with_the_words_around_the_images_flags() {
    let mut world = World::new();
    world.shift_held = true;
    if let crate::plan::SlotFiles::Whole(whole) = &mut world.slots[0] {
        whole.image.flags = String::from("slot-flag=1");
    }
    let plan = world.plan();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Char('e')), Effect::Open(Screen::Edit));
    assert_eq!(menu.hint(), Some(Hint::Edit));
    let line = menu.edit_line().unwrap();
    assert_eq!(
        line.before(),
        "root=UUID=0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11 slot=a panic=10 quiet console=ttyS0"
    );
    assert_eq!(line.flags(), "slot-flag=1");
    assert_eq!(line.after(), "nokaslr");
    assert_eq!(menu.seconds_left(), None);
}

#[test]
fn the_edit_line_moves_inserts_and_deletes_in_both_parts() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    menu.key(Key::Char('E'));
    // The cursor starts at the end of the last word.
    assert_eq!(menu.key(Key::Char('!')), Effect::Redraw(Redraw::Line));
    assert_eq!(menu.edit_line().unwrap().after(), "nokaslr!");
    menu.key(Key::Backspace);
    // Left across the start of `after` goes to the end of `before`.
    press(&mut menu, &[Key::Home, Key::Right]);
    assert_eq!(menu.edit_line().unwrap().cursor(), (Part::Before, 1));
    press(&mut menu, &[Key::End]);
    press(&mut menu, &[Key::Left; 7]);
    assert_eq!(menu.edit_line().unwrap().cursor(), (Part::After, 0));
    assert_eq!(menu.key(Key::Left), Effect::Redraw(Redraw::Line));
    let (part, offset) = menu.edit_line().unwrap().cursor();
    assert_eq!(part, Part::Before);
    assert_eq!(offset, menu.edit_line().unwrap().before().len());
    // Typing goes before the flags; Backspace at the start of `after` and
    // Delete at the end of the line do nothing.
    menu.key(Key::Char('Z'));
    assert!(menu.edit_line().unwrap().before().ends_with("ttyS0Z"));
    press(&mut menu, &[Key::Right]);
    assert_eq!(menu.key(Key::Backspace), Effect::Nothing);
    press(&mut menu, &[Key::End]);
    assert_eq!(menu.key(Key::Delete), Effect::Nothing);
    press(&mut menu, &[Key::Left, Key::Delete]);
    assert_eq!(menu.edit_line().unwrap().after(), "nokaslr".strip_suffix('r').unwrap());
    // A control character is not text.
    assert_eq!(menu.key(Key::Char('\n')), Effect::Nothing);
}

#[test]
fn the_edit_line_never_changes_the_images_flags() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    menu.key(Key::Char('e'));
    let flags = menu.edit_line().unwrap().flags().to_owned();
    press(&mut menu, &[Key::Home, Key::Delete, Key::Char('x'), Key::End, Key::Backspace]);
    assert_eq!(menu.edit_line().unwrap().flags(), flags);
}

#[test]
fn enter_in_the_edit_line_starts_once_and_esc_goes_back() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    menu.key(Key::Char('e'));
    menu.key(Key::Char('1'));
    let Effect::Start(Chosen::Edited(entry, edit)) = menu.key(Key::Enter) else {
        panic!("Enter should start")
    };
    assert_eq!((entry.id, edit.after.as_str()), ("dukovo", "nokaslr1"));
    assert_eq!(menu.key(Key::Esc), Effect::Open(Screen::Menu));
    assert_eq!(menu.screen(), Screen::Menu);
    assert!(menu.edit_line().is_none());
    // Back in Troubleshooting for an entry opened there.
    press(&mut menu, &[Key::End, Key::Up, Key::Enter, Key::Char('e')]);
    assert_eq!(menu.screen(), Screen::Edit);
    assert_eq!(menu.key(Key::Esc), Effect::Open(Screen::Troubleshooting));
}

#[test]
fn e_is_for_entries_that_start_a_kernel() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    press(&mut menu, &[Key::Char('e')]);
    menu.key(Key::Esc);
    // Windows is the third entry here.
    menu.key(Key::Down);
    menu.key(Key::Down);
    assert_eq!(menu.rows()[menu.selected()].title, "Windows Boot Manager");
    assert_eq!(menu.key(Key::Char('e')), Effect::Nothing);
    assert_eq!(menu.screen(), Screen::Menu);
}

#[test]
fn edit_refused_under_secure_boot() {
    let mut world = World::new();
    world.shift_held = true;
    world.secure_boot = true;
    let plan = world.plan();
    let (mut menu, _) = Menu::open(&plan);
    menu.key(Key::Esc);
    assert_eq!(menu.key(Key::Char('e')), Effect::Redraw(Redraw::Footer));
    assert_eq!(menu.note(), Some(Note::SecureBoot));
    assert_eq!(
        menu.note().unwrap().text(),
        "Start options cannot be changed while Secure Boot is on"
    );
    assert_eq!(menu.screen(), Screen::Menu);
    // Any other key takes the note away.
    assert_eq!(menu.key(Key::Down), Effect::Redraw(Redraw::All));
    assert_eq!(menu.note(), None);
}

#[test]
fn the_start_trouble_screen_stands_in_place_of_the_menu() {
    let world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    let plan = world.plan();
    let (mut menu, effect) = Menu::open(&plan);
    assert_eq!(effect, Effect::Open(Screen::StartTrouble));
    assert_eq!(menu.hint(), Some(Hint::StartTrouble));
    assert_eq!(menu.rows().len(), 5);
    assert_eq!(menu.seconds_left(), Some(10));
    // The countdown starts the usual start, and says so.
    let (mut timed, _) = Menu::open(&plan);
    assert!(timed.starts_normally());
    assert_eq!(id_of(&timed.tick(10_000)), "trouble-normal");
    // Choices start, and More choices shows the whole menu.
    assert_eq!(id_of(&menu.key(Key::Char('3'))), "trouble-essentials");
    assert_eq!(menu.key(Key::Char('5')), Effect::Open(Screen::Menu));
    assert_eq!(menu.rows().len(), plan.entries.len());
    assert_eq!(menu.selected(), plan.default);
    assert_eq!(menu.seconds_left(), None);
}

#[test]
fn the_countdown_to_rescue_does_not_say_it_starts_normally() {
    // The third start in a row that did not finish: Rescue is chosen.
    let mut world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    world.rescue_starts = Some(2);
    let plan = world.plan();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.screen(), Screen::StartTrouble);
    assert!(!menu.starts_normally());
    // Home chooses Start normally, and stops the countdown.
    assert_eq!(menu.key(Key::Home), Effect::Redraw(Redraw::All));
    assert!(menu.starts_normally());
    // Not on the menu itself, whose rows are the entries' own.
    let shown = shown();
    assert!(!Menu::open(&shown).0.starts_normally());
}

#[test]
fn e_does_nothing_on_the_start_trouble_screen() {
    let world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    let plan = world.plan();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Char('e')), Effect::Redraw(Redraw::Footer));
    assert_eq!(menu.screen(), Screen::StartTrouble);
}

#[test]
fn the_could_not_start_screen_counts_down_to_the_next_start() {
    let plan = World::new().plan();
    let next = plan.after_failure(Attempt::Slot(Slot::A));
    let (mut menu, effect) = Menu::failed(&plan, &next);
    assert_eq!(effect, Effect::Open(Screen::CouldNotStart));
    let titles: Vec<&str> = menu.rows().iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Start Dukovo Server 1.2.0 now", "Show the menu"]);
    assert_eq!(menu.seconds_left(), Some(10));
    assert_eq!(menu.tick(10_000), Effect::Start(Chosen::Next));
    let (mut menu, _) = Menu::failed(&plan, &next);
    assert_eq!(menu.key(Key::Enter), Effect::Start(Chosen::Next));
    let (mut menu, _) = Menu::failed(&plan, &next);
    menu.key(Key::Down);
    assert_eq!(menu.key(Key::Enter), Effect::Open(Screen::Menu));
    assert_eq!(menu.seconds_left(), None);
}

#[test]
fn after_a_second_failure_the_menu_shows_with_rescue_and_a_countdown() {
    let plan = World::new().plan();
    let next = plan.after_failure(Attempt::Fallback);
    let (mut menu, effect) = Menu::failed(&plan, &next);
    assert_eq!(effect, Effect::Open(Screen::Menu));
    assert_eq!(menu.rows()[menu.selected()].title, "Rescue (Dukovo 1.2.1)");
    assert_eq!(menu.seconds_left(), Some(10));
    assert_eq!(id_of(&menu.tick(10_000)), "rescue");
}

#[test]
fn a_menu_with_nothing_to_start_has_no_countdown() {
    let mut world = World::new();
    world.slots = [
        crate::plan::SlotFiles::Unreadable(String::new()),
        crate::plan::SlotFiles::Unreadable(String::new()),
    ];
    world.rescue = None;
    let plan = world.plan();
    assert!(plan.entries.is_empty());
    let (mut menu, effect) = Menu::open(&plan);
    assert_eq!(effect, Effect::Open(Screen::Menu));
    assert_eq!(menu.seconds_left(), None);
    assert_eq!(menu.key(Key::Enter), Effect::Nothing);
    assert_eq!(menu.key(Key::Down), Effect::Nothing);
}

#[test]
fn shift_still_held_as_the_menu_shows_does_not_stop_the_countdown() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::ShiftHeld), Effect::Nothing);
    assert_eq!(menu.seconds_left(), Some(5));
}

#[test]
fn with_speech_a_hidden_menu_shows_and_its_countdown_waits_for_the_first_announcement() {
    let plan = World::new().plan();
    let (mut menu, effect) = Menu::open_with(&plan, true);
    assert_eq!((effect, menu.screen()), (Effect::Open(Screen::Menu), Screen::Menu));
    assert_eq!(menu.seconds_left(), Some(SPOKEN_WAIT_SECONDS));
    assert!(menu.held());
    assert_eq!(menu.tick(60_000), Effect::Nothing);
    assert_eq!(menu.seconds_left(), Some(SPOKEN_WAIT_SECONDS));
    menu.announced();
    assert!(!menu.held());
    assert_eq!(menu.tick(9_000), Effect::Redraw(Redraw::Footer));
    assert_eq!(id_of(&menu.tick(1_000)), "dukovo");
}

#[test]
fn with_speech_a_menu_that_starts_at_once_shows_and_counts_ten_seconds() {
    let mut world = World::new();
    world.settings.timeout = 0;
    let plan = world.plan();
    assert!(matches!(Menu::open(&plan).1, Effect::Start(_)));
    let (menu, effect) = Menu::open_with(&plan, true);
    assert_eq!(effect, Effect::Open(Screen::Menu));
    assert_eq!(menu.seconds_left(), Some(10));
    assert!(menu.held());
}

#[test]
fn with_speech_a_longer_countdown_keeps_its_length() {
    let mut world = World::new();
    world.shift_held = true;
    world.settings.timeout = 30;
    let plan = world.plan();
    let (menu, _) = Menu::open_with(&plan, true);
    assert_eq!(menu.seconds_left(), Some(30));
}

#[test]
fn a_menu_that_waits_for_a_person_waits_with_speech_too() {
    let plan = shown();
    let next = plan.after_failure(Attempt::Slot(Slot::A));
    let (menu, _) = Menu::failed_with(&plan, &next, true);
    assert_eq!(menu.seconds_left(), Some(10));
    assert!(menu.held());
}

#[test]
fn ctrl_alt_s_asks_for_speech_and_leaves_the_countdown_and_the_line_alone() {
    let plan = shown();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Speech), Effect::Speech);
    assert_eq!(menu.seconds_left(), Some(5));
    // Turned on: the countdown is held, and at least ten seconds.
    assert_eq!(menu.set_speech(true), Effect::Redraw(Redraw::Footer));
    assert_eq!((menu.seconds_left(), menu.held()), (Some(10), true));
    assert_eq!(menu.tick(5_000), Effect::Nothing);
    // Turned off: it runs again.
    assert_eq!(menu.set_speech(false), Effect::Nothing);
    assert_eq!(menu.tick(1_000), Effect::Redraw(Redraw::Footer));
    assert_eq!(menu.seconds_left(), Some(9));
    // On the edit line, it types nothing.
    let (mut menu, _) = Menu::open(&plan);
    menu.key(Key::Char('e'));
    let before = String::from(menu.edit_line().unwrap().flags());
    assert_eq!(menu.key(Key::Speech), Effect::Speech);
    assert_eq!(menu.edit_line().unwrap().flags(), before);
}

#[test]
fn speech_turned_on_in_the_hidden_second_shows_the_menu_waiting_for_a_person() {
    let plan = World::new().plan();
    let (mut menu, _) = Menu::open(&plan);
    assert_eq!(menu.key(Key::Speech), Effect::Speech);
    assert_eq!(menu.set_speech(true), Effect::Open(Screen::Menu));
    assert_eq!((menu.screen(), menu.seconds_left()), (Screen::Menu, None));
}
