// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Runners that are played, each at its end of a socket.

use std::os::unix::fs::{MetadataExt, symlink};
use std::os::unix::net::UnixStream;
use std::thread;

use file_work::wire::Reader;

use super::*;
use crate::kept::tests::Folder;
use crate::who::AppKey;

const RUNNER: Conn = Conn(3);

fn app(id: &str, run: u64) -> App {
    let key = AppKey { id: id.into(), key: "k".into() };
    App { key, run, network: false, git_settings: false, in_place: true }
}

/// The runner of a run, which hears what docd says.
pub(crate) struct Played {
    stream: UnixStream,
    said: Reader,
}

impl Played {
    pub(crate) fn of(runners: &Runners, app: &App, conn: Conn) -> Played {
        let (docd, stream) = UnixStream::pair().unwrap();
        let outbox = Arc::new(Outbox::default());
        runners.begins(app, (conn, 1), Arc::clone(&outbox));
        thread::spawn(move || outbox.write_to(&docd));
        let mut played = Played { stream, said: Reader::default() };
        assert_eq!(played.hears().0, Answer::Ok, "before all that it is asked");
        played
    }

    /// The number of what it is told of the folder at `path`, which was taken
    /// back.
    pub(crate) fn is_taken_back(&mut self, path: &str) -> u64 {
        match self.hears().0 {
            Answer::TakenBack { number, path: of } if of == path => number,
            answer => panic!("{answer:?}"),
        }
    }

    fn hears(&mut self) -> (Answer, Vec<OwnedFd>) {
        loop {
            if let Some(line) = self.said.line().unwrap() {
                let Answered { id, answer } = serde_json::from_slice(line).unwrap();
                let ask::Answer::App(answer) = answer else { panic!("{answer:?}") };
                assert_eq!(id, 1, "under the request of the run's files");
                let beside = self.said.beside(answer.beside()).unwrap();
                return (answer, beside);
            }
            assert!(self.said.receive(&self.stream).unwrap(), "docd went");
        }
    }

    /// The number, the path and the folder that it is asked about.
    pub(crate) fn is_asked(&mut self, step: Step) -> (u64, String, u64) {
        let (Answer::InPlace(asked), beside) = self.hears() else { panic!("no folder") };
        assert_eq!(asked.step, step);
        let is = fs::File::from(beside.into_iter().next().unwrap()).metadata().unwrap();
        (asked.number, asked.path, is.ino())
    }
}

fn place(folder: &Folder, name: &str) -> String {
    let path = folder.0.canonicalize().unwrap().join(name);
    fs::create_dir_all(&path).unwrap();
    path.into_os_string().into_string().unwrap()
}

#[test]
fn the_runner_gets_the_very_folder_and_says_what_comes_of_it() {
    let folder = Folder::new("in-place-asks");
    let work = place(&folder, "work");
    let inode = fs::metadata(&work).unwrap().ino();
    let (runners, code) = (Runners::default(), app("org.code", 71));
    let mut runner = Played::of(&runners, &code, RUNNER);
    let asks = |step| {
        let (runners, code, work) = (runners.clone(), code.clone(), work.clone());
        thread::spawn(move || runners.does(&code, &work, step))
    };
    for (step, said) in
        [(Step::Look, Ok(())), (Step::Search, Err(NotInPlace::OtherName)), (Step::Attach, Ok(()))]
    {
        let asked = asks(step);
        let (number, path, is) = runner.is_asked(step);
        assert_eq!((path, is), (work.clone(), inode));
        // Nobody else can say it in the runner's place.
        runners.said(Conn(9), number, Err(NotInPlace::Failed));
        runners.said(RUNNER, number + 1, Err(NotInPlace::Failed));
        runners.said(RUNNER, number, said);
        assert_eq!(asked.join().unwrap(), said.map_err(Refused::InPlace));
    }
}

#[test]
fn no_folder_goes_to_a_runner_by_a_link_or_for_an_app_that_may_not() {
    let folder = Folder::new("in-place-links");
    let work = place(&folder, "team/work");
    let runners = Runners::default();
    let code = app("org.code", 71);
    let refused = |why| Err(Refused::InPlace(why));
    let look = |app: &App, path: &str| runners.does(app, path, Step::Look);
    assert_eq!(look(&code, &work), refused(NotInPlace::AtTerminal), "it has no such runner");
    let runner = Played::of(&runners, &code, RUNNER);
    let may_not = App { in_place: false, ..code.clone() };
    assert_eq!(look(&may_not, &work), Err(Refused::NotAllowed));
    let links = place(&folder, "links");
    symlink(&work, format!("{links}/work")).unwrap();
    symlink(place(&folder, "team"), format!("{links}/team")).unwrap();
    for path in ["work", "team/work"] {
        assert_eq!(look(&code, &format!("{links}/{path}")), refused(NotInPlace::Link), "{path}");
    }
    assert_eq!(look(&code, &format!("{links}/gone")), refused(NotInPlace::Moved));
    assert!(look(&code, "team/work").is_err());
    runner.stream.set_nonblocking(true).unwrap();
    let heard = Reader::default().receive(&runner.stream).unwrap_err();
    assert_eq!(heard.kind(), io::ErrorKind::WouldBlock, "the runner hears of none");
}

