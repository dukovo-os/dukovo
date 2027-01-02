// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Security check, with a result of dukovo-check(8) that the test
//! writes and an elevate(8) that the test plays.

use super::ai_assistants::NOON;
use super::*;
use crate::ai::{Ai, settings};

/// One point: where it is, how it came out, what was found, and the ID of the
/// warning with what the check says there is to do.
pub(super) fn point(
    (area, check): (&str, &str),
    result: &str,
    detail: &str,
    id: Option<(&str, &str)>,
) -> Value {
    let mut point = json!({"area": area, "check": check, "result": result, "detail": detail});
    if let Some((id, fix)) = id {
        (point["id"], point["fix"]) = (id.into(), fix.into());
    }
    point
}

/// What the check finds on a computer where all is in order, but alertd did
/// not answer.
pub(super) fn in_order() -> Vec<Value> {
    let passed = |area, check, detail| point((area, check), "passed", detail, None);
    vec![
        passed("network", "reachable", "from other machines: 445 (shared)"),
        passed("network", "firewall rules", "2 rules; none lets every port in from everywhere"),
        passed("network", "firewall on", "the firewall service loaded its rules"),
        passed("ssh", "passwords", "SSH is off"),
        passed("ssh", "who may sign in", "SSH is off"),
        passed("ssh", "blocking", "5 wrong tries in 10 minutes block an address for 10 minutes"),
        passed("accounts", "empty passwords", "every person's account has a password"),
        passed("accounts", "administrators", "1 administrator: alex"),
        passed(
            "updates",
            "waiting",
            "none: the last check, 7 hours ago, found Dukovo 1.8.0 current",
        ),
        passed("updates", "last check", "7 hours ago"),
        passed("time", "clock", "synchronized 4 minutes ago"),
        passed("services", "failed", "none gave up"),
        passed("health", "early warnings", "none"),
        passed("health", "hardware", "the last test passed, 3 days ago"),
        passed("health", "processor flaws", "each is closed"),
        point(("alerts", "reach"), "skipped", "alertd did not answer", None),
        passed("backups", "snapshots", "a snapshot of /users and /shared is made each day"),
    ]
}

/// The warnings that the check may give, in its own words.
fn warnings() -> Vec<Value> {
    let warning = |at, detail, id, fix| point(at, "warning", detail, Some((id, fix)));
    vec![
        warning(
            ("updates", "waiting"),
            "Dukovo 1.8.1 waits, found 7 hours ago",
            "SEC-130",
            "Stage it with elevate update apply, and restart when it suits you.",
        ),
        warning(
            ("ssh", "passwords"),
            "passwords sign in (sshd_config: PasswordAuthentication yes)",
            "SEC-110",
            "Add your SSH key, then set PasswordAuthentication no in \
             /system/settings/ssh/sshd_config.",
        ),
        warning(
            ("network", "firewall on"),
            "the firewall service is off",
            "SEC-102",
            "Run service firewall explain to see why the rules are not loaded, then elevate \
             service firewall start.",
        ),
        warning(("ssh", "who may sign in"), "anyone with a password", "SEC-111", "Name who may."),
        warning(("ssh", "blocking"), "blocking.toml says on = false", "SEC-112", "Remove it."),
        warning(("accounts", "empty passwords"), "dana has no password", "SEC-120", "Give one."),
        warning(("time", "clock"), "timed has never synchronized the clock", "SEC-140", "See why."),
        warning(("services", "failed"), "indexd gave up", "SEC-150", "Run service indexd explain."),
        warning(("backups", "snapshots"), "the snap service is off", "SEC-160", "Start it."),
        point(
            ("health", "hardware"),
            "failed",
            "the solid state drive nvme0n1 says that it wears out, and that what is on it is to be \
             copied to another one soon",
            Some(("HW-113", "Copy your files to another drive, and have this one replaced.")),
        ),
    ]
}

/// What a computer has where the first `open` of the warnings hold.
pub(super) fn found(open: usize) -> Vec<Value> {
    let mut points = in_order();
    for warning in warnings().into_iter().take(open) {
        let its = |point: &Value| ["area", "check"].iter().all(|key| point[key] == warning[key]);
        let at = points.iter().position(its).unwrap();
        points[at] = warning;
    }
    points
}

