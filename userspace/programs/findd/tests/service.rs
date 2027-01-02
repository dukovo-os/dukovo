// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service, as a program meets it at the socket.

#![forbid(unsafe_code)]

use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use findd::inside::Plain;
use findd::keeper::Times;
use findd::power::Places;
use findd::service::{Given, serve, socket};
use findd::shared::Shared;
use finding::ask::{Answer, Answered, Ask, Does, Done, Find, Inside, Row, Status};
use finding::client::{Asks, connect};
use finding::question::Question;
use sysapi::deadline::Quiet;

/// How long a test waits for what is to come.
const WAITS: Duration = Duration::from_secs(5);

/// A home whose files are found, with the service that finds them.
struct Trial {
    top: PathBuf,
    names_stay: Duration,
    shared: Option<Arc<Shared>>,
    starter: Option<UnixStream>,
    serves: Option<JoinHandle<()>>,
}

impl Trial {
    fn new(name: &str) -> Trial {
        let top = std::env::temp_dir().join(format!("findd-service-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        fs::create_dir_all(top.join("home")).unwrap();
        let names_stay = Times::default().names_stay;
        Trial { top, names_stay, shared: None, starter: None, serves: None }
    }

    /// Starts the service as docd does.
    fn start(&mut self) {
        let at = self.top.join("find");
        let _ = fs::remove_file(&at);
        let listener = UnixListener::bind(&at).unwrap();
        let (ours, theirs) = UnixStream::pair().unwrap();
        sysapi::net::send_with_fds(&ours, &[0], &[listener.as_fd()]).unwrap();
        self.starter = Some(ours);
        let given = Given {
            uid: sysapi::process::uid(),
            home: self.home(""),
            settings: (self.top.join("system.json"), self.top.join("person.json")),
            power: Places {
                supplies: self.top.join("supplies"),
                changes: self.top.join("changes"),
                saving: self.top.join("now.toml"),
            },
            times: Times {
                quiet: Duration::from_millis(10),
                quiet_most: Duration::from_millis(50),
                unchanged: Duration::from_millis(10),
                after_question: Duration::ZERO,
                names_stay: self.names_stay,
                rests: 0,
                ..Times::default()
            },
        };
        let index = self.top.join("index");
        let shared = Shared::new(index, given.rules(), Box::new(Plain), Box::new(Vec::new));
        let shared = Arc::new(shared);
        self.shared = Some(shared.clone());
        self.serves = Some(std::thread::spawn(move || {
            let listener = socket(&theirs).unwrap();
            serve(&listener, &theirs, &given, &shared).unwrap();
        }));
    }

    fn stop(&mut self) {
        self.starter = None;
        if let Some(serves) = self.serves.take() {
            serves.join().unwrap();
        }
    }

    fn home(&self, name: &str) -> String {
        let home = self.top.join("home");
        let path = if name.is_empty() { home } else { home.join(name) };
        path.to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.home(name);
        fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn set(&self, settings: &str) {
        fs::write(self.top.join("person.json"), settings).unwrap();
    }

    fn connect(&self) -> Client {
        let (asks, answers) = connect(&self.top.join("find")).unwrap();
        let (hears, heard) = channel();
        std::thread::spawn(move || {
            // The client goes away with its test.
            answers.flatten().try_for_each(|answered| hears.send(answered))
        });
        Client { asks, heard }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.starter = None;
        let _ = fs::remove_dir_all(&self.top);
    }
}

fn find(typed: &str, folders: Vec<String>, inside: Inside) -> Find {
    Find { question: Question::read(typed), folders, inside, hidden: false, most: 100 }
}

/// A program that asks.
struct Client {
    asks: Asks,
    heard: Receiver<Answered>,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.asks.close();
    }
}

impl Client {
    fn answer(&mut self) -> (u32, Answer) {
        let answered = self.heard.recv_timeout(WAITS).expect("an answer");
        (answered.id, answered.answer)
    }

    fn find(&mut self, typed: &str, folders: Vec<String>, inside: Inside) -> (Vec<Row>, Done) {
        self.find_all(find(typed, folders, inside))
    }

    fn find_all(&mut self, find: Find) -> (Vec<Row>, Done) {
        let asked = self.asks.ask(Ask::Find(find)).unwrap();
        let mut rows = Vec::new();
        loop {
            match self.answer() {
                (id, Answer::Found(more)) if id == asked => rows.extend(more),
                (id, Answer::Done(done)) if id == asked => return (rows, done),
                _ => {}
            }
        }
    }

    fn names(&mut self, typed: &str, inside: Inside) -> Vec<String> {
        let (rows, _) = self.find(typed, Vec::new(), inside);
        rows.iter().map(|row| row.path.rsplit('/').next().unwrap().to_owned()).collect()
    }

    /// Waits until the service says a state of which `is_so`.
    fn wait_for(&mut self, is_so: impl Fn(&Status) -> bool) -> Status {
        self.asks.ask(Ask::Status).unwrap();
        loop {
            if let (_, Answer::Status(status)) = self.answer()
                && is_so(&status)
            {
                return *status;
            }
        }
    }
}

fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < WAITS, "not {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_is_written_is_found_by_its_name_and_by_what_is_inside() {
    let mut trial = Trial::new("found");
    trial.write("documents/tax.txt", "due in april");
    trial.start();
    let mut client = trial.connect();
    let status = client.wait_for(|status| status.does == Does::Keeps);
    assert_eq!((status.read, status.unread, status.broken), (1, 0, None));
    assert_eq!(client.names("tax", Inside::No), ["tax.txt"]);
    assert_eq!(client.names("april", Inside::Index), ["tax.txt"]);
    assert_eq!(client.names("april", Inside::No), [""; 0]);

    trial.write("documents/letter.txt", "until april");
    wait_until("found", || client.names("april", Inside::Index).len() == 2);
    fs::remove_file(trial.home("documents/tax.txt")).unwrap();
    wait_until("gone", || client.names("april", Inside::Index) == ["letter.txt"]);

    let question = Question::read("april");
    let paths = vec![trial.home("documents/letter.txt"), trial.home("documents/tax.txt")];
    let asked = client.asks.ask(Ask::Lines { question, paths }).unwrap();
    // The service also says by itself what it does.
    let lines = loop {
        match client.answer() {
            (id, Answer::Lines(lines)) if id == asked => break lines,
            _ => {}
        }
    };
    let texts: Vec<_> = lines.iter().map(|line| line.as_ref().map(|line| &*line.text)).collect();
    assert_eq!(texts, [Some("until april"), None]);
}

#[test]
fn a_folder_known_by_its_names_alone_is_told_of_and_read_where_that_is_asked_for() {
    let mut trial = Trial::new("by-name");
    trial.write("site/.git/HEAD", "");
    trial.write("site/readme.txt", "april");
    trial.write("site/src/main.rs", "april");
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps);
    let (site, src) = (trial.home("site"), trial.home("site/src"));
    let (rows, done) = client.find("april", vec![site.clone(), src.clone()], Inside::Index);
    assert_eq!((rows.len(), done.by_name, done.walked), (1, vec![src.clone()], Vec::new()));
    // Names are all that is asked for here.
    for (typed, inside) in [("april", Inside::No), ("kind:text", Inside::Index)] {
        assert_eq!(client.find(typed, vec![src.clone()], inside).1.by_name, [""; 0]);
    }
    let (rows, done) = client.find("april", vec![src.clone()], Inside::All);
    assert_eq!((rows.len(), done.by_name, done.walked), (1, Vec::new(), vec![src]));

