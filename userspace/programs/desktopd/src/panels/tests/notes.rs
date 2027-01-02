// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The banners and the center, with notifyd's side of the connection stood
//! in for.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Instant;

use dukui::shell::Handed;
use notifications::{
    Action, Change, Does, Group, Heard, Kind, Notification, Picture, Progress, ROOT, Request, Show,
    Switch, Told, Urgency,
};
use sysapi::deadline::Deadline;

use super::*;
use crate::notes::NotesCommand;

pub(super) fn note(id: u64, name: &str, title: &str, body: &str) -> Notification {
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
pub(super) fn tell_on(stage: &mut Stage, number: u64, told: Told) {
    stage.app.run_unasked(NotesCommand::Heard(number, Heard { told, picture: Vec::new() }));
}

fn tell(stage: &mut Stage, told: Told) {
    tell_on(stage, 0, told);
}

pub(super) fn came(stage: &mut Stage, note: Notification) {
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
pub(super) fn linked(stage: &mut Stage) -> UnixStream {
    let (ours, theirs) = UnixStream::pair().unwrap();
    stage.app.tell_shell(ShellEvent::Notifications(Some(Handed::new(ours.into()))));
    tell_on(stage, 1, Told::Ready);
    theirs
}

/// What the desktop asks on the connection up to that all are gone, which
/// this has it ask as the last.
pub(super) fn asked(stage: &mut Stage, notifyd: &UnixStream) -> Vec<Request> {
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
    stage.app.window(2);
}

#[test]
fn a_banner_s_panel_is_there_only_while_one_shows() {
    let mut stage = Stage::new(&[]);
    assert_eq!(stage.open(), 2);
    came(&mut stage, note(1, "a", "Backup done", ""));
    assert_eq!(stage.open(), 3);
    stage.app.advance(Duration::from_secs(5));
    assert_eq!(stage.open(), 3);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_banner_grows_its_time_with_the_text() {
    let mut stage = Stage::new(&[]);
    stage.look((Scheme::Dark, 150, Direction::LeftToRight));
    came(&mut stage, note(1, "a", "Backup done", ""));
    stage.app.advance(Duration::from_secs(8));
    assert_eq!(stage.open(), 3);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 2);
}

#[test]
fn super_n_opens_the_center_and_closes_it() {
    let mut stage = Stage::new(&[]);
    center(&mut stage);
    stage.app.window(2);
    stage.app.find(Role::Label, "No new notifications");
    stage.key(ShellKeyKind::Center, 0);
    assert_eq!(stage.open(), 2);
}

#[test]
fn escape_closes_the_center() {
    let mut stage = Stage::new(&[]);
    center(&mut stage);
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_key_that_opens_the_super_menu_closes_the_center_and_the_other_way_round() {
    let mut stage = Stage::new(&[]);
    center(&mut stage);
    stage.key(ShellKeyKind::Menu, 0);
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.find(Role::SearchField, "Search");
    // Longer than one press of the bell takes.
    stage.app.advance(Duration::from_secs(1));
    center(&mut stage);
    assert_eq!(stage.open(), 3);
    stage.app.find(Role::Label, "No new notifications");
    // Neither is taken for open still.
    stage.key(ShellKeyKind::Center, 0);
    assert_eq!(stage.open(), 2);
    stage.key(ShellKeyKind::Menu, 0);
    assert_eq!(stage.open(), 3);
}

#[test]
fn the_bell_says_how_many_were_not_seen_and_opens_the_center() {
    let mut stage = Stage::new(&[]);
    drawn(&mut stage);
    stage.app.window(0);
    stage.app.click(Role::Button, "Notifications, 6 not seen");
    assert_eq!(stage.open(), 3, "the banners go");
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
fn a_notifyd_of_the_desktop_s_own_is_gone_to_and_the_window_server_not_asked() {
    let mut listener = None;
    let mut stage = Stage::made("{}", |home| {
        crate::first_time::shown(home).unwrap();
        listener = Some(UnixListener::bind(home.join("notifyd")).unwrap());
    });
    let (mut notifyd, _) = listener.unwrap().accept().unwrap();
    let panels = stage.app.windows();
    for told in [Told::Ready, Told::Notification(Box::new(note(1, "a", "Backup done", "")))] {
        writeln!(notifyd, "{}", serde_json::to_string(&told).unwrap()).unwrap();
    }
    let until = Instant::now() + Duration::from_secs(30);
    while stage.app.windows() == panels && Instant::now() < until {
        stage.app.settle();
    }
    assert_eq!(stage.app.windows(), panels + 1, "its banner");
    assert!(!stage.asked().iter().any(|asked| matches!(asked, ShellRequest::Notifications)));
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
fn a_folder_opens_in_atlas() {
    let mut stage = Stage::new(&[]);
    came(&mut stage, does("CAMERA is ready", &[("Open", Does::OpenFolder("/volumes/A".into()))]));
    center(&mut stage);
    stage.app.click(Role::Button, "Open");
    let started = stage.asked().into_iter().find_map(|request| match request {
        ShellRequest::Launch { launcher, task, folder, .. } => Some((launcher, task, folder)),
        _ => None,
    });
    let here = Some("here".to_owned());
    assert_eq!(started, Some(("atlas".to_owned(), here, Some("/volumes/A".into()))));
}

/// What volumed says, as notification `id`, when a drive is plugged in, or
/// with `app` a disc is put in.
fn ready(id: u64, app: &str) -> Notification {
    let open =
        Action { does: Some(Does::OpenFolder("/volumes/A".into())), ..action("open", "Open") };
    let note = Notification {
        key: Some("volume/A".into()),
        actions: vec![open],
        ..system(app, note(id, "", "A is ready", ""))
    };
    Notification { name: "volumed".into(), ..note }
}

/// The folders that Atlas was opened at by itself since this was last asked.
fn opened(stage: &mut Stage) -> Vec<PathBuf> {
    let started = stage.asked().into_iter().filter_map(|request| match request {
        ShellRequest::Launch { launcher, folder, how: How::Quiet, .. } if launcher == "atlas" => {
            folder
        }
        _ => None,
    });
    started.collect()
}

#[test]
fn a_drive_that_is_plugged_in_opens_or_is_left_alone_as_the_person_chose() {
    let mut stage = Stage::made("{}", |home| {
        crate::first_time::shown(home).unwrap();
        let files = r#"{"drives": {"stick": "open", "disc": "nothing"}}"#;
        fs::write(home.join(settings_file::files::PERSONAL), files).unwrap();
    });
    // Its banner is a window more.
    let panels = stage.app.windows();
    let is_told = |stage: &mut Stage| stage.app.windows() > panels;
    came(&mut stage, ready(1, "USB"));
    assert_eq!((opened(&mut stage), is_told(&mut stage)), (vec!["/volumes/A".into()], false));
    came(&mut stage, ready(2, "Disc"));
    assert_eq!((opened(&mut stage), is_told(&mut stage)), (vec![], false));
    // What somebody else calls so is told, and opens nothing.
    came(&mut stage, Notification { user: Some(1000), ..ready(3, "USB") });
    assert_eq!((opened(&mut stage), is_told(&mut stage)), (vec![], true));
    tell(&mut stage, Told::Gone(vec![3]));

    // Nothing opens behind a locked screen.
    let locked = ShellSession { front: true, locked: true, ..Default::default() };
    stage.app.tell_shell(ShellEvent::Session(locked));
    came(&mut stage, ready(4, "USB"));
    assert_eq!((opened(&mut stage), is_told(&mut stage)), (vec![], true));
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
    stage.app.window(2);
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
        assert_eq!(stage.open(), 3, "over {name}");
        // The next one, elsewhere, is not held by it once it is gone.
        stage.app.run(NotesCommand::Away(1));
        came(&mut stage, note(2, "a", "Backup done", ""));
        stage.app.settle();
        stage.app.advance(Duration::from_secs(10));
        assert_eq!(stage.open(), 2, "after {name}");
    }
}

#[test]
fn a_banner_stays_while_the_keyboard_is_anywhere_in_it() {
    let mut stage = shown(ana(1));
    stage.app.give_panel_keyboard();
    for _ in 0..4 {
        stage.app.press("Tab");
        stage.app.advance(Duration::from_secs(60));
        assert_eq!(stage.open(), 3);
    }
}

#[test]
fn a_swipe_puts_a_banner_away_and_presses_nothing() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    for by in [-200.0, 200.0] {
        tell_on(&mut stage, 1, Told::Notification(Box::new(mix(1))));
        assert_eq!(stage.open(), 3);
        stage.app.window(2);
        let press = "Music: Today's mix is ready. Yesterday you heard 12 songs.";
        let [left, top, right, bottom] =
            stage.app.find(Role::Button, press).place().unwrap().map(f64::from);
        let middle = ((left + right) / 2.0, (top + bottom) / 2.0);
        stage.app.drag_by(middle, Vector::new(by, 0.0));
        assert_eq!(stage.open(), 2, "by {by}");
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
    stage.app.window(2);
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
        stage.app.window(2);
        stage.app.expect(Role::Label, "Keep these?");
        stage.app.click(Role::Button, name);
        // Kept, it goes on without the question; else the banner goes.
        assert_eq!(stage.open(), if show == Show::Banner { 3 } else { 2 }, "{name}");
        if show == Show::Banner {
            stage.app.window(2);
            stage.app.expect_none(Role::Label, "Keep these?");
        }
        let chosen = Group::Program("music".into());
        let asked = asked(&mut stage, &notifyd);
        assert!(asked.contains(&crate::notes::choose(chosen, show)), "{name}: {asked:?}");
        let set = |a: &&Request| matches!(a, Request::Set { change: Change::Show { .. } });
        assert_eq!(asked.iter().filter(set).count(), 1);
    }
}

/// The window server gives the token that the desktop asks for at a press on a
/// notification. Returns the launcher that the desktop named.
fn gives_a_token(stage: &mut Stage) -> String {
    let asks = stage.asked();
    let [ShellRequest::OpenHere { token, launcher }] = &asks[..] else { panic!("{asks:?}") };
    let activation = "b1".to_owned();
    stage.app.tell_shell(ShellEvent::OpensFor { token: *token, pressed: true, activation });
    launcher.clone()
}

#[test]
fn an_app_hears_of_a_press_with_the_token_that_brings_its_window_in_front() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    let theme = Notification { open: Some("show".into()), ..note(3, "settings", "Hello", "") };
    tell_on(&mut stage, 1, Told::Notification(Box::new(theme)));
    stage.app.settle();
    stage.asked();
    stage.app.window(2);
    stage.app.click(Role::Button, "Settings: Hello");
    assert_eq!(gives_a_token(&mut stage), "", "its name is no proof of whose window it is");
    let press =
        Request::Press { id: 3, action: Some("show".into()), activation: Some("b1".into()) };
    assert_eq!(asked(&mut stage, &notifyd).last(), Some(&press));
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
        stage.app.window(2);
        stage.app.right_click(Role::Button, banner);
        stage.asked();
        stage.app.click(role, line);
        stage.app.settle();
        if line == "Play it" {
            gives_a_token(&mut stage);
        }
        asked(&mut stage, &notifyd)
    };
    let activation = Some("b1".into());
    let played = Request::Press { id: 2, action: Some("play".into()), activation };
    let quietly = crate::notes::choose(Group::Program("music".into()), Show::Center);
    for (role, line, request) in [
        (Role::MenuItem, "Play it", played),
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
            let from = Instant::now();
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
            stage.app.window(2);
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
            stage.app.window(2);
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
    assert_eq!(stage.open(), 3);
    stage.app.press("Escape");
    stage.app.advance(Duration::from_secs(60));
    assert_eq!(stage.open(), 2);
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
            stage.app.window(2);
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

/// The notification `id` that shows until it is answered.
fn critical(id: u64) -> Notification {
    Notification { urgency: Urgency::Critical, ..note(id, "power", "Battery almost empty", "") }
}

#[test]
fn banners_show_again_after_the_screen_with_the_open_center_went() {
    let mut stage = Stage::new(&[]);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    let (kind, phase) = (ShellKeyKind::Center, ShellKeyPhase::Pressed);
    let key = ShellKey { kind, phase, number: 0, screen: ScreenId(2) };
    stage.app.tell_shell(ShellEvent::Key(key));
    assert_eq!(stage.open(), 5);
    stage.app.set_screens(vec![screen(1)]);
    assert_eq!(stage.open(), 2);
    came(&mut stage, note(1, "a", "Backup done", ""));
    assert_eq!(stage.open(), 3);
}

#[test]
fn the_oldest_banner_gives_way_but_none_that_waits_for_an_answer_or_is_written_in() {
    let mut stage = shown(ana(1));
    stage.app.give_panel_keyboard();
    stage.app.click(Role::TextField, "Reply");
    stage.app.type_text("Yes");
    came(&mut stage, critical(2));
    (3..=6).for_each(|id| came(&mut stage, note(id, "a", &format!("Build {id}"), "")));
    stage.app.settle();
    stage.app.expect(Role::TextField, "Reply");
    stage.app.expect(Role::Button, "power: Battery almost empty");
    stage.app.expect(Role::Button, "a: Build 6");
    stage.app.expect_none(Role::Button, "a: Build 5");
}

#[test]
fn what_comes_into_the_open_center_is_seen_and_has_its_picture() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    center(&mut stage);
    let picture = Some(Picture { kind: Kind::Jpeg, bytes: 10 });
    let photo = Notification { picture, ..note(1, "photos", "Imported", "") };
    tell_on(&mut stage, 1, Told::Notification(Box::new(photo)));
    stage.app.window(0);
    stage.app.expect(Role::Button, "Notifications");
    let asked = asked(&mut stage, &notifyd);
    assert!(asked.contains(&Request::Picture { id: 1 }), "{asked:?}");
    assert_eq!(asked.iter().filter(|asked| **asked == Request::Seen).count(), 2, "{asked:?}");
}

#[test]
fn a_long_name_and_four_long_buttons_stay_on_the_card() {
    let label = |id: &str| format!("An answer of forty letters, that is all {id}");
    let long = Notification {
        app: Some("n".repeat(notifications::NAME_MAX)),
        actions: ["a", "b", "c", "d"].map(|id| action(id, &label(id))).into(),
        ..note(1, &"p".repeat(notifications::NAME_MAX), &"t".repeat(120), &"b".repeat(1000))
    };
    let mut stage = shown(long);
    let title = "t".repeat(120);
    let buttons = ["a", "b", "c", "d"].map(label);
    for name in buttons.into_iter().chain([format!("Dismiss {title}")]) {
        let [left, _, width, _] = stage.app.find(Role::Button, &name).place().unwrap();
        assert!(left >= 10 && left + width <= 290, "{name} is {width} wide at {left}");
    }
}

#[test]
fn the_reader_says_how_many_came_when_do_not_disturb_ends() {
    let mut stage = Stage::new(&[]);
    tell(&mut stage, Told::QuietOver(4));
    let words = "4 notifications came while you were not to be disturbed";
    let mut asked = stage.app.shell_asked().into_iter();
    assert!(asked.any(|(asked, _)| matches!(asked, ShellRequest::Say(said) if said == words)));
}

#[test]
fn the_banners_go_over_to_another_main_screen() {
    let mut stage = Stage::new(&[]);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    came(&mut stage, note(1, "a", "Backup done", ""));
    assert_eq!(stage.open(), 5);
    // The second is the largest one from here on.
    let mut large = screen(2);
    (large.size.width, large.size.height) = (2560, 1440);
    stage.app.set_screens(vec![screen(1), large]);
    stage.app.settle();
    assert_eq!(stage.open(), 5);
    stage.app.window(4);
    stage.app.expect(Role::Button, "a: Backup done");
    assert!(stage.app.panel_area().origin.x > 2000.0, "{:?}", stage.app.panel_area());
}

#[test]
fn banners_that_have_no_room_wait_in_the_center() {
    let mut stage = Stage::new(&[]);
    stage.app.set_screen(0, 0, 800, 600);
    stage.look((Scheme::Dark, 200, Direction::LeftToRight));
    let body = "This one is as long as a banner shows, which is four lines of the text. ".repeat(4);
    (1..=3).for_each(|id| came(&mut stage, note(id, "a", &format!("Build {id}"), &body)));
    stage.app.settle();
    stage.app.window(2);
    let shown = |stage: &mut Stage, id| {
        stage.app.find(Role::Button, &format!("Dismiss Build {id}")).place()
    };
    let [_, _, _, height] = shown(&mut stage, 3).unwrap();
    assert_eq!(height, 36, "its cross is as high as the text's size has it");
    stage.app.expect_none(Role::Button, "Dismiss Build 1");
}

#[test]
fn a_reply_that_was_sent_is_not_in_the_field_again() {
    let mut stage = Stage::new(&[]);
    came(&mut stage, ana(1));
    center(&mut stage);
    stage.app.click(Role::TextField, "Reply");
    stage.app.type_text("Yes");
    stage.app.click(Role::Button, "Send");
    stage.app.expect_none(Role::TextField, "Reply");
    came(&mut stage, ana(1));
    stage.app.settle();
    assert_eq!(stage.app.find(Role::TextField, "Reply").value(), "");
}

#[test]
fn what_is_answered_without_notifyd_is_told_to_the_next_one() {
    let mut stage = shown(ana(1));
    stage.app.run(NotesCommand::Ask(Request::Reply { id: 1, text: "Yes".into() }));
    came(&mut stage, note(2, "a", "Backup done", ""));
    stage.app.run(NotesCommand::Ask(Request::ClearAll));
    let notifyd = linked(&mut stage);
    let asked = asked(&mut stage, &notifyd);
    let waited = [Request::Reply { id: 1, text: "Yes".into() }, Request::Clear { ids: vec![2] }];
    assert!(asked.starts_with(&waited), "{asked:?}");
}

#[test]
fn the_list_of_do_not_disturb_says_until_when_and_its_schedule() {
    let mut stage = Stage::new(&[]);
    let quiet = r#"{"do_not_disturb": {"now": {"why": "person", "until": 1797082200},
        "schedule": {"days": [1, 2], "from": "22:00", "to": "07:00"}}}"#;
    tell(&mut stage, Told::Settings(serde_json::from_str(quiet).unwrap()));
    center(&mut stage);
    stage.app.run(crate::quick::QuickCommand::Unfold(Some(crate::quick::List::Quiet)));
    stage.app.expect(Role::Label, "On until 13:30");
    stage.app.expect(Role::Label, "Comes on by itself from 22:00 to 07:00 on Mon, Tue");
    stage.app.click(Role::ToggleButton, "Turn it off");
}