/// Writes what the check found at `at`, in seconds since 1970, as the service
/// does.
pub(super) fn checked(folder: &Folder, at: u64, points: &[Value]) {
    let at = DateTime::from(std::time::UNIX_EPOCH + Duration::from_secs(at));
    let told = json!({
        "version": 1, "checked": at.to_string(), "release": "1.8.0", "results": points,
        "counts": {},
    });
    let file = folder.files().computer.checked;
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, told.to_string()).unwrap();
}

/// A quarter past five in the morning of the test's day.
pub(super) const MORNING: u64 = NOON - 24_300;

/// The window on the page with `points`.
fn on_points(points: &[Value]) -> Stage {
    let folder = Folder::with("", "");
    checked(&folder, MORNING, points);
    at_points(folder)
}

fn at_points(folder: Folder) -> Stage {
    let mut stage = Stage::opened(folder);
    stage.app.resize(1040, 1240);
    stage.go("Security check");
    stage
}

/// Every look that the page is drawn in, but for the first.
pub(super) fn looks() -> Variants {
    Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft))
        .as_checksums()
}

#[test]
fn every_point_shows_with_what_was_found_and_why_it_matters() {
    let mut stage = on_points(&found(3));
    stage.app.snapshot("security-check");
    stage.app.check_accessibility();
    for part in ["Open", "In order", "Could not be looked at"] {
        stage.app.expect(Role::Heading, part);
    }
    let _ = stage.app.find_containing(Role::Group, "3 points are open");
    let _ = stage.app.find_containing(Role::Group, "Checked today at 05:15");
    let _ = stage.app.find_containing(Role::Group, "A key cannot be guessed.");
    stage.app.expect(Role::Label, "synchronized 4 minutes ago");
    stage.app.snapshot_in("security-check-looks", looks());
    stage.app.resize(600, 1240);
    stage.app.settle();
    stage.app.snapshot_in("security-check-narrow", FURTHER);
    stage.app.resize(1120, 2200);
    stage.app.settle();
    let large = Variants::one(Scheme::Dark, 200, Direction::LeftToRight).as_checksums();
    stage.app.snapshot_in("security-check-large", large);
}

#[test]
fn ten_open_points_fit_and_what_failed_comes_first_and_cannot_be_kept() {
    let mut stage = on_points(&found(10));
    stage.app.snapshot("security-check-ten");
    stage.app.check_accessibility();
    let whats = stage.app.names(Role::Button);
    let whats: Vec<_> = whats.iter().filter(|name| name.starts_with("What to do: ")).collect();
    assert_eq!(whats.len(), 10);
    assert!(whats[0].contains("The last test of the hardware"), "{}", whats[0]);
    let _ = stage.app.find_containing(Role::Group, "nvme0n1 says that it wears out");
    let keeps = stage.app.names(Role::Button);
    assert!(!keeps.iter().any(|name| name.starts_with("Keep it") && name.contains("hardware")));
}

#[test]
fn a_point_that_is_kept_is_not_open_until_it_is_taken_up_again() {
    let mut stage = on_points(&found(2));
    stage.app.click(Role::Button, "Keep it: Passwords sign in over SSH");
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Group, "1 point is open");
    stage.app.expect(Role::Heading, "You keep these as they are");
    stage.app.snapshot_in("security-check-kept", FURTHER);
    // It stays so for the next window, and in the next look with the same find.
    let folder = stage.folder.files();
    let mut app = stage.app.restarted(Ending::Quit, crate::app(folder, false));
    app.settle();
    let _ = app.find_containing(Role::Group, "1 point is open");
    app.click(Role::Button, "Take it up again: Passwords sign in over SSH");
    app.settle();
    let _ = app.find_containing(Role::Group, "2 points are open");
    app.expect_none(Role::Heading, "You keep these as they are");
}

