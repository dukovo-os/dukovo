// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::PermissionsExt;

use notifications::{Asker, Kind, Schedule, Switch, Turned, When};

use super::super::senders::Sender;
use super::super::senders::tests::{app, program};
use super::super::testing::{Scratch, after, clock, png};
use super::*;

const UTC: TimeZone = TimeZone::UTC;

fn noon() -> Clock {
    clock("2026-12-23T12:00")
}

fn read(scratch: &Scratch, clock: Clock) -> Store {
    Store::read(scratch.0.join("1000"), scratch.0.join("live"), clock, &UTC)
}

/// `title` from `sender`, as number `id` of all.
fn note(sender: &Sender, id: u64, title: &str) -> Notification {
    let send = notifications::Send { title: title.into(), ..Default::default() };
    Notification { id, ..sender.notification(&send, "t".into()).unwrap() }
}

fn keep(store: &mut Store, sender: &Sender, id: u64, at: Clock) -> Vec<u64> {
    let kept = Kept::new(note(sender, id, "x"), sender.owner(), id, at.seconds());
    store.keep(kept, None, at).into_iter().map(|kept| kept.note.id).collect()
}

/// Keeps number `id` with a picture of `size` bytes.
fn keep_pictured(store: &mut Store, sender: &Sender, id: u64, size: u32, at: Clock) -> Vec<u64> {
    let picture = Some(Picture { kind: Kind::Png, bytes: size });
    let note = Notification { picture, ..note(sender, id, "x") };
    let kept = Kept::new(note, sender.owner(), id, at.seconds());
    let bytes = png(usize::try_from(size).unwrap());
    store.keep(kept, Some(&bytes), at).into_iter().map(|kept| kept.note.id).collect()
}

fn ids(store: &Store) -> Vec<u64> {
    store.kept().iter().map(|kept| kept.note.id).collect()
}

fn shows(store: &mut Store, sender: &Sender, at: Clock) -> Showing {
    store.shows(&note(sender, 1, "x"), &sender.owner(), at, &UTC).unwrap()
}

#[test]
fn what_is_kept_is_written_five_seconds_later_and_read_again() {
    let scratch = Scratch::new("written");
    let mut store = read(&scratch, noon());
    assert!(store.is_on_the_disk());
    let sender = program(7, "backup", 1000);
    keep(&mut store, &sender, 4, noon());
    keep(&mut store, &sender, 5, after(noon(), 3));
    store.cleared.insert(9);
    store.marked(after(noon(), 3));
    store.change(Change::History(History::Kept), noon(), &UTC).unwrap();
    store.change(Change::DoNotDisturb(Switch::Hour), noon(), &UTC).unwrap();
    assert_eq!(store.write_at(), Some(after(noon(), 5).now));
    assert!(!store.is_on_the_disk());
    store.write(after(noon(), 5).now);
    assert!(store.is_on_the_disk());

    let again = read(&scratch, after(noon(), 60));
    assert_eq!((again.kept(), &again.cleared), (store.kept(), &store.cleared));
    assert_eq!(again.highest(), 9);
    let at = after(noon(), 60).seconds();
    assert_eq!(again.settings(at, &UTC), store.settings(at, &UTC));
    assert!(again.settings(at, &UTC).do_not_disturb.now.is_some());
    // Nobody but root reads any of it.
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let folder = scratch.0.join("1000");
    assert_eq!((mode(&folder), mode(&folder.join(KEPT_FILE))), (0o700, 0o600));
}

