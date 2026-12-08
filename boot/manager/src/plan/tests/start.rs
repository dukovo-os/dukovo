// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chosen entry writes and starts, and the edit screen's rules.

use super::*;

fn path_of(launch: &Launch) -> &str {
    match launch {
        Launch::Image { path, .. } => path,
        other => panic!("not an image: {other:?}"),
    }
}

#[test]
fn a_slot_starts_with_the_words_menu_cfg_puts_on_the_kernel_line() {
    let plan = World::new().plan();
    let start = plan.start(action_of(&plan, "dukovo"));
    assert_eq!(path_of(&start.step.launch), "\\EFI\\Dukovo\\a\\startup.efi");
    let request = request_of(&start.step.launch);
    assert_eq!(request.before, format!("root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0"));
    assert_eq!(request.after, "nokaslr");
    assert!(request.image_flags);
    assert_eq!(request.manager.as_deref(), Some("1.2.1"));
    assert_eq!(request.microcode, None);
    let write = start.step.slot_write.unwrap();
    assert_eq!(write.state, state().started());
    assert_eq!(write.over, slots::state::Copy::Second);
}

#[test]
fn the_write_goes_over_the_older_copy() {
    let mut world = World::new();
    world.copies =
        [Some(State { generation: 0, ..state() }), Some(State { generation: 1, ..state() })];
    let plan = world.plan();
    let write = plan.start(action_of(&plan, "dukovo")).step.slot_write.unwrap();
    assert_eq!(write.over, slots::state::Copy::First);
    // One copy whole: the write goes over the one that is not.
    world.copies = [None, Some(state())];
    let plan = world.plan();
    let write = plan.start(action_of(&plan, "dukovo")).step.slot_write.unwrap();
    assert_eq!(write.over, slots::state::Copy::First);
}

#[test]
fn the_serial_consoles_flags_win_over_start_env() {
    let mut world = World::new();
    world.serial_console = Some(String::from(" console=ttyS1,57600n8 console=ttyS0,115200n8"));
    let plan = world.plan();
    let start = plan.start(action_of(&plan, "dukovo"));
    assert_eq!(
        request_of(&start.step.launch).before,
        format!(
            "root=UUID={ROOT} slot=a panic=10 quiet console=ttyS1,57600n8 console=ttyS0,115200n8"
        )
    );
}

#[test]
fn startup_trouble_starts_the_default_with_the_kernel_log() {
    let plan = World::new().plan();
    let start = plan.start(action_of(&plan, "startup-trouble"));
    assert_eq!(
        request_of(&start.step.launch).before,
        format!("startup-trouble root=UUID={ROOT} slot=a panic=10 console=ttyS0")
    );
    assert_eq!(start.step.slot_write, None);
    assert_eq!(start.saved_entry, None);
}

