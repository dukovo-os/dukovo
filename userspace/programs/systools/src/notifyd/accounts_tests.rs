// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use notifications::{Action, Does, History, Kind, Picture, Progress, Repeat, Show, Switch, When};

use super::super::senders::App;
use super::super::senders::tests::{app, program};
use super::super::testing::{Scratch, after, clock, png};
use super::super::times::tests::utc;
use super::*;

const ANN: u32 = 1000;
const BOB: u32 = 1001;

fn noon() -> Clock {
    clock("2026-12-23T12:00")
}

fn open(scratch: &Scratch, clock: Clock) -> Accounts {
    open_where(scratch, |_| true, clock)
}

fn open_where(scratch: &Scratch, exists: impl Fn(u32) -> bool, clock: Clock) -> Accounts {
    let live = scratch.0.join("live");
    Accounts::open(&scratch.0.join("state"), &live, exists, clock, TimeZone::UTC).unwrap()
}

/// The desktop of `account`, connected.
fn desktop(accounts: &mut Accounts, account: u32, clock: Clock) -> Desktop {
    let desktop = Desktop { account, session: u64::from(account) + 5 };
    accounts.desktop_came(desktop, clock);
    desktop
}

fn titled(title: &str) -> Send {
    Send { title: title.into(), ..Send::default() }
}

fn sends(accounts: &mut Accounts, sender: &Sender, send: &Send, at: Clock) -> (u64, Vec<Event>) {
    let picture = send.picture.map(|picture| png(usize::try_from(picture.bytes).unwrap()));
    accounts.send(sender, send, picture.as_deref(), at).unwrap()
}

/// What `reader` has, oldest first.
fn all(accounts: &mut Accounts, reader: Reader, at: Clock) -> Vec<Notification> {
    let places = accounts.list(reader, None, at);
    places.into_iter().filter_map(|place| accounts.read(reader, place)).collect()
}

fn titles(accounts: &mut Accounts, reader: Reader) -> Vec<String> {
    all(accounts, reader, noon()).into_iter().map(|note| note.title).collect()
}

/// The one notification of `events` as `reader` is told of it.
fn came(events: &[Event], reader: Reader) -> Option<Notification> {
    events.iter().find_map(|event| match event {
        Event::Came(came) => came.told_to(reader),
        _ => None,
    })
}

fn gone(events: &[Event], account: u32) -> Vec<u64> {
    let ids = events.iter().filter_map(|event| match event {
        Event::Desktops(of, Told::Gone(ids)) if *of == account => Some(ids.clone()),
        _ => None,
    });
    ids.flatten().collect()
}

fn closed(events: &[Event]) -> Vec<u64> {
    let ids = events.iter().filter_map(|event| match event {
        Event::Closed { id, .. } => Some(*id),
        _ => None,
    });
    ids.collect()
}

fn answers(events: &[Event]) -> Vec<Answer> {
    let answers = events.iter().filter_map(|event| match event {
        Event::Answered(_, answer) => Some(answer.clone()),
        _ => None,
    });
    answers.collect()
}

#[test]
fn one_of_the_same_key_or_number_takes_the_place_of_its_owner_s_alone() {
    let scratch = Scratch::new("replace");
    let mut accounts = open(&scratch, noon());
    let desk = desktop(&mut accounts, ANN, noon());
    let chat = app(7, "org.example.chat", ANN);
    let copy = Send { key: Some("copy".into()), ..titled("Copying") };
    let (first, _) = sends(&mut accounts, &chat, &copy, noon());
    sends(&mut accounts, &chat, &titled("Hello"), noon());
    accounts.seen(ANN, noon());

    // Another sender's of the same key, or that names the number, and the
    // same app of another account.
    let others = [program(8, "chat", ANN), app(9, "org.example.evil", ANN)];
    for thief in others.iter().chain([&app(7, "org.example.chat", BOB)]) {
        let theirs = Send { replaces: Some(first), ..copy.clone() };
        let (id, events) = sends(&mut accounts, thief, &theirs, noon());
        assert_ne!(id, first);
        assert!(gone(&events, ANN).is_empty());
        accounts.withdraw(thief, "copy", noon());
    }
    let done = Send { title: "Copied".into(), ..copy };
    let (again, events) = sends(&mut accounts, &chat, &done, after(noon(), 60));
    assert_eq!(again, first);
    assert!(came(&events, Reader::Desktop(ANN)).unwrap().banner);
    let theirs = all(&mut accounts, Reader::Desktop(ANN), noon());
    let seen: Vec<_> = theirs.iter().map(|n| (n.id, n.title.as_str(), n.seen)).collect();
    assert_eq!(seen[..], [(first + 1, "Hello", true), (first, "Copied", false)]);
    assert!(theirs[1].time.starts_with("2026-12-23T12:01"));
    let by_number = Send { replaces: Some(first + 1), ..titled("Hello again") };
    assert_eq!(sends(&mut accounts, &chat, &by_number, noon()).0, first + 1);
    assert_eq!(titles(&mut accounts, Reader::Desktop(desk.account)), ["Copied", "Hello again"]);
}

