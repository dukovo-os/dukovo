// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A lease under attack: whoever asks here wants more than the person allowed.

use std::os::unix::net::UnixStream;

use file_work::administrator::{Kind, ServiceAct, Setting};

use super::super::super::Peer;
use super::super::{Held, Waiting};
use super::*;

const LEASES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../leases");

/// The window server, Settings, and the window that its page was unlocked in.
const SERVER: u64 = 500;
const SETTINGS: u64 = 640;
const WINDOW: u64 = 7;
const SCREEN: u64 = 3;

/// When the page was unlocked, by the clock of [`since_start`].
const UNLOCKED: Duration = Duration::from_hours(20);

fn sets(settings: &[(&str, &str)]) -> Plan {
    let setting = |(key, value): &(&str, &str)| Setting {
        key: (*key).to_owned(),
        value: (*value).to_owned(),
    };
    Plan::new(Work::Settings(settings.iter().map(setting).collect()))
}

fn zone() -> Plan {
    sets(&[("time.zone", "UTC")])
}

fn page() -> Page {
    Page::read(Path::new(LEASES), "date-and-time").unwrap()
}

/// A connection of the process `process` of the person 1000.
fn connected(process: u64) -> Client {
    // Its other end is closed, which nothing here reads.
    let (stream, _) = UnixStream::pair().unwrap();
    Client::new(stream, Peer { process, user: 1000, login: SCREEN }, Instant::now())
}

/// The lease that Settings got at [`UNLOCKED`].
fn lease() -> Lease {
    Lease {
        page: page(),
        asker: "settings".into(),
        screen: SCREEN,
        server: SERVER,
        window: WINDOW,
        over: UNLOCKED + LASTS,
    }
}

/// The window server, the connection with Settings' [`lease`], and a new one
/// of Settings', which asks for a change.
fn unlocked() -> Vec<Client> {
    let (mut server, mut holder) = (connected(SERVER), connected(SETTINGS));
    server.presses = Some(SCREEN);
    holder.lease = Some(lease());
    vec![server, holder, connected(SETTINGS)]
}

/// Whether what the last of `clients` asks for at `now` is done with no
/// question.
fn is_let(clients: &[Client], plan: &Plan, window: Option<u64>, now: Duration) -> bool {
    let change = Change { plan, asker: "settings", theirs: true, window };
    lets(clients, clients.len() - 1, &change, now).is_some()
}

#[test]
fn a_press_on_the_page_changes_what_its_list_names_and_nothing_else() {
    let now = UNLOCKED;
    let clients = unlocked();
    let both = sets(&[("time.zone", "UTC"), ("time.automatic", "true")]);
    for plan in [zone(), both] {
        assert!(is_let(&clients, &plan, Some(WINDOW), now), "{plan:?}");
    }
    for plan in [
        sets(&[("developers.allow", "on")]),
        // One that is on the list does not bring one that is not.
        sets(&[("time.zone", "UTC"), ("developers.allow", "on")]),
        sets(&[]),
        Plan::new(Work::Service { name: "sshd".into(), act: ServiceAct::Start }),
    ] {
        assert!(!is_let(&clients, &plan, Some(WINDOW), now), "{plan:?}");
    }
}

#[test]
fn a_press_elsewhere_or_none_at_all_uses_no_lease() {
    let now = UNLOCKED;
    let clients = unlocked();
    for (window, why) in [
        (Some(WINDOW + 1), "another window of the same program"),
        (Some(0), "a press in no window that the server can name"),
        // What an AI client called is never asked of the window server.
        (None, "a client's call between two presses"),
    ] {
        assert!(!is_let(&clients, &zone(), window, now), "{why}");
    }
}

