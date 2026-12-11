// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The install stick's menu and the boot test image's.

use super::*;

fn plan_of(kind: Kind, settings: &Settings) -> Plan {
    decide(&Inputs {
        kind,
        settings: Some(settings),
        serial_console: None,
        memtest_console: "",
        manager_version: "1.2.1",
        copies: [None, None],
        trial: None,
        rescue_starts: None,
        grubenv_exists: false,
        saved_entry: None,
        once: None,
        slots: [SlotFiles::Unreadable(String::new()), SlotFiles::Unreadable(String::new())],
        rescue: None,
        image: Some(image(
            if kind == Kind::Live { ImageKind::Live } else { ImageKind::Tests },
            "1.2.1",
            None,
            if kind == Kind::Live { "live" } else { "selftest=none" },
        )),
        windows: false,
        firmware_settings: true,
        secure_boot: false,
        shift_held: false,
    })
}

fn stick(default: LiveDefault, timeout: u32) -> Settings {
    Settings {
        kind: Kind::Live,
        root: String::new(),
        console: String::new(),
        cmdline: String::from("quiet-flag"),
        timeout,
        default,
        extras: Vec::new(),
        speech: false,
    }
}

#[test]
fn live_entries_and_hotkeys() {
    let plan = plan_of(Kind::Live, &stick(LiveDefault::Install, 10));
    assert_eq!(
        titles(&plan.entries),
        [
            "Try Dukovo 1.2.1 (live console)",
            "Install Dukovo Desktop 1.2.1",
            "Install Dukovo Server 1.2.1",
            "Install Dukovo 1.2.1 with speech",
            "Install Dukovo 1.2.1 (serial console)",
            "Repair startup of an installed Dukovo",
            "Test the memory (memtest86+)",
            "Boot from first disk",
        ]
    );
    let hotkeys: Vec<Option<char>> = plan.entries.iter().map(|entry| entry.hotkey).collect();
    assert_eq!(hotkeys, [None, None, None, Some('s'), None, Some('r'), Some('m'), None]);
    // Desktop's install starts when nobody chooses, under Try.
    assert_eq!(plan.entries[plan.default].id, "install");
    assert_eq!(plan.show, Show::Menu { timeout: 10 });
    assert_eq!(plan.notice, None);
    assert_eq!(plan.rescue_count_write, None);
}

#[test]
fn live_default_try_and_timeout_zero() {
    let plan = plan_of(Kind::Live, &stick(LiveDefault::Try, 0));
    assert_eq!(plan.entries[plan.default].id, "try");
    assert_eq!(plan.show, Show::Now);
}

#[test]
fn live_entries_start_the_live_image_with_their_words() {
    let plan = plan_of(Kind::Live, &stick(LiveDefault::Install, 10));
    let after: Vec<String> = plan
        .entries
        .iter()
        .filter_map(|entry| match &entry.item {
            Item::Start(action @ Action::Live { .. }) => {
                let start = plan.start(action);
                match &start.step.launch {
                    Launch::Image { path, request } => {
                        assert_eq!(path, "\\boot\\live.efi");
                        assert_eq!(request.before, "");
                        Some(request.after.clone())
                    }
                    other => panic!("{other:?}"),
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        after,
        [
            "console-sign-in=off quiet-flag",
            "install edition=desktop console-sign-in=off quiet-flag",
            "install edition=server console-sign-in=off quiet-flag",
            "install speech console-sign-in=off quiet-flag",
            "install serial-console=any console-sign-in=off quiet-flag",
            "install repair-startup console-sign-in=off quiet-flag",
        ]
    );
    assert_eq!(
        plan.start(action_of(&plan, "memory-test")).step.launch,
        Launch::Memtest {
            path: String::from("\\boot\\memtest"),
            options: String::from("console=ttyS0,115200"),
        }
    );
    assert_eq!(plan.start(action_of(&plan, "first-disk")).step.launch, Launch::FirstDisk);
}

#[test]
fn speech_turned_on_in_the_menu_starts_the_live_system_speaking() {
    let plan = plan_of(Kind::Live, &stick(LiveDefault::Install, 10));
    let after = |id| match plan.start_spoken(action_of(&plan, id)).step.launch {
        Launch::Image { request, .. } => request.after,
        other => panic!("{other:?}"),
    };
    assert_eq!(after("install"), "install edition=desktop speech console-sign-in=off quiet-flag");
    assert_eq!(
        after("install-server"),
        "install edition=server speech console-sign-in=off quiet-flag"
    );
    // The entry that speaks already says so once.
    assert_eq!(after("install-speech"), "install speech console-sign-in=off quiet-flag");
    assert_eq!(
        after("repair-startup"),
        "install repair-startup speech console-sign-in=off quiet-flag"
    );
    assert_eq!(after("try"), "speech console-sign-in=off quiet-flag");
    // What is not the live system starts as it would.
    for id in ["memory-test", "first-disk"] {
        let action = action_of(&plan, id);
        assert_eq!(plan.start_spoken(action), plan.start(action));
    }
}

#[test]
fn tests_entries_with_disk_check() {
    let mut settings = stick(LiveDefault::Install, 3);
    settings.kind = Kind::Tests;
    settings.extras = vec![Extra {
        title: String::from("Dukovo disk check: erases the disk with serial X1"),
        flags: String::from("selftest=bench init-after-selftest -- --yes-erase X1"),
    }];
    let plan = plan_of(Kind::Tests, &settings);
    assert_eq!(
        titles(&plan.entries),
        [
            "Dukovo Server 1.2.1 (Radix)",
            "Dukovo Server 1.2.1: startup trouble",
            "Dukovo disk check: erases the disk with serial X1",
        ]
    );
    assert_eq!((plan.default, plan.show), (0, Show::Menu { timeout: 3 }));
    let requests: Vec<(String, String)> = plan
        .entries
        .iter()
        .map(|entry| {
            let Item::Start(action) = &entry.item else { panic!() };
            let start = plan.start(action);
            let Launch::Image { path, request } = &start.step.launch else { panic!() };
            assert_eq!(path, "\\boot\\tests.efi");
            (request.before.clone(), request.after.clone())
        })
        .collect();
    assert_eq!(
        requests,
        [
            (String::new(), String::new()),
            (String::from("startup-trouble"), String::new()),
            (String::new(), String::from("selftest=bench init-after-selftest -- --yes-erase X1")),
        ]
    );
}

#[test]
fn a_stick_has_no_slot_and_edits_its_entries_words() {
    let plan = plan_of(Kind::Live, &stick(LiveDefault::Install, 10));
    let edit = plan.edit(action_of(&plan, "install")).unwrap();
    assert_eq!(edit.before, "");
    assert_eq!(edit.flags, "live");
    assert_eq!(edit.after, "install edition=desktop console-sign-in=off quiet-flag");
    assert_eq!(plan.start(action_of(&plan, "install")).step.slot_write, None);
}
