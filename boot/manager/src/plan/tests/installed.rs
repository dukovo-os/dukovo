// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of `installed.cfg.in`, `menu.cfg` and `rescue.cfg`.

use slots::once::{Choice, Once};

use super::*;

fn trying(tries: u8) -> State {
    State { trying: Some(Slot::B), tries, previous: None, ..state() }
}

fn submenu(plan: &Plan) -> &[Entry] {
    match &plan.entries.iter().find(|entry| entry.id == "troubleshooting").unwrap().item {
        Item::Submenu(list) => list,
        other => panic!("{other:?}"),
    }
}

fn dukovo_write(plan: &Plan) -> Option<StateWrite> {
    plan.start(action_of(plan, "dukovo")).step.slot_write
}

#[test]
fn the_usual_menu_has_the_titles_menu_cfg_makes() {
    let plan = World::new().plan();
    assert_eq!(
        titles(&plan.entries),
        [
            "Dukovo Server 1.2.1",
            "Dukovo Server 1.2.0, previous version (Dec 20)",
            "Dukovo Server 1.2.1: startup trouble",
            "Troubleshooting",
            "Rescue (Dukovo 1.2.1)",
        ]
    );
    assert_eq!(plan.default, 0);
    assert_eq!(plan.notice, None);
    assert_eq!(plan.trouble, None);
    assert_eq!(plan.rescue_count_write, None);
}

#[test]
fn a_quiet_start_hides_the_menu_for_one_second() {
    assert_eq!(World::new().plan().show, Show::Hidden { seconds: 1 });
}

#[test]
fn timeout_zero_has_no_hidden_second() {
    let mut world = World::new();
    world.settings.timeout = 0;
    assert_eq!(world.plan().show, Show::Now);
}

#[test]
fn shift_held_shows_the_menu_for_the_whole_timeout() {
    let mut world = World::new();
    world.shift_held = true;
    world.settings.timeout = 7;
    assert_eq!(world.plan().show, Show::Menu { timeout: 7 });
    world.settings.timeout = 0;
    assert_eq!(world.plan().show, Show::Now);
}

#[test]
fn the_saved_entry_is_chosen_again() {
    let mut world = World::new();
    world.windows = true;
    world.saved_entry = Some(SavedEntry::Windows);
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "windows");
    world.saved_entry = Some(SavedEntry::Dukovo);
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "dukovo");
    world.windows = false;
    world.saved_entry = Some(SavedEntry::Windows);
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "dukovo");
}

#[test]
fn windows_shows_for_5_and_remembers() {
    let mut world = World::new();
    world.windows = true;
    world.settings.timeout = 2;
    let plan = world.plan();
    assert_eq!(plan.show, Show::Menu { timeout: 5 });
    assert_eq!(
        titles(&plan.entries),
        [
            "Dukovo Server 1.2.1",
            "Dukovo Server 1.2.0, previous version (Dec 20)",
            "Windows Boot Manager",
            "Dukovo Server 1.2.1: startup trouble",
            "Troubleshooting",
            "Rescue (Dukovo 1.2.1)",
        ]
    );
    // Quiet boot sets the wait to one second before Windows raises it to 5,
    // whatever the timeout is; with Shift held the timeout is the wait.
    world.settings.timeout = 30;
    assert_eq!(world.plan().show, Show::Menu { timeout: 5 });
    world.shift_held = true;
    assert_eq!(world.plan().show, Show::Menu { timeout: 30 });
    world.settings.timeout = 0;
    assert_eq!(world.plan().show, Show::Menu { timeout: 5 });
}

#[test]
fn neither_copy_whole_starts_a_and_offers_b() {
    let mut world = World::new();
    world.copies = [None, None];
    let plan = world.plan();
    assert_eq!(plan.entries[0].title, "Dukovo Server 1.2.1");
    assert_eq!(plan.entries[1].title, "Dukovo Server 1.2.0, previous version (Dec 20)");
    // The menu shows, and nothing is written.
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
    assert_eq!(plan.trouble, None);
    let start = plan.start(action_of(&plan, "dukovo"));
    assert_eq!(start.step.slot_write, None);
    assert_eq!(
        request_of(&start.step.launch).before,
        format!("root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0")
    );
}