#[test]
fn the_lease_is_the_process_s_that_unlocked_the_page() {
    let now = UNLOCKED;
    let asks = |peer: Peer, asker: &str, theirs: bool| {
        let mut clients = unlocked();
        clients[2].peer = peer;
        let change = Change { plan: &zone(), asker, theirs, window: Some(WINDOW) };
        lets(&clients, 2, &change, now)
    };
    let own = Peer { process: SETTINGS, user: 1000, login: SCREEN };
    assert_eq!(asks(own, "settings", true), Some(1));
    for (peer, asker, theirs, why) in [
        (Peer { process: 641, ..own }, "settings", true, "one that got its descriptors"),
        (Peer { user: 1001, ..own }, "settings", true, "another person's"),
        (Peer { login: 9, ..own }, "settings", true, "one in another session"),
        (own, "logs", true, "another program"),
        (own, "settings", false, "one that a terminal started"),
    ] {
        assert_eq!(asks(peer, asker, theirs), None, "{why}");
    }
}

#[test]
fn five_minutes_after_the_last_change_it_is_over_whatever_the_clock_says() {
    let now = UNLOCKED;
    let mut clients = unlocked();
    let last = now + LASTS - Duration::from_secs(1);
    assert!(is_let(&clients, &zone(), Some(WINDOW), last));
    // At its end it lets nothing more, though nobody has looked yet.
    assert!(!is_let(&clients, &zone(), Some(WINDOW), now + LASTS));
    tidy(&mut clients, last);
    assert!(clients[1].lease.is_some() && !clients[1].done);
    tidy(&mut clients, now + LASTS);
    assert!(clients[1].lease.is_none() && clients[1].done, "its connection closes");
    // Nor does a moment before the end bring it back.
    assert!(!is_let(&clients, &zone(), Some(WINDOW), last));
}

#[test]
fn each_change_and_nothing_else_has_the_page_stay_unlocked_for_five_minutes_more() {
    let minutes = |minutes| UNLOCKED + Duration::from_mins(minutes);
    let mut clients = unlocked();
    let (zone, service) =
        (zone(), Plan::new(Work::Service { name: "sshd".into(), act: ServiceAct::Start }));
    let mut asks = |plan: &Plan, now| {
        let change = Change { plan, asker: "settings", theirs: true, window: Some(WINDOW) };
        used(&mut clients, 2, &change, now)
    };
    assert_eq!(asks(&zone, minutes(4)).as_deref(), Some("date-and-time"));
    assert_eq!(asks(&service, minutes(8)), None);
    assert_eq!(asks(&zone, minutes(8)).as_deref(), Some("date-and-time"));
    assert_eq!(asks(&service, minutes(12)), None);
    assert_eq!(asks(&zone, minutes(13)), None);
}

#[test]
fn a_page_is_locked_as_another_of_the_program_is_unlocked() {
    let mut clients = unlocked();
    let mut others = connected(SETTINGS + 1);
    others.lease = Some(lease());
    clients.push(others);
    begin(&mut clients, 2, lease());
    assert!(clients[1].lease.is_none() && clients[1].done);
    assert!(clients[2].lease.is_some() && !clients[2].done);
    assert!(clients[3].lease.is_some(), "that of another process");
}

#[test]
fn it_ends_with_its_window_with_the_session_and_with_the_window_server() {
    let now = UNLOCKED;
    for (window, ends) in [(Some(WINDOW), true), (None, true), (Some(WINDOW + 1), false)] {
        let mut clients = unlocked();
        assert!(left(&mut clients, window, SERVER));
        assert_eq!(clients[1].lease.is_none(), ends, "{window:?}");
        assert_eq!(is_let(&clients, &zone(), Some(WINDOW), now), !ends, "{window:?}");
    }
    // The window server is started again: its link ends, and the numbers of
    // its windows begin anew.
    let mut clients = unlocked();
    clients[0].done = true;
    assert!(!is_let(&clients, &zone(), Some(WINDOW), now));
    let mut other = connected(SERVER + 1);
    other.presses = Some(SCREEN);
    clients.insert(0, other);
    assert!(!is_let(&clients, &zone(), Some(WINDOW), now));
    tidy(&mut clients, now);
    assert!(clients.iter().all(|client| client.lease.is_none()));
}

