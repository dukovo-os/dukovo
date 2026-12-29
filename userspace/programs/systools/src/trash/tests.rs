// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::thread::JoinHandle;

use file_work::apps;
use file_work::ask::{Answer, Answered, Asked, Doing, Hello, Refusal, Row as Job, Say, Saying};
use file_work::ask::{State, VERSION};
use file_work::lines;
use file_work::plan::Moment;
use file_work::said::{Answer as Choices, Choice, Clash, Ended, Group, Left, Side, Why};

use super::*;

/// What docd hears next, and what it answers to that request.
type Turn = (Ask, Vec<Answer>);

/// A docd that hears and answers `turns`, and the connection to it.
fn played(turns: Vec<Turn>) -> (Service, JoinHandle<()>) {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let plays = std::thread::spawn(move || {
        let mut from = BufReader::new(theirs.try_clone().unwrap());
        assert_eq!(lines::read::<Hello>(&mut from).unwrap().unwrap().version, VERSION);
        lines::write(&mut theirs, &Hello { version: VERSION }).unwrap();
        // The work, which its end answers after other requests, is the first.
        for (ask, answers) in turns {
            let asked: Asked = lines::read(&mut from).unwrap().unwrap();
            assert_eq!(asked.ask, ask);
            for answer in answers {
                let id = if matches!(answer, Answer::Ended(_)) { 0 } else { asked.id };
                lines::write(&mut theirs, &Answered { id, answer }).unwrap();
            }
        }
        assert!(lines::read::<Asked>(&mut from).unwrap().is_none(), "nothing else is asked");
    });
    (Service::over(ours).unwrap(), plays)
}

#[test]
fn an_app_gives_back_all_that_it_was_handed() {
    let ask =
        |app: &str| Ask::Manage(apps::Manage::TakeBack { app: app.into(), files: Vec::new() });
    let (mut docd, plays) = played(vec![
        (ask("org.a"), vec![Answer::App(apps::Answer::Ok)]),
        (ask("org.b"), vec![Answer::Refused(Refusal::TooMany)]),
    ]);
    docd.take_back_all("org.a").unwrap();
    assert!(docd.take_back_all("org.b").is_err());
    drop(docd);
    plays.join().unwrap();
}

fn end(done: u64, stayed: u64, left: Vec<Left>) -> Answer {
    let ended = Ended {
        how: How::Done,
        done,
        of: done + stayed + left.len() as u64,
        bytes: 0,
        stayed,
        left: left.len() as u64,
        not_kept: Vec::new(),
        checked: file_work::said::Checked::No,
    };
    Answer::Ended(Box::new(End { act: None, ended, left, made: Vec::new(), went: Vec::new() }))
}

fn throws(path: &str) -> Ask {
    let items = Items { items: vec![Item::new(path)], more: false };
    Ask::Do(Work { act: Act::Trash, items, check: false, ledger: None, client: None })
}

fn row(id: u64, state: State) -> Answer {
    let doing = Doing {
        id,
        act: Act::Trash,
        count: 1,
        first: "/a".into(),
        from: None,
        to: None,
        client: None,
    };
    Answer::Row(Box::new(Job {
        doing,
        back: false,
        administrator: false,
        check: false,
        began: Moment(0, 0),
        state,
        progress: None,
        left: 0,
    }))
}

fn says(say: Saying) -> Ask {
    Ask::Say(Say { job: 7, say })
}

fn thing(at: &str, from: Option<&str>, when: &str) -> Trashed {
    Trashed {
        at: at.into(),
        from: from.map(str::to_owned),
        when: Some(when.into()),
        until: None,
        folder: false,
        size: 5,
        drive: "/".into(),
    }
}

#[test]
fn work_that_is_done_at_once_is_one_request() {
    let (mut service, plays) = played(vec![(throws("/a"), vec![end(1, 0, Vec::new())])]);
    assert_eq!(works(&mut service, Act::Trash, vec![Item::new("/a")]).unwrap(), 0);
    drop(service);
    plays.join().unwrap();
}

#[test]
fn what_was_left_out_is_an_error_and_its_row_goes_off_the_list() {
    let left = Left { path: "/a".into(), to: None, entry: None, why: Why::NoTrash };
    let (mut service, plays) = played(vec![
        (throws("/a"), vec![Answer::Job(7)]),
        (Ask::Jobs, vec![end(0, 0, vec![left])]),
        (says(Saying::Seen), vec![Answer::Ok]),
    ]);
    assert_eq!(works(&mut service, Act::Trash, vec![Item::new("/a")]).unwrap(), 1);
    drop(service);
    plays.join().unwrap();
}

#[test]
fn a_name_that_is_taken_stays_in_the_trash() {
    let side =
        |path: &str| Side { path: path.into(), folder: false, size: 1, modified: Moment(0, 0) };
    let clash = Clash { id: 1, from: side("/t/a"), to: side("/a"), trash: true };
    let answer = Choices {
        rows: Vec::new(),
        unchosen: Vec::new(),
        others: Choice::LeaveOut,
        leave_same: false,
    };
    let (mut service, plays) = played(vec![
        (throws("/a"), vec![Answer::Job(7)]),
        // Another job is none of this one's business.
        (Ask::Jobs, vec![row(6, State::Clashes(9)), row(7, State::Clashes(1))]),
        (Ask::Clashes { job: 7 }, vec![Answer::Clashes(Group { rows: vec![clash], more: false })]),
        (says(Saying::Answer(answer)), vec![Answer::Ok, end(0, 1, Vec::new())]),
    ]);
    assert_eq!(works(&mut service, Act::Trash, vec![Item::new("/a")]).unwrap(), 1);
    drop(service);
    plays.join().unwrap();
}