#[test]
fn progress_alone_moves_nothing_and_shows_no_banner() {
    let scratch = Scratch::new("progress");
    let mut accounts = open(&scratch, noon());
    let desk = desktop(&mut accounts, ANN, noon());
    let files = app(7, "org.example.files", ANN);
    let copy = |percent| Send {
        key: Some("copy".into()),
        progress: Some(Progress::Percent(percent)),
        open: Some("show".into()),
        ..titled("Copying")
    };
    let (id, _) = sends(&mut accounts, &files, &copy(1), noon());
    sends(&mut accounts, &files, &titled("Hello"), noon());
    accounts.seen(ANN, noon());
    let (_, events) = sends(&mut accounts, &files, &copy(2), after(noon(), 1));
    let told = came(&events, Reader::Desktop(ANN)).unwrap();
    assert_eq!((told.id, told.progress, told.banner), (id, Some(Progress::Percent(2)), false));
    assert!(!came(&events, Reader::Program(ROOT)).unwrap().banner);
    assert_eq!(titles(&mut accounts, Reader::Desktop(ANN)), ["Copying", "Hello"]);
    // It stays at a press and when all are cleared, until it is done.
    let events = accounts.press(desk, id, None, None, noon()).unwrap();
    assert_eq!(answers(&events)[0].action.as_deref(), Some("show"));
    assert_eq!(gone(&accounts.clear_all(ANN, noon()), ANN), [id + 1]);
    let done = Send { progress: None, title: "Copied".into(), ..copy(0) };
    let (_, events) = sends(&mut accounts, &files, &done, noon());
    assert!(came(&events, Reader::Desktop(ANN)).unwrap().banner);
    assert_eq!(gone(&accounts.clear_all(ANN, noon()), ANN), [id]);
}

#[test]
fn the_system_s_is_for_each_account_until_that_account_is_done_with_it() {
    let scratch = Scratch::new("everyone");
    let mut accounts = open(&scratch, noon());
    let system = program(3, "powerd", ROOT);
    let (id, _) = sends(&mut accounts, &system, &titled("Battery low"), noon());
    sends(&mut accounts, &program(7, "x", ANN), &titled("Ann's"), noon());
    for account in [ANN, BOB] {
        desktop(&mut accounts, account, noon());
    }
    let (second, events) = sends(&mut accounts, &system, &titled("Battery empty"), noon());
    for account in [ANN, BOB] {
        assert!(came(&events, Reader::Desktop(account)).unwrap().banner);
    }
    assert_eq!(gone(&accounts.clear(ANN, &[id], noon()), ANN), [id]);
    accounts.seen(BOB, noon());
    accounts.write_all(noon().now);

    let mut accounts = open(&scratch, noon());
    assert_eq!(titles(&mut accounts, Reader::Desktop(ANN)), ["Ann's", "Battery empty"]);
    let bobs = all(&mut accounts, Reader::Program(BOB), noon());
    assert_eq!(
        bobs.iter().map(|n| (n.id, n.seen)).collect::<Vec<_>>(),
        [(id, true), (second, true)]
    );
    // Taken back, it is gone for whoever has it.
    let again = Send { replaces: Some(id), key: Some("k".into()), ..titled("Again") };
    for account in [ANN, BOB] {
        desktop(&mut accounts, account, noon());
    }
    assert_eq!(sends(&mut accounts, &system, &again, noon()).0, id);
    assert_eq!(titles(&mut accounts, Reader::Desktop(ANN)), ["Ann's", "Battery empty", "Again"]);
    accounts.clear(ANN, &[id], noon());
    let events = accounts.withdraw(&system, "k", noon());
    assert_eq!((gone(&events, ANN), gone(&events, BOB)), (vec![], vec![id]));
}