#[test]
fn only_the_window_server_says_that_a_window_is_gone() {
    let mut clients = unlocked();
    let mut other = connected(501);
    other.presses = Some(SCREEN + 1);
    clients.push(other);
    for process in [SETTINGS, 999] {
        assert!(!left(&mut clients, None, process), "{process}");
    }
    // That of another session speaks for its own windows.
    assert!(left(&mut clients, None, 501));
    assert!(clients[1].lease.is_some());
}

#[test]
fn a_page_that_is_left_and_entered_again_is_locked() {
    let now = UNLOCKED;
    let mut clients = unlocked();
    // Settings closes the connection as the page is left.
    clients[1].done = true;
    assert!(!is_let(&clients, &zone(), Some(WINDOW), now + Duration::from_secs(1)));
    clients.retain(|client| !client.done);
    assert!(!is_let(&clients, &zone(), Some(WINDOW), now + Duration::from_secs(1)));
}

#[test]
fn a_yes_that_comes_after_the_window_closed_or_the_session_locked_unlocks_nothing() {
    let asks = |held: Held| Waiting {
        kind: Kind::Settings,
        held,
        asked: String::new(),
        screen: Some(SCREEN),
        words: None,
        until: Instant::now(),
        press: None,
        window: Some(WINDOW),
        is_left: false,
        by_client: false,
    };
    for (window, is_left) in [(Some(WINDOW), true), (None, true), (Some(WINDOW + 1), false)] {
        let mut clients = unlocked();
        clients[2].plan = Some(asks(Held::Page(page(), "settings".into())));
        assert!(left(&mut clients, window, SERVER));
        assert_eq!(clients[2].plan.as_ref().unwrap().is_left, is_left, "{window:?}");
        // A single change is done by its own yes, wherever its window went.
        clients[2].plan = Some(asks(Held::Here(zone(), "settings".into())));
        assert!(left(&mut clients, window, SERVER));
        assert!(!clients[2].plan.as_ref().unwrap().is_left, "{window:?}");
    }
}

#[test]
fn a_page_has_a_lease_only_by_a_list_of_settings_that_there_are() {
    let folder = std::env::temp_dir().join(format!("leases-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (id, text) in [
        ("none", ""),
        ("empty", "name = \"x\"\nsettings = []\n"),
        ("unknown", "name = \"x\"\nsettings = [\"time.zone\", \"sign-in.password\"]\n"),
        ("more", "name = \"x\"\nsettings = [\"time.zone\"]\ncommands = [\"sh\"]\n"),
    ] {
        std::fs::write(folder.join(format!("{id}.toml")), text).unwrap();
        assert!(matches!(Page::read(&folder, id), Err(Refused::Unclear(_))), "{id}");
    }
    assert!(matches!(Page::read(&folder, "display"), Err(Refused::Unclear(_))));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_question_names_the_page_and_all_that_it_can_change() {
    for list in std::fs::read_dir(LEASES).unwrap() {
        let path = list.unwrap().path();
        let id = path.file_stem().unwrap().to_str().unwrap();
        let page = Page::read(Path::new(LEASES), id).unwrap();
        let words = page.words("Settings");
        assert_eq!(PlanWords::decode(&words.encode()), Some(words.clone()), "{id}");
        assert!(words.what.len() <= PLAN_WHAT_MOST, "{id}: {words:?}");
        for key in &page.settings {
            let called = kinds::called(key).unwrap();
            assert!(words.what.iter().any(|line| line.contains(called)), "{id}: {key}");
        }
        let texts = [&[words.heading][..], &words.what, &words.places, &words.warnings].concat();
        assert!(texts.iter().all(|text| text.chars().count() <= PLAN_WORDS_MAX), "{id}");
    }
    let words = page().words("Settings");
    assert_eq!(words.heading, "Change the settings of the page “Date and time”?");
    assert_eq!(words.what, ["Set the clock from the internet", "Time zone"]);
    let many = Page { settings: vec!["time.zone".into(); 60], ..page() };
    assert!(many.lines().iter().all(|line| line.chars().count() <= PLAN_WORDS_MAX));
}