#[test]
fn default_image_unreadable_takes_the_other() {
    let mut world = World::new();
    world.slots[0] = SlotFiles::Unreadable(String::from("startup.efi is missing"));
    let plan = world.plan();
    assert_eq!(
        titles(&plan.entries),
        [
            "Dukovo Server 1.2.0",
            "Dukovo Server 1.2.0: startup trouble",
            "Troubleshooting",
            "Rescue (Dukovo 1.2.1)",
        ]
    );
    // GRUB writes the state it went by: B the default, nothing before it.
    let write = dukovo_write(&plan).unwrap();
    assert_eq!(write.state.default, Slot::B);
    assert_eq!(write.state.previous, None);
    assert_eq!(write.state.boot, Some(Slot::B));
}

#[test]
fn default_image_unreadable_drops_the_update_being_tried() {
    let mut world = World::new().with_state(trying(3));
    world.slots[0] = SlotFiles::Unreadable(String::from("being rebuilt"));
    let plan = world.plan();
    assert_eq!(plan.entries[0].title, "Dukovo Server 1.2.0");
    assert_eq!(dukovo_write(&plan).unwrap().state.tries, 0);
}

#[test]
fn try_with_tries_left_starts_the_try_and_counts() {
    for (tries, title) in [
        (3, "Dukovo Server 1.2.2 (update, first try)"),
        (2, "Dukovo Server 1.2.2 (update, second try)"),
        (1, "Dukovo Server 1.2.2 (update, last try)"),
    ] {
        let mut world = World::new().with_state(trying(tries));
        world.slots[1] = slot_files("1.2.2", "2027-01-10");
        let plan = world.plan();
        assert_eq!(plan.entries[0].title, title);
        assert_eq!(plan.entries[1].title, "Dukovo Server 1.2.1 (without the update)");
        let start = plan.start(action_of(&plan, "dukovo"));
        let write = start.step.slot_write.unwrap();
        assert_eq!(write.state, trying(tries).started());
        assert_eq!(write.state.tries, tries - 1);
        assert_eq!(write.over, slots::state::Copy::Second);
        let request = request_of(&start.step.launch);
        assert_eq!(request.before, format!("root=UUID={ROOT} slot=b panic=10 quiet console=ttyS0"));
        // A try that cannot be counted is not started: the default is.
        let instead = request_of(start.step.if_unwritten.as_ref().unwrap());
        assert_eq!(instead.before, format!("root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0"));
    }
}

#[test]
fn try_out_of_tries_titles_the_failed_update() {
    let mut world = World::new().with_state(trying(0));
    world.slots[1] = slot_files("1.2.2", "2027-01-10");
    let plan = world.plan();
    assert_eq!(plan.entries[0].title, "Dukovo Server 1.2.1 (the update to 1.2.2 failed)");
    assert!(!titles(&plan.entries).iter().any(|title| title.ends_with("(without the update)")));
    let start = plan.start(action_of(&plan, "dukovo"));
    assert_eq!(
        request_of(&start.step.launch).before,
        format!("fallback=b root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0")
    );
    assert_eq!(start.step.if_unwritten, None);
    // An image with no version is "the update failed".
    let mut world = World::new().with_state(trying(0));
    world.slots[1] = SlotFiles::Unreadable(String::from("gone"));
    assert_eq!(world.plan().entries[0].title, "Dukovo Server 1.2.1 (the update failed)");
}

#[test]
fn firmware_update_titles() {
    let with_firmware = |version: &str, set: &str| {
        let mut files = slot_files(version, "2027-01-10");
        if let SlotFiles::Whole(whole) = &mut files {
            whole.firmware = Some(String::from(set));
        }
        files
    };
    for (tries, title) in [
        (3, "Dukovo Server 1.2.1 (firmware update, first try)"),
        (0, "Dukovo Server 1.2.1 (the firmware update to set-2 failed)"),
    ] {
        let mut world = World::new().with_state(trying(tries));
        world.slots[0] = with_firmware("1.2.1", "set-1");
        world.slots[1] = with_firmware("1.2.1", "set-2");
        assert_eq!(world.plan().entries[0].title, title);
    }
    // The same firmware set, or another version, is an update.
    let mut world = World::new().with_state(trying(3));
    world.slots[0] = with_firmware("1.2.1", "set-1");
    world.slots[1] = with_firmware("1.2.1", "set-1");
    assert_eq!(world.plan().entries[0].title, "Dukovo Server 1.2.1 (update, first try)");
    world.slots[1] = with_firmware("1.2.2", "set-2");
    assert_eq!(world.plan().entries[0].title, "Dukovo Server 1.2.2 (update, first try)");
}