#[test]
fn what_holds_the_work_ends_it_unless_it_tries_again_by_itself() {
    let held = |by_itself| {
        row(7, State::Held { why: Why::ServerGone, path: "/network/a".into(), by_itself })
    };
    let (mut service, plays) = played(vec![
        (throws("/a"), vec![Answer::Job(7)]),
        (Ask::Jobs, vec![held(true), row(7, State::Running), held(false)]),
        (says(Saying::Stop), vec![Answer::Ok, end(0, 0, Vec::new())]),
    ]);
    works(&mut service, Act::Trash, vec![Item::new("/a")]).unwrap();
    drop(service);
    plays.join().unwrap();
}

#[test]
fn a_refusal_and_a_docd_that_ends_are_said() {
    let kept = Answer::Refused(Refusal::Kept("/system".into()));
    let (mut service, plays) = played(vec![(throws("/system"), vec![kept])]);
    let why = works(&mut service, Act::Trash, vec![Item::new("/system")]).unwrap_err();
    assert_eq!(why.message, "/system: the system looks after this, so nothing was done");
    drop(service);
    plays.join().unwrap();
    let (mut service, plays) = played(Vec::new());
    service.work(Ask::Empty { drive: None }).unwrap_err();
    drop(service);
    // It heard a request it was not told of.
    plays.join().unwrap_err();
}

#[test]
fn a_file_is_named_by_its_whole_path_and_a_link_is_itself() {
    let top = std::env::temp_dir().join(format!("trash-names-{}", std::process::id()));
    std::fs::create_dir_all(top.join("a/b")).unwrap();
    std::os::unix::fs::symlink("a/b", top.join("link")).unwrap();
    let top = std::fs::canonicalize(top).unwrap();
    let path = |rest: &str| top.join(rest).into_os_string();
    let text = |rest: &str| path(rest).into_string().unwrap();
    assert_eq!(whole(&path("a/b//")).unwrap(), text("a/b"));
    assert_eq!(whole(&path("a/../link/")).unwrap(), text("link"));
    assert_eq!(whole(&path("missing")).unwrap_err(), "No such file or directory");
    for no_name in ["a/.", "a/./", "a/.."] {
        whole(&path(no_name)).unwrap_err();
    }
    for no_name in ["", ".", "..", "/", "//"] {
        whole(OsStr::new(no_name)).unwrap_err();
    }
    std::fs::remove_dir_all(top).unwrap();
}

#[test]
fn a_thing_is_found_by_the_path_it_had_by_its_name_and_by_its_path_in_the_trash() {
    let mut there = vec![
        thing("/t/files/a.txt", Some("/gone/a.txt"), "2026-12-01T10:00:00"),
        thing("/t/files/a.txt.2", Some("/gone/a.txt"), "2026-12-02T10:00:00"),
        thing("/t/files/b", Some("/gone/b"), "2026-12-01T10:00:00"),
        thing("/t/files/b.2", Some("/else/b"), "2026-12-01T10:00:00"),
        thing("/t/files/c", None, ""),
    ];
    newest_first(&mut there);
    let at = |word: &str| named(&there, OsStr::new(word)).map(|thing| thing.at.as_str());
    assert_eq!(at("/gone/a.txt").unwrap(), "/t/files/a.txt.2", "the one that went last");
    assert_eq!(at("a.txt").unwrap(), "/t/files/a.txt.2");
    assert_eq!(at("/t/files/a.txt").unwrap(), "/t/files/a.txt");
    assert_eq!(at("/else/b/").unwrap(), "/t/files/b.2");
    assert_eq!(at("c").unwrap(), "/t/files/c");
    assert_eq!(at("b").unwrap_err(), "there are several, say which: /gone/b, /else/b");
    assert_eq!(at("d").unwrap_err(), "it is not in the Trash");
}

#[test]
fn a_drive_is_named_by_its_name_or_its_path() {
    assert_eq!(place("HOLIDAY"), "/volumes/HOLIDAY");
    assert_eq!(place("/volumes/HOLIDAY/"), "/volumes/HOLIDAY");
    assert_eq!(place("/"), "/");
}

#[test]
fn the_list_shows_what_the_trash_knows() {
    // The Trash and the table have times by the clocks here, in whatever zone
    // the test runs, and the document has them in UTC.
    let (went, goes) = (1_798_045_449, 1_800_637_449);
    let mut letters = thing(
        "/users/alice/.local/share/Trash/files/letters",
        Some("/users/alice/Documents/letters"),
        &util::local_time(went, "%Y-%m-%dT%H:%M:%S"),
    );
    (letters.folder, letters.until) = (true, Some(goes));
    let mut sea = thing("/volumes/HOLIDAY/.Trash-1000/files/sea.jpg", None, "");
    (sea.when, sea.size, sea.drive) = (None, 2048, "/volumes/HOLIDAY".into());
    let there = [letters, sea];
    let line = json::line(&document(&there)).unwrap();
    json::assert_golden(&line, include_str!("../../tests/json/trash-list.json"));
    let text = table(&there);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "DELETED              GOES          SIZE  WAS");
    assert_eq!(
        lines[1],
        format!(
            "{}  {}       -  /users/alice/Documents/letters/",
            util::local_time(went, "%Y-%m-%d %H:%M:%S"),
            util::local_time(goes, "%Y-%m-%d")
        )
    );
    assert_eq!(
        lines[2],
        "-                    -             2.0K  /volumes/HOLIDAY/.Trash-1000/files/sea.jpg"
    );
    assert_eq!(shown("two\nlines"), "two?lines");
}