#[test]
fn a_file_that_does_not_read_is_set_aside_and_the_rest_is_there() {
    let scratch = Scratch::new("unread");
    let folder = scratch.0.join("1000");
    let mut store = read(&scratch, noon());
    keep(&mut store, &program(7, "backup", 1000), 4, noon());
    store.change(Change::FullScreen(false), noon(), &UTC).unwrap();
    store.write(noon().now);
    let whole = fs::read(folder.join(KEPT_FILE)).unwrap();
    let huge = vec![b' '; usize::try_from(FILE_MAX).unwrap() + 1];
    let cut = &whole[..whole.len() / 2];
    for wrong in [cut, b"", b"[1,2]", b"{\"kept\":4}", b"\xff\xfe", &huge] {
        fs::write(folder.join(KEPT_FILE), wrong).unwrap();
        let store = read(&scratch, noon());
        assert!(store.kept().is_empty());
        assert!(!store.settings(0, &UTC).do_not_disturb.full_screen, "the settings are read");
        assert_eq!(fs::read(folder.join("kept.json.unread")).unwrap(), wrong);
        assert!(!folder.join(KEPT_FILE).exists());
    }
    for name in [TIMED_FILE, SETTINGS_FILE] {
        fs::write(folder.join(name), b"{\"settings\":[]").unwrap();
    }
    fs::write(folder.join(KEPT_FILE), &whole).unwrap();
    let store = read(&scratch, noon());
    assert_eq!(ids(&store), [4]);
    assert!(store.settings(0, &UTC).do_not_disturb.full_screen, "as if none was chosen");
}

#[test]
fn what_cannot_be_written_stays_and_is_tried_again() {
    let scratch = Scratch::new("full-disk");
    let mut store = read(&scratch, noon());
    keep(&mut store, &program(7, "backup", 1000), 4, noon());
    // A file where the folder belongs.
    fs::write(scratch.0.join("1000"), b"").unwrap();
    store.write(noon().now);
    assert!(!store.is_on_the_disk());
    assert_eq!(store.write_at(), Some(noon().now + WRITE_AGAIN));
    fs::remove_file(scratch.0.join("1000")).unwrap();
    store.write(after(noon(), 60).now);
    assert!(store.is_on_the_disk());
    assert_eq!(ids(&read(&scratch, noon())), [4]);
}

#[test]
fn the_last_fifty_of_a_sender_and_two_hundred_in_all_are_kept() {
    let scratch = Scratch::new("many");
    let mut store = read(&scratch, noon());
    let first = program(1, "first", 1000);
    for id in 1..=50 {
        assert!(keep(&mut store, &first, id, noon()).is_empty());
    }
    assert_eq!(keep(&mut store, &first, 51, noon()), [1]);
    for (sender, start) in [(2, 100), (3, 200), (4, 300)] {
        let sender = program(sender, &format!("sender-{sender}"), 1000);
        for id in start..start + 50 {
            assert!(keep(&mut store, &sender, id, noon()).is_empty());
        }
    }
    assert_eq!(store.kept().len(), KEPT);
    assert_eq!(keep(&mut store, &program(5, "fifth", 1000), 400, noon()), [2]);
}

#[test]
fn a_notification_goes_after_two_weeks() {
    let scratch = Scratch::new("old");
    let mut store = read(&scratch, noon());
    let sender = program(7, "backup", 1000);
    keep(&mut store, &sender, 1, noon());
    keep(&mut store, &sender, 2, after(noon(), 60));
    store.write(noon().now);
    let two_weeks = after(noon(), 14 * 24 * 60 * 60);
    assert_eq!(ids(&read(&scratch, two_weeks)), [2]);
    let gone = store.make_room(two_weeks);
    assert_eq!(gone.iter().map(|kept| kept.note.id).collect::<Vec<_>>(), [1]);
}

#[test]
fn pictures_are_on_the_disk_and_make_room_with_their_notifications() {
    let scratch = Scratch::new("pictures");
    let pictures = scratch.0.join("1000").join(PICTURES);
    let mut store = read(&scratch, noon());
    let sender = program(7, "camera", 1000);
    for id in 1..=15 {
        assert!(keep_pictured(&mut store, &sender, id, PICTURE_MAX, noon()).is_empty());
    }
    // Sixteen of a mebibyte and their words are more than sixteen.
    assert_eq!(keep_pictured(&mut store, &sender, 16, PICTURE_MAX, noon()), [1]);
    assert!(!pictures.join("1").exists());
    let (mut file, bytes) = store.picture(16).unwrap();
    let mut read_back = Vec::new();
    file.read_to_end(&mut read_back).unwrap();
    assert_eq!((bytes, read_back), (PICTURE_MAX, png(1024 * 1024)));
    // One that takes its place has another picture, or none.
    keep_pictured(&mut store, &sender, 16, 20, noon());
    assert_eq!(store.picture(16).unwrap().1, 20);
    keep(&mut store, &sender, 16, noon());
    assert!(store.picture(16).is_err());

    // One that an end between two writes left goes at the next start.
    store.write(noon().now);
    fs::write(pictures.join("99"), b"").unwrap();
    let store = read(&scratch, noon());
    assert!(!pictures.join("99").exists() && pictures.join("15").exists());
    assert_eq!(store.kept().len(), 15);
}

