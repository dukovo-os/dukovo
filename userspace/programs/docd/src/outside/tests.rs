// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd as programs know it, with an authd(8) that is played, jobs on
//! threads, and real files.

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use accounts::request::{Answer as Said, Request};
use file_inside::words;
use file_job::system::System;
use file_work::allow::{Asked as AskedOfAuthd, Refused, Told};
use file_work::apps::{self, Manage, Offer, Offered};
use file_work::ask::{
    Answer, Answered, Ask, Asked, End, Hello, Items, Refusal, Say, Saying, Trashed, VERSION, Work,
};
use file_work::plan::{Act, Item, Moment, Person, Plan};
use file_work::said::{Group, How, Why};
use file_work::versions::{Draft, Drafted, Kept};
use file_work::wire::{self, Reader};
use file_work::{inside, join, lines};
use sysapi::net;
use sysapi::poll::wait_readable;

use super::{Apps, CONNS_MAX, Given, Outside};
use crate::authd::Authd;
use crate::bundled::Bundled;
use crate::looks::Looks;
use crate::looks::kept;
use crate::looks::tests::{plain, played};
use crate::process::Process;
use crate::trash::Trash;
use crate::versions::{self, Versions};
use crate::who::{App, AppKey};

/// How long nothing comes before nothing more does.
const QUIET: Duration = crate::watches::REST.saturating_mul(4);

/// What the played authd is told to do.
enum Tell {
    End,
    /// To close all it has and listen again, as after a crash.
    Restart,
}

/// docd, with a home and an authd of its own.
struct Computer {
    folder: PathBuf,
    docd: Option<JoinHandle<io::Result<()>>>,
    authd: Sender<Tell>,
    /// Whether an administrator allows what is asked for next.
    allows: Sender<bool>,
}

