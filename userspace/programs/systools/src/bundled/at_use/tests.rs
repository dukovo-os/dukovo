// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::Write as _;

use super::super::grants_file;
use super::super::runs::tests::run_that_asks;
use super::*;
use crate::bundles::minisign::SecretKey;
use crate::bundles::protocol::started_line;
use crate::bundles::registry::Installed;

const UID: u32 = 1000;
const MEETING: &str = "org.lantern.meeting";
const PROCESS: u64 = 71;
const DAY: u64 = 24 * 60 * 60;

/// A run of [`MEETING`] whose manifest asks for every kind but fonts, as the
/// process [`PROCESS`], and its runner's end.
fn meeting(shared: &Shared) -> UnixStream {
    app(shared, MEETING, PROCESS)
}

fn app(shared: &Shared, id: &str, process: u64) -> UnixStream {
    app_started(shared, id, process, Started::Launched)
}

fn app_started(shared: &Shared, id: &str, process: u64, how: Started) -> UnixStream {
    let asks = [Kind::ScreenCapture, Kind::InputControl];
    let mut runner = run_that_asks(shared, UID, id, how, &asks);
    runner.write_all(started_line(process).as_bytes()).unwrap();
    runner
}

/// timed(8) says whether a server gave the time.
fn clock(is_set: bool) {
    let word = if is_set { "yes, at 10:00" } else { "no" };
    fs::write(
        format!("{}/timed", super::super::tests::state_folder()),
        format!("Synchronized: {word}\n"),
    )
    .unwrap();
}

/// A window server's end of a link, which reads what bundled says.
struct Server {
    link: Arc<Link>,
    hears: BufReader<UnixStream>,
}

impl Server {
    fn of(shared: &Shared, uid: u32) -> Server {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let link = link(shared, uid, &ours).unwrap();
        Server { link, hears: BufReader::new(theirs) }
    }

    /// The server says `ask`, and nothing is waited for.
    fn says(&self, shared: &Shared, ask: Ask) {
        self.link.hear(shared, ask);
    }

    /// What bundled said since the last look.
    fn hears(&mut self) -> Vec<Told> {
        let mut told = Vec::new();
        self.hears.get_ref().set_nonblocking(true).unwrap();
        let mut line = String::new();
        while self.hears.read_line(&mut line).is_ok_and(|read| read > 0) {
            told.push(Told::read(line.trim_end_matches('\n')).unwrap());
            line.clear();
        }
        told
    }

    /// The last state said of `kind` since the last look.
    fn last(&mut self, kind: Kind) -> Option<State> {
        self.hears().into_iter().rev().find_map(|told| match told {
            Told::State { kind: of, state, .. } if of == kind => Some(state),
            _ => None,
        })
    }
}

fn answer(kind: Kind, said: Answered) -> Ask {
    Ask::Answer { process: PROCESS, kind, said }
}

/// Where `kind` stands for the process `process` of `uid`'s, if it is an
/// app's.
fn stands(shared: &Shared, uid: u32, process: u64, kind: Kind) -> Option<State> {
    let held = runs::held(shared, uid, process)?;
    Some(stands_for(shared, uid, &held, kind))
}

fn state(shared: &Shared, kind: Kind) -> Option<State> {
    stands(shared, UID, PROCESS, kind)
}

#[test]
fn only_the_window_server_that_the_system_started_has_a_link() {
    assert!(admitted(Is::Theirs).is_ok());
    assert!(admitted(Is::Doubtful).is_err(), "a program runs windowd's file");
    assert!(admitted(Is::Another).is_err());
    // As a program of the person's that connects and says the line.
    let shared = Shared::empty();
    let (mut asks, ours) = UnixStream::pair().unwrap();
    asks.write_all(b"permissions\nanswer\t71\tscreen.capture\tallow\n").unwrap();
    assert!(super::super::serve(&shared, ours, UID).is_none());
    let mut said = String::new();
    BufReader::new(asks).read_line(&mut said).unwrap();
    assert!(said.starts_with("error"), "{said}");
    assert!(locked(&shared.links.0).is_empty());
}