#[test]
fn a_session_s_history_leaves_the_disk_and_ends_a_minute_after_the_last_desktop() {
    let scratch = Scratch::new("session");
    let folder = scratch.0.join("1000");
    let mut store = read(&scratch, noon());
    let sender = program(7, "camera", 1000);
    keep_pictured(&mut store, &sender, 1, 100, noon());
    store.write(noon().now);
    assert!(folder.join(PICTURES).join("1").exists());

    store.desktop_came(noon().seconds(), &UTC);
    assert!(store.change(Change::History(History::Session), noon(), &UTC).unwrap().is_empty());
    keep_pictured(&mut store, &sender, 2, 100, noon());
    store.write(noon().now);
    let left: Vec<_> = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, [SETTINGS_FILE]);
    assert_eq!((store.picture(1).unwrap().1, store.picture(2).unwrap().1), (100, 100));

    assert_eq!(store.forgets_at(), None);
    store.desktop_went(3, noon().now);
    assert!(!store.is_on_the_disk(), "it would be lost");
    assert_eq!(store.forgets_at(), Some(after(noon(), 60).now));
    assert_eq!(store.forget_session(after(noon(), 60), &UTC).len(), 2);
    assert!(store.kept().is_empty() && store.picture(1).is_err());
    assert_eq!(store.forgets_at(), None);
}

#[test]
fn without_a_history_only_what_shows_a_banner_is_kept() {
    let scratch = Scratch::new("off");
    let mut store = read(&scratch, noon());
    let sender = program(7, "backup", 1000);
    keep(&mut store, &sender, 1, noon());
    let gone = store.change(Change::History(History::Off), noon(), &UTC).unwrap();
    assert_eq!((gone.len(), store.kept().len()), (1, 0));
    assert!(shows(&mut store, &sender, noon()).kept);
    store.change(Change::DoNotDisturb(Switch::On), noon(), &UTC).unwrap();
    assert!(!shows(&mut store, &sender, noon()).kept);
}

#[test]
fn the_fifth_of_a_sender_within_a_minute_shows_no_banner_and_is_counted() {
    let scratch = Scratch::new("crowd");
    let mut store = read(&scratch, noon());
    let (chat, other) = (program(7, "chat", 1000), program(8, "mail", 1000));
    let mut showed = |sender, seconds| {
        let shown = shows(&mut store, sender, after(noon(), seconds));
        (shown.banner, shown.crowded)
    };
    for second in 0..4 {
        assert_eq!(showed(&chat, second), (true, 0));
    }
    assert_eq!([showed(&chat, 4), showed(&chat, 5)], [(false, 1), (false, 2)]);
    assert_eq!(showed(&other, 5), (true, 0));
    // A minute after most of them there is room again.
    assert_eq!(showed(&chat, 63), (true, 0));
}

#[test]
fn an_app_asks_with_its_first_two_until_the_person_chose() {
    let scratch = Scratch::new("asks");
    let mut store = read(&scratch, noon());
    let (chat, mail) = (app(7, "org.example.chat", 1000), app(8, "org.example.mail", 1000));
    let asks = |store: &mut Store, sender: &Sender| shows(store, sender, noon()).asks;
    assert_eq!([(); 3].map(|()| asks(&mut store, &chat)), [true, true, false]);
    assert!(asks(&mut store, &mail));
    let change = Change::Show { app: Group::App("org.example.mail".into()), show: Show::Center };
    store.change(change, noon(), &UTC).unwrap();
    assert!(!asks(&mut store, &mail) && !shows(&mut store, &mail, noon()).banner);
    // A program is no app, and it does not ask again after a restart.
    assert!(!asks(&mut store, &program(9, "backup", 1000)));
    store.write(noon().now);
    assert!(!asks(&mut read(&scratch, noon()), &chat));
}