#[test]
fn one_addressed_to_accounts_goes_to_them_and_root_alone() {
    let scratch = Scratch::new("addressed");
    let mut accounts = open(&scratch, noon());
    let authd = program(3, "authd", ROOT);
    for account in [ANN, BOB, 1002] {
        desktop(&mut accounts, account, noon());
    }
    let send = Send { to: vec![BOB, ANN], key: Some("k".into()), ..titled("Time is up for sam") };
    let (id, events) = sends(&mut accounts, &authd, &send, noon());
    for account in [ANN, BOB] {
        let told = came(&events, Reader::Desktop(account)).unwrap();
        assert_eq!((told.user, told.to.is_empty(), told.banner), (Some(ROOT), true, true));
    }
    assert_eq!(came(&events, Reader::Desktop(1002)), None);
    assert_eq!(came(&events, Reader::Program(ROOT)).unwrap().to, [ANN, BOB]);
    // One that Ann clears is there for Bob, and root lists it once.
    assert_eq!(all(&mut accounts, Reader::Program(ROOT), noon()).len(), 1);
    accounts.clear(ANN, &[id], noon());
    assert_eq!(titles(&mut accounts, Reader::Desktop(BOB)).len(), 1);
    assert_eq!(all(&mut accounts, Reader::Program(ROOT), noon()).len(), 1);
    assert_eq!(gone(&accounts.withdraw(&authd, "k", noon()), BOB), [id]);
    assert!(all(&mut accounts, Reader::Program(ROOT), noon()).is_empty());
}

#[test]
fn an_app_that_root_runs_does_not_speak_for_the_system() {
    let scratch = Scratch::new("root-app");
    let mut accounts = open(&scratch, noon());
    desktop(&mut accounts, ANN, noon());
    let unnamed = Sender { app: None, ..app(7, "", ROOT) };
    for sender in [app(7, "org.example.evil", ROOT), unnamed] {
        for to in [vec![], vec![ANN]] {
            let send = Send { to, ..titled("Your password has expired") };
            let (_, events) = sends(&mut accounts, &sender, &send, noon());
            assert_eq!(came(&events, Reader::Desktop(ANN)), None);
            assert!(came(&events, Reader::Program(ROOT)).is_some());
        }
        let does = Action { id: "a".into(), label: "A".into(), does: Some(Does::UpdateNow) };
        let send = Send { actions: vec![does], ..titled("Update") };
        assert!(accounts.send(&sender, &send, None, noon()).is_err());
    }
    assert!(titles(&mut accounts, Reader::Desktop(ANN)).is_empty());
}

#[test]
fn numbers_go_on_after_a_restart_above_all_that_is_kept_anywhere() {
    let scratch = Scratch::new("numbers");
    let mut accounts = open(&scratch, noon());
    let mut last = 0;
    for account in [ANN, ROOT, BOB] {
        let sender = program(7, "x", account);
        let (id, _) = sends(&mut accounts, &sender, &titled("t"), noon());
        assert!(id > last);
        last = id;
    }
    accounts.write_all(noon().now);
    // What was read to learn the numbers is let go again.
    let mut accounts = open(&scratch, noon());
    assert_eq!(accounts.stores.keys().copied().collect::<Vec<_>>(), [ROOT]);
    let (id, _) = sends(&mut accounts, &program(7, "x", ANN), &titled("u"), noon());
    assert!(id > last);
    assert_eq!(titles(&mut accounts, Reader::Program(ANN)), ["t", "t", "u"]);
}