    // With no words in the index at all, the same is so of the whole home.
    trial.set(r#"{"format": 1, "search": {"inside": false}}"#);
    client.wait_for(|status| status.does == Does::Keeps && status.read == 0);
    let (rows, done) = client.find("april", Vec::new(), Inside::Index);
    assert_eq!((rows.len(), done.by_name), (0, vec![trial.home("")]));
    let (rows, done) = client.find("april", Vec::new(), Inside::All);
    assert_eq!((rows.len(), done.walked), (2, vec![trial.home("")]));
    assert_eq!(client.find("april", vec![site], Inside::All).0.len(), 2);
}

#[test]
fn a_search_in_a_link_to_a_folder_looks_through_it() {
    let mut trial = Trial::new("link");
    trial.write("documents/work/tax.txt", "april");
    std::os::unix::fs::symlink("documents/work", trial.home("work")).unwrap();
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps);
    let work = trial.home("work");
    let (rows, done) = client.find("tax", vec![work.clone()], Inside::Index);
    assert_eq!((rows.len(), done.walked), (1, vec![work]));
}

#[test]
fn files_that_were_not_read_for_words_in_quotes_are_counted() {
    let mut trial = Trial::new("unproved");
    trial.write("documents/report 0.txt", "the annual report");
    // The one with the phrase is the oldest, so it is the last to be read.
    let old = SystemTime::UNIX_EPOCH + Duration::from_hours(24);
    let file = fs::File::options().write(true).open(trial.home("documents/report 0.txt")).unwrap();
    file.set_modified(old).unwrap();
    for number in 1..600 {
        trial.write(&format!("documents/report {number}.txt"), "a report, annual or not");
    }
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps && status.read == 600);
    let (rows, done) = client.find("\"annual report\"", Vec::new(), Inside::Index);
    assert_eq!((rows.len(), done.unproved), (0, 100));
    // Past the limit, a file that has a phrase which must not be there is
    // listed all the same, and counted.
    let asked =
        Find { most: 1_000, ..find("report -\"annual report\"", Vec::new(), Inside::Index) };
    let (rows, done) = client.find_all(asked);
    assert_eq!((rows.len(), done.unproved), (600, 100));
}