#[test]
fn who_turned_do_not_disturb_outlasts_the_service_and_so_does_what_was_before() {
    let scratch = Scratch::new("turned");
    let mut store = read(&scratch, noon());
    let at = noon().seconds();
    assert!(store.change(Change::DoNotDisturbBack, noon(), &UTC).is_err());
    let client = Asker::new("0f", "Helper");
    let change = Change::DoNotDisturbFor { to: Switch::On, client: client.clone() };
    store.change(change, noon(), &UTC).unwrap();
    store.write(noon().now);
    let mut store = read(&scratch, noon());
    let quiet = store.settings(at, &UTC).do_not_disturb;
    assert!(quiet.now.is_some());
    assert_eq!(quiet.turned, Some(Turned { at, was_on: false, client: Some(client) }));
    store.change(Change::DoNotDisturbBack, noon(), &UTC).unwrap();
    let quiet = store.settings(at, &UTC).do_not_disturb;
    assert_eq!((quiet.now, quiet.turned), (None, None));
}

#[test]
fn the_end_of_do_not_disturb_says_how_many_came() {
    let scratch = Scratch::new("quiet-over");
    let mut store = read(&scratch, noon());
    let (at, sender) = (noon().seconds(), program(7, "chat", 1000));
    store.desktop_came(at, &UTC);
    let schedule = Schedule {
        days: (1..=7).collect(),
        from: notifications::Minute::new(12, 0).unwrap(),
        to: notifications::Minute::new(13, 0).unwrap(),
    };
    store.change(Change::Schedule(Some(schedule)), noon(), &UTC).unwrap();
    assert!(matches!(&store.news(at, &UTC)[..], [Told::Settings(now)]
        if now.do_not_disturb.now.unwrap().until == Some(at + 3600)));
    for _ in 0..3 {
        assert!(!shows(&mut store, &sender, noon()).banner);
    }
    let critical =
        Notification { urgency: Urgency::Critical, ..note(&program(1, "powerd", 0), 1, "x") };
    assert!(store.shows(&critical, &program(1, "powerd", 0).owner(), noon(), &UTC).unwrap().banner);
    assert_eq!(store.next_moment(at, &UTC), Some(at + 3600));
    // The settings name the sender that is there since.
    assert!(matches!(store.news(at, &UTC)[..], [Told::Settings(_)]));
    assert!(store.news(at, &UTC).is_empty());
    assert!(matches!(store.news(at + 3600, &UTC)[..], [Told::Settings(_), Told::QuietOver(3)]));
    assert!(store.news(at + 3600, &UTC).is_empty());
}

#[test]
fn the_settings_hold_as_many_senders_and_no_more() {
    let scratch = Scratch::new("groups");
    let mut store = read(&scratch, noon());
    let chosen = Group::Program("chosen".into());
    let show = |app: &Group| Change::Show { app: app.clone(), show: Show::Center };
    store.change(show(&chosen), noon(), &UTC).unwrap();
    for number in 0..2 * GROUPS_MAX {
        shows(&mut store, &program(7, &format!("name-{number}"), 1000), noon());
    }
    let apps = store.settings(0, &UTC).apps;
    assert_eq!(apps.len(), GROUPS_MAX);
    assert!(apps.contains_key(&chosen) && apps.contains_key(&Group::System));
    // Once the person chose about each, there is no room.
    for app in apps.keys() {
        store.change(show(app), noon(), &UTC).unwrap();
    }
    assert!(store.change(show(&Group::Program("more".into())), noon(), &UTC).is_err());
    assert!(shows(&mut store, &program(7, "more", 1000), noon()).banner);
}

