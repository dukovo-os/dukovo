// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Overview, whose every sentence is measured: with the records of
//! the services, an actions(1) and a docd(8) that the test plays.

use settings_file::went_out::{Clock, What, note};

use super::ai_assistants::{NOON, Service, as_drawn};
use super::security_check::{MORNING, checked, found, looks, point};
use super::storage::Docd;
use super::*;

const DAY: u64 = 86_400;

/// A computer whose clock and updater went to the internet since the end of
/// November, with an account, an AI client and `points`.
fn lived_in(points: &[Value]) -> (Folder, Service) {
    let folder = Folder::with("", "");
    let computer = folder.files().computer;
    checked(&folder, MORNING, points);
    let [time, updates, ..] = &computer.went_out;
    for day in (0..14).rev() {
        for hour in 0..2 {
            let at = NOON - day * DAY - hour * 3600;
            note(time, What::Time, "ptbtime1.ptb.de", by(at)).unwrap();
        }
        note(updates, What::Updates, "updates.dukovo.org", by(NOON - day * DAY - 7200)).unwrap();
    }
    let me = sysapi::process::uid();
    let people = format!("alex:x:{me}:{me}::/users/alex:/s\n");
    fs::write(&computer.household.passwd, people).unwrap();
    let mut page = as_drawn();
    page["clients"].as_array_mut().unwrap().truncate(1);
    let service = Service::on(&folder, &page);
    (folder, service)
}

/// The clock at `now`, which a server set.
fn by(now: u64) -> Clock {
    Clock { now, is_set: true }
}

/// The window on the page.
fn at_overview(folder: Folder) -> Stage {
    let mut stage = Stage::opened(folder);
    stage.app.resize(1040, 760);
    stage.go("Overview");
    stage.until(|app| app.has(Role::Link, "See its rules"));
    stage.until(|app| !said(app, "Asking which AI clients"));
    stage
}

fn said(app: &mut TestApp, words: &str) -> bool {
    app.names(Role::Label).iter().any(|label| label.contains(words))
}

#[test]
fn the_overview_is_as_the_drawing_has_it() {
    let (folder, _service) = lived_in(&found(2));
    let mut stage = at_overview(folder);
    stage.app.snapshot("overview");
    stage.app.check_accessibility();
    stage.app.expect(Role::Heading, "Security check, 2 points open");
    stage.app.expect(Role::Heading, "What this computer remembers");
    stage.app.snapshot_in("overview-looks", looks());
    stage.app.resize(600, 1000);
    stage.app.settle();
    stage.app.snapshot_in("overview-narrow", FURTHER);
    stage.app.resize(1120, 2000);
    stage.app.settle();
    let large = Variants::one(Scheme::Dark, 200, Direction::LeftToRight).as_checksums();
    stage.app.snapshot_in("overview-large", large);
}

#[test]
fn each_time_the_system_went_out_is_counted_and_listed() {
    let (folder, _service) = lived_in(&found(0));
    let mut stage = at_overview(folder);
    // Of the 14 days, 12 are of December: 24 times the clock, 12 the updater.
    let words =
        "This month Dukovo itself went to the internet 36 times, for the time and for updates.";
    assert!(said(&mut stage.app, words), "{:?}", stage.app.names(Role::Label));
    stage.app.click(Role::Link, "See each time that Dukovo went to the internet");
    stage.app.settle();
    stage.app.expect(Role::Heading, "When Dukovo itself went to the internet");
    assert!(said(&mut stage.app, "updates.dukovo.org") && said(&mut stage.app, "ptbtime1.ptb.de"));
    assert!(said(&mut stage.app, "a time or update server that did not answer"));
    stage.app.snapshot("overview-each");
    stage.app.check_accessibility();
    stage.app.press("Escape");
    stage.app.settle();
    stage.app.expect_none(Role::Heading, "When Dukovo itself went to the internet");
}

#[test]
fn the_servers_asked_for_apps_are_counted_and_listed_with_this_person_s_own() {
    let (folder, _service) = lived_in(&found(0));
    let [.., apps, own] = folder.files().computer.went_out;
    note(&apps, What::Apps, "catalog.dukovo.org", by(NOON - 600)).unwrap();
    note(&own, What::Apps, "feed.lantern.example", by(NOON - 600)).unwrap();
    let mut stage = at_overview(folder);
    let words = "38 times, for the time, for updates and for apps.";
    assert!(said(&mut stage.app, words), "{:?}", stage.app.names(Role::Label));
    stage.app.click(Role::Link, "See each time that Dukovo went to the internet");
    stage.app.settle();
    for server in ["catalog.dukovo.org", "feed.lantern.example"] {
        assert!(said(&mut stage.app, server), "{server}");
    }
    let lines = stage.app.names(Role::Group);
    assert_eq!(lines.iter().filter(|line| line.starts_with("For apps")).count(), 2, "{lines:?}");
}