#[test]
fn trial_only_of_default_or_previous() {
    let pending = |world: &World| {
        matches!(action_of(&world.plan(), "dukovo"), Action::Dukovo { trial: Some(_), .. })
    };
    let mut world = World::new();
    world.trial = Some(trial(4, Slot::A));
    assert!(pending(&world));
    assert_eq!(world.plan().entries[0].title, "Dukovo Server 1.2.1 (changes bisect, try 4)");
    world.trial = Some(trial(4, Slot::B));
    assert!(pending(&world));
    assert_eq!(world.plan().entries[0].title, "Dukovo Server 1.2.0 (changes bisect, try 4)");
    // Slot B is neither the default nor the previous version.
    let mut world = World::new().with_state(State { previous: None, ..state() });
    world.trial = Some(trial(4, Slot::B));
    assert!(!pending(&world));
    // An update being tried, a try taken, or a slot with no release.
    let mut world = World::new().with_state(trying(3));
    world.trial = Some(trial(4, Slot::A));
    assert!(!pending(&world));
    let mut world = World::new();
    world.trial = Some(TrialRead { taken: true, ..trial(4, Slot::A) });
    assert!(!pending(&world));
    let mut world = World::new();
    world.slots[1] = SlotFiles::Unreadable(String::from("gone"));
    world.trial = Some(trial(4, Slot::B));
    assert!(!pending(&world));
    // Neither copy whole.
    let mut world = World::new();
    world.copies = [None, None];
    world.trial = Some(trial(4, Slot::A));
    assert!(!pending(&world));
}

#[test]
fn menu_after_unfinished_start_10_seconds() {
    let boot = State { boot: Some(Slot::A), ..state() };
    let mut world = World::new().with_state(boot);
    let plan = world.plan();
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
    assert_eq!(plan.trouble.as_ref().unwrap().starts, 1);
    world.settings.timeout = 30;
    assert_eq!(world.plan().show, Show::Menu { timeout: 30 });
    world.settings.timeout = 9;
    assert_eq!(world.plan().show, Show::Menu { timeout: 10 });
}

#[test]
fn timeout_zero_shows_for_1() {
    let mut world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    world.settings.timeout = 0;
    assert_eq!(world.plan().show, Show::Menu { timeout: 1 });
}

#[test]
fn the_start_trouble_screen_has_the_choices_of_the_locked_design() {
    let world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    let plan = world.plan();
    let trouble = plan.trouble.as_ref().unwrap();
    assert_eq!(
        titles(&trouble.entries),
        [
            "Start normally",
            "Go back to the previous version (Dukovo Server 1.2.0, Dec 20)",
            "Start only the essentials",
            "Rescue: repair, restore or reinstall",
            "More choices",
        ]
    );
    assert_eq!(trouble.default, 0);
    assert_eq!(trouble.entries[4].item, Item::MoreChoices);
    assert_eq!(trouble.line, Fixed::NothingChanged);
}

#[test]
fn the_start_trouble_screen_says_an_update_out_of_tries_is_set_aside() {
    let with_firmware = |version: &str, set: &str| {
        let mut files = slot_files(version, "2027-01-10");
        if let SlotFiles::Whole(whole) = &mut files {
            whole.firmware = Some(String::from(set));
        }
        files
    };
    let line = |world: &World| world.plan().trouble.as_ref().unwrap().line;
    // The last try of the update did not finish: Start normally goes back.
    let spent = State { boot: Some(Slot::B), ..trying(0) };
    let mut world = World::new().with_state(spent);
    world.slots[1] = slot_files("1.2.2", "2027-01-10");
    assert_eq!(line(&world), Fixed::UpdateSetAside);
    world.slots[0] = with_firmware("1.2.1", "set-1");
    world.slots[1] = with_firmware("1.2.1", "set-2");
    assert_eq!(line(&world), Fixed::FirmwareUpdateSetAside);
    // With a try left, Start normally tries it again: nothing is set aside.
    let left = State { boot: Some(Slot::B), ..trying(1) };
    let mut world = World::new().with_state(left);
    world.slots[1] = slot_files("1.2.2", "2027-01-10");
    assert_eq!(line(&world), Fixed::NothingChanged);
}

#[test]
fn rescue_count_counts_a_start_not_seen_through() {
    let mut world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    for (before, after) in [(0, 1), (1, 2), (2, 3), (3, 3)] {
        world.rescue_starts = Some(before);
        assert_eq!(world.plan().rescue_count_write, Some(after));
    }
    // The count is kept in memory, and written only where the file is.
    world.rescue_starts = None;
    let plan = world.plan();
    assert_eq!(plan.rescue_count_write, None);
    assert_eq!(plan.trouble.as_ref().unwrap().starts, 1);
}