#[test]
fn an_order_to_look_again_is_answered_once_it_is_carried_out() {
    let mut trial = Trial::new("order");
    trial.write("documents/tax.txt", "april");
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps);
    let mut again = |folder: Option<&str>| {
        let folder = folder.map(|folder| trial.home(folder));
        let asked = client.asks.ask(Ask::Again { folder }).unwrap();
        loop {
            match client.answer() {
                (id, Answer::Done(_)) if id == asked => return true,
                (id, Answer::Refused) if id == asked => return false,
                _ => {}
            }
        }
    };
    assert!(again(Some("documents")) && again(None));
    assert!(!again(Some("no such")));
}

#[test]
fn the_names_leave_memory_once_nobody_asked_for_a_while() {
    let mut trial = Trial::new("rests");
    trial.names_stay = Duration::from_millis(50);
    trial.write("tax.txt", "due in april");
    trial.start();
    let shared = trial.shared.clone().unwrap();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps);
    // The program stays connected, as Atlas does with its window open.
    for _ in 0..2 {
        assert_eq!(client.names("tax", Inside::No), ["tax.txt"]);
        wait_until("without the names", || !shared.has_names());
    }
}

#[test]
fn a_newer_question_ends_the_older() {
    let mut trial = Trial::new("newer");
    for at in 0..200 {
        trial.write(&format!(".hidden/{at}/tax {at}.txt"), "");
    }
    trial.start();
    let mut client = trial.connect();
    let asks = || Ask::Find(find("tax", vec![trial.home(".hidden")], Inside::No));
    let ids: Vec<u32> = (0..20).map(|_| client.asks.ask(asks()).unwrap()).collect();
    let mut done = Vec::new();
    while !done.contains(&ids[19]) {
        let (id, answer) = client.answer();
        if matches!(answer, Answer::Done(_)) {
            done.push(id);
        }
    }
    assert!(done.is_sorted() && done.len() < 20, "{done:?}");
}

#[test]
fn lines_are_said_while_a_folder_is_looked_through() {
    let mut trial = Trial::new("lines");
    trial.write("notes.txt", "one\nthe tax papers\n");
    // More than are said together, so there are pauses in which to say them.
    for at in 0..6_100 {
        trial.write(&format!(".hidden/tax {at}.txt"), "");
    }
    trial.start();
    let mut client = trial.connect();
    let (question, paths) = (Question::read("tax"), vec![trial.home("notes.txt")]);
    let hidden = vec![trial.home(".hidden")];
    client.asks.ask(Ask::Find(find("tax", hidden, Inside::No))).unwrap();
    let lines = client.asks.ask(Ask::Lines { question, paths }).unwrap();
    loop {
        match client.answer() {
            (id, Answer::Lines(said)) if id == lines => {
                assert_eq!(said[0].as_ref().unwrap().text, "the tax papers");
                break;
            }
            (_, answer) => assert!(!matches!(answer, Answer::Done(_)), "the lines come too late"),
        }
    }
}

