// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Permissions, with a bundle(1) that the test plays.

use super::*;

/// The window on the page, with two apps, and where bundle(1) notes what it
/// takes back.
fn on_permissions() -> (Stage, PathBuf) {
    let folder = Folder::with("", "");
    let revoked = folder.path().join("revoked");
    let script = r#"case "$1 $2" in
"list --json") echo '{"bundles": [{"id": "org.example.meeting"}, {"id": "org.example.photos"}]}' ;;
"info org.example.meeting") echo '{"name": "Meeting",
  "permissions": [{"name": "screen.capture"}, {"name": "network.outbound"}],
  "grants": [{"permission": "screen.capture", "said": "allow", "since": "2026-02-03T09:00:00Z"}]}' ;;
"info org.example.photos") echo '{"name": "Photo import",
  "permissions": [{"name": "screen.capture"}], "grants": []}' ;;
*) echo "$*" >> REVOKED ;;
esac"#;
    let script = script.replace("REVOKED", revoked.to_str().unwrap());
    program(&folder.files().computer.bundle, &script);
    let mut stage = Stage::opened(folder);
    stage.go("Permissions");
    stage.until(|app| app.names(Role::RadioButton).iter().any(|name| name == "Your screen"));
    (stage, revoked)
}

#[test]
fn permissions_shows_each_kind_with_its_apps_and_takes_one_back() {
    let (mut stage, revoked) = on_permissions();
    stage.app.click(Role::RadioButton, "Your screen");
    stage.app.settle();
    stage.app.snapshot("permissions");
    stage.app.check_accessibility();
    stage.app.expect(Role::Label, "Not asked yet");
    assert!(stage.app.find(Role::CheckBox, "Meeting: allowed").is_checked());
    stage.app.click(Role::CheckBox, "Meeting: allowed");
    stage.app.settle();
    let said = || fs::read_to_string(&revoked).unwrap_or_default();
    stage.until(|_| said().contains("revoke org.example.meeting screen.capture"));
    stage.app.resize(600, 690);
    stage.app.settle();
    stage.app.snapshot("permissions-narrow");
}

#[test]
fn a_permission_that_an_app_does_not_have_is_not_given_from_here_and_says_who_asks() {
    let (mut stage, revoked) = on_permissions();
    stage.app.click(Role::RadioButton, "Your screen");
    stage.app.settle();
    let photos = stage.app.find(Role::CheckBox, "Photo import: allowed");
    assert!(!photos.is_checked() && !photos.is_enabled());
    stage.app.click(Role::Button, "Take all of these back");
    stage.until(|_| revoked.exists());
    let said = fs::read_to_string(&revoked).unwrap();
    assert_eq!(said.trim(), "revoke org.example.meeting screen.capture");
}

#[test]
fn the_kinds_of_permissions_are_walked_by_the_arrows_and_say_how_many_have_each() {
    let (mut stage, _) = on_permissions();
    stage.app.click(Role::RadioButton, "Internet");
    stage.app.settle();
    stage.app.expect(Role::CheckBox, "Meeting: allowed");
    stage.app.expect_none(Role::CheckBox, "Photo import: allowed");
    stage.app.press("Down");
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Your screen").is_checked());
    stage.app.expect(Role::CheckBox, "Photo import: allowed");
}

#[test]
fn what_apps_may_do_looks_right_in_every_look() {
    let (mut stage, _) = on_permissions();
    stage.app.click(Role::RadioButton, "Your screen");
    stage.app.settle();
    let looks = Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
    stage.app.snapshot_in("permissions-looks", looks);
}