#[test]
fn a_time_of_the_sender_s_grows_with_the_text_too() {
    let mut stage = Stage::new(&[]);
    stage.look((Scheme::Dark, 200, Direction::LeftToRight));
    came(&mut stage, Notification { timed: true, seconds: 4, ..note(1, "a", "Backup done", "") });
    stage.app.advance(Duration::from_secs(7));
    assert_eq!(stage.open(), 3);
    stage.app.advance(Duration::from_secs(2));
    assert_eq!(stage.open(), 2);
}

#[test]
fn the_keyboard_goes_to_the_next_when_one_is_removed() {
    let mut stage = Stage::new(&[]);
    (1..=3).for_each(|id| came(&mut stage, note(id, &format!("a{id}"), "Done", "")));
    center(&mut stage);
    while !stage.app.find(Role::Button, "a3: Done").has_focus() {
        stage.app.press("Tab");
    }
    stage.app.press("Delete");
    stage.app.settle();
    assert!(stage.app.find(Role::Button, "a2: Done").has_focus());
}

#[test]
fn a_reply_that_is_begun_is_not_folded_away() {
    let mut stage = Stage::new(&[]);
    came(&mut stage, ana(1));
    center(&mut stage);
    stage.app.click(Role::TextField, "Reply");
    stage.app.type_text("Yes");
    (2..=5).for_each(|id| came(&mut stage, note(id, "mail", "Ben Ode", "Hello.")));
    stage.app.settle();
    stage.app.expect(Role::TextField, "Reply");
}