impl Computer {
    fn new(name: &str) -> Computer {
        let folder = std::env::temp_dir().join(format!("docd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("home")).unwrap();
        let folder = folder.canonicalize().unwrap();
        fs::write(folder.join("clock"), "Synchronized: yes, at 10:00\n").unwrap();
        let (authd, tells) = channel();
        let (allows, allowed) = channel();
        let socket = UnixListener::bind(folder.join("authd")).unwrap();
        let at = folder.clone();
        thread::spawn(move || play_authd(&at, socket, &tells, &allowed));
        let mut computer = Computer { folder, docd: None, authd, allows };
        computer.start();
        computer
    }

    fn start(&mut self) {
        let home = self.home("");
        let person =
            Person { uid: sysapi::process::uid(), home: home.trim_end_matches('/').into() };
        let state = self.folder.join("state");
        let given = Given {
            person: person.clone(),
            trash: Trash {
                person,
                known: state.join("trash.json"),
                settings: (self.folder.join("none"), self.folder.join("none")),
                clock: self.folder.join("clock"),
                turn: Arc::default(),
            },
            state,
            authd: Authd::at(&self.folder.join("authd")),
            start: Box::new(job_on_a_thread),
            looks: Looks::new(
                played(|question| match question.ask {
                    words::Ask::Picture { side } => vec![plain(side)],
                    _ => vec![],
                }),
                kept::Kept::new(self.folder.join("kept")),
                (self.folder.join("none"), self.folder.join("none")),
                self.folder.join("none"),
            ),
            peer: |stream| Ok((7, net::peer_user(stream)?)),
            apps: Apps { keep: |_| Ok(()), name: Box::new(|_| Ok(Some(app()))) },
            bundled: Arc::new(Bundled::by(|| Err(io::ErrorKind::NotFound.into()))),
            desktop: (self.folder.join("none"), self.folder.join("none")),
            finds: |_| Err(io::ErrorKind::NotFound.into()),
            versions: Versions::new(versions::tests::given(&self.folder)),
        };
        self.docd = Some(thread::spawn(|| Outside::new(given)?.serve()));
    }

    fn home(&self, name: &str) -> String {
        join(self.folder.join("home").to_str().unwrap(), name)
    }

    fn connect(&self) -> Program {
        let mut program = self.connect_only();
        program.write(&Hello { version: VERSION });
        let hello: Hello = lines::read(&mut program.from).unwrap().unwrap();
        assert_eq!(hello.version, VERSION);
        program
    }

    fn connect_only(&self) -> Program {
        self.connect_to("files")
    }

    /// Connects as the app does.
    fn connect_app(&self) -> Program {
        let mut program = self.connect_to("apps");
        program.write(&Hello { version: VERSION });
        let _: Hello = lines::read(&mut program.from).unwrap().unwrap();
        program
    }

    fn connect_to(&self, socket: &str) -> Program {
        let until = Instant::now() + Duration::from_secs(10);
        let to = loop {
            match UnixStream::connect(self.folder.join(socket)) {
                Ok(stream) => break stream,
                Err(why) if Instant::now() > until => panic!("{why}"),
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        };
        Program { from: BufReader::new(to.try_clone().unwrap()), to, id: 0 }
    }

    fn ends(&mut self) {
        // Whoever connects from now on waits for the next docd.
        for socket in ["files", "apps"] {
            fs::remove_file(self.folder.join(socket)).unwrap();
        }
        self.authd.send(Tell::End).unwrap();
        self.docd.take().unwrap().join().unwrap().unwrap();
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The app that connects by the socket for apps.
fn app() -> App {
    App { key: AppKey { id: "org.one".into(), key: "0a".into() }, run: 71, network: false }
}

fn job_on_a_thread() -> io::Result<Process> {
    let (plan, words) = io::pipe()?;
    let (reports, to) = io::pipe()?;
    thread::spawn(move || {
        // One that is never given a plan has none to read.
        let _ = file_job::start::run(&System, Box::new(BufReader::new(plan)), None, to);
    });
    Ok(Process { words: Box::new(words), reports: Box::new(reports), child: None })
}

/// authd as far as docd knows it. An administrator's job runs as the one
/// who runs the test.
fn play_authd(
    folder: &std::path::Path,
    mut socket: UnixListener,
    tells: &Receiver<Tell>,
    allows: &Receiver<bool>,
) {
    let mut serves: Option<UnixStream> = None;
    loop {
        socket.set_nonblocking(true).unwrap();
        let Ok((mut stream, _)) = socket.accept() else {
            match tells.recv_timeout(Duration::from_millis(2)) {
                Ok(Tell::End) => {
                    let line = serde_json::to_string(&Told::End).unwrap() + "\n";
                    serves.take().unwrap().write_all(line.as_bytes()).unwrap();
                }
                Ok(Tell::Restart) => {
                    serves = None;
                    fs::remove_file(folder.join("authd")).unwrap();
                    socket = UnixListener::bind(folder.join("authd")).unwrap();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
            continue;
        };
        let (mut bytes, mut given) = (vec![0; 64 << 10], Vec::new());
        stream.set_nonblocking(false).unwrap();
        let len = net::receive_with_fds(&stream, &mut bytes, &mut given, 3).unwrap();
        let Ok(Request::Files { ref asked, .. }) = Request::decode(&bytes[..len]) else { panic!() };
        match serde_json::from_str(asked).unwrap() {
            AskedOfAuthd::Serve => {
                let listeners = ["files", "apps", "find"].map(|name| {
                    let _ = fs::remove_file(folder.join(name));
                    UnixListener::bind(folder.join(name)).unwrap()
                });
                net::send_with_fds(&stream, b"ok\n", &listeners.each_ref().map(AsFd::as_fd))
                    .unwrap();
                serves = Some(stream);
            }
            AskedOfAuthd::Running(_) => stream.write_all(b"ok\n").unwrap(),
            AskedOfAuthd::Shared(news) => panic!("nothing is shared here: {news:?}"),
            AskedOfAuthd::Bundled => panic!("no app is asked about here"),
            AskedOfAuthd::Write { .. } => panic!("no app has a file here"),
            AskedOfAuthd::Allow { program } => {
                assert_eq!(program, 7);
                let [plan, reports, words]: [OwnedFd; 3] = given.try_into().unwrap();
                if !allows.recv_timeout(Duration::from_secs(5)).unwrap() {
                    let no = Said::Refused(Refused::NotAdministrator.write()).encode();
                    stream.write_all(no.as_bytes()).unwrap();
                    continue;
                }
                let mut plan = BufReader::new(File::from(plan));
                let first: Plan = lines::read(&mut plan).unwrap().unwrap();
                let mut rest = Vec::new();
                plan.read_to_end(&mut rest).unwrap();
                let mut checked = Vec::new();
                let as_of = Some(Moment(i64::MAX / 2, 0));
                lines::write(&mut checked, &Plan { as_of, ..first }).unwrap();
                checked.extend(rest);
                stream.write_all(b"ok\n").unwrap();
                thread::spawn(move || {
                    let words = Box::new(BufReader::new(File::from(words)));
                    let plan = Box::new(io::Cursor::new(checked));
                    file_job::start::run(&System, plan, Some(words), File::from(reports)).unwrap();
                });
            }
        }
    }
}

/// A program that asks.
struct Program {
    to: UnixStream,
    from: BufReader<UnixStream>,
    id: u32,
}

impl Program {
    fn write(&mut self, said: &impl serde::Serialize) {
        lines::write(&mut self.to, said).unwrap();
    }

    fn asks(&mut self, ask: Ask) -> u32 {
        self.id += 1;
        self.write(&Asked { id: self.id, ask });
        self.id
    }

    fn hears(&mut self) -> Answered {
        lines::read(&mut self.from).unwrap().expect("docd let the program go")
    }

    /// The next answer to a request that is over by it.
    fn end(&mut self, id: u32) -> Answer {
        loop {
            match self.hears() {
                Answered { id: of, answer: answer @ (Answer::Ended(_) | Answer::Refused(_)) }
                    if of == id =>
                {
                    return answer;
                }
                _ => {}
            }
        }
    }

    fn does(&mut self, act: Act, items: Vec<Item>) -> End {
        let items = Items { items, more: false };
        self.done(Ask::Do(Work { act, items, check: false, ledger: None, client: None }))
    }

    fn done(&mut self, ask: Ask) -> End {
        let id = self.asks(ask);
        match self.end(id) {
            Answer::Ended(end) => *end,
            other => panic!("{other:?}"),
        }
    }

    fn trash(&mut self) -> Vec<Trashed> {
        let id = self.asks(Ask::Trash);
        let mut all = Vec::new();
        loop {
            let Answered { id: of, answer: Answer::Trashed(Group { rows, more }) } = self.hears()
            else {
                continue;
            };
            assert_eq!(of, id);
            all.extend(rows);
            if !more {
                return all;
            }
        }
    }
}

#[test]
fn work_is_done_undone_and_done_again() {
    let mut computer = Computer::new("work");
    let (a, b) = (computer.home("a"), computer.home("b"));
    fs::create_dir(&a).unwrap();
    fs::write(join(&a, "x"), "text").unwrap();
    let mut program = computer.connect();
    let end = program.does(Act::Copy, vec![Item::going(&*a, &*b)]);
    assert_eq!((end.ended.how, end.ended.left, &end.made), (How::Done, 0, &vec![b.clone()]));
    assert_eq!(fs::read(join(&b, "x")).unwrap(), b"text");

    // Another window takes it back, and does it again.
    let mut other = computer.connect();
    let act = end.act.unwrap();
    assert_eq!(other.done(Ask::Undo { act }).ended.left, 0);
    assert!(!fs::exists(&b).unwrap());
    let trashed = other.trash();
    assert_eq!(trashed.len(), 1);
    assert_eq!((trashed[0].from.as_deref(), trashed[0].folder), (Some(&*b), true));
    assert_eq!(program.done(Ask::Redo { act }).made, vec![b.clone()]);
    assert!(fs::exists(join(&b, "x")).unwrap());

    // A new folder takes the next free name.
    let new = Item { free: true, ..Item::going("", &*b) };
    let end = program.does(Act::MakeFolder, vec![new]);
    assert_eq!(end.made, [computer.home("b (2)")]);

    // What is in the Trash comes back, or goes for good.
    program.does(Act::Trash, vec![Item::new(&*a), Item::new(&*b)]);
    let at = program.trash().into_iter().find(|trashed| trashed.from.as_ref() == Some(&a));
    program.does(Act::PutBack, vec![Item::new(at.unwrap().at)]);
    assert!(fs::exists(join(&a, "x")).unwrap());
    assert_eq!(program.done(Ask::Empty { drive: None }).ended.left, 0);
    assert_eq!(program.trash(), []);
    computer.ends();
}

#[test]
fn a_program_sees_what_is_in_a_file() {
    let computer = Computer::new("inside");
    fs::write(computer.home("a"), "a").unwrap();
    let mut program = computer.connect_only();
    program.write(&Hello { version: VERSION });
    let ask = |file| inside::Ask::Picture { file, side: 64, large: false };
    program.asks(Ask::Inside(ask(computer.home("a"))));
    program.asks(Ask::Inside(ask("a".into())));
    program.asks(Ask::Jobs);
    let mut reader = Reader::default();
    let mut answers: Vec<Answered> = Vec::new();
    let mut hears_hello = false;
    let mut beside = Vec::new();
    while answers.len() < 3 {
        let Some(line) = reader.line().unwrap() else {
            assert!(reader.receive(&program.to).unwrap());
            continue;
        };
        if hears_hello {
            answers.push(serde_json::from_slice(line).unwrap());
            let count = answers.last().unwrap().answer.beside();
            beside.append(&mut reader.beside(count).unwrap());
        }
        hears_hello = true;
    }
    // It holds nothing else up, so the order is any.
    answers.sort_by_key(|answered| answered.id);
    let picture = inside::Picture { width: 64, height: 32, frames: vec![] };
    let bytes = picture.bytes().unwrap() as u64;
    assert_eq!(answers[0].answer, Answer::Inside(inside::Answer::Picture(picture)));
    assert_eq!(answers[1].answer, Answer::Refused(Refusal::Words));
    assert_eq!(beside.len(), 1);
    assert_eq!(File::from(beside.remove(0)).metadata().unwrap().len(), bytes);
}

#[test]
fn an_administrator_is_asked_through_authd() {
    let mut computer = Computer::new("allow");
    let a = computer.home("a");
    let mut program = computer.connect();
    // Nobody may delete what is not there, and as good as that is a file in
    // a folder of somebody else's to one who tests as root.
    let id = program.asks(Ask::Do(Work {
        act: Act::Delete,
        items: Items { items: vec![Item::new(&*a)], more: false },
        check: false,
        ledger: None,
        client: None,
    }));
    let Answered { answer: Answer::Job(job), .. } = program.hears() else { panic!() };
    let Answer::Ended(end) = program.end(id) else { panic!() };
    assert_eq!(end.ended.left, 1);
    fs::write(&a, "it came").unwrap();
    let again = Ask::Say(Say { job, say: Saying::Again { administrator: true } });
    computer.allows.send(false).unwrap();
    let id = program.asks(again.clone());
    let refused = Answer::Refused(Refusal::NotAllowed(Refused::NotAdministrator));
    assert_eq!(program.end(id), refused);
    assert!(fs::exists(&a).unwrap());
    computer.allows.send(true).unwrap();
    assert_eq!(program.done(again).ended.left, 0);
    assert!(!fs::exists(&a).unwrap());
    computer.ends();
}

#[test]
fn docd_serves_on_when_authd_is_started_again() {
    let mut computer = Computer::new("again");
    let mut program = computer.connect();
    let end = program.does(Act::MakeFile, vec![Item::going("", computer.home("a"))]);
    fs::remove_file(computer.folder.join("files")).unwrap();
    computer.authd.send(Tell::Restart).unwrap();
    // The one that is connected stays so, and the history is the same.
    let mut other = computer.connect();
    assert_eq!(other.done(Ask::Undo { act: end.act.unwrap() }).ended.left, 0);
    program.done(Ask::Redo { act: end.act.unwrap() });
    computer.ends();
}

#[test]
fn a_large_job_is_offered_again_after_a_sign_out() {
    let mut computer = Computer::new("sign-out");
    let (a, b) = (computer.home("a"), computer.home("b"));
    fs::create_dir(&a).unwrap();
    let large = File::create(join(&a, "large")).unwrap();
    large.set_len(1 << 30).unwrap();
    // Not a hole at every place, so that there is something to copy.
    std::os::unix::fs::FileExt::write_all_at(&large, b"end", (1 << 30) - 3).unwrap();
    let mut program = computer.connect();
    let work = Work {
        act: Act::Copy,
        items: Items { items: vec![Item::going(&*a, &*b)], more: false },
        check: true,
        ledger: None,
        client: None,
    };
    let jobs = program.asks(Ask::Jobs);
    program.asks(Ask::Do(work));
    // Else the end may be heard before the work is asked for.
    let asked = Instant::now();
    while !fs::exists(&b).unwrap() {
        assert!(
            asked.elapsed() < Duration::from_secs(60),
            "the copy did not begin; is there 1 GiB free for it?"
        );
        thread::sleep(Duration::from_millis(1));
    }
    computer.ends();
    assert!(fs::metadata(join(&b, "large")).is_err(), "it was done too soon for this test");

    computer.start();
    let mut program = computer.connect();
    assert_eq!(program.asks(Ask::Jobs), jobs);
    let Answered { answer: Answer::Jobs(Group { rows, .. }), .. } = program.hears() else {
        panic!()
    };
    assert_eq!(rows.len(), 1, "{rows:?}");
    let job = rows[0].doing.id;
    program.asks(Ask::Say(Say { job, say: Saying::Go }));
    loop {
        if program.hears().answer == Answer::NoRow(job) {
            break;
        }
    }
    assert_eq!(fs::metadata(join(&b, "large")).unwrap().len(), 1 << 30);
    computer.ends();
}

#[test]
fn a_program_that_says_no_more_hears_what_it_asked_for() {
    const ASKED: u32 = 10_000;
    let mut computer = Computer::new("last-words");
    let mut program = computer.connect();
    // The answers are more than a socket holds, so that most of them still
    // wait when docd hears that nothing more comes.
    let mut to = io::BufWriter::new(program.to.try_clone().unwrap());
    for id in 1..=ASKED {
        lines::write(&mut to, &Asked { id, ask: Ask::Undo { act: 0 } }).unwrap();
    }
    to.flush().unwrap();
    program.to.shutdown(Shutdown::Write).unwrap();
    for id in 1..=ASKED {
        assert_eq!(program.hears().id, id);
    }
    assert!(lines::read::<Answered>(&mut program.from).unwrap().is_none());
    computer.ends();
}

#[test]
fn whoever_asks_too_much_harms_nobody_else() {
    let mut computer = Computer::new("flood");
    let mut good = computer.connect();

    // A program that says anything is let go, one that says half a line
    // waits, and one that reads nothing is let go.
    let mut noise = computer.connect_only();
    let _ = noise.to.write_all(&b"\xff\0{]\n".repeat(1_000));
    let _ = noise.to.shutdown(Shutdown::Write);
    let mut said = Vec::new();
    let _ = noise.from.read_to_end(&mut said);
    assert_eq!(said.iter().filter(|byte| **byte == b'\n').count(), 3);
    let mut half = computer.connect();
    half.to.write_all(b"{\"id\":").unwrap();
    let mut deaf = computer.connect();
    let to = deaf.to.try_clone().unwrap();
    let floods = thread::spawn(move || {
        let mut to = io::BufWriter::new(to);
        let mut asked = 0;
        // Each has the largest answer that so short a line gives.
        while lines::write(&mut to, &Asked { id: asked, ask: Ask::Undo { act: 0 } }).is_ok() {
            asked += 1;
        }
        asked
    });

    // More programs than there are places find them taken.
    let many: Vec<Program> = (0..CONNS_MAX).map(|_| computer.connect_only()).collect();

    let began = Instant::now();
    let mut asked = 0;
    // A machine with little else to do answers some thousand in the second, and
    // one with far more work than processors still some tens, if not in the
    // first.
    while began.elapsed() < Duration::from_secs(1) || asked <= 20 {
        assert!(began.elapsed() < Duration::from_secs(20), "{asked}");
        let id = good.asks(Ask::Back);
        assert!(matches!(good.hears().answer, Answer::Back(_)));
        good.write(&Asked { id, ask: Ask::Close });
        asked += 2;
    }
    eprintln!("{asked} requests in {:?}, one after the other, beside a flood", began.elapsed());
    good.does(Act::MakeFolder, vec![Item::going("", computer.home("a"))]);

    drop(many);
    let asked = floods.join().unwrap();
    eprintln!("the flood had {asked}");
    let mut rest = Vec::new();
    let _ = deaf.from.read_to_end(&mut rest);
    drop(half);
    computer.ends();
}

impl Program {
    /// What an app asks, or any program as one.
    fn app(&mut self, ask: apps::Ask) -> apps::Answer {
        match self.asks_with(Ask::App(ask), &[]).0 {
            Answer::App(answer) => answer,
            other => panic!("{other:?}"),
        }
    }

    /// Follows `file`, and gives the number of the request.
    fn follows(&mut self, file: &str) -> u32 {
        let id = self.asks(Ask::App(apps::Ask::Watch { file: file.into() }));
        assert_eq!(self.news(), [(id, apps::Answer::Ok)]);
        id
    }

    /// What it hears, which is something, until nothing more comes: each
    /// answer to a request once.
    fn news(&mut self) -> Vec<(u32, apps::Answer)> {
        let mut news = Vec::new();
        // A machine with much else to do takes its time for the first.
        let mut wait = Duration::from_secs(20);
        while self.hears_within(wait) {
            let Some(Answered { id, answer }) = lines::read(&mut self.from).unwrap() else { break };
            let Answer::App(answer) = answer else { panic!("{answer:?}") };
            if !news.contains(&(id, answer.clone())) {
                news.push((id, answer));
            }
            wait = QUIET;
        }
        news
    }

    /// Whether something comes within `wait`.
    fn hears_within(&self, wait: Duration) -> bool {
        !self.from.buffer().is_empty() || wait_readable(&self.to, wait).unwrap()
    }

    /// Asks with a descriptor beside the line, and gives the answer, with
    /// the descriptors beside it.
    fn asks_with(&mut self, ask: Ask, beside: &[OwnedFd]) -> (Answer, Vec<OwnedFd>) {
        self.id += 1;
        let mut line = Vec::new();
        lines::write(&mut line, &Asked { id: self.id, ask }).unwrap();
        let beside: Vec<_> = beside.iter().map(AsFd::as_fd).collect();
        wire::send(&self.to, &line, &beside).unwrap();
        let mut reader = Reader::default();
        loop {
            if let Some(line) = reader.line().unwrap() {
                let answered: Answered = serde_json::from_slice(line).unwrap();
                assert_eq!(answered.id, self.id);
                let count = match &answered.answer {
                    Answer::App(answer) => answer.beside(),
                    _ => 0,
                };
                return (answered.answer, reader.beside(count).unwrap());
            }
            assert!(reader.receive(&self.to).unwrap(), "docd let the program go");
        }
    }
}

#[test]
fn a_file_goes_from_one_program_into_the_hands_of_another_and_is_theirs_the_next_time() {
    let mut computer = Computer::new("hands");
    fs::write(computer.home("a.txt"), "text").unwrap();
    let (mut person, mut one) = (computer.connect(), computer.connect_app());
    let offered =
        |offered: Vec<Offered>| Ask::App(apps::Ask::Offer(Offer { files: offered, change: true }));
    let made = File::open(computer.home("a.txt")).unwrap();
    let files = vec![Offered::Made("copy.txt".into()), Offered::At(computer.home("a.txt"))];
    let (answer, _) = person.asks_with(offered(files), &[made.into()]);
    let Answer::App(apps::Answer::Ticket(ticket)) = answer else { panic!("{answer:?}") };
    let take = Ask::App(apps::Ask::Take { ticket, change: true });
    let (answer, beside) = one.asks_with(take.clone(), &[]);
    let Answer::App(apps::Answer::Handed(group)) = answer else { panic!("{answer:?}") };
    let paths: Vec<&str> = group.rows.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(paths, ["/documents/1/copy.txt", "/documents/2/a.txt"]);
    for file in beside {
        assert_eq!(io::read_to_string(File::from(file)).unwrap(), "text");
    }
    let none = Answer::App(apps::Answer::Refused(apps::Refused::NoTicket));
    assert_eq!(one.asks_with(take, &[]).0, none);
    // The app is not where jobs are asked for, however it asks.
    let refused = Answer::App(apps::Answer::Refused(apps::Refused::NotAllowed));
    let documents = Ask::Manage(Manage::Documents { process: 71, before: 0 });
    let connection = File::open(computer.home("a.txt")).unwrap();
    assert_eq!(one.asks_with(documents, &[connection.into()]).0, refused);
    assert_eq!(one.asks_with(Ask::Jobs, &[]).0, refused);

    computer.ends();
    drop((person, one));
    fs::create_dir(computer.folder.join("state/copies/copy-0a")).unwrap();
    computer.start();
    // What it was handed is still its own, the copy too, since it may still
    // run and have that open. What no app has goes.
    let again = Ask::App(apps::Ask::Again { files: vec!["/documents/1/copy.txt".into()] });
    let (answer, beside) = computer.connect_app().asks_with(again, &[]);
    assert!(matches!(answer, Answer::App(apps::Answer::Handed(_))), "{answer:?}");
    let [file] = <[OwnedFd; 1]>::try_from(beside).unwrap();
    assert_eq!(io::read_to_string(File::from(file)).unwrap(), "text");
    assert!(!computer.folder.join("state/copies/copy-0a").exists());
    let held = Ask::Manage(Manage::Held { app: Some("org.one".into()) });
    let (answer, _) = computer.connect().asks_with(held, &[]);
    let Answer::App(apps::Answer::Held(group)) = answer else { panic!("{answer:?}") };
    let paths: Vec<&str> = group.rows.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(paths, ["/documents/2/a.txt"]);
    computer.ends();
}

#[test]
fn docd_serves_while_what_was_half_saved_is_put_back() {
    let mut computer = Computer::new("half");
    let half = computer.home("half.txt");
    computer.connect();
    computer.ends();
    let run = computer.folder.join("state/runs/9");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("old-1"), "what it held").unwrap();
    fs::write(run.join("over-1"), &half).unwrap();
    fs::write(&half, "half").unwrap();
    // As a folder on another computer does that is away, this keeps docd from
    // putting it back.
    let away = crate::documents::saving();
    computer.start();
    assert_eq!(computer.connect().trash(), []);
    assert_eq!(fs::read(&half).unwrap(), b"half");
    drop(away);
    let until = Instant::now() + Duration::from_secs(10);
    while run.exists() && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fs::read(&half).unwrap(), b"what it held");
    computer.ends();
}

#[test]
fn an_app_s_files_are_taken_back_once_that_is_on_the_disk() {
    let mut computer = Computer::new("take-back");
    fs::write(computer.home("a.txt"), "text").unwrap();
    let (mut person, mut one) = (computer.connect(), computer.connect_app());
    let offer = Offer { files: vec![Offered::At(computer.home("a.txt"))], change: true };
    let (answer, _) = person.asks_with(Ask::App(apps::Ask::Offer(offer)), &[]);
    let Answer::App(apps::Answer::Ticket(ticket)) = answer else { panic!("{answer:?}") };
    one.asks_with(Ask::App(apps::Ask::Take { ticket, change: true }), &[]);
    let take_back = || Ask::Manage(Manage::TakeBack { app: "org.one".into(), files: Vec::new() });
    let handed = computer.folder.join("state/handed");
    let file = handed.join("0a_org.one.json");
    let until = Instant::now() + Duration::from_secs(10);
    while !file.exists() && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    // Nothing can be written where a folder has the name of the new file.
    fs::create_dir(handed.join("0a_org.one.new")).unwrap();
    let (answer, _) = person.asks_with(take_back(), &[]);
    assert!(
        matches!(answer, Answer::App(apps::Answer::Refused(apps::Refused::Failed(_)))),
        "{answer:?}"
    );
    fs::remove_dir(handed.join("0a_org.one.new")).unwrap();
    // It is still to be written, though the app has nothing any more.
    let (answer, _) = person.asks_with(take_back(), &[]);
    assert_eq!(answer, Answer::App(apps::Answer::Ok));
    assert!(!fs::read_to_string(&file).unwrap().contains("a.txt"));
    computer.ends();
}

#[test]
fn an_app_keeps_moves_and_gets_back_its_file_and_the_versions_stay_with_it() {
    let mut computer = Computer::new("versions");
    fs::create_dir(computer.home("work")).unwrap();
    fs::write(computer.home("a.txt"), "one").unwrap();
    let (mut person, mut one) = (computer.connect(), computer.connect_app());
    let files = ["a.txt", "work"].map(|name| Offered::At(computer.home(name))).to_vec();
    let offer = Ask::App(apps::Ask::Offer(Offer { files, change: true }));
    let Answer::App(apps::Answer::Ticket(ticket)) = person.asks_with(offer, &[]).0 else {
        panic!("no ticket")
    };
    one.app(apps::Ask::Take { ticket, change: true });
    let keep = |file: &str| apps::Ask::Keep {
        file: file.into(),
        why: Kept::Saved,
        beside: false,
        app: None,
    };
    let count =
        |one: &mut Program, file: &str| match one.app(apps::Ask::Versions { file: file.into() }) {
            apps::Answer::Versions(versions) => versions.rows.rows.len(),
            other => panic!("{other:?}"),
        };
    assert_eq!(one.app(keep("/documents/1/a.txt")), apps::Answer::Ok);
    fs::write(computer.home("a.txt"), "two").unwrap();
    assert_eq!(one.app(keep("/documents/1/a.txt")), apps::Answer::Ok);

    let moves = |file: &str, name: Option<&str>, folder: Option<&str>| apps::Ask::Move {
        file: file.into(),
        name: name.map(str::to_owned),
        folder: folder.map(str::to_owned),
    };
    let taken = |why| apps::Answer::Refused(apps::Refused::Failed(why));
    fs::write(computer.home("work/b.txt"), "other").unwrap();
    let clash = moves("/documents/1/a.txt", Some("b.txt"), Some("/documents/2/work"));
    assert_eq!(one.app(clash), taken(Why::Taken));
    let there = moves("/documents/1/a.txt", Some("c.txt"), Some("/documents/2/work"));
    let apps::Answer::Handed(group) = one.app(there) else { panic!("it is not there") };
    assert_eq!(group.rows[0].path, "/documents/1/c.txt");
    assert_eq!(group.rows[0].place.as_ref(), Some(&computer.home("work/c.txt")));
    assert_eq!(fs::read_to_string(computer.home("work/c.txt")).unwrap(), "two");
    assert!(!fs::exists(computer.home("a.txt")).unwrap());
    assert_eq!(count(&mut one, "/documents/1/c.txt"), 2);
    assert_eq!(count(&mut one, "/documents/2/work/b.txt"), 0);

    // Thrown away, and back.
    let thrown = apps::Ask::Trash { files: vec!["/documents/1/c.txt".into()] };
    assert_eq!(one.app(thrown), apps::Answer::Left(Vec::new()));
    assert!(!fs::exists(computer.home("work/c.txt")).unwrap());
    let back = apps::Ask::PutBack { file: "/documents/1/c.txt".into() };
    assert_eq!(one.app(back.clone()), apps::Answer::Ok);
    assert_eq!(one.app(back), taken(Why::Taken));
    assert_eq!(count(&mut one, "/documents/1/c.txt"), 2);

    // The person renames the folder that it is in, and docd starts again.
    let (from, to) = (computer.home("work"), computer.home("old"));
    person.does(Act::Rename, vec![Item::going(from, to)]);
    let draft = Draft {
        id: "u1".into(),
        title: "Untitled".into(),
        detail: String::new(),
        changed: Moment(1, 0),
    };
    let drafts = apps::Ask::Drafts { drafts: vec![draft.clone()], app: None };
    assert_eq!(one.app(drafts), apps::Answer::Dropped(Vec::new()));
    computer.ends();
    drop((person, one));
    computer.start();
    let mut person = computer.connect();
    assert_eq!(count(&mut person, &computer.home("old/c.txt")), 2);
    let Answer::App(apps::Answer::Drafts(group)) =
        person.asks_with(Ask::Manage(Manage::Drafts), &[]).0
    else {
        panic!("no drafts")
    };
    assert_eq!(group.rows, [Drafted { app: "org.one".into(), key: "0a".into(), draft }]);

    // They go with the file, and not before it is gone for good.
    person.does(Act::Trash, vec![Item::new(computer.home("old"))]);
    let used =
        |person: &mut Program| match person.asks_with(Ask::Manage(Manage::VersionsUse), &[]).0 {
            Answer::App(apps::Answer::VersionsUse(used)) => used.bytes,
            other => panic!("{other:?}"),
        };
    assert_eq!(used(&mut person), 6);
    let id = person.asks(Ask::Empty { drive: None });
    let answer = person.end(id);
    assert!(matches!(answer, Answer::Ended(_)), "{answer:?}");
    let until = Instant::now() + Duration::from_secs(10);
    while used(&mut person) > 0 {
        assert!(Instant::now() < until, "they stay");
        thread::sleep(Duration::from_millis(5));
    }
    computer.ends();
}

#[test]
fn what_a_person_leaves_out_is_kept_whether_it_comes_with_the_line_or_is_in_the_file() {
    let mut computer = Computer::new("left-out");
    fs::write(computer.home("a.txt"), "theirs").unwrap();
    fs::write(computer.home("draft"), "mine").unwrap();
    let mut person = computer.connect();
    let file = computer.home("a.txt");
    let keep = |beside| {
        let (file, app) = (file.clone(), Some("org.one".into()));
        Ask::App(apps::Ask::Keep { file, why: Kept::LeftOut, beside, app })
    };
    let mine = File::open(computer.home("draft")).unwrap();
    let ok = Answer::App(apps::Answer::Ok);
    assert_eq!(person.asks_with(keep(true), &[mine.into()]).0, ok);
    // The same connection goes on.
    assert_eq!(person.asks_with(keep(false), &[]).0, ok);
    let apps::Answer::Versions(versions) = person.app(apps::Ask::Versions { file: file.clone() })
    else {
        panic!("no versions")
    };
    let kept = versions.rows.rows.into_iter().map(|version| {
        assert_eq!(version.why, Some(Kept::LeftOut));
        let read = Ask::App(apps::Ask::Version { file: file.clone(), id: version.id });
        let [kept] = <[OwnedFd; 1]>::try_from(person.asks_with(read, &[]).1).unwrap();
        io::read_to_string(File::from(kept)).unwrap()
    });
    assert_eq!(kept.collect::<Vec<_>>(), ["theirs", "mine"]);
    computer.ends();
}

#[test]
fn an_app_hears_what_other_programs_do_to_its_files() {
    let mut computer = Computer::new("watches");
    let trip = computer.home("trip");
    fs::create_dir_all(join(&trip, "work")).unwrap();
    for name in ["trip/a.txt", "trip/b.txt", "trip/work/x"] {
        fs::write(computer.home(name), "one").unwrap();
    }
    let (mut person, mut one) = (computer.connect(), computer.connect_app());
    let files = ["trip/a.txt", "trip/work"].map(|name| Offered::At(computer.home(name))).to_vec();
    let offer = Ask::App(apps::Ask::Offer(Offer { files, change: true }));
    let Answer::App(apps::Answer::Ticket(ticket)) = person.asks_with(offer, &[]).0 else {
        panic!("no ticket")
    };
    one.app(apps::Ask::Take { ticket, change: true });
    let (file, folder) = (one.follows("/documents/1/a.txt"), one.follows("/documents/2/work"));
    let look = |id| (id, apps::Answer::Ok);

    // Written in place, by a new file, and thrown away.
    fs::write(join(&trip, "a.txt"), "two").unwrap();
    assert_eq!(one.news(), [look(file)]);
    fs::rename(join(&trip, "b.txt"), join(&trip, "a.txt")).unwrap();
    assert_eq!(one.news(), [look(file)]);
    fs::remove_file(join(&trip, "a.txt")).unwrap();
    assert_eq!(one.news(), [look(file)]);
    fs::write(join(&trip, "c.txt"), "nobody's").unwrap();
    assert!(!one.hears_within(QUIET));
    fs::write(join(&trip, "a.txt"), "again").unwrap();
    assert_eq!(one.news(), [look(file)]);
    fs::write(join(&trip, "work/y"), "new").unwrap();
    assert_eq!(one.news(), [look(folder)]);

    // What it does not follow any more, and what is not its own any more.
    let again = one.follows("/documents/1/a.txt");
    one.write(&Asked { id: file, ask: Ask::Close });
    assert!(!one.hears_within(QUIET));
    fs::write(join(&trip, "a.txt"), "more").unwrap();
    assert_eq!(one.news(), [look(again)]);
    let back = Manage::TakeBack { app: "org.one".into(), files: vec![join(&trip, "a.txt")] };
    person.asks_with(Ask::Manage(back), &[]);
    fs::write(join(&trip, "a.txt"), "not for it").unwrap();
    let refused = |why| apps::Answer::Refused(why);
    assert_eq!(one.news(), [(again, refused(apps::Refused::NotYours))]);
    fs::write(join(&trip, "a.txt"), "nor this").unwrap();
    assert!(!one.hears_within(QUIET));

    // The folder that it is in gets another name, and it is asked for anew.
    let gone = refused(apps::Refused::Failed(Why::Missing));
    fs::rename(&trip, computer.home("old")).unwrap();
    assert_eq!(one.news(), [(folder, gone.clone())]);
    let asks = one.asks(Ask::App(apps::Ask::Watch { file: "/documents/2/work".into() }));
    assert_eq!(one.news(), [(asks, gone)]);
    fs::rename(computer.home("old"), &trip).unwrap();
    one.follows("/documents/2/work");
    computer.ends();
}

#[test]
fn an_app_hears_nothing_of_what_a_link_leads_to() {
    let computer = Computer::new("watches-link");
    fs::create_dir_all(computer.home("work")).unwrap();
    fs::create_dir_all(computer.home("else")).unwrap();
    std::os::unix::fs::symlink(computer.home("else"), computer.home("work/link")).unwrap();
    let (mut person, mut one) = (computer.connect(), computer.connect_app());
    let files = vec![Offered::At(computer.home("work"))];
    let offer = Ask::App(apps::Ask::Offer(Offer { files, change: true }));
    let Answer::App(apps::Answer::Ticket(ticket)) = person.asks_with(offer, &[]).0 else {
        panic!("no ticket")
    };
    one.app(apps::Ask::Take { ticket, change: true });
    let id = one.asks(Ask::App(apps::Ask::Watch { file: "/documents/1/work/link/x".into() }));
    let news = one.news();
    assert!(matches!(&news[..], [(of, apps::Answer::Refused(_))] if *of == id), "{news:?}");
    fs::write(computer.home("else/x"), "x").unwrap();
    assert!(!one.hears_within(QUIET));
}