#[test]
fn a_folder_is_taken_back_once_every_run_of_the_app_said_so_or_ended() {
    let runners = Runners::default();
    let (one, two, other) = (app("org.code", 71), app("org.code", 72), app("org.draw", 73));
    let mut first = Played::of(&runners, &one, RUNNER);
    let mut second = Played::of(&runners, &two, Conn(4));
    let third = Played::of(&runners, &other, Conn(5));
    let back = takes_back(&runners);
    let number = first.is_taken_back("/home/work");
    second.is_taken_back("/home/work");
    runners.said(RUNNER, number, Ok(()));
    thread::sleep(Duration::from_millis(50));
    assert!(!back.is_finished(), "one of them still runs");
    runners.ended(72);
    assert!(back.join().unwrap());
    third.stream.set_nonblocking(true).unwrap();
    assert!(Reader::default().receive(&third.stream).is_err(), "another app goes on");
}

/// A runner that was slow may have put the folder into the view after all.
#[test]
fn an_app_ends_if_nobody_hears_whether_it_has_the_folder() {
    let folder = Folder::new("in-place-unheard");
    let work = place(&folder, "work");
    let (runners, code) = (Runners::default(), app("org.code", 71));
    let mut runner = Played::of(&runners, &code, RUNNER);
    for step in [Step::Search, Step::Attach] {
        let done = runners.does_within(&code, &work, step, Duration::from_millis(5));
        assert_eq!(done, Err(Refused::InPlace(NotInPlace::Failed)));
        runner.is_asked(step);
    }
    runner.is_taken_back(&work);
}

fn takes_back(runners: &Runners) -> thread::JoinHandle<bool> {
    let runners = runners.clone();
    thread::spawn(move || runners.take_back("org.code", &["/home/work".into()]))
}

/// Nobody says that a folder is taken back while an app may have it.
#[test]
fn a_folder_is_not_taken_back_from_a_run_that_did_not_end_or_that_nobody_reaches() {
    let (runners, code) = (Runners::default(), app("org.code", 71));
    let mut runner = Played::of(&runners, &code, RUNNER);
    let back = takes_back(&runners);
    let number = runner.is_taken_back("/home/work");
    runners.said(RUNNER, number, Err(NotInPlace::Failed));
    assert!(!back.join().unwrap(), "some of it runs on");
    // The runner was killed, and what it ran was not.
    drop(runner);
    let outbox = Arc::clone(&runners.table().runs[&71].outbox);
    while !outbox.is_closed() {
        outbox.put(&());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!takes_back(&runners).join().unwrap());
    runners.ended(71);
    assert!(takes_back(&runners).join().unwrap());
}

#[test]
fn a_folder_waits_for_its_turn_and_then_has_all_the_time_of_an_answer() {
    let folder = Folder::new("in-place-turns");
    let (runners, code) = (Runners::default(), app("org.code", 71));
    let mut runner = Played::of(&runners, &code, RUNNER);
    let asks = |name: &str| {
        let (runners, code, work) = (runners.clone(), code.clone(), place(&folder, name));
        thread::spawn(move || runners.does(&code, &work, Step::Search))
    };
    let first = asks("one");
    let (number, one, _) = runner.is_asked(Step::Search);
    let second = asks("two");
    let more = sysapi::poll::wait_readable(&runner.stream, Duration::from_millis(50));
    assert!(!more.unwrap(), "it has one thing to do");
    runners.said(RUNNER, number, Ok(()));
    assert_eq!(first.join().unwrap(), Ok(()));
    let (number, two, _) = runner.is_asked(Step::Search);
    assert_ne!(one, two, "one at a time");
    runners.said(RUNNER, number, Ok(()));
    assert_eq!(second.join().unwrap(), Ok(()));
}

#[test]
fn a_run_that_ends_keeps_nobody_waiting() {
    let folder = Folder::new("in-place-ends");
    let (runners, code) = (Runners::default(), app("org.code", 71));
    let work = place(&folder, "work");
    let mut runner = Played::of(&runners, &code, RUNNER);
    let asked = {
        let (runners, code) = (runners.clone(), code.clone());
        thread::spawn(move || runners.does(&code, &work, Step::Search))
    };
    runner.is_asked(Step::Search);
    runners.ended(71);
    assert_eq!(asked.join().unwrap(), Err(Refused::InPlace(NotInPlace::Failed)));
}