#[test]
fn what_to_do_says_it_in_plain_words_and_with_commands_and_leads_to_help() {
    let mut stage = on_points(&found(2));
    stage.app.click(Role::Button, "What to do: Passwords sign in over SSH");
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Label, "Put your key on this computer");
    let _ = stage.app.find_containing(Role::Label, "PasswordAuthentication no");
    stage.app.snapshot("security-check-what");
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "More in Help");
    let opened = stage.app.opened_links().last().unwrap().url().as_str().to_owned();
    assert_eq!(opened, "manual://help/check-how-safe-this-computer-is");
    stage.app.press("Escape");
    stage.app.settle();
    stage.app.expect_none(Role::Button, "More in Help");
}

#[test]
fn checking_again_asks_an_administrator_and_shows_what_was_found() {
    let mut stage = on_points(&found(3));
    let elevate = stage.folder.files().computer.elevate;
    let file = stage.folder.files().computer.checked;
    let asked = stage.folder.path().join("asked");
    // The person closes the system's question: nothing is said of it.
    let closes = "echo 'elevate: no password was typed' >&2; exit 1";
    program(&elevate, &format!("echo \"$*\" >> '{}'; {closes}", asked.display()));
    stage.app.click(Role::Button, "Check again");
    stage.until(|_| asked.exists());
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Group, "3 points are open");
    // One who may looks, and the computer has nothing open any more. The check
    // ends with an error for its warnings, which is no failure to look.
    let folder = Folder::with("", "");
    checked(&folder, NOON - 60, &in_order());
    let new = folder.files().computer.checked;
    program(&elevate, &format!("cp '{}' '{}'; exit 2", new.display(), file.display()));
    stage.app.click(Role::Button, "Check again");
    stage.until(|app| app.has(Role::Heading, "In order") && !app.has(Role::Heading, "Open"));
    let _ = stage.app.find_containing(Role::Group, "Checked today at 11:59");
    stage.app.snapshot_in("security-check-nothing-open", FURTHER);
    // It could not look: why is said, and what was found before stays.
    program(&elevate, "echo 'dukovo-check: it is locked' >&2; exit 3");
    stage.app.click(Role::Button, "Check again");
    stage.until(|app| app.names(Role::Status).iter().any(|said| said.contains("it is locked")));
    let _ = stage.app.find_containing(Role::Group, "No point is open");
}

#[test]
fn the_firewall_is_turned_on_from_its_point_by_an_administrator() {
    let mut stage = on_points(&found(3));
    let elevate = stage.folder.files().computer.elevate;
    let asked = stage.folder.path().join("asked");
    program(&elevate, &format!("echo \"$*\" > '{}'", asked.display()));
    stage.app.click(Role::Button, "Turn it on");
    stage.until(|app| app.names(Role::Status).iter().any(|its| its.contains("The firewall is on")));
    assert_eq!(fs::read_to_string(asked).unwrap(), "service firewall enable\n");
}

#[test]
fn a_computer_that_was_never_checked_says_so_and_can_be_checked_now() {
    let mut stage = at_points(Folder::with("", ""));
    let _ = stage.app.find_containing(Role::Group, "This computer was not checked yet");
    stage.app.expect(Role::Button, "Check now");
    stage.app.snapshot_in("security-check-never", FURTHER);
    stage.app.check_accessibility();
}

#[test]
fn a_result_that_does_not_read_is_no_computer_in_order() {
    let folder = Folder::with("", "");
    checked(&folder, MORNING, &found(1));
    fs::write(folder.files().computer.checked, "{\"version\": 9}").unwrap();
    let mut stage = at_points(folder);
    let _ = stage.app.find_containing(Role::Group, "What the check found cannot be read");
    stage.app.expect_none(Role::Heading, "In order");
    stage.app.snapshot_in("security-check-unread", FURTHER);
}

#[test]
fn no_ai_client_is_offered_the_points_or_the_overview() {
    let offered = settings();
    for page in ["overview", "security-check"] {
        let mut its = offered.iter().filter(|its| its.page == page).peekable();
        assert!(its.all(|its| its.ai == Ai::Never), "{page}");
    }
    let mut rows = PAGES.iter().filter(|page| ["overview", "security-check"].contains(&page.id));
    assert!(rows.all(|page| (page.rows)().iter().all(|row| row.keys().is_empty())));
}