#[test]
fn the_center_says_how_many_reminders_passed_until_it_was_closed() {
    let mut stage = Stage::new(&[]);
    tell(&mut stage, Told::Missed(2));
    center(&mut stage);
    let said = "2 reminders passed while you were away";
    stage.app.expect(Role::Label, said);
    stage.app.settle();
    stage.app.snapshot("center-reminders-passed");
    stage.app.press("Escape");
    stage.app.settle();
    // Longer than one press of the bell takes.
    stage.app.advance(Duration::from_secs(1));
    center(&mut stage);
    stage.app.expect_none(Role::Label, said);
}

#[test]
fn what_an_open_center_shows_as_the_list_comes_again_is_seen() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    center(&mut stage);
    stage.app.settle();
    tell_on(&mut stage, 1, Told::Ready);
    stage.app.settle();
    assert!(asked(&mut stage, &notifyd).contains(&Request::Seen));
}

#[test]
fn do_not_disturb_from_the_search_is_asked_of_notifyd() {
    let mut stage = Stage::new(&[]);
    let notifyd = linked(&mut stage);
    stage.menu();
    stage.app.type_text("do not disturb");
    stage.app.press("Enter");
    stage.app.settle();
    let change = Change::DoNotDisturb(Switch::On);
    assert!(asked(&mut stage, &notifyd).contains(&Request::Set { change }));
}
