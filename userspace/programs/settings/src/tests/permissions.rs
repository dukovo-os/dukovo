// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Permissions, with a bundled that the test plays: it tells what the
//! apps may do, does what is asked of it, and tells that.

use launchers::permitted::{App, Permission, Stands};

use super::installed::{Holds, plays};
use super::*;

const MEETING: &str = "org.example.meeting";
const PHOTOS: &str = "org.example.photos";
const BROWSER: &str = "org.example.browser";

/// A permission of an app that stands so.
fn its(name: &str, stands: Stands) -> Permission {
    Permission {
        name: name.into(),
        stands,
        words: Vec::new(),
        why: None,
        since: None,
        used: None,
        closes: false,
        keeps: false,
        fixed: None,
    }
}

fn app_of(id: &str, name: &str, permissions: Vec<Permission>) -> App {
    let opened = Some("2026-12-12".into());
    App { id: id.into(), name: name.into(), runs: true, opened, permissions }
}

/// The apps of the drawing, with one whose name is long and one that nobody
/// can give a permission.
fn apps() -> Vec<App> {
    let used =
        |day: &str| Permission { used: Some(day.into()), ..its("screen.capture", Stands::Allowed) };
    let asked =
        Permission { since: Some("2026-12-03".into()), ..its("screen.capture", Stands::Refused) };
    let folder = |words: &str| Permission {
        words: vec![words.into()],
        closes: true,
        ..its("files.folder", Stands::Allowed)
    };
    let internet = || Permission { closes: true, ..its("network.outbound", Stands::Installed) };
    vec![
        app_of(PHOTOS, "Photo import", vec![folder("pictures=read-write"), internet(), asked]),
        app_of(MEETING, "Meeting", vec![internet(), used("2026-12-12")]),
        app_of(BROWSER, "Browser", vec![folder("downloads=read"), internet(), used("2026-12-09")]),
    ]
}

/// The window on the page, with a bundled that `holds`.
fn on_page(holds: Holds) -> (Stage, Arc<Mutex<Holds>>) {
    let folder = Folder::with("", "");
    let holds = plays(&folder, holds);
    let mut stage = Stage::opened(folder);
    // As large as the drawing's.
    stage.app.resize(1026, 674);
    stage.go("Permissions");
    (stage, holds)
}

fn on_permissions() -> (Stage, Arc<Mutex<Holds>>) {
    let (mut stage, holds) = on_page(Holds { apps: apps(), ..Holds::default() });
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "Meeting: allowed"));
    (stage, holds)
}

/// What was asked of bundled, once it was `count` times.
fn asked(stage: &mut Stage, holds: &Arc<Mutex<Holds>>, count: usize) -> Vec<String> {
    stage.until(|_| holds.lock().unwrap().asked.len() >= count);
    holds.lock().unwrap().asked.clone()
}

fn looks() -> Variants {
    let more = Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
    Variants::DEFAULT.union(more.as_checksums())
}

#[test]
fn permissions_shows_each_kind_with_its_apps_and_when_they_used_it() {
    let (mut stage, _) = on_permissions();
    stage.app.snapshot_in("permissions", looks());
    stage.app.check_accessibility();
    for said in ["used today", "used Dec 9", "asked Dec 3"] {
        stage.app.expect(Role::Label, said);
    }
    // How many have each is read with the kind.
    let kinds = |app: &mut TestApp, name: &str| app.find(Role::RadioButton, name).description();
    for (kind, count) in [("Mouse and keys", "nobody"), ("Other programs", "System only")] {
        let said = kinds(&mut stage.app, kind);
        assert!(said.contains(count), "{said}");
    }
    assert!(stage.app.find(Role::CheckBox, "Browser: allowed").is_checked());
    assert!(!stage.app.find(Role::CheckBox, "Photo import: allowed").is_checked());
}

#[test]
fn a_box_takes_back_at_once_and_gives_again_with_the_number_of_the_press() {
    let (mut stage, holds) = on_permissions();
    stage.app.click(Role::CheckBox, "Meeting: allowed");
    stage.until(|app| !app.find(Role::CheckBox, "Meeting: allowed").is_checked());
    // By the keyboard it is given again.
    stage.app.press("Space");
    stage.until(|app| app.find(Role::CheckBox, "Meeting: allowed").is_checked());
    // The last word is the number of the press, which a test's window has not.
    let expected = [
        "take-permission screen.capture now org.example.meeting",
        "give-permission org.example.meeting screen.capture - 0",
    ];
    assert_eq!(asked(&mut stage, &holds, 2), expected);
}