#[test]
fn rescue_count_not_for_a_try() {
    let state = State { boot: Some(Slot::B), ..trying(2) };
    let mut world = World::new().with_state(state);
    world.rescue_starts = Some(1);
    let plan = world.plan();
    assert_eq!(plan.rescue_count_write, None);
    // The menu still shows after it.
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
}

#[test]
fn rescue_after_three() {
    let mut world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    world.rescue_starts = Some(2);
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "rescue");
    assert_eq!(plan.notice, Some(Notice::ThreeUnfinished));
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
    let trouble = plan.trouble.as_ref().unwrap();
    assert_eq!(trouble.starts, 3);
    assert_eq!(trouble.entries[trouble.default].id, "trouble-rescue");
    // Three counted already, with the last start seen through: Rescue is
    // still chosen, on the plain menu.
    let mut world = World::new();
    world.rescue_starts = Some(3);
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "rescue");
    assert_eq!(plan.trouble, None);
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
}

#[test]
fn no_slot_rescue_now_with_memtest() {
    let mut world = World::new();
    world.slots = [
        SlotFiles::Unreadable(String::from("missing")),
        SlotFiles::Unreadable(String::from("missing")),
    ];
    world.firmware_settings = true;
    let plan = world.plan();
    assert_eq!(
        titles(&plan.entries),
        ["Rescue (Dukovo 1.2.1)", "Test the memory (memtest86+)", "UEFI firmware settings"]
    );
    assert_eq!(plan.default, 0);
    assert_eq!(plan.notice, Some(Notice::NoSystem { rescue: true }));
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
    assert_eq!(plan.trouble, None);
    let Action::Memtest(from) = action_of(&plan, "memory-test") else { panic!() };
    assert_eq!(*from, MemtestFrom::Rescue { old: false });
    // No Rescue either: only what the firmware offers.
    world.rescue = None;
    let plan = world.plan();
    assert_eq!(titles(&plan.entries), ["UEFI firmware settings"]);
    assert_eq!(plan.notice, Some(Notice::NoSystem { rescue: false }));
}

#[test]
fn troubleshooting_entries() {
    let plan = World::new().plan();
    assert_eq!(
        titles(submenu(&plan)),
        [
            "Start with all of the kernel's messages",
            "Start only the essentials (no added apps or services)",
            "Start without the desktop (text consoles only)",
            "Start the previous version, Dukovo Server 1.2.0",
            "Test the memory (memtest86+)",
        ]
    );
}

#[test]
fn troubleshooting_without_a_previous_version_or_a_memory_test() {
    let mut world = World::new().with_state(State { previous: None, ..state() });
    if let SlotFiles::Whole(whole) = &mut world.slots[0] {
        whole.memtest = false;
    }
    let plan = world.plan();
    assert_eq!(submenu(&plan).len(), 3);
    assert_eq!(plan.entries.len(), 4);
}

#[test]
fn previous_firmware_shows_only_when_the_set_changed() {
    let set = |name: Option<&str>| {
        let mut files = slot_files("1.2.0", "2026-12-20");
        if let SlotFiles::Whole(whole) = &mut files {
            whole.firmware = name.map(String::from);
        }
        files
    };
    let mut world = World::new();
    world.slots[1] = set(Some("2026-11"));
    let plan = world.plan();
    assert_eq!(submenu(&plan)[3].title, "Start with the previous firmware, 2026-11");
    assert_eq!(submenu(&plan).len(), 6);
    // The same set in both, or an update being tried, hides it.
    if let SlotFiles::Whole(whole) = &mut world.slots[0] {
        whole.firmware = Some(String::from("2026-11"));
    }
    assert_eq!(submenu(&world.plan()).len(), 5);
}

#[test]
fn every_start_marks_but_startup_trouble_which_writes_nothing() {
    let plan = World::new().plan();
    let state = state();
    let writes = |action: &Action| plan.start(action).step.slot_write.map(|write| write.state);
    assert_eq!(writes(action_of(&plan, "dukovo")), Some(state.started()));
    assert_eq!(writes(action_of(&plan, "dukovo-previous")), Some(state.chose(Slot::B)));
    assert_eq!(writes(action_of(&plan, "startup-trouble")), None);
    for entry in submenu(&plan) {
        let Item::Start(Action::Slot(run)) = &entry.item else { continue };
        assert_eq!(run.write, Write::Chose, "{}", entry.id);
    }
}

#[test]
fn firmware_settings_entry_only_when_supported() {
    let mut world = World::new();
    assert!(!titles(&world.plan().entries).contains(&"UEFI firmware settings"));
    world.firmware_settings = true;
    let plan = world.plan();
    assert_eq!(plan.entries.last().unwrap().title, "UEFI firmware settings");
}

