// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The banners and the center, with notifyd's side of the connection stood
//! in for.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;

use dukui::shell::Handed;
use notifications::{
    Action, Change, Does, Group, Heard, Kind, Notification, Picture, Progress, ROOT, Request, Show,
    Told,
};
use sysapi::deadline::Deadline;

use super::*;
use crate::notes::NotesCommand;

fn note(id: u64, name: &str, title: &str, body: &str) -> Notification {
    Notification {
        id,
        name: name.into(),
        title: title.into(),
        body: body.into(),
        seconds: 8,
        banner: true,
        ..Notification::default()
    }
}

/// Has the model hear `told` on the connection `number`, 0 for the one it
/// has not yet.
fn tell_on(stage: &mut Stage, number: u64, told: Told) {
    stage.app.run_unasked(NotesCommand::Heard(number, Heard { told, picture: Vec::new() }));
}

fn tell(stage: &mut Stage, told: Told) {
    tell_on(stage, 0, told);
}

fn came(stage: &mut Stage, note: Notification) {
    tell(stage, Told::Notification(Box::new(note)));
}

fn action(id: &str, label: &str) -> Action {
    Action { id: id.into(), label: label.into(), does: None }
}

/// `note` as the system's own `app` sends it.
fn system(app: &str, note: Notification) -> Notification {
    Notification { user: Some(ROOT), app: Some(app.into()), name: "authd".into(), ..note }
}

/// The notifications of the drawing of the center.
fn drawn(stage: &mut Stage) {
    let terminal = |id| note(id, "terminal", "Build done", "");
    (1..=4).for_each(|id| came(stage, terminal(id)));
    let family = Notification {
        time: "2026-12-12T11:48:00Z".into(),
        actions: vec![action("allow", "Allow"), action("no", "Not now")],
        ..note(5, "", "Sam asks for 30 more minutes", "Today, on this computer.")
    };
    came(stage, system("Family", family));
    let updates = Notification {
        time: "2026-12-12T12:00:00Z".into(),
        actions: vec![action("now", "Restart now"), action("tonight", "Tonight")],
        ..note(6, "", "Dukovo 1.6.1 is ready", "It installs when you restart.")
    };
    came(stage, system("Updates", updates));
}

/// The first one of an app, which asks whether to keep them, and is pressed
/// to play.
fn mix(id: u64) -> Notification {
    Notification {
        asks: true,
        actions: vec![action("play", "Play it")],
        open: Some("play".into()),
        ..note(id, "music", "Today's mix is ready", "Yesterday you heard 12 songs.")
    }
}

/// One that is replied to in its place.
fn ana(id: u64) -> Notification {
    Notification {
        reply: Some("Write a reply".into()),
        ..note(id, "mail", "Ana Silva", "Are we still on for Thursday at 6?")
    }
}

/// notifyd's side of the connection that the desktop has from here on, on
/// which it was told all that is kept: none.
fn linked(stage: &mut Stage) -> UnixStream {
    let (ours, theirs) = UnixStream::pair().unwrap();
    stage.app.tell_shell(ShellEvent::Notifications(Some(Handed::new(ours.into()))));
    tell_on(stage, 1, Told::Ready);
    theirs
}

/// What the desktop asks on the connection up to that all are gone, which
/// this has it ask as the last.
fn asked(stage: &mut Stage, notifyd: &UnixStream) -> Vec<Request> {
    stage.app.run(NotesCommand::Ask(Request::ClearAll));
    // Nothing comes after that, so what it reads ahead is nothing.
    let within = Deadline::new(notifyd, Duration::from_secs(10)).unwrap();
    let mut lines = BufReader::new(within);
    let mut asked = Vec::new();
    loop {
        let mut line = String::new();
        assert_ne!(lines.read_line(&mut line).unwrap(), 0, "{asked:?}");
        match serde_json::from_str(&line).unwrap() {
            Request::ClearAll => return asked,
            request => asked.push(request),
        }
    }
}

fn center(stage: &mut Stage) {
    stage.key(ShellKeyKind::Center, 0);
    stage.app.window(1);
}

#[test]
fn a_banner_s_panel_is_there_only_while_one_shows() {
    let mut stage = Stage::new(&[]);
    assert_eq!(stage.open(), 1);
    came(&mut stage, note(1, "a", "Backup done", ""));
    assert_eq!(stage.open(), 2);
    stage.app.advance(Duration::from_secs(5));
    assert_eq!(stage.open(), 2);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 1);
}