#[test]
fn a_process_that_is_no_app_and_an_app_of_another_person_have_nothing() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let mut theirs = Server::of(&shared, UID + 1);
    theirs.says(&shared, Ask::Follow { process: PROCESS });
    assert_eq!(theirs.hears(), [Told::NoRun { process: PROCESS }]);
    theirs.says(&shared, answer(Kind::ScreenCapture, Answered::Allow));
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
    let mut ours = Server::of(&shared, UID);
    ours.says(&shared, Ask::Follow { process: 72 });
    assert_eq!(ours.hears(), [Told::NoRun { process: 72 }]);
    assert_eq!(stands(&shared, UID, 72, Kind::Fonts), None);
}

#[test]
fn what_the_manifest_does_not_ask_for_is_not_given_by_any_answer() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let mut server = Server::of(&shared, UID);
    server.says(&shared, Ask::Follow { process: PROCESS });
    let told = server.hears();
    let run = Told::Run { process: PROCESS, id: MEETING.into(), name: "Meeting".into() };
    assert_eq!(told[0], run);
    server.says(&shared, answer(Kind::Fonts, Answered::Allow));
    assert_eq!(server.last(Kind::Fonts), Some(State::Undeclared));
    assert!(shared.grants().0.is_empty());
}

#[test]
fn an_answer_that_the_question_did_not_have_is_none() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let server = Server::of(&shared, UID);
    server.says(&shared, answer(Kind::InputControl, Answered::Allow));
    assert_eq!(state(&shared, Kind::InputControl), Some(State::NotAsked));
}

#[test]
fn a_yes_that_lasts_is_there_for_the_next_run_and_one_for_this_run_is_not() {
    let shared = Shared::empty();
    let runner = meeting(&shared);
    let server = Server::of(&shared, UID);
    server.says(&shared, answer(Kind::ScreenCapture, Answered::Allow));
    server.says(&shared, answer(Kind::InputControl, Answered::Once));
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
    assert_eq!(state(&shared, Kind::InputControl), Some(State::GrantedOnce));
    // Another app that runs meanwhile has none of it.
    let _notes = app(&shared, "org.example.notes", 80);
    assert_eq!(stands(&shared, UID, 80, Kind::ScreenCapture), Some(State::NotAsked));
    assert_eq!(stands(&shared, UID, 80, Kind::InputControl), Some(State::NotAsked));
    drop(runner);
    assert_eq!(state(&shared, Kind::ScreenCapture), None, "it ended");
    let _runner = meeting(&shared);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
    assert_eq!(state(&shared, Kind::InputControl), Some(State::NotAsked));
}

#[test]
fn after_a_no_nothing_that_a_card_still_says_gives_it() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let server = Server::of(&shared, UID);
    for kind in [Kind::ScreenCapture, Kind::InputControl] {
        server.says(&shared, answer(kind, Answered::Never));
        server.says(&shared, answer(kind, Answered::Once));
        assert_eq!(state(&shared, kind), Some(State::Denied), "{kind:?}");
    }
}

#[test]
fn once_ends_as_the_session_locks_and_a_yes_that_lasts_and_a_no_do_not() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let _notes = app(&shared, "org.example.notes", 80);
    let mut server = Server::of(&shared, UID);
    server.says(&shared, Ask::Follow { process: PROCESS });
    server.says(&shared, answer(Kind::ScreenCapture, Answered::Once));
    server.says(
        &shared,
        Ask::Answer { process: 80, kind: Kind::ScreenCapture, said: Answered::Allow },
    );
    assert_eq!(server.last(Kind::ScreenCapture), Some(State::Granted));
    server.says(&shared, Ask::Locked);
    assert_eq!(server.last(Kind::ScreenCapture), Some(State::NotAsked), "this run is told");
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
    assert_eq!(stands(&shared, UID, 80, Kind::ScreenCapture), Some(State::Granted));
}