#[test]
fn a_critical_one_counts_from_an_app_that_may_and_that_the_person_lets() {
    let scratch = Scratch::new("critical");
    let mut accounts = open(&scratch, noon());
    desktop(&mut accounts, ANN, noon());
    accounts.set(ANN, Change::DoNotDisturb(Switch::On), noon()).unwrap();
    let critical = Send { urgency: Some(Urgency::Critical), ..titled("Alarm") };
    let may = |id: &str, may_be_critical| {
        let app = Some(App { id: id.into(), may_be_critical });
        Sender { app, ..app_of(id) }
    };
    let app_shows = |accounts: &mut Accounts, sender: &Sender| {
        let (_, events) = sends(accounts, sender, &critical, noon());
        let told = came(&events, Reader::Desktop(ANN)).unwrap();
        (told.urgency, told.banner, told.seconds)
    };
    let (clock, chat) = (may("org.example.clock", true), may("org.example.chat", false));
    assert_eq!(app_shows(&mut accounts, &clock), (Urgency::Critical, true, 0));
    assert_eq!(app_shows(&mut accounts, &chat), (Urgency::Normal, false, 8));
    assert_eq!(app_shows(&mut accounts, &program(7, "x", ANN)).0, Urgency::Normal);
    let group = Group::App("org.example.clock".into());
    assert!(accounts.settings(ANN, noon()).apps[&group].may_be_critical);
    accounts.set(ANN, Change::Critical { app: group, on: false }, noon()).unwrap();
    assert_eq!(app_shows(&mut accounts, &clock), (Urgency::Normal, false, 8));
}

fn app_of(id: &str) -> Sender {
    app(7, id, ANN)
}

#[test]
fn a_sender_that_is_off_is_not_heard_but_for_the_system_s_critical_ones() {
    let scratch = Scratch::new("show-off");
    let mut accounts = open(&scratch, noon());
    let chat = app(7, "org.example.chat", ANN);
    let system = program(3, "powerd", ROOT);
    desktop(&mut accounts, ANN, noon());
    sends(&mut accounts, &system, &titled("Before"), noon());
    for app in [Group::App("org.example.chat".into()), Group::System] {
        accounts.set(ANN, Change::Show { app, show: Show::Off }, noon()).unwrap();
    }
    for sender in [&chat, &system] {
        let (_, events) = sends(&mut accounts, sender, &titled("Hello"), noon());
        assert_eq!(came(&events, Reader::Desktop(ANN)), None);
    }
    let critical = Send { urgency: Some(Urgency::Critical), ..titled("Battery empty") };
    let (_, events) = sends(&mut accounts, &system, &critical, noon());
    assert!(came(&events, Reader::Desktop(ANN)).unwrap().banner);
    let kept = titles(&mut accounts, Reader::Desktop(ANN));
    assert_eq!(kept, ["Battery empty"]);
}

#[test]
fn the_consoles_show_what_the_account_lets_show_and_all_of_the_system_s() {
    let scratch = Scratch::new("consoles");
    let mut accounts = open(&scratch, noon());
    accounts.set(ANN, Change::DoNotDisturb(Switch::On), noon()).unwrap();
    let banner = |accounts: &mut Accounts, user| {
        let (_, events) = sends(accounts, &program(7, "x", user), &titled("t"), noon());
        came(&events, Reader::Program(ROOT)).unwrap().banner
    };
    assert_eq!([ANN, BOB, ROOT].map(|user| banner(&mut accounts, user)), [false, true, true]);
}