#[test]
fn what_an_app_has_to_close_for_is_asked_about_first() {
    let (mut stage, holds) = on_permissions();
    stage.app.click(Role::RadioButton, "Files and folders");
    stage.app.settle();
    let photos = "Photo import, Pictures: allowed";
    stage.app.click(Role::CheckBox, photos);
    stage.app.settle();
    stage.app.expect(Role::Button, "Close it now");
    stage.app.snapshot_in("permissions-closes", FURTHER);
    stage.app.check_accessibility();
    stage.app.press("Escape");
    stage.app.settle();
    assert!(stage.app.find(Role::CheckBox, photos).is_checked());
    assert!(holds.lock().unwrap().asked.is_empty());
    stage.app.click(Role::CheckBox, photos);
    stage.app.settle();
    stage.app.click(Role::Button, "When it closes");
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == "has it until it closes"));
    let photos = "take-permission files.folder closes org.example.photos";
    assert_eq!(asked(&mut stage, &holds, 1), [photos]);
}

#[test]
fn all_of_a_kind_is_taken_back_by_one_request() {
    let (mut stage, holds) = on_permissions();
    stage.app.click(Role::Button, "Take all of these back");
    assert_eq!(asked(&mut stage, &holds, 1), ["take-permission screen.capture now -"]);
    stage.until(|app| !app.find(Role::Button, "Take all of these back").is_enabled());
    // Several apps have to close for the internet.
    stage.app.click(Role::RadioButton, "Internet");
    stage.app.click(Role::Button, "Take all of these back");
    stage.app.settle();
    stage.app.expect(Role::Heading, "3 apps have to close for this");
    stage.app.click(Role::Button, "Close it now");
    assert_eq!(asked(&mut stage, &holds, 2)[1], "take-permission network.outbound now -");
}

#[test]
fn the_90_days_are_a_box_of_their_own_at_the_foot() {
    let (mut stage, holds) = on_permissions();
    const IDLE: &str = "Take back what an app asked for when it was not opened for 90 days";
    assert!(stage.app.find(Role::CheckBox, IDLE).is_checked());
    stage.app.click(Role::CheckBox, IDLE);
    stage.until(|app| !app.find(Role::CheckBox, IDLE).is_checked());
    stage.app.click(Role::CheckBox, IDLE);
    stage.until(|app| app.find(Role::CheckBox, IDLE).is_checked());
    assert_eq!(asked(&mut stage, &holds, 2), ["take-back-idle off 0", "take-back-idle on 0"]);
}

#[test]
fn a_change_that_bundled_does_not_make_says_why_and_shows_what_holds() {
    let holds = Holds { apps: apps(), refuses: Some("press it again"), ..Holds::default() };
    let (mut stage, _) = on_page(holds);
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "Meeting: allowed"));
    stage.app.click(Role::CheckBox, "Meeting: allowed");
    stage.until(|app| app.names(Role::Status).iter().any(|name| name.contains("press it again")));
    assert!(stage.app.find(Role::CheckBox, "Meeting: allowed").is_checked());
}

#[test]
fn a_bundled_that_does_not_answer_is_said_and_can_be_asked_again() {
    let (mut stage, holds) = on_page(Holds { is_silent: true, ..Holds::default() });
    stage.until(|app| app.names(Role::Button).iter().any(|name| name == "Try again"));
    stage.app.snapshot_in("permissions-silent", FURTHER);
    stage.app.check_accessibility();
    {
        let holds = &mut holds.lock().unwrap();
        (holds.is_silent, holds.apps) = (false, apps());
    }
    stage.app.click(Role::Button, "Try again");
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "Meeting: allowed"));
}

#[test]
fn what_nobody_can_give_has_a_lock_and_the_reason_and_what_was_not_asked_for_waits() {
    let fixed = Permission {
        fixed: Some("This version of Dukovo cannot allow this yet.".into()),
        ..its("processes.debug", Stands::NotAsked)
    };
    let later = its("screen.capture", Stands::NotAsked);
    let apps = vec![app_of(MEETING, "Meeting", vec![later, fixed])];
    let (mut stage, _) = on_page(Holds { apps, ..Holds::default() });
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "Meeting: allowed"));
    let waits = stage.app.find(Role::CheckBox, "Meeting: allowed");
    assert!(!waits.is_checked() && !waits.is_enabled());
    stage.app.expect(Role::Label, "not asked yet");
    stage.app.click(Role::RadioButton, "Other programs");
    stage.app.settle();
    stage.app.expect_none(Role::CheckBox, "Meeting: allowed");
    let _ = stage.app.find_containing(Role::Label, "cannot allow this yet");
    stage.app.expect(Role::Image, "Cannot be changed here");
    stage.app.snapshot_in("permissions-fixed", FURTHER);
    stage.app.check_accessibility();
}

#[test]
fn the_kinds_are_walked_by_the_arrows_and_say_how_many_have_each() {
    let (mut stage, _) = on_permissions();
    stage.app.click(Role::RadioButton, "Files and folders");
    stage.app.settle();
    stage.app.expect(Role::CheckBox, "Browser, Downloads, only to read: allowed");
    stage.app.expect_none(Role::CheckBox, "Meeting: allowed");
    stage.app.press("Down");
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Your screen").is_checked());
    stage.app.expect(Role::CheckBox, "Meeting: allowed");
    stage.app.press("Down");
    stage.app.settle();
    stage.app.expect(Role::Label, "No app asks for this.");
}