#[test]
fn what_is_taken_back_ends_at_once_and_the_app_runs_on() {
    let shared = Shared::empty();
    let mut runner = meeting(&shared);
    let mut server = Server::of(&shared, UID);
    server.says(&shared, Ask::Follow { process: PROCESS });
    server.says(&shared, answer(Kind::InputControl, Answered::Once));
    assert_eq!(server.last(Kind::InputControl), Some(State::GrantedOnce));
    // As `bundle revoke` does.
    let key = runs::held(&shared, UID, PROCESS).unwrap().key;
    end_here(&shared, UID, MEETING, "input.control");
    let grant = Grant {
        permission: "input.control".into(),
        said: Said::Never,
        since: now(),
        given: Vec::new(),
        asked: Vec::new(),
    };
    record(&shared, UID, MEETING, key, grant).unwrap();
    assert_eq!(server.last(Kind::InputControl), Some(State::Denied));
    runner.set_nonblocking(true).unwrap();
    let mut said = [0u8; 8];
    let none = runner.read(&mut said).unwrap_err();
    assert_eq!(none.kind(), io::ErrorKind::WouldBlock, "its runner hears nothing");
    // And `bundle grant`, which gives for good nothing of this kind.
    assert_eq!(may_ask_again(&shared, UID, MEETING, "input.control"), Ok(true));
    assert_eq!(server.last(Kind::InputControl), Some(State::NotAsked));
    assert_eq!(may_ask_again(&shared, UID, MEETING, "screen.capture"), Ok(false));
}

#[test]
fn an_app_that_runs_long_hears_what_is_taken_back_however_many_ran_since() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let mut server = Server::of(&shared, UID);
    server.says(&shared, Ask::Follow { process: PROCESS });
    server.says(&shared, answer(Kind::InputControl, Answered::Once));
    let mut over = Vec::new();
    for process in 1000..1000 + 2 * FOLLOWS_MAX as u64 {
        let short = app(&shared, "org.example.notes", process);
        server.says(&shared, Ask::Follow { process });
        drop(short);
        over.extend(server.hears().into_iter().filter(|told| matches!(told, Told::NoRun { .. })));
    }
    let follows = locked(&server.link.follows).clone();
    assert!(follows.len() <= FOLLOWS_MAX && follows.contains(&PROCESS));
    // The server hears of each that made room that it is over.
    assert_eq!(over.len(), 1 + 2 * FOLLOWS_MAX - follows.len());
    assert_eq!(over[0], Told::NoRun { process: 1000 });
    server.says(&shared, Ask::Locked);
    assert_eq!(server.last(Kind::InputControl), Some(State::NotAsked));
}

#[test]
fn another_version_and_another_publisher_s_app_of_the_name_have_none_of_an_answer() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let server = Server::of(&shared, UID);
    server.says(&shared, answer(Kind::ScreenCapture, Answered::Allow));
    let _other = app(&shared, "org.lantern.meeting@22", 90);
    assert_eq!(stands(&shared, UID, 90, Kind::ScreenCapture), Some(State::NotAsked));
    // Signed by another key, under the same ID.
    let mut held = runs::held(&shared, UID, PROCESS).unwrap();
    held.key = SecretKey::generate(&[8; 40]).unwrap().public();
    assert_eq!(stands_for(&shared, UID, &held, Kind::ScreenCapture), State::NotAsked);
}

#[test]
fn a_window_server_hears_which_apps_are_of_a_later_maker_and_only_when_that_changes() {
    let shared = Shared::empty();
    let key = |n: u8| SecretKey::generate(&[n; 40]).unwrap().public();
    let install = |uid: u32, n: u8| {
        let (id, version, list) = (MEETING.into(), "1.0".into(), "ab".repeat(32));
        let place = Place::User(uid);
        let one = Installed { place, id, version, key: key(n), list, when: u64::from(n) };
        shared.lock().record(one, None);
        makers_changed(&shared, place);
    };
    let (mut ours, mut theirs) = (Server::of(&shared, UID), Server::of(&shared, UID + 1));
    for server in [&mut ours, &mut theirs] {
        server.link.tell_makers(&shared);
        assert_eq!(server.hears(), [Told::Makers], "as the link opens");
    }
    install(UID, 1);
    assert_eq!(ours.hears(), [], "the first maker");
    install(UID + 1, 2);
    let later = Told::Maker { id: MEETING.into(), maker: 1 };
    assert_eq!(theirs.hears(), [later.clone(), Told::Makers]);
    assert_eq!(ours.hears(), []);
    makers_changed(&shared, Place::Everyone);
    assert_eq!(theirs.hears(), [], "nothing changed");
    // The ID goes to the other key for the first person too.
    shared.lock().unbind(Place::User(UID), MEETING);
    install(UID, 2);
    assert_eq!(ours.hears(), [later, Told::Makers]);
    shared.lock().unbind(Place::User(UID), MEETING);
    install(UID, 1);
    assert_eq!(ours.hears(), [Told::Makers], "the first came back");
}