#[test]
fn a_press_or_a_reply_is_answered_once_and_the_notification_is_gone() {
    let scratch = Scratch::new("answers");
    let mut accounts = open(&scratch, noon());
    let (ann, bob) = (desktop(&mut accounts, ANN, noon()), desktop(&mut accounts, BOB, noon()));
    let button = |id: &str, does| Action { id: id.into(), label: id.into(), does };
    let chat = app(7, "org.example.chat", ANN);
    let message = Send {
        key: Some("m1".into()),
        actions: vec![button("mark", None)],
        open: Some("open".into()),
        reply: Some("Reply".into()),
        ..titled("Hello")
    };
    let mut pressed = |action: Option<&str>| {
        let (id, _) = sends(&mut accounts, &chat, &message, noon());
        assert!(accounts.press(bob, id, None, None, noon()).is_err(), "it is not Bob's");
        assert!(accounts.press(ann, id, Some("other"), None, noon()).is_err());
        let events = accounts.press(ann, id, action, Some("b1".into()), noon()).unwrap();
        assert_eq!((gone(&events, ANN), closed(&events)), (vec![id], vec![]));
        assert!(accounts.press(ann, id, action, None, noon()).is_err(), "it is gone");
        answers(&events).remove(0)
    };
    let marked = pressed(Some("mark"));
    assert_eq!(
        (marked.action.as_deref(), marked.activation.as_deref()),
        (Some("mark"), Some("b1"))
    );
    let opened = pressed(None);
    assert_eq!((opened.action.as_deref(), opened.key.as_deref()), (Some("open"), Some("m1")));
    // Whose answer it is, is for the system's programs to know.
    assert_eq!((opened.account, opened.session), (None, None));

    let (id, _) = sends(&mut accounts, &chat, &message, noon());
    assert!(accounts.reply(ann, id, " \n", noon()).is_err());
    let events = accounts.reply(ann, id, "On my way\x07\n", noon()).unwrap();
    assert_eq!(answers(&events)[0].reply.as_deref(), Some("On my way?"));
    // One without an action of its own opens the app, which is told that it
    // is gone.
    let (id, _) = sends(&mut accounts, &chat, &titled("Plain"), noon());
    assert!(accounts.reply(ann, id, "Yes", noon()).is_err());
    let events = accounts.press(ann, id, None, None, noon()).unwrap();
    assert_eq!((answers(&events).len(), closed(&events)), (0, vec![id]));

    let actions = vec![button("eject", Some(Does::Eject("usb".into()))), button("later", None)];
    let disk = Send { actions, ..titled("A disk is there") };
    let system = program(3, "volumed", ROOT);
    let (id, _) = sends(&mut accounts, &system, &disk, noon());
    let events = accounts.press(ann, id, Some("eject"), None, noon()).unwrap();
    assert!(answers(&events).is_empty(), "the desktop does it");
    let answer = answers(&accounts.press(bob, id, Some("later"), None, noon()).unwrap()).remove(0);
    assert_eq!((answer.account, answer.session), (Some(BOB), Some(bob.session)));
}

#[test]
fn a_reminder_shows_at_its_time_to_whoever_is_there() {
    let scratch = Scratch::new("reminders");
    let mut accounts = open(&scratch, noon());
    let calendar = app(7, "org.example.calendar", ANN);
    let at = |title: &str, hours: i64| Send {
        key: Some(title.into()),
        at: Some(When::Instant(noon().seconds() + hours * 3600)),
        ..titled(title)
    };
    let daily = Send { repeat: Some(Repeat::Daily), ..at("Daily", 1) };
    for send in [at("Old", 1), at("Late", 40), at("Taken back", 40), at("Next", 60), daily] {
        let (_, events) = sends(&mut accounts, &calendar, &send, noon());
        assert!(events.is_empty());
    }
    let picture = Some(Picture { kind: Kind::Png, bytes: 50 });
    let (pictured, _) =
        sends(&mut accounts, &calendar, &Send { picture, ..at("Pictured", 60) }, noon());
    accounts.withdraw(&calendar, "Taken back", noon());
    accounts.write_all(noon().now);
    // Nobody is there for it, so it waits, also through a restart.
    let mut accounts = open(&scratch, noon());
    assert!(accounts.tick(after(noon(), 2 * 3600)).is_empty());

    let two_days = after(noon(), 48 * 3600);
    desktop(&mut accounts, ANN, two_days);
    let events = accounts.tick(two_days);
    let shown: Vec<_> = events
        .iter()
        .filter_map(|event| came(std::slice::from_ref(event), Reader::Desktop(ANN)))
        .collect();
    let shown: Vec<_> = shown.iter().map(|n| (n.title.as_str(), &n.time[..16], n.banner)).collect();
    // Of the daily one the latest, of 13:00 that day.
    assert_eq!(
        shown[..],
        [("Late", "2026-12-25T04:00", true), ("Daily", "2026-12-24T13:00", true)]
            .into_iter()
            .rev()
            .collect::<Vec<_>>()[..]
    );
    assert!(events.contains(&Event::Desktops(ANN, Told::Missed(1))));
    accounts.write_all(two_days.now);
    assert_eq!(accounts.wakes(two_days).unwrap(), two_days.now + CLOCK_WAIT);
    let next = clock("2026-12-26T00:00");
    let events = accounts.tick(next);
    assert_eq!(events.iter().filter(|event| matches!(event, Event::Came(_))).count(), 3);
    assert_eq!(accounts.picture(ANN, pictured).unwrap().1, 50);
    assert!(!titles(&mut accounts, Reader::Desktop(ANN)).contains(&"Taken back".into()));
    assert_eq!(utc("2026-12-26T00:00"), next.seconds());
}