#[test]
fn a_banner_grows_its_time_with_the_text() {
    let mut stage = Stage::new(&[]);
    stage.look((Scheme::Dark, 150, Direction::LeftToRight));
    came(&mut stage, note(1, "a", "Backup done", ""));
    stage.app.advance(Duration::from_secs(8));
    assert_eq!(stage.open(), 2);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 1);
}

#[test]
fn super_n_opens_the_center_and_closes_it() {
    let mut stage = Stage::new(&[]);
    center(&mut stage);
    stage.app.window(1);
    stage.app.find(Role::Label, "No new notifications");
    stage.key(ShellKeyKind::Center, 0);
    assert_eq!(stage.open(), 1);
}

#[test]
fn escape_closes_the_center() {
    let mut stage = Stage::new(&[]);
    center(&mut stage);
    stage.app.press("Escape");
    assert_eq!(stage.open(), 1);
}

#[test]
fn the_bell_says_how_many_were_not_seen_and_opens_the_center() {
    let mut stage = Stage::new(&[]);
    drawn(&mut stage);
    stage.app.window(0);
    stage.app.click(Role::Button, "Notifications, 6 not seen");
    assert_eq!(stage.open(), 2, "the banners go");
    stage.app.window(0);
    stage.app.find(Role::Button, "Notifications");
}

#[test]
fn more_than_three_of_an_app_are_folded() {
    let mut stage = Stage::new(&[]);
    (1..=4).for_each(|id| came(&mut stage, note(id, "terminal", &format!("Build {id}"), "")));
    center(&mut stage);
    stage.app.expect_none(Role::Button, "Terminal: Build 1");
    stage.app.click(Role::PopupButton, "Terminal · 4");
    stage.app.settle();
    stage.app.expect(Role::Button, "Terminal: Build 1");
    stage.app.click(Role::PopupButton, "Terminal · 4");
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Terminal: Build 1");
}

#[test]
fn the_model_asks_again_after_the_connection_ends_and_follows_the_next() {
    let mut stage = Stage::new(&[]);
    let asks = |stage: &mut Stage| {
        let asked = stage.asked();
        asked.iter().filter(|a| matches!(a, ShellRequest::Notifications)).count()
    };
    assert_eq!(asks(&mut stage), 1);
    let link = |stage: &mut Stage| {
        let (ours, theirs) = UnixStream::pair().unwrap();
        stage.app.tell_shell(ShellEvent::Notifications(Some(Handed::new(ours.into()))));
        theirs
    };
    let mut theirs = link(&mut stage);
    let line = |told: &Told| format!("{}\n", serde_json::to_string(told).unwrap());
    let new = Told::Notification(Box::new(note(1, "a", "Backup done", "")));
    theirs.write_all(line(&new).as_bytes()).unwrap();
    theirs.write_all(line(&Told::Ready).as_bytes()).unwrap();
    // What is asked goes out on the connection.
    stage.app.run(NotesCommand::Ask(Request::Seen));
    let within = Deadline::new(&theirs, Duration::from_secs(10)).unwrap();
    let mut reader = BufReader::new(within);
    let mut asked = String::new();
    while !asked.contains("seen") {
        assert_ne!(reader.read_line(&mut asked).unwrap(), 0);
    }
    stage.app.tell_shell(ShellEvent::Notifications(None));
    assert_eq!(asks(&mut stage), 0);
    stage.app.advance(Duration::from_secs(1));
    assert_eq!(asks(&mut stage), 1);
    stage.app.tell_shell(ShellEvent::Notifications(None));
    stage.app.advance(Duration::from_secs(1));
    assert_eq!(asks(&mut stage), 0, "the wait doubles");
    stage.app.advance(Duration::from_secs(1));
    assert_eq!(asks(&mut stage), 1);
}

/// A notification of the system's whose buttons the desktop does.
fn does(title: &str, actions: &[(&str, Does)]) -> Notification {
    let actions = actions.iter().map(|(label, does)| Action {
        id: label.to_lowercase().replace(' ', "-"),
        label: (*label).to_owned(),
        does: Some(does.clone()),
    });
    Notification { actions: actions.collect(), ..note(1, "updated", title, "") }
}

/// The task of the launcher for updates that was asked for, and as whom.
fn update_asked(stage: &mut Stage) -> Option<(String, How)> {
    stage.asked().into_iter().find_map(|request| match request {
        ShellRequest::Launch { launcher, task, how, .. } if launcher == "updates" => {
            Some((task?, how))
        }
        _ => None,
    })
}