#[test]
fn an_app_in_the_making_keeps_no_answer_beyond_its_run() {
    let shared = Shared::empty();
    let id = "org.lantern.meeting.dev";
    let runner = app(&shared, id, PROCESS);
    let server = Server::of(&shared, UID);
    server.says(&shared, answer(Kind::ScreenCapture, Answered::Never));
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Denied));
    drop(runner);
    let _runner = app(&shared, id, PROCESS);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
    assert!(shared.grants().0.is_empty());
}

#[test]
fn an_app_that_nobody_opened_for_ninety_days_loses_its_yes_and_keeps_its_no() {
    let shared = Shared::empty();
    clock(true);
    let _runner = app_started(&shared, MEETING, PROCESS, Started::Asked);
    let key = runs::held(&shared, UID, PROCESS).unwrap().key;
    let grant = |permission: &str, said, days| Grant {
        permission: permission.into(),
        said,
        since: now() - days * DAY,
        given: Vec::new(),
        asked: Vec::new(),
    };
    let kept = [
        ("screen.capture", Said::Allow),
        ("input.control", Said::Never),
        // What is given as an app starts has nothing to do with this.
        ("network.local", Said::Allow),
    ];
    for (permission, said) in kept {
        record(&shared, UID, MEETING, key, grant(permission, said, 91)).unwrap();
    }
    record(&shared, UID, "org.example.notes", key, grant("fonts", Said::Allow, 89)).unwrap();
    // A program that runs the app does not open it.
    opened(&shared, UID, MEETING, Started::Asked);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
    assert_eq!(state(&shared, Kind::InputControl), Some(State::Denied));
    let left = |id| shared.grants().of(UID, id, &key).len();
    assert_eq!((left(MEETING), left("org.example.notes")), (2, 1));
    // One that was opened in between keeps it.
    record(&shared, UID, MEETING, key, grant("screen.capture", Said::Allow, 91)).unwrap();
    shared.uses.change(UID, |uses| uses.opened(MEETING, now() - DAY, true));
    opened(&shared, UID, MEETING, Started::Launched);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
}

#[test]
fn an_app_that_nobody_opens_keeps_its_yes_where_the_person_wants_that() {
    let shared = Shared::empty();
    clock(true);
    let _runner = app_started(&shared, MEETING, PROCESS, Started::Asked);
    let key = runs::held(&shared, UID, PROCESS).unwrap().key;
    let grant = Grant {
        permission: "screen.capture".into(),
        said: Said::Allow,
        since: now() - 91 * DAY,
        given: Vec::new(),
        asked: Vec::new(),
    };
    set_takes_back_idle(&shared, UID, false);
    record(&shared, UID, MEETING, key, grant).unwrap();
    opened(&shared, UID, MEETING, Started::Asked);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
    assert!(fs::read_to_string(uses_file(UID)).unwrap().starts_with("keep-idle\n"));
    // Once they want it taken back, it goes at once.
    set_takes_back_idle(&shared, UID, true);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
}

/// A yes to the screen for [`MEETING`], given 91 days ago.
fn old_yes(shared: &Shared) {
    let key = runs::held(shared, UID, PROCESS).unwrap().key;
    let (permission, since) = ("screen.capture".into(), now() - 91 * DAY);
    let grant =
        Grant { permission, said: Said::Allow, since, given: Vec::new(), asked: Vec::new() };
    record(shared, UID, MEETING, key, grant).unwrap();
}

#[test]
fn an_app_that_is_open_for_months_keeps_its_yes() {
    let shared = Shared::empty();
    clock(true);
    let runner = meeting(&shared);
    old_yes(&shared);
    opened(&shared, UID, "org.example.notes", Started::Launched);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
    // And so it does once it is closed: that day counts, not the one on which
    // it was opened.
    shared.uses.change(UID, |uses| uses.opened(MEETING, now() - 91 * DAY, true));
    note_open(&shared);
    drop(runner);
    let _next = app_started(&shared, MEETING, PROCESS, Started::Asked);
    opened(&shared, UID, "org.example.notes", Started::Launched);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
}