#[test]
fn a_narrow_window_has_the_kinds_first_and_back_leads_to_them() {
    let (mut stage, _) = on_permissions();
    stage.app.resize(600, 674);
    stage.app.settle();
    stage.app.expect_none(Role::CheckBox, "Meeting: allowed");
    stage.app.resize(400, 674);
    stage.app.settle();
    stage.app.snapshot_in("permissions-narrow-kinds", FURTHER);
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "Your screen");
    stage.app.settle();
    stage.app.expect(Role::Heading, "Your screen");
    assert!(stage.app.find(Role::CheckBox, "Meeting: allowed").is_checked());
    stage.app.expect_none(Role::Button, "Mouse and keys");
    stage.app.snapshot_in("permissions-narrow", FURTHER);
    stage.app.check_accessibility();
    stage.app.press("Alt+Left");
    stage.app.settle();
    stage.app.expect(Role::Button, "Mouse and keys");
    // A wide one has the kind that was opened.
    stage.app.press("Alt+Right");
    stage.app.resize(1026, 674);
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Your screen").is_checked());
}

#[test]
fn no_app_sixty_apps_and_a_long_name_have_room() {
    let (mut stage, holds) = on_page(Holds::default());
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == "No app asks for this."));
    stage.app.snapshot_in("permissions-no-app", FURTHER);
    let many = (0..60).map(|n| {
        let long = "The complete workshop for photographs, films and sound of the whole family";
        let name = if n == 1 { long.to_owned() } else { format!("App {n:02}") };
        let screen = its("screen.capture", Stands::Allowed);
        app_of(&format!("org.example.app{n}"), &name, vec![screen])
    });
    {
        let holds = &mut holds.lock().unwrap();
        holds.apps = many.collect();
        holds.tells_all();
    }
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "App 59: allowed"));
    stage.app.snapshot_in("permissions-many", FURTHER);
    stage.app.check_accessibility();
}

/// What is followed is let go of as the page is left, and asked for anew as
/// the person comes back.
#[test]
fn bundled_is_followed_only_while_the_page_shows() {
    let (mut stage, holds) = on_permissions();
    stage.go("Taskbar");
    stage.until(|_| {
        let holds = &mut holds.lock().unwrap();
        holds.tells_all();
        holds.follow.is_empty()
    });
    holds.lock().unwrap().apps.remove(1);
    stage.go("Permissions");
    stage.until(|app| !app.names(Role::CheckBox).iter().any(|name| name == "Meeting: allowed"));
    stage.app.expect(Role::CheckBox, "Browser: allowed");
}

#[test]
fn two_windows_on_permissions_show_each_its_own_kind() {
    let (mut stage, _) = on_permissions();
    stage.app.middle_click(Role::TreeItem, "Permissions");
    stage.until(|app| app.windows() == 2);
    let _ = stage.app.window(1);
    stage.until(|app| app.names(Role::RadioButton).iter().any(|name| name == "Internet"));
    stage.app.click(Role::RadioButton, "Internet");
    stage.app.settle();
    let _ = stage.app.window(0);
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Your screen").is_checked());
    // So do two narrow ones.
    stage.app.resize(500, 674);
    stage.app.click(Role::Button, "Notifications");
    stage.app.settle();
    stage.app.expect(Role::Heading, "Notifications");
    let _ = stage.app.window(1);
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Internet").is_checked());
}

#[test]
fn no_client_has_the_page_or_a_box_of_it() {
    let (mut stage, holds) = on_permissions();
    let of_page = crate::ai::settings().into_iter().filter(|its| its.page == "permissions");
    assert!(of_page.map(|its| its.ai).all(|ai| ai == crate::ai::Ai::Never));
    for command in ["permissions.allow", "permissions.take-all", "permissions.idle"] {
        let call = stage.app.mcp_call(command, json!({"id": MEETING, "on": true}));
        stage.app.settle();
        assert!(!call.result().is_ok(), "{command}");
    }
    let found = stage.app.mcp_call("settings.find", json!({ "words": "permissions" }));
    stage.app.settle();
    assert!(!found.result().text().contains("\"permissions\""), "{}", found.result().text());
    assert!(holds.lock().unwrap().asked.is_empty());
}

/// Keys that apps have everywhere are kept with those of the desktop; the page
/// has them among the kinds and changes them there.
#[test]
fn the_keys_that_apps_ask_for_are_a_kind_with_a_box_each() {
    let (mut stage, _) = on_permissions();
    stage.app.click(Role::RadioButton, "Keys from anywhere");
    stage.app.settle();
    let drink = "Water, Ctrl+Alt+D: Drink a glass: allowed";
    assert!(!stage.app.find(Role::CheckBox, drink).is_checked());
    stage.app.click(Role::CheckBox, drink);
    stage.until(|app| app.find(Role::CheckBox, drink).is_checked());
    let given = json!({"org.example.water": {"glass.drink": "Ctrl+Alt+D"}});
    assert_eq!(stage.folder.has(Key::Windows("global_shortcuts")), Some(given));
    stage.app.snapshot("permissions-keys");
    stage.app.check_accessibility();
}