#[test]
fn a_kind_that_is_off_is_not_heard_and_the_sender_s_others_are() {
    let scratch = Scratch::new("kinds");
    let mut store = read(&scratch, noon());
    let sender = app(7, "org.example.chat", 1000);
    let app = Group::App("org.example.chat".into());
    let kind = |kind: &str, on| Change::Kind { app: app.clone(), kind: kind.into(), on };
    store.change(kind("joined", false), noon(), &UTC).unwrap();
    let mut came = |of: Option<&str>| {
        let kind = of.map(Into::into);
        let note = Notification { kind, ..note(&sender, 1, "x") };
        store.shows(&note, &sender.owner(), noon(), &UTC).is_some()
    };
    assert_eq!([Some("joined"), Some("message"), None].map(&mut came), [false, true, true]);
    // What the person said is there after a restart.
    store.write(after(noon(), 5).now);
    let mut store = read(&scratch, noon());
    assert_eq!(store.settings(0, &UTC).apps[&app].kinds_off.len(), 1);
    store.change(kind("joined", true), noon(), &UTC).unwrap();
    assert!(store.settings(0, &UTC).apps[&app].kinds_off.is_empty());
}

#[test]
fn a_kind_is_an_app_s_and_one_word_and_no_app_fills_the_settings_with_them() {
    let scratch = Scratch::new("kinds-most");
    let mut store = read(&scratch, noon());
    let app = Group::App("org.example.chat".into());
    let mut change = |app: &Group, kind: &str| {
        let change = Change::Kind { app: app.clone(), kind: kind.into(), on: false };
        store.change(change, noon(), &UTC).map(drop)
    };
    for kind in ["", "-a", "A", "a b", "../a", "a\n", &"x".repeat(33)] {
        assert!(change(&app, kind).is_err(), "{kind:?}");
    }
    for other in [Group::System, Group::Program("make".into())] {
        assert!(change(&other, "joined").is_err());
    }
    for number in 0..32 {
        change(&app, &format!("kind-{number}")).unwrap();
    }
    assert!(change(&app, "kind-32").is_err());
    // One that is off already needs no room.
    change(&app, "kind-31").unwrap();
    let mut refused = false;
    for number in 0..GROUPS_MAX * 32 {
        let app = Group::App(format!("org.example.a{}", number / 32));
        refused |= change(&app, &format!("{number:032}")).is_err();
    }
    assert!(refused);
    let told = Told::Settings(Box::new(store.settings(noon().seconds(), &UTC)));
    let line = serde_json::to_vec(&told).unwrap();
    assert!(line.len() < notifications::LINE_MAX, "{}", line.len());
}

#[test]
fn as_many_wait_for_a_time_as_may_and_no_more() {
    let scratch = Scratch::new("timed");
    let mut store = read(&scratch, noon());
    let mut wait = |sender: &Sender, id, key: Option<&str>| {
        let note = Notification { key: key.map(Into::into), ..note(sender, id, "x") };
        let at = When::Instant(noon().seconds() + 60);
        let timed = Timed { note, owner: sender.owner(), at, repeat: None, done: noon().seconds() };
        store.wait_for_time(timed, None, noon(), &UTC)
    };
    let calendar = program(7, "calendar", 1000);
    wait(&calendar, 1, Some("first")).unwrap();
    for id in 2..=64 {
        wait(&calendar, id, None).unwrap();
    }
    assert!(wait(&calendar, 65, None).is_err());
    // One that takes another's place needs none.
    wait(&calendar, 65, Some("first")).unwrap();
    for number in 1..=3 {
        for id in 0..64 {
            wait(&program(7, &format!("p{number}"), 1000), 100 * number + id, None).unwrap();
        }
    }
    assert!(wait(&program(7, "more", 1000), 999, None).is_err());
    assert_eq!(store.take_due(after(noon(), 60), &UTC).shown.len(), TIMED);
}

#[test]
fn what_was_cleared_of_the_system_s_stays_so_without_a_history() {
    for history in [History::Session, History::Off] {
        let scratch = Scratch::new("marks");
        let mut store = read(&scratch, noon());
        store.change(Change::History(history), noon(), &UTC).unwrap();
        store.cleared.insert(9);
        store.seen.insert(8);
        store.marked(noon());
        store.write(noon().now);
        let left: Vec<_> = fs::read_dir(scratch.0.join("1000")).unwrap().collect();
        assert_eq!(left.len(), 1, "nothing of a notification is on the disk");
        let again = read(&scratch, noon());
        assert_eq!((&again.cleared, &again.seen), (&store.cleared, &store.seen));
        assert_eq!(again.highest(), 9);
    }
}