#[test]
fn a_folder_opens_in_a_terminal_that_starts_there() {
    let mut stage = Stage::new(&[]);
    came(&mut stage, does("CAMERA is ready", &[("Open", Does::OpenFolder("/volumes/A".into()))]));
    center(&mut stage);
    stage.app.click(Role::Button, "Open");
    let started = stage.asked().into_iter().find_map(|request| match request {
        ShellRequest::Launch { launcher, folder, .. } => Some((launcher, folder)),
        _ => None,
    });
    assert_eq!(started, Some(("terminal".to_owned(), Some("/volumes/A".into()))));
}

#[test]
fn an_update_that_restarts_asks_first_and_tonight_does_not() {
    let both = [("Restart now", Does::UpdateNow), ("Tonight", Does::UpdateTonight)];
    let mut stage = Stage::new(&[]);
    came(&mut stage, does("Dukovo 1.6.1 is ready", &both));
    center(&mut stage);
    stage.app.click(Role::Button, "Tonight");
    assert_eq!(update_asked(&mut stage), Some(("tonight".to_owned(), How::Administrator)));
    // It stays until updated says that it is done.
    stage.app.expect(Role::Button, "Restart now");
    stage.app.click(Role::Button, "Restart now");
    assert_eq!(update_asked(&mut stage), None);
    stage.app.settle();
    let last = stage.open() - 1;
    stage.app.window(last);
    stage.app.click(Role::Button, "Restart");
    assert_eq!(update_asked(&mut stage), Some(("restart".to_owned(), How::Administrator)));
}

#[test]
fn an_update_of_apps_alone_starts_at_the_press() {
    let mut stage = Stage::new(&[]);
    came(&mut stage, does("2 updates are ready", &[("Update now", Does::UpdateNow)]));
    center(&mut stage);
    stage.app.click(Role::Button, "Update now");
    assert_eq!(update_asked(&mut stage), Some(("apps".to_owned(), How::Administrator)));
}

#[test]
fn a_full_center_builds_only_the_rows_in_sight() {
    let mut stage = Stage::new(&[]);
    (1..=200).for_each(|id| came(&mut stage, note(id, &format!("app{id}"), "Done", "")));
    center(&mut stage);
    stage.app.expect(Role::Button, "app200: Done");
    stage.app.expect_none(Role::Button, "app1: Done");
}

/// Opens the banner of `note` on a desktop of its own.
fn shown(note: Notification) -> Stage {
    let mut stage = Stage::new(&[]);
    came(&mut stage, note);
    stage.app.settle();
    stage.app.window(1);
    stage
}

#[test]
fn a_banner_stays_while_the_pointer_is_anywhere_on_it() {
    for (role, name) in [
        (Role::Button, "Mail: Ana Silva. Are we still on for Thursday at 6?"),
        (Role::Button, "Dismiss Ana Silva"),
        (Role::TextField, "Reply"),
    ] {
        let mut stage = shown(ana(1));
        stage.app.hover(role, name);
        stage.app.advance(Duration::from_secs(60));
        assert_eq!(stage.open(), 2, "over {name}");
        // The next one, elsewhere, is not held by it once it is gone.
        stage.app.run(NotesCommand::Away(1));
        came(&mut stage, note(2, "a", "Backup done", ""));
        stage.app.settle();
        stage.app.advance(Duration::from_secs(10));
        assert_eq!(stage.open(), 1, "after {name}");
    }
}

#[test]
fn a_banner_stays_while_the_keyboard_is_anywhere_in_it() {
    let mut stage = shown(ana(1));
    stage.app.give_panel_keyboard();
    for _ in 0..4 {
        stage.app.press("Tab");
        stage.app.advance(Duration::from_secs(60));
        assert_eq!(stage.open(), 2);
    }
}

#[test]
fn a_swipe_puts_a_banner_away_and_presses_nothing() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    for by in [-200.0, 200.0] {
        tell_on(&mut stage, 1, Told::Notification(Box::new(mix(1))));
        assert_eq!(stage.open(), 2);
        stage.app.window(1);
        let press = "Music: Today's mix is ready. Yesterday you heard 12 songs.";
        let [left, top, right, bottom] =
            stage.app.find(Role::Button, press).place().unwrap().map(f64::from);
        let middle = ((left + right) / 2.0, (top + bottom) / 2.0);
        stage.app.drag_by(middle, Vector::new(by, 0.0));
        assert_eq!(stage.open(), 1, "by {by}");
    }
    assert_eq!(stage.launched(), []);
    let asked = asked(&mut stage, &notifyd);
    assert!(!asked.iter().any(|a| matches!(a, Request::Press { .. })), "{asked:?}");
}