#[test]
fn by_a_clock_that_no_server_set_nothing_is_taken_back() {
    let shared = Shared::empty();
    let _runner = app_started(&shared, MEETING, PROCESS, Started::Asked);
    old_yes(&shared);
    for is_there in [false, true] {
        if is_there {
            clock(false);
        }
        opened(&shared, UID, "org.example.notes", Started::Launched);
        assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::Granted));
    }
    clock(true);
    opened(&shared, UID, "org.example.notes", Started::Launched);
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
}

#[test]
fn an_app_whose_no_cannot_be_forgotten_may_not_ask() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let key = runs::held(&shared, UID, PROCESS).unwrap().key;
    let (permission, said) = ("input.control".into(), Said::Never);
    let grant = Grant { permission, said, since: now(), given: Vec::new(), asked: Vec::new() };
    record(&shared, UID, MEETING, key, grant).unwrap();
    // A folder that is not empty stands where the file goes.
    let file = grants_file(UID);
    fs::remove_file(&file).unwrap();
    fs::create_dir_all(format!("{file}/in-the-way")).unwrap();
    assert!(may_ask_again(&shared, UID, MEETING, "input.control").is_err());
    assert_eq!(state(&shared, Kind::InputControl), Some(State::Denied));
    fs::remove_dir_all(&file).unwrap();
    assert_eq!(may_ask_again(&shared, UID, MEETING, "input.control"), Ok(true));
    assert_eq!(state(&shared, Kind::InputControl), Some(State::NotAsked));
}

#[test]
fn a_use_is_kept_of_what_is_allowed_alone_and_goes_with_the_person() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let server = Server::of(&shared, UID);
    let used = Ask::Used { process: PROCESS, kind: Kind::ScreenCapture };
    server.says(&shared, used);
    assert!(!fs::exists(uses_file(UID)).unwrap());
    server.says(&shared, answer(Kind::ScreenCapture, Answered::Once));
    server.says(&shared, used);
    let text = fs::read_to_string(uses_file(UID)).unwrap();
    assert!(text.contains("\tscreen.capture\t"), "{text}");
    super::super::forget_person(&shared, 0, UID).unwrap();
    assert!(!fs::exists(uses_file(UID)).unwrap());
}

#[test]
fn a_link_ends_with_a_line_that_is_none_of_its_own_and_what_holds_once_with_it() {
    let shared = Shared::empty();
    let _runner = meeting(&shared);
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let opened = link(&shared, UID, &ours).unwrap();
    opened.hear(&shared, answer(Kind::InputControl, Answered::Once));
    assert_eq!(state(&shared, Kind::InputControl), Some(State::GrantedOnce));
    theirs.write_all(b"grant everything\nanswer\t71\tscreen.capture\tallow\n").unwrap();
    opened.run(&shared, ours, b"follow\t71\n".to_vec());
    assert!(locked(&shared.links.0).is_empty());
    assert_eq!(state(&shared, Kind::ScreenCapture), Some(State::NotAsked));
    // Nobody would say that the session locks.
    assert_eq!(state(&shared, Kind::InputControl), Some(State::NotAsked));
    let mut said = String::new();
    theirs.read_to_string(&mut said).unwrap();
    assert!(said.contains("\nrun\t71\t"), "{said}");
    let _kept: Vec<Server> = (0..LINKS_OF_ONE_MAX).map(|_| Server::of(&shared, UID)).collect();
    let (one_more, _) = UnixStream::pair().unwrap();
    assert!(link(&shared, UID, &one_more).is_err());
    assert!(link(&shared, UID + 1, &one_more).is_ok());
}

/// Says `ran` of each press that `server` is asked about, until its link
/// ends, and gives what it was asked.
fn answers(shared: &Shared, server: Server, ran: bool) -> Vec<Told> {
    let Server { link, mut hears } = server;
    let mut asked = Vec::new();
    let mut line = String::new();
    while hears.read_line(&mut line).is_ok_and(|read| read > 0) {
        let told = Told::read(line.trim_end_matches('\n')).unwrap();
        line.clear();
        if let Told::Press { number, .. } | Told::Did { number, .. } = &told {
            // One that was not asked changes nothing.
            link.hear(shared, Ask::Ran { number: number + 1, ran: true });
            link.hear(shared, Ask::Ran { number: *number, ran });
        }
        asked.push(told);
    }
    asked
}

fn pressed() -> Pressed {
    Pressed {
        id: "org.example.water".into(),
        page: "general".into(),
        row: "log".into(),
        command: "log.open".into(),
        serial: 31,
    }
}