#[test]
fn the_pictures_of_those_that_wait_take_no_more_than_the_kept_ones() {
    let scratch = Scratch::new("timed-pictures");
    let mut store = read(&scratch, noon());
    let sender = program(7, "calendar", 1000);
    let bytes = png(usize::try_from(PICTURE_MAX).unwrap());
    let mut wait = |id| {
        let picture = Some(Picture { kind: Kind::Png, bytes: PICTURE_MAX });
        let note = Notification { picture, ..note(&sender, id, "x") };
        let at = When::Instant(noon().seconds() + 60);
        let done = noon().seconds();
        let timed = Timed { note, owner: sender.owner(), at, repeat: None, done };
        store.wait_for_time(timed, Some(&bytes), noon(), &UTC)
    };
    let most = SIZE_MAX / u64::from(PICTURE_MAX);
    for id in 1..=most {
        wait(id).unwrap();
    }
    assert!(wait(most + 1).is_err());
    // One that takes another's place has its room.
    wait(most).unwrap();
    let pictures = fs::read_dir(scratch.0.join("1000").join(PICTURES)).unwrap();
    assert_eq!(pictures.count() as u64, most);
}

#[test]
fn a_clock_that_was_ahead_and_is_set_back_silences_no_reminder() {
    let scratch = Scratch::new("set-back");
    let mut store = read(&scratch, noon());
    let sender = program(7, "calendar", 1000);
    let daily = Timed {
        note: note(&sender, 1, "Pills"),
        owner: sender.owner(),
        at: When::Instant(noon().seconds() + 3600),
        repeat: Some(notifications::Repeat::Daily),
        done: noon().seconds(),
    };
    store.wait_for_time(daily, None, noon(), &UTC).unwrap();
    let ahead = after(noon(), 300 * 24 * 3600 + 3600);
    assert_eq!(store.take_due(ahead, &UTC).shown.len(), 1);
    assert!(store.take_due(noon(), &UTC).shown.is_empty());
    assert_eq!(store.next_moment(noon().seconds(), &UTC), Some(noon().seconds() + 3600));
    assert_eq!(store.take_due(after(noon(), 3600), &UTC).shown.len(), 1);
    // Set back by an hour, it does not show a second time.
    assert!(store.take_due(noon(), &UTC).shown.is_empty());
    assert!(store.take_due(after(noon(), 3600), &UTC).shown.is_empty());
}

#[test]
fn the_settings_are_a_line_that_a_desktop_reads_whatever_the_senders_are_called() {
    let scratch = Scratch::new("settings-line");
    let mut store = read(&scratch, noon());
    let days = [1, 2, 3, 4, 5, 6, 7].repeat(2000);
    let minute = |hour| notifications::Minute::new(hour, 0).unwrap();
    let schedule = Schedule { days, from: minute(22), to: minute(7) };
    store.change(Change::Schedule(Some(schedule)), noon(), &UTC).unwrap();
    let mut refused = 0;
    for number in 0..2 * GROUPS_MAX {
        // Each letter is two in JSON.
        let app = Group::Program(format!("{number:03}{}", "\"".repeat(NAME_MAX - 3)));
        let chosen = Change::Critical { app, on: false };
        refused += u32::from(store.change(chosen, noon(), &UTC).is_err());
    }
    assert!(refused > 0);
    for name in ["x".repeat(NAME_MAX + 1), "a\u{1b}[2J".into()] {
        let app = Group::Program(name);
        assert!(store.change(Change::Show { app, show: Show::Off }, noon(), &UTC).is_err());
    }
    for number in 0..GROUPS_MAX {
        shows(&mut store, &program(7, &format!("p{number}"), 1000), noon());
    }
    let told = Told::Settings(Box::new(store.settings(noon().seconds(), &UTC)));
    let line = serde_json::to_vec(&told).unwrap();
    assert!(line.len() < notifications::LINE_MAX, "{}", line.len());
}