#[test]
fn troubleshooting_starts_have_their_words() {
    let plan = World::new().plan();
    let Item::Submenu(list) = &plan.entries[3].item else { panic!() };
    let before: Vec<String> = list
        .iter()
        .filter_map(|entry| match &entry.item {
            Item::Start(action @ Action::Slot(_)) => {
                Some(request_of(&plan.start(action).step.launch).before.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        before,
        [
            format!("root=UUID={ROOT} slot=a panic=10 console=ttyS0"),
            format!("essentials root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0"),
            format!("no-desktop root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0"),
            format!("root=UUID={ROOT} slot=b panic=10 quiet console=ttyS0"),
        ]
    );
}

#[test]
fn the_previous_firmwares_microcode_replaces_the_defaults() {
    let mut world = World::new();
    for (index, set) in [(0, "set-2"), (1, "set-1")] {
        if let SlotFiles::Whole(whole) = &mut world.slots[index] {
            whole.firmware = Some(String::from(set));
            whole.microcode = true;
        }
    }
    let plan = world.plan();
    let usual = plan.start(action_of(&plan, "dukovo"));
    assert_eq!(
        request_of(&usual.step.launch).microcode.as_deref(),
        Some("\\EFI\\Dukovo\\a\\microcode")
    );
    let Item::Submenu(list) = &plan.entries[3].item else { panic!() };
    let entry = list.iter().find(|entry| entry.id == "previous-firmware").unwrap();
    let Item::Start(action) = &entry.item else { panic!() };
    let start = plan.start(action);
    let request = request_of(&start.step.launch);
    assert_eq!(
        request.before,
        format!("firmware-from=b root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0")
    );
    assert_eq!(request.microcode.as_deref(), Some("\\EFI\\Dukovo\\b\\microcode"));
    assert_eq!(path_of(&start.step.launch), "\\EFI\\Dukovo\\a\\startup.efi");
}

#[test]
fn a_try_of_changes_bisect_is_taken_then_marks_the_start() {
    let mut world = World::new();
    world.trial = Some(trial(4, Slot::B));
    let plan = world.plan();
    let start = plan.start(action_of(&plan, "dukovo"));
    let step = start.trial.as_ref().unwrap();
    assert_eq!(step.number, 4);
    assert_eq!(step.step.slot_write.unwrap().state, state().chose(Slot::B));
    let request = request_of(&step.step.launch);
    assert_eq!(request.before, format!("trial=4 root=UUID={ROOT} slot=b panic=10 nomodeset"));
    assert!(!request.image_flags);
    assert_eq!(request.after, "");
    assert_eq!(path_of(&step.step.launch), "\\EFI\\Dukovo\\b\\startup.efi");
    // The usual start follows when the try cannot be taken.
    assert_eq!(start.step.slot_write.unwrap().state, state().started());
}

#[test]
fn the_dukovo_entry_remembers_itself_only_when_it_must() {
    let mut world = World::new();
    world.windows = true;
    world.saved_entry = Some(SavedEntry::Windows);
    let plan = world.plan();
    assert_eq!(plan.start(action_of(&plan, "dukovo")).saved_entry, Some(SavedEntry::Dukovo));
    assert_eq!(plan.start(action_of(&plan, "windows")).saved_entry, None);
    world.saved_entry = Some(SavedEntry::Dukovo);
    let plan = world.plan();
    assert_eq!(plan.start(action_of(&plan, "dukovo")).saved_entry, None);
    assert_eq!(plan.start(action_of(&plan, "windows")).saved_entry, Some(SavedEntry::Windows));
    // The entries Troubleshooting holds never remember themselves.
    assert_eq!(plan.start(action_of(&plan, "startup-trouble")).saved_entry, None);
    assert_eq!(plan.start(action_of(&plan, "windows")).step.launch, Launch::Windows);
}

#[test]
fn rescue_starts_its_live_image_with_its_own_archive() {
    let plan = World::new().plan();
    let start = plan.start(action_of(&plan, "rescue"));
    assert_eq!(path_of(&start.step.launch), "\\boot\\rescue\\startup\\live.efi");
    let request = request_of(&start.step.launch);
    assert_eq!(request.before, "");
    assert_eq!(request.after, format!("rescue={ROOT} console=ttyS0 nokaslr"));
    assert_eq!(request.files.get("bootfs").map(String::as_str), Some("\\boot\\rescue\\system"));
    assert_eq!(start.step.slot_write, None);
    // The copy that is being switched in starts from its old place.
    let mut world = World::new();
    world.rescue.as_mut().unwrap().old = true;
    let plan = world.plan();
    let start = plan.start(action_of(&plan, "rescue"));
    assert_eq!(path_of(&start.step.launch), "\\boot\\rescue.old\\startup\\live.efi");
    assert_eq!(
        request_of(&start.step.launch).files.get("bootfs").map(String::as_str),
        Some("\\boot\\rescue.old\\system")
    );
}

#[test]
fn the_memory_test_starts_with_the_menus_serial_port() {
    let plan = World::new().plan();
    let Item::Submenu(list) = &plan.entries[3].item else { panic!() };
    let Item::Start(action) = &list.last().unwrap().item else { panic!() };
    assert_eq!(
        plan.start(action).step.launch,
        Launch::Memtest {
            path: String::from("\\EFI\\Dukovo\\a\\memtest.efi"),
            options: String::from("console=ttyS0,115200"),
        }
    );
    let mut world = World::new();
    world.slots = [SlotFiles::Unreadable(String::new()), SlotFiles::Unreadable(String::new())];
    let plan = world.plan();
    assert_eq!(
        plan.start(action_of(&plan, "memory-test")).step.launch,
        Launch::Memtest {
            path: String::from("\\boot\\rescue\\startup\\memtest"),
            options: String::from("console=ttyS0,115200"),
        }
    );
}

#[test]
fn edit_changes_the_words_around_the_images_flags() {
    let mut world = World::new();
    if let SlotFiles::Whole(whole) = &mut world.slots[0] {
        whole.image.flags = String::from("slot-flag=1");
    }
    let plan = world.plan();
    let action = action_of(&plan, "dukovo");
    let edit = plan.edit(action).unwrap();
    assert_eq!(edit.before, format!("root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0"));
    assert_eq!(edit.flags, "slot-flag=1");
    assert_eq!(edit.after, "nokaslr");
    let edited = Edit { before: String::from("slot=a single"), after: String::from("x=1"), ..edit };
    let start = plan.start_edited(action, &edited).unwrap();
    let request = request_of(&start.step.launch);
    assert_eq!((request.before.as_str(), request.after.as_str()), ("slot=a single", "x=1"));
    // The edit starts this start once: the writes stay, nothing is saved.
    assert_eq!(start.step.slot_write.unwrap().state, state().started());
}

#[test]
fn edit_leaves_a_pending_try_for_the_next_start() {
    let mut world = World::new();
    world.trial = Some(trial(2, Slot::A));
    let plan = world.plan();
    let action = action_of(&plan, "dukovo");
    let edit = plan.edit(action).unwrap();
    assert!(edit.before.starts_with("root=UUID="));
    assert_eq!(plan.start_edited(action, &edit).unwrap().trial, None);
}

#[test]
fn edit_refused_under_secure_boot() {
    let mut world = World::new();
    world.secure_boot = true;
    let plan = world.plan();
    assert_eq!(plan.edit(action_of(&plan, "dukovo")), Err(EditRefused::SecureBoot));
    let edit = Edit { before: String::new(), flags: String::new(), after: String::new() };
    assert_eq!(plan.start_edited(action_of(&plan, "dukovo"), &edit), Err(EditRefused::SecureBoot));
}

#[test]
fn edit_is_for_entries_that_start_a_kernel() {
    let mut world = World::new();
    world.windows = true;
    world.firmware_settings = true;
    let plan = world.plan();
    for id in ["windows", "uefi-settings"] {
        assert_eq!(plan.edit(action_of(&plan, id)), Err(EditRefused::NotEditable), "{id}");
    }
    for id in ["dukovo", "dukovo-previous", "startup-trouble", "rescue"] {
        assert!(plan.edit(action_of(&plan, id)).is_ok(), "{id}");
    }
}

#[test]
fn a_launch_says_which_slot_it_starts() {
    let plan = World::new().plan();
    let usual = plan.start(action_of(&plan, "dukovo"));
    assert_eq!(usual.step.launch.slot(), Some(Slot::A));
    let previous = plan.start(action_of(&plan, "dukovo-previous"));
    assert_eq!(previous.step.launch.slot(), Some(Slot::B));
    assert_eq!(plan.start(action_of(&plan, "rescue")).step.launch.slot(), None);
    assert_eq!(Launch::Windows.slot(), None);
}