#[test]
fn a_reply_is_sent_from_its_banner() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    tell_on(&mut stage, 1, Told::Notification(Box::new(ana(7))));
    stage.app.settle();
    stage.app.window(1);
    // Nothing is no reply.
    stage.app.click(Role::Button, "Send");
    stage.app.click(Role::TextField, "Reply");
    stage.app.type_text("Yes, see you there");
    stage.app.click(Role::Button, "Send");
    let replies: Vec<Request> = asked(&mut stage, &notifyd)
        .into_iter()
        .filter(|asked| matches!(asked, Request::Reply { .. }))
        .collect();
    assert_eq!(replies, [Request::Reply { id: 7, text: "Yes, see you there".into() }]);
}

#[test]
fn the_choice_of_the_first_one_is_sent_and_the_question_goes() {
    for (name, show) in [("Keep", Show::Banner), ("Quietly", Show::Center), ("Turn off", Show::Off)]
    {
        let mut stage = Stage::new(&[]);
        let notifyd = linked(&mut stage);
        tell_on(&mut stage, 1, Told::Notification(Box::new(mix(1))));
        stage.app.settle();
        stage.app.window(1);
        stage.app.expect(Role::Label, "Keep these?");
        stage.app.click(Role::Button, name);
        // Kept, it goes on without the question; else the banner goes.
        assert_eq!(stage.open(), if show == Show::Banner { 2 } else { 1 }, "{name}");
        if show == Show::Banner {
            stage.app.window(1);
            stage.app.expect_none(Role::Label, "Keep these?");
        }
        let chosen = Group::Program("music".into());
        let asked = asked(&mut stage, &notifyd);
        assert!(asked.contains(&crate::notes::choose(chosen, show)), "{name}: {asked:?}");
        let set = |a: &&Request| matches!(a, Request::Set { change: Change::Show { .. } });
        assert_eq!(asked.iter().filter(set).count(), 1);
    }
}

#[test]
fn the_menu_of_a_notification_does_what_it_says() {
    let banner = "Music: Today's mix is ready. Yesterday you heard 12 songs.";
    let open = |role, line: &str| {
        let mut stage = Stage::new(&[]);
        stage.app.set_screen(0, 0, 1280, 760);
        let notifyd = linked(&mut stage);
        for id in 1..=2 {
            tell_on(&mut stage, 1, Told::Notification(Box::new(mix(id))));
        }
        stage.app.run(NotesCommand::Away(1));
        stage.app.settle();
        stage.app.window(1);
        stage.app.right_click(Role::Button, banner);
        stage.app.click(role, line);
        stage.app.settle();
        asked(&mut stage, &notifyd)
    };
    let quietly = crate::notes::choose(Group::Program("music".into()), Show::Center);
    for (role, line, request) in [
        (Role::MenuItem, "Play it", Request::Press { id: 2, action: Some("play".into()) }),
        (Role::RadioMenuItem, "Quietly, in the center only", quietly),
        (Role::MenuItem, "Remove", Request::Clear { ids: vec![2] }),
        (Role::MenuItem, "Remove all from this app", Request::Clear { ids: vec![2, 1] }),
    ] {
        let asked = open(role, line);
        assert!(asked.contains(&request), "{line}: {asked:?}");
    }
}

#[test]
fn delete_removes_the_notification_that_the_keyboard_is_on() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    tell_on(&mut stage, 1, Told::Notification(Box::new(note(3, "a", "Backup done", ""))));
    center(&mut stage);
    stage.app.click(Role::Button, "Dismiss Backup done");
    let first = asked(&mut stage, &notifyd);
    assert!(first.contains(&Request::Clear { ids: vec![3] }), "{first:?}");
    tell_on(&mut stage, 1, Told::Notification(Box::new(note(4, "a", "Backup done", ""))));
    stage.app.settle();
    while !stage.app.find(Role::Button, "a: Backup done").has_focus() {
        stage.app.press("Tab");
    }
    stage.app.press("Delete");
    let second = asked(&mut stage, &notifyd);
    assert!(second.contains(&Request::Clear { ids: vec![4] }), "{second:?}");
}

#[test]
fn that_a_window_fills_a_screen_is_told_once_each_way_and_only_from_the_front() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    let front = |stage: &mut Stage, front| {
        stage.app.tell_shell(ShellEvent::Session(ShellSession { front, ..Default::default() }));
    };
    let told = |stage: &mut Stage| -> Vec<bool> {
        let asked = asked(stage, &notifyd).into_iter();
        asked
            .filter_map(|asked| match asked {
                Request::FullScreen { on } => Some(on),
                _ => None,
            })
            .collect()
    };
    assert_eq!(told(&mut stage), [false], "as it is at the start");
    let film = with(window(1, "photos"), state::FULLSCREEN);
    stage.windows(vec![film.clone()]);
    stage.windows(vec![window(2, "notes"), film.clone()]);
    assert_eq!(told(&mut stage), [true]);
    stage.windows(vec![]);
    assert_eq!(told(&mut stage), [false]);
    front(&mut stage, false);
    stage.windows(vec![film]);
    assert_eq!(told(&mut stage), [] as [bool; 0], "another session is in front");
    front(&mut stage, true);
    assert_eq!(told(&mut stage), [true]);
}