#[test]
fn a_missing_start_env_shows_the_menu_with_rescue_chosen() {
    let world = World::new();
    let plan = decide(&Inputs {
        kind: Kind::Installed,
        settings: None,
        serial_console: None,
        memtest_console: "",
        manager_version: "1.2.1",
        copies: world.copies,
        trial: None,
        rescue_starts: Some(0),
        grubenv_exists: true,
        saved_entry: None,
        once: None,
        slots: world.slots.clone(),
        rescue: world.rescue.clone(),
        image: None,
        windows: false,
        firmware_settings: false,
        secure_boot: false,
        shift_held: false,
    });
    assert_eq!(plan.notice, Some(Notice::SettingsMissing));
    assert_eq!(plan.entries[plan.default].id, "rescue");
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
}

#[test]
fn once_starts_the_choice_with_no_menu() {
    for (choice, id) in [(Choice::Previous, "dukovo-previous"), (Choice::Rescue, "rescue")] {
        let mut world = World::new();
        world.once = Some(Once { choice: Some(choice), serial: 9 });
        let plan = world.plan();
        assert_eq!(plan.entries[plan.default].id, id);
        assert_eq!(plan.show, Show::Hidden { seconds: 1 });
        assert_eq!(plan.once_clear, Some(9));
        assert_eq!(plan.notice, None);
    }
    let mut world = World::new();
    world.windows = true;
    world.once = Some(Once { choice: Some(Choice::Windows), serial: 2 });
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "windows");
    assert_eq!(plan.show, Show::Hidden { seconds: 1 });
    // The choice wins over the menu that an unfinished start would show.
    let mut world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    world.once = Some(Once { choice: Some(Choice::Rescue), serial: 2 });
    let plan = world.plan();
    assert_eq!(plan.show, Show::Hidden { seconds: 1 });
    assert_eq!(plan.trouble, None);
}

#[test]
fn once_that_is_not_there_shows_the_menu_and_says_so() {
    let mut world = World::new().with_state(State { previous: None, ..state() });
    world.once = Some(Once { choice: Some(Choice::Previous), serial: 4 });
    let plan = world.plan();
    assert_eq!(plan.notice, Some(Notice::OnceMissing(Choice::Previous)));
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
    assert_eq!(plan.once_clear, Some(4));
    // An empty block asks for nothing and is not written back.
    world.once = Some(Once { choice: None, serial: 4 });
    let plan = world.plan();
    assert_eq!(plan.once_clear, None);
    assert_eq!(plan.notice, None);
}

#[test]
fn once_windows_leaves_the_saved_entry_alone() {
    let mut world = World::new();
    world.windows = true;
    world.saved_entry = Some(SavedEntry::Dukovo);
    let plan = world.plan();
    assert_eq!(plan.start(action_of(&plan, "windows")).saved_entry, Some(SavedEntry::Windows));
    world.once = Some(Once { choice: Some(Choice::Windows), serial: 1 });
    let plan = world.plan();
    assert_eq!(plan.entries[plan.default].id, "windows");
    assert_eq!(plan.start(action_of(&plan, "windows")).saved_entry, None);
}

#[test]
fn windows_raises_the_wait_after_an_unfinished_start_as_grub_does() {
    // GRUB's order: the slot's menu sets 1 s for a timeout of 0, then
    // Windows raises it to 5.
    let mut world = World::new().with_state(State { boot: Some(Slot::A), ..state() });
    world.windows = true;
    world.settings.timeout = 0;
    assert_eq!(world.plan().show, Show::Menu { timeout: 5 });
}

#[test]
fn no_system_and_no_rescue_waits_for_a_person_unless_windows_is_here() {
    let mut world = World::new();
    world.slots = [
        SlotFiles::Unreadable(String::from("missing")),
        SlotFiles::Unreadable(String::from("missing")),
    ];
    world.rescue = None;
    world.firmware_settings = true;
    assert_eq!(world.plan().show, Show::Wait);
    world.windows = true;
    let plan = world.plan();
    assert_eq!(plan.show, Show::Menu { timeout: 5 });
    assert_eq!(plan.entries[plan.default].id, "windows");
}

#[test]
fn once_with_shift_held_shows_the_menu_on_the_choice() {
    let mut world = World::new();
    world.shift_held = true;
    world.once = Some(Once { choice: Some(Choice::Rescue), serial: 1 });
    let plan = world.plan();
    assert_eq!(plan.show, Show::Menu { timeout: 5 });
    assert_eq!(plan.entries[plan.default].id, "rescue");
}