#[test]
fn a_button_runs_its_command_only_where_a_window_server_of_the_person_saw_the_press() {
    let shared = Shared::empty();
    assert!(shared.links.press(UID, PROCESS, &pressed()).is_err(), "there is no desktop");
    let end = |uid| {
        let links: Vec<Arc<Link>> = locked(&shared.links.0).clone();
        for link in links.iter().filter(|link| link.uid == uid) {
            let _ = locked(&link.writer).shutdown(std::net::Shutdown::Both);
        }
        locked(&shared.links.0).retain(|link| link.uid != uid);
    };
    for (says, ran) in [([false, false], false), ([false, true], true)] {
        let servers = says.map(|ran| (Server::of(&shared, UID), ran));
        let mut other = Server::of(&shared, UID + 1);
        std::thread::scope(|scope| {
            let shared = &shared;
            let asked =
                servers.map(|(server, ran)| scope.spawn(move || answers(shared, server, ran)));
            assert_eq!(shared.links.press(UID, PROCESS, &pressed()).is_ok(), ran);
            end(UID);
            for asked in asked {
                let press = Told::Press {
                    number: 1,
                    process: PROCESS,
                    serial: 31,
                    id: pressed().id,
                    command: pressed().command,
                };
                assert_eq!(asked.join().unwrap(), [press]);
            }
        });
        assert_eq!(other.hears(), [], "another person's hears nothing");
        end(UID + 1);
    }
}

#[test]
fn a_window_server_is_asked_about_a_few_presses_at_once_and_one_that_ends_says_no() {
    let shared = Shared::empty();
    let mut server = Server::of(&shared, UID);
    let (says, said) = mpsc::channel();
    let link = Arc::clone(&server.link);
    let did = |number| Told::Did { number, process: PROCESS, serial: 31 };
    let ask = |_| link.ask(did, &says);
    let asked: Vec<Option<u64>> = (0..1000).map(ask).collect();
    assert_eq!(asked.iter().flatten().count(), PRESSES_MAX);
    assert_eq!(server.hears().len(), PRESSES_MAX);
    drop(says);
    // As its link ends, nobody waits for it any more.
    locked(&link.presses).waits.clear();
    let begun = Instant::now();
    assert!(!any_yes(&said, Duration::from_secs(60)));
    assert!(begun.elapsed() < Duration::from_secs(30));
}

#[test]
fn what_settings_does_itself_takes_a_press_that_a_window_server_of_the_person_saw() {
    let shared = Shared::empty();
    assert!(shared.links.person_did(UID, PROCESS, 31).is_err(), "there is no desktop");
    for saw in [false, true] {
        let server = Server::of(&shared, UID);
        let link = Arc::clone(&server.link);
        let mut other = Server::of(&shared, UID + 1);
        std::thread::scope(|scope| {
            let shared = &shared;
            let asked = scope.spawn(move || answers(shared, server, saw));
            assert_eq!(shared.links.person_did(UID, PROCESS, 31).is_ok(), saw);
            let _ = locked(&link.writer).shutdown(std::net::Shutdown::Both);
            assert_eq!(
                asked.join().unwrap(),
                [Told::Did { number: 1, process: PROCESS, serial: 31 }]
            );
        });
        assert_eq!(other.hears(), [], "another person's hears nothing");
        locked(&shared.links.0).clear();
    }
}

/// docd(8) asks for each reading whether the app may.
#[test]
fn a_run_may_read_git_s_settings_from_the_yes_until_it_is_taken_back() {
    let shared = Shared::empty();
    let asks = [Kind::GitSettings];
    let mut runner = run_that_asks(&shared, UID, MEETING, Started::Launched, &asks);
    runner.write_all(started_line(PROCESS).as_bytes()).unwrap();
    let may = || runs::run_of(&shared, UID, PROCESS).unwrap().git_settings;
    assert!(!may(), "not asked");
    let server = Server::of(&shared, UID);
    server.says(&shared, answer(Kind::GitSettings, Answered::Allow));
    assert!(may());
    let mut grants = shared.grants();
    let records = grants.0.get_mut(&UID).unwrap();
    records.iter_mut().for_each(|record| record.grant.said = Said::Never);
    drop(grants);
    assert!(!may(), "taken back");
}
