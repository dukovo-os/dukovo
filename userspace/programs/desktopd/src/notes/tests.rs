// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use notifications::{Action, DoNotDisturb, Does, Picture, Quiet, ROOT, Why};

use super::*;

/// The notification `id` of the program `name`, which shows a banner.
fn note(id: u64, name: &str) -> Notification {
    Notification {
        id,
        name: name.into(),
        title: format!("title {id}"),
        seconds: 8,
        banner: true,
        ..Notification::default()
    }
}

/// The words that the screen reader has of `told`, after "now" those that
/// cannot wait.
fn hear(notes: &mut Notes, told: Told) -> Vec<String> {
    let says = notes.hear(Heard { told, picture: Vec::new() }, SHOWN).0;
    let words = says.into_iter().map(|says| match says {
        ShellRequest::Say(words) => words,
        ShellRequest::SayNow(words) => format!("now {words}"),
        other => panic!("{other:?}"),
    });
    words.collect()
}

fn came(notes: &mut Notes, note: Notification) -> Vec<String> {
    hear(notes, Told::Notification(Box::new(note)))
}

fn ids(notes: &Notes) -> (Vec<u64>, Vec<u64>) {
    (notes.kept().iter().map(|n| n.id).collect(), notes.banners().iter().map(|b| b.id).collect())
}

#[test]
fn a_known_number_replaces_and_moves_to_the_front() {
    let mut notes = Notes::default();
    assert_eq!(came(&mut notes, note(1, "a")), ["title 1"]);
    came(&mut notes, note(2, "a"));
    let other = Notification { title: "other".into(), ..note(1, "a") };
    assert_eq!(came(&mut notes, other), [] as [&str; 0], "it is said once");
    assert_eq!(ids(&notes), (vec![1, 2], vec![1, 2]));
    assert_eq!(notes.get(1).unwrap().title, "other");
    let critical = Notification { urgency: Urgency::Critical, ..note(3, "a") };
    assert_eq!(came(&mut notes, critical), ["now title 3"]);
    hear(&mut notes, Told::Gone(vec![3]));
    hear(&mut notes, Told::Gone(vec![1]));
    assert_eq!(ids(&notes), (vec![2], vec![2]));
}

#[test]
fn only_an_administrator_has_the_buttons_that_update_the_computer() {
    let action = |id: &str, does| Action { id: id.into(), label: id.into(), does };
    let sent = Notification {
        actions: vec![
            action("now", Some(Does::UpdateNow)),
            action("tonight", Some(Does::UpdateTonight)),
            action("more", None),
        ],
        ..note(1, "updated")
    };
    for (updates, shown) in [(true, &["now", "tonight", "more"][..]), (false, &["more"])] {
        let mut notes = Notes { updates, ..Notes::default() };
        came(&mut notes, sent.clone());
        // The list told at the start too.
        notes.loading = Some(Vec::new());
        came(&mut notes, Notification { id: 2, ..sent.clone() });
        hear(&mut notes, Told::Ready);
        let ids: Vec<_> = notes.kept()[0].actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, shown);
        assert_eq!(notes.restarts(2), updates);
    }
}

#[test]
fn a_new_list_takes_the_old_one_s_place_at_ready() {
    let mut notes = Notes::default();
    came(&mut notes, note(1, "a"));
    notes.loading = Some(Vec::new());
    came(&mut notes, note(2, "a"));
    came(&mut notes, note(3, "a"));
    assert_eq!(ids(&notes).0, [1]);
    hear(&mut notes, Told::Ready);
    assert_eq!(ids(&notes), (vec![3, 2], vec![]));
}

#[test]
fn three_banners_show_and_the_time_stands_still_while_held() {
    let mut notes = Notes::default();
    (1..=4).for_each(|id| {
        came(&mut notes, note(id, "a"));
    });
    assert_eq!(ids(&notes).1, [4, 3, 2]);
    notes.held = vec![2];
    notes.pass(SHOWN * 2);
    assert_eq!(notes.banners().len(), 3);
    notes.held.clear();
    notes.pass(SHOWN - Duration::from_millis(1));
    assert_eq!(notes.banners().len(), 3);
    notes.pass(Duration::from_millis(1));
    assert!(notes.banners().is_empty());
    assert_eq!(notes.kept().len(), 4);
}

#[test]
fn a_critical_one_stays_and_the_sender_s_seconds_count() {
    let mut notes = Notes::default();
    let critical = Notification { urgency: Urgency::Critical, ..note(1, "a") };
    came(&mut notes, critical);
    came(&mut notes, Notification { timed: true, seconds: 30, ..note(2, "a") });
    notes.pass(Duration::from_secs(29));
    assert_eq!(ids(&notes).1, [2, 1]);
    notes.pass(Duration::from_secs(1));
    assert_eq!(ids(&notes).1, [1]);
}