#[test]
fn a_folder_around_the_home_is_looked_through_but_for_what_is_in_the_index() {
    let mut trial = Trial::new("around");
    trial.write("documents/tax.txt", "due in april");
    trial.write(".config/tax.conf", "april");
    fs::write(trial.top.join("tax beside.txt"), "april").unwrap();
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps);
    let top = trial.top.to_str().unwrap().to_owned();
    let mut names = |typed: &str, folder: &str, hidden: bool| {
        let find = Find { hidden, ..find(typed, vec![folder.to_owned()], Inside::Index) };
        let (rows, done) = client.find_all(find);
        assert_eq!(done.found, rows.len() as u64);
        let name = |row: &Row| row.path.rsplit('/').next().unwrap().to_owned();
        let mut names: Vec<String> = rows.iter().map(name).collect();
        names.sort();
        (names.join(", "), done.walked)
    };
    let around = || vec![top.clone()];
    assert_eq!(names("tax", &top, false), ("tax beside.txt, tax.txt".into(), around()));
    // What is inside is known of the home alone.
    assert_eq!(names("april", &top, false), ("tax.txt".into(), around()));
    let all = "tax beside.txt, tax.conf, tax.txt";
    assert_eq!(names("tax", &top, true), (all.into(), around()));
    let home = trial.home("");
    assert_eq!(names("tax", &home, true), ("tax.conf, tax.txt".into(), Vec::new()));
    // A name that nearly fits is offered once nothing was found anywhere.
    assert_eq!(names("besdie", &top, false), ("tax beside.txt".into(), around()));
}

#[test]
fn the_settings_are_followed_while_it_runs() {
    let mut trial = Trial::new("settings");
    trial.write("music/song.txt", "la");
    trial.write("notes.txt", "la");
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps && status.read == 2);
    trial.set(&format!(r#"{{"search": {{"skip": ["{}"]}}}}"#, trial.home("music")));
    // The folder that was left out is still found by its own name.
    let status = client.wait_for(|status| status.names == 3 && status.does == Does::Keeps);
    assert_eq!(status.left_out, [trial.home("music")]);
    assert_eq!(client.names("song", Inside::No), [""; 0]);

    // With no index it walks, and nothing of the index stays on the drive.
    trial.set(r#"{"search": {"files": false}}"#);
    client.wait_for(|status| status.does == Does::Nothing);
    wait_until("gone", || !trial.top.join("index").exists());
    let (rows, done) = client.find("song", Vec::new(), Inside::No);
    assert_eq!((rows.len(), done.walked), (1, vec![trial.home("")]));
}

#[test]
fn it_ends_with_the_one_who_started_it_and_goes_on_where_it_was() {
    let mut trial = Trial::new("again");
    trial.write("a.txt", "one");
    trial.start();
    let mut stays = trial.connect();
    stays.wait_for(|status| status.does == Does::Keeps && status.read == 1);
    // It does not wait for the programs that are connected.
    trial.stop();
    trial.write("b.txt", "two");
    trial.start();
    let mut client = trial.connect();
    client.wait_for(|status| status.does == Does::Keeps && status.read == 2);
    assert_eq!(client.names("two", Inside::Index), ["b.txt"]);
}

#[test]
fn the_question_that_starts_it_is_answered_with_the_index() {
    let mut trial = Trial::new("first");
    trial.write("notes.txt", "a zeppelin over the lake");
    trial.start();
    trial.connect().wait_for(|status| status.does == Does::Keeps);
    for start in 0..20 {
        trial.stop();
        trial.start();
        let found = trial.connect().names("zeppelin", Inside::Index);
        assert_eq!(found, ["notes.txt"], "after start {start}");
    }
}

#[test]
fn what_makes_no_sense_ends_the_connection_and_nothing_else() {
    let mut trial = Trial::new("sense");
    trial.write("a.txt", "one");
    trial.start();
    trial.connect().wait_for(|status| status.does == Does::Keeps);
    for said in ["{}\n", "\n", "no json at all\n", "{\"version\":999}\n"] {
        let stream = UnixStream::connect(trial.top.join("find")).unwrap();
        let mut stream = Quiet::new(stream, WAITS).unwrap();
        stream.write_all(said.as_bytes()).unwrap();
        // The service's own hello, and then its end.
        let mut heard = String::new();
        stream.read_to_string(&mut heard).unwrap();
        assert!(heard.lines().count() <= 1, "{said} is answered {heard}");
    }
    // A folder with no whole path is refused.
    let mut client = trial.connect();
    let find = |folder: &str| {
        let folders = vec![folder.to_owned()];
        Ask::Find(Find {
            question: Question::read("a"),
            folders,
            inside: Inside::No,
            hidden: false,
            most: 100,
        })
    };
    let asked = client.asks.ask(find("../a")).unwrap();
    let (id, answer) = client.answer();
    assert!(id == asked && matches!(answer, Answer::Refused), "{answer:?}");
    assert_eq!(client.names("a", Inside::No), ["a.txt"]);
}