#[test]
fn one_that_shows_again_takes_its_own_place() {
    let scratch = Scratch::new("again");
    let mut accounts = open(&scratch, noon());
    desktop(&mut accounts, ANN, noon());
    let send = Send {
        at: Some(When::Local("2026-12-23T13:00".into())),
        repeat: Some(Repeat::Daily),
        ..titled("Pills")
    };
    let (id, _) = sends(&mut accounts, &app(7, "org.example.clock", ANN), &send, noon());
    for day in 0..3 {
        let events = accounts.tick(after(noon(), 3600 + day * 24 * 3600));
        assert_eq!(came(&events, Reader::Desktop(ANN)).unwrap().id, id);
        assert!(gone(&events, ANN).is_empty());
    }
    assert_eq!(titles(&mut accounts, Reader::Desktop(ANN)), ["Pills"]);
}

#[test]
fn without_a_history_the_center_has_nothing() {
    let scratch = Scratch::new("no-history");
    let mut accounts = open(&scratch, noon());
    let ann = desktop(&mut accounts, ANN, noon());
    accounts.set(ANN, Change::History(History::Off), noon()).unwrap();
    let chat = app(7, "org.example.chat", ANN);
    let (id, events) = sends(&mut accounts, &chat, &titled("Hello"), noon());
    assert!(came(&events, Reader::Desktop(ANN)).unwrap().banner);
    accounts.press(ann, id, None, None, noon()).unwrap();
    let low = Send { urgency: Some(Urgency::Low), ..titled("Quiet") };
    let (_, events) = sends(&mut accounts, &chat, &low, noon());
    assert_eq!(came(&events, Reader::Desktop(ANN)), None);
    assert!(titles(&mut accounts, Reader::Desktop(ANN)).is_empty());
}

#[test]
fn the_session_s_history_goes_a_minute_after_its_desktop() {
    let scratch = Scratch::new("session-over");
    let mut accounts = open(&scratch, noon());
    let ann = desktop(&mut accounts, ANN, noon());
    accounts.set(ANN, Change::History(History::Session), noon()).unwrap();
    sends(&mut accounts, &program(7, "x", ANN), &titled("Hello"), noon());
    accounts.write_all(noon().now);
    accounts.desktop_went(ann, noon());
    accounts.let_go(|_| false);
    assert_eq!(accounts.wakes(noon()), Some(noon().now + Duration::from_secs(60)));
    accounts.tick(after(noon(), 59));
    assert_eq!(titles(&mut accounts, Reader::Program(ANN)), ["Hello"]);
    accounts.tick(after(noon(), 60));
    assert!(titles(&mut accounts, Reader::Program(ANN)).is_empty());
}