/// Prints how long the center takes to open with all that notifyd keeps.
/// The bound is four times what it may take, as other tests run beside this
/// one, and five times that for code that is not optimized.
#[test]
fn a_full_center_opens_within_50_ms() {
    let mut stage = Stage::new(&[]);
    for id in 1..=notifications::KEPT as u64 {
        came(&mut stage, note(id, &format!("app{id}"), "Done", "All of it was written."));
    }
    stage.app.settle();
    let took = (0..5)
        .map(|_| {
            let from = std::time::Instant::now();
            stage.key(ShellKeyKind::Center, 0);
            let took = from.elapsed();
            stage.key(ShellKeyKind::Center, 0);
            stage.app.settle();
            // The press that closed it does not open it again.
            stage.app.advance(Duration::from_secs(1));
            took
        })
        .min()
        .unwrap();
    println!("the center opened with {} in {took:?}", notifications::KEPT);
    let slower = if cfg!(debug_assertions) { 5 } else { 1 };
    assert!(took < Duration::from_millis(50) * 4 * slower, "{took:?}");
}

#[test]
fn the_banners_look_as_drawn() {
    pictures(
        "banners",
        || Stage::new(&[]),
        |stage| {
            came(stage, mix(1));
            came(stage, ana(2));
            stage.app.settle();
            stage.app.window(1);
        },
    );
}

#[test]
fn a_banner_shows_a_picture_how_far_it_is_and_how_many_more_came() {
    let picture = include_bytes!("../../../../session-screens/tests/picture.jpg");
    pictures(
        "banners-parts",
        || Stage::new(&[]),
        |stage| {
            let picture = &picture[..];
            let bytes = picture.len() as u32;
            let photo = Notification {
                picture: Some(Picture { kind: Kind::Jpeg, bytes }),
                ..note(1, "photos", "Imported from CAMERA", "")
            };
            came(stage, photo);
            let told = Told::Picture { id: 1, bytes };
            stage.app.run(NotesCommand::Want(vec![1]));
            stage
                .app
                .run_unasked(NotesCommand::Heard(0, Heard { told, picture: picture.to_vec() }));
            let copy = note(2, "terminal", "Copying to HOLIDAY", "4 of 10 files");
            came(stage, Notification { progress: Some(Progress::Percent(40)), ..copy });
            (3..=8).for_each(|id| {
                let quiet = note(id, "terminal", "Build done", "");
                came(stage, Notification { banner: false, crowded: id as u32 - 2, ..quiet });
            });
            tell(stage, Told::QuietOver(4));
            stage.app.settle();
            stage.app.window(1);
            stage.app.expect(Role::Label, "and 6 more");
        },
    );
}

#[test]
fn a_banner_stays_where_it_is_as_long_as_its_menu_is_open() {
    let mut stage = shown(note(1, "a", "Backup done", ""));
    let before = stage.app.panel_area();
    stage.app.right_click(Role::Button, "a: Backup done");
    stage.app.hover(Role::MenuItem, "Remove");
    assert_eq!(stage.app.panel_area(), before);
    stage.app.advance(Duration::from_secs(60));
    assert_eq!(stage.open(), 2);
    stage.app.press("Escape");
    stage.app.advance(Duration::from_secs(60));
    assert_eq!(stage.open(), 1);
}

#[test]
fn the_menu_of_a_notification_looks_as_drawn() {
    pictures(
        "menu-note",
        || Stage::new(&[]),
        |stage| {
            stage.app.set_screen(0, 0, 1280, 760);
            came(stage, Notification { asks: false, ..mix(1) });
            stage.app.settle();
            stage.app.window(1);
            let banner = "Music: Today's mix is ready. Yesterday you heard 12 songs.";
            stage.app.right_click(Role::Button, banner);
        },
    );
}

#[test]
fn the_center_looks_as_drawn() {
    pictures(
        "center",
        || super::quick::accepting().0,
        |stage| {
            drawn(stage);
            center(stage);
            stage.app.settle();
        },
    );
}

#[test]
fn the_empty_center_looks_as_drawn() {
    pictures("center-empty", || Stage::new(&[]), center);
}