#[test]
fn without_a_banner_it_is_kept_and_counts_as_not_seen() {
    let mut notes = Notes::default();
    assert!(came(&mut notes, Notification { banner: false, ..note(1, "a") }).is_empty());
    assert_eq!(ids(&notes), (vec![1], vec![]));
    came(&mut notes, Notification { banner: false, ..note(2, "a") });
    assert_eq!(notes.unseen(), 2);
    notes.asked(&Request::Seen);
    assert_eq!(notes.unseen(), 0);
}

#[test]
fn over_a_full_screen_window_what_comes_with_a_banner_shows_it() {
    let mut notes = Notes { full_screen: true, ..Notes::default() };
    came(&mut notes, note(1, "a"));
    came(&mut notes, Notification { banner: false, ..note(2, "a") });
    assert_eq!(ids(&notes).1, [1]);
}

#[test]
fn a_window_that_fills_a_screen_takes_the_banners_only_where_that_is_switched_on() {
    for (on, stay) in [(true, vec![2]), (false, vec![2, 1])] {
        let mut notes = Notes::default();
        notes.settings.do_not_disturb.full_screen = on;
        came(&mut notes, note(1, "a"));
        came(&mut notes, Notification { urgency: Urgency::Critical, ..note(2, "a") });
        notes.fills(true);
        assert_eq!(ids(&notes).1, stay);
    }
}

#[test]
fn reminders_that_passed_add_up_until_the_list_is_cleared() {
    let mut notes = Notes::default();
    hear(&mut notes, Told::Missed(2));
    hear(&mut notes, Told::Missed(1));
    assert_eq!(notes.passed(), 3);
    notes.asked(&Request::ClearAll);
    assert_eq!(notes.passed(), 0);
}

#[test]
fn choosing_quietly_answers_the_question_and_takes_the_banner() {
    let mut notes = Notes::default();
    came(&mut notes, Notification { asks: true, ..note(1, "a") });
    let group = Group::Program("a".into());
    notes.asked(&choose(group.clone(), Show::Center));
    assert!(!notes.get(1).unwrap().asks);
    assert!(notes.banners().is_empty());
    assert_eq!(notes.settings().apps[&group].show, Some(Show::Center));
}

#[test]
fn clear_all_keeps_what_shows_progress() {
    let mut notes = Notes::default();
    came(&mut notes, note(1, "a"));
    let progress = Some(notifications::Progress::Unknown);
    came(&mut notes, Notification { progress, ..note(2, "a") });
    notes.asked(&Request::ClearAll);
    assert_eq!(ids(&notes).0, [2]);
}

#[test]
fn an_app_that_does_not_listen_is_started_at_the_press() {
    let apps = Apps::join(
        &[launchers::Launcher {
            id: "a.b/main".into(),
            name: "B".into(),
            ..launchers::Launcher::default()
        }],
        &[],
        &[],
        &crate::text::Language::new("en-US"),
    );
    let mut notes = Notes::default();
    let action = Action { id: "show".into(), label: "Show".into(), does: None };
    let sent = Notification {
        bundle: Some("a.b".into()),
        actions: vec![action],
        open: Some("show".into()),
        ..note(1, "b")
    };
    came(&mut notes, sent);
    let plan = notes.plan(1, None, &apps, &[]).unwrap();
    let action = Some("show".into());
    assert_eq!(plan.request, Some(Request::Press { id: 1, action, activation: None }));
    assert_eq!((plan.start.as_deref(), plan.comes), (Some("a.b/main"), false));
    // One that hears of it brings its own window in front.
    hear(&mut notes, Told::Listening(vec!["a.b".into()]));
    let plan = notes.plan(1, None, &apps, &[]).unwrap();
    assert_eq!((plan.start, plan.comes), (None, true));
}

#[test]
fn without_open_the_newest_window_comes_forward_and_a_program_is_cleared() {
    let mut notes = Notes::default();
    came(&mut notes, note(1, "term"));
    let apps = Apps::default();
    let window = |id, used| ShellWindow { id, used, program: "term".into(), ..Default::default() };
    let plan = notes.plan(1, None, &apps, &[window(5, 2), window(6, 1)]).unwrap();
    assert_eq!((plan.raise, plan.start), (Some(5), None));
    let plan = notes.plan(1, None, &apps, &[]).unwrap();
    assert_eq!((plan.raise, plan.start), (None, None));
    assert_eq!(plan.request, Some(Request::Clear { ids: vec![1] }));
}