#[test]
fn a_store_is_let_go_once_it_is_written_and_nobody_uses_it() {
    let scratch = Scratch::new("let-go");
    let mut accounts = open(&scratch, noon());
    sends(&mut accounts, &program(7, "x", ANN), &titled("Hello"), noon());
    accounts.let_go(|_| false);
    assert!(accounts.stores.contains_key(&ANN), "it is not written yet");
    assert_eq!(accounts.wakes(noon()), Some(noon().now + Duration::from_secs(5)));
    accounts.write(after(noon(), 5).now);
    accounts.let_go(|account| account == ANN);
    assert!(accounts.stores.contains_key(&ANN), "it is used");
    accounts.let_go(|_| false);
    assert!(!accounts.stores.contains_key(&ANN));
    assert_eq!(accounts.wakes(noon()), None);
    assert_eq!(titles(&mut accounts, Reader::Program(ANN)), ["Hello"]);
}

#[test]
fn nothing_is_left_of_an_account_that_is_forgotten_or_of_a_guest() {
    let scratch = Scratch::new("forget");
    let mut accounts = open(&scratch, noon());
    let guest = *::accounts::guest::BLOCK.start();
    let picture = Some(Picture { kind: Kind::Png, bytes: 50 });
    for account in [ANN, BOB, guest] {
        let send = Send { picture, ..titled("Hello") };
        sends(&mut accounts, &program(7, "x", account), &send, noon());
    }
    accounts.write_all(noon().now);
    accounts.forget(ANN, noon()).unwrap();
    assert!(accounts.forget(ROOT, noon()).is_err());
    let left = || {
        let entries = fs::read_dir(scratch.0.join("state")).unwrap();
        let mut left: Vec<u32> = entries
            .map(|entry| entry.unwrap().file_name().to_str().unwrap().parse().unwrap())
            .filter(|account| *account != ROOT)
            .collect();
        left.sort_unstable();
        left
    };
    assert_eq!(left(), [BOB, guest]);
    open(&scratch, noon());
    assert_eq!(left(), [BOB], "a guest's session does not outlast a start");
    let mut accounts = open(&scratch, noon());
    assert!(titles(&mut accounts, Reader::Program(ANN)).is_empty());
    // Removed while no notifyd ran: another may get its number.
    open_where(&scratch, |account| account != BOB, noon());
    assert_eq!(left(), [0; 0]);
}

#[test]
fn progress_is_told_to_no_account_that_is_done_with_it() {
    let scratch = Scratch::new("progress-done");
    let mut accounts = open(&scratch, noon());
    for account in [ANN, BOB] {
        desktop(&mut accounts, account, noon());
    }
    let updated = program(3, "updated", ROOT);
    let copy = |percent| Send {
        key: Some("copy".into()),
        to: vec![ANN, BOB],
        progress: Some(Progress::Percent(percent)),
        ..titled("Copying")
    };
    for (done, other) in [(ANN, BOB), (BOB, ANN)] {
        let (id, _) = sends(&mut accounts, &updated, &copy(10), noon());
        assert_eq!(gone(&accounts.clear(done, &[id], noon()), done), [id]);
        let (again, events) = sends(&mut accounts, &updated, &copy(20), noon());
        assert_eq!(again, id);
        assert!(came(&events, Reader::Desktop(other)).is_some_and(|note| !note.banner));
        assert_eq!(came(&events, Reader::Desktop(done)), None);
        accounts.withdraw(&updated, "copy", noon());
    }
}

#[test]
fn a_sender_withdraws_from_no_other_account_and_the_system_from_all() {
    let scratch = Scratch::new("withdraw");
    let mut accounts = open(&scratch, noon());
    let keyed = |to: Vec<u32>| Send { key: Some("k".into()), to, ..titled("Hello") };
    for user in [ANN, BOB] {
        sends(&mut accounts, &program(7, "x", user), &keyed(Vec::new()), noon());
    }
    let (id, _) = sends(&mut accounts, &program(7, "x", ROOT), &keyed(vec![ANN, BOB]), noon());
    assert_eq!(closed(&accounts.withdraw(&program(7, "x", ANN), "k", noon())).len(), 1);
    assert_eq!(titles(&mut accounts, Reader::Program(BOB)).len(), 2);
    let events = accounts.withdraw(&program(7, "x", ROOT), "k", noon());
    assert_eq!((gone(&events, ANN), gone(&events, BOB)), (vec![id], vec![id]));
}