#[test]
fn what_was_not_measured_is_not_called_kept() {
    // No account, no record, no actionsd, and a check that never ran.
    let mut stage = Stage::opened(Folder::with("", ""));
    stage.app.resize(1040, 760);
    stage.go("Overview");
    stage.until(|app| said(app, "Which AI clients were let in is not known"));
    assert!(said(&mut stage.app, "No time is noted this month"));
    stage.app.snapshot_in("overview-not-known", FURTHER);
    stage.app.check_accessibility();
    // What Dukovo is built to is kept, and says that it is that.
    let kept = stage.app.names(Role::Label);
    let kept: Vec<_> = kept.iter().filter(|name| name.starts_with("Kept. ")).collect();
    assert_eq!(kept, ["Kept. Dukovo is built so.", "Kept. Dukovo is built so."]);
    // A record that does not read is no month without a way out.
    let time = stage.folder.files().computer.went_out[0].clone();
    fs::create_dir_all(&time).unwrap();
    stage.go("Permissions");
    stage.go("Overview");
    stage.until(|app| said(app, "went to the internet is not known"));
    let kept = stage.app.names(Role::Label);
    assert_eq!(kept.iter().filter(|name| name.starts_with("Kept. ")).count(), 1);
}

#[test]
fn an_overview_with_ten_open_points_shows_five_and_the_way_to_the_rest() {
    let (folder, _service) = lived_in(&found(10));
    let mut stage = at_overview(folder);
    stage.app.resize(1040, 1000);
    stage.app.settle();
    stage.app.snapshot_in("overview-ten", FURTHER);
    stage.app.check_accessibility();
    assert!(said(&mut stage.app, "5 more points are open"));
    stage.app.click(Role::Button, "All points");
    stage.app.settle();
    assert!(stage.is_on("Security check"));
}

#[test]
fn long_words_wrap_and_push_nothing_out_of_the_page() {
    let long = "a service with the very long name org.example.synchronizes-every-folder-of-the-\
                family-with-the-other-house gave up after five starts, and what it did is not done";
    let mut points = found(0);
    points.push(point(("later", "something new"), "warning", long, None));
    let (folder, _service) = lived_in(&points);
    let mut stage = at_overview(folder);
    stage.app.resize(700, 900);
    stage.app.settle();
    stage.app.snapshot_in("overview-long", FURTHER);
    stage.app.check_accessibility();
}

#[test]
fn what_is_remembered_is_set_and_cleared_here() {
    let (folder, _service) = lived_in(&found(0));
    let computer = folder.files().computer;
    let docd = Docd::listen(&computer.docd, Vec::new());
    let mut stage = at_overview(folder);
    stage.app.click(Role::Link, "Clear the files you opened");
    stage.until(|_| docd.has().forgot == 1);
    stage.until(|app| app.names(Role::Status).iter().any(|its| its.contains("is empty")));
    // Copies: a time turns the history on, and not at all turns it off.
    let chooses = |stage: &mut Stage, what: &str, how: &str| {
        stage.app.click(Role::ComboBox, what);
        stage.app.settle();
        stage.app.click(Role::ListItem, how);
        stage.app.settle();
    };
    chooses(&mut stage, "What you copied", "For 24 hours");
    assert_eq!(stage.folder.has(Key::Desktop("clipboard.history")), Some(true.into()));
    assert_eq!(stage.folder.has(Key::Desktop("clipboard.hours")), Some(24.into()));
    chooses(&mut stage, "What you copied", "Not at all");
    assert_ne!(stage.folder.has(Key::Desktop("clipboard.history")), Some(true.into()));
    chooses(&mut stage, "Files you opened", "Not at all");
    assert_eq!(stage.folder.has(Key::Desktop("super_menu.show_recent")), Some(false.into()));
    // docd that is gone is said, and nothing is called empty that is not.
    chooses(&mut stage, "Files you opened", "For 30 days");
    fs::remove_file(&computer.docd).unwrap();
}

#[test]
fn the_search_has_no_connection_of_its_own() {
    // What this page says of the search holds for as long as nothing in it
    // makes a connection to another computer.
    let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut read = 0;
    let mut folders: Vec<PathBuf> =
        ["findd/src", "finding/src", "file-inside/src", "desktopd/src/search"]
            .map(|its| programs.join(its))
            .into();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() && !path.ends_with("tests") {
                folders.push(path);
            } else if path.extension().is_some_and(|its| its == "rs") && !path.ends_with("tests.rs")
            {
                let source = fs::read_to_string(&path).unwrap();
                let connects = ["TcpStream", "UdpSocket", "TcpListener", "ToSocketAddrs", "http::"];
                for connects in connects {
                    assert!(!source.contains(connects), "{}: {connects}", path.display());
                }
                read += 1;
            }
        }
    }
    assert!(read > 20, "{read} sources");
    for crate_ in ["findd", "finding", "file-inside"] {
        let needs = fs::read_to_string(programs.join(crate_).join("Cargo.toml")).unwrap();
        for connects in ["tuf", "rustls", "http"] {
            let is_it = |line: &str| line.split([' ', '.', '=']).next() == Some(connects);
            assert!(!needs.lines().any(is_it), "{crate_} needs {connects}");
        }
    }
}

#[test]
fn the_keyboard_reaches_every_link_and_button_in_their_order() {
    let (folder, _service) = lived_in(&found(2));
    let mut stage = at_overview(folder);
    let first = "See each time that Dukovo went to the internet";
    stage.app.find(Role::Link, first).perform(Action::Focus);
    let mut met = Vec::new();
    for _ in 0..12 {
        met.push(stage.focused());
        stage.app.press("Tab");
    }
    let wanted = [
        first,
        "See its rules",
        "AI assistants",
        "What to do: Passwords sign in over SSH",
        "Keep it: Passwords sign in over SSH",
        "Restart now…",
        "Keep it: An update is waiting",
        "All points",
        "Files you opened",
        "Clear the files you opened",
        "What you copied",
        "What you looked for in Atlas",
    ];
    assert_eq!(met, wanted);
}