#[test]
fn no_more_than_32_pictures_are_held() {
    let mut notes = Notes::default();
    let picture = Some(Picture { kind: notifications::Kind::Png, bytes: 1 });
    (1..=40).for_each(|id| {
        came(&mut notes, Notification { picture, ..note(id, "a") });
    });
    let first: Vec<u64> = (1..=32).collect();
    assert_eq!(notes.wanted(&first).len(), 32);
    assert!(notes.wanted(&first).is_empty(), "each is asked for once");
    assert_eq!(notes.wanted(&[33]), [33]);
    assert_eq!(notes.pictures.len(), PICTURES_MOST);
    assert!(!notes.pictures.contains_key(&1));
}

#[test]
fn a_word_says_how_many_came_while_not_to_be_disturbed() {
    let mut notes = Notes::default();
    let now = Some(Quiet { why: Why::Person, until: None });
    let do_not_disturb = DoNotDisturb { now, ..DoNotDisturb::default() };
    hear(&mut notes, Told::Settings(Box::new(Settings { do_not_disturb, ..Settings::default() })));
    assert!(notes.quiet());
    hear(&mut notes, Told::QuietOver(4));
    assert_eq!((notes.missed(), ids(&notes).1), (4, vec![0]));
}

#[test]
fn the_system_s_go_by_their_own_names_with_an_icon_for_each() {
    let apps = Apps::default();
    let system =
        |app: &str| Notification { user: Some(ROOT), app: Some(app.into()), ..note(1, "authd") };
    let shown = |note: &Notification| {
        let Some(Icon::Set(icon)) = Notes::icon(note, &apps) else { panic!("{note:?}") };
        (Notes::sender(note, &apps), icon)
    };
    for (app, icon) in [
        ("USB", "drive-removable-media-usb"),
        ("Updates", "system-software-update"),
        ("Family", "system-users"),
        ("Battery", "battery"),
        ("Other", "dialog-information"),
    ] {
        assert_eq!(shown(&system(app)), (app.to_owned(), icon));
    }
    // windowd's, which is of the person's account.
    let screen =
        Notification { user: Some(1000), desktop: true, ..system("Pictures of the screen") };
    assert_eq!(shown(&screen), ("Pictures of the screen".to_owned(), "camera-photo"));
    let critical = Notification { urgency: Urgency::Critical, ..system("Other") };
    assert_eq!(shown(&critical).1, "dialog-warning");
    // Without a name of its own, the process it is from.
    let plain = Notification { app: None, ..system("") };
    assert_eq!(shown(&plain), ("authd".to_owned(), "dialog-information"));
    // Still in use, with the way to eject it again.
    let eject = Does::Eject("HOLIDAY".into());
    let again = Action { id: "eject".into(), label: "Eject again".into(), does: Some(eject) };
    let key = Some("eject/HOLIDAY".into());
    let busy = Notification { key: key.clone(), actions: vec![again], ..system("USB") };
    assert_eq!(shown(&busy).1, "dialog-warning");
    assert_eq!(shown(&Notification { key, ..system("USB") }).1, "drive-removable-media-usb");
}

#[test]
fn what_a_program_says_of_itself_does_not_make_it_the_system() {
    let apps = Apps::default();
    let program = Notification { user: Some(1000), app: Some("USB".into()), ..note(1, "nc") };
    assert_eq!(Notes::sender(&program, &apps), "nc (USB)");
    assert_eq!(Notes::icon(&program, &apps), None);
}

#[test]
fn removing_all_of_a_sender_leaves_the_system_s_others() {
    let mut notes = Notes::default();
    let system = |id, app: &str| Notification {
        user: Some(ROOT),
        app: Some(app.into()),
        ..note(id, "authd")
    };
    for sent in [system(1, "USB"), system(2, "Family"), system(3, "USB"), note(4, "authd")] {
        came(&mut notes, sent);
    }
    assert_eq!(notes.of_sender(&system(3, "USB")), [3, 1]);
}

#[test]
fn a_banner_wakes_the_desktop_at_its_end_and_not_before() {
    let mut notes = Notes::default();
    came(&mut notes, note(1, "a"));
    let wall: DateTime = "2026-12-24T12:00:00Z".parse().unwrap();
    notes.wake(wall);
    assert_eq!(notes.due, Some(wall.plus(SHOWN)));
    notes.held = vec![1];
    notes.wake(wall);
    assert_eq!(notes.due, None);
}
