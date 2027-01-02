// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app may ask for, and how its children are waited for and ended, with
//! children that the tests play. What a child really finds is the boot test
//! `bundle-less`'s to see.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead as _, Read as _, Write as _};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use serde_json::{Value, json};
use sysapi::less::{Answer, Child, Ended, Folder, LINE_MOST, Running, Signal, start_at};

use super::serving::{Children, Ends, Times, serve};
use super::*;

/// A request that is within every limit, for the words in it to be changed.
fn asked() -> Value {
    json!({
        "program": "/system/commands/git",
        "arguments": ["status", "-z"],
        "environment": [["GIT_OPTIONAL_LOCKS", "0"]],
        "in": "/users/ana/work",
        "folders": [{"at": "/users/ana/work", "change": true}],
        "files": [{"at": "/tmp/home/.gitconfig", "text": "[user]\n"}],
        "network": false,
        "memory": 1 << 30,
        "threads": 256,
        "seconds": 60,
        "gives_way": false,
    })
}

/// What becomes of it with `name` set to `value`, and as many descriptors as
/// it has folders.
fn with(name: &str, value: Value) -> Result<Plan, Refused> {
    let mut asked = asked();
    asked[name] = value;
    let folders = asked["folders"].as_array().map_or(0, Vec::len);
    plan(read(asked.to_string().as_bytes())?, STREAMS + folders)
}

fn why(name: &str, value: Value) -> Why {
    with(name, value).unwrap_err().why
}

fn place(at: &str) -> Value {
    json!({"at": at, "change": false})
}

#[test]
fn a_request_within_the_limits_is_a_plan() {
    let plan = with("network", json!(true)).unwrap();
    assert_eq!(plan.program, "/system/commands/git");
    assert_eq!(plan.starts_in, "/users/ana/work");
    assert_eq!(plan.folders, [Place { at: "/users/ana/work".into(), change: true }]);
    assert!(plan.network);
    assert_eq!(plan.time, Some(Duration::from_secs(60)));
    assert_eq!(with("in", Value::Null).unwrap().starts_in, "/tmp/home");
    assert_eq!(with("seconds", Value::Null).unwrap().time, None);
}

#[test]
fn what_is_past_a_limit_is_refused_and_what_reaches_it_is_not() {
    let texts = |count: usize| json!(vec!["x"; count]);
    assert!(with("arguments", texts(1024)).is_ok());
    assert_eq!(why("arguments", texts(1025)), Why::Wrong);
    let variables = |count: usize| json!(vec![["A", "b"]; count]);
    assert!(with("environment", variables(128)).is_ok());
    assert_eq!(why("environment", variables(129)), Why::Wrong);
    let folders = |count: usize| {
        json!((0..count).map(|index| place(&format!("/work/{index}"))).collect::<Vec<_>>())
    };
    assert!(with("folders", folders(16)).is_ok());
    assert_eq!(why("folders", folders(17)), Why::Folder);
    let files = |count: usize, size: usize| {
        let file = |index| json!({"at": format!("/tmp/{index}"), "text": "x".repeat(size)});
        json!((0..count).map(file).collect::<Vec<_>>())
    };
    assert!(with("files", files(8, 8 << 10)).is_ok());
    assert_eq!(why("files", files(9, 1)), Why::Wrong);
    assert_eq!(why("files", files(2, (32 << 10) + 1)), Why::Wrong);
    for (name, most) in [("memory", MEMORY_MOST), ("threads", THREADS_MOST.into())] {
        assert!(with(name, json!(most)).is_ok(), "{name}");
        assert_eq!(why(name, json!(most + 1)), Why::Wrong, "{name}");
        assert_eq!(why(name, json!(0)), Why::Wrong, "{name}");
    }
    assert_eq!(why("seconds", json!(0)), Why::Wrong);
}

#[test]
fn a_word_that_is_not_known_or_not_there_is_no_request() {
    assert_eq!(why("terminal", json!(true)), Why::Wrong);
    assert_eq!(why("network", Value::Null), Why::Wrong);
    assert_eq!(why("gives_way", Value::Null), Why::Wrong);
    assert_eq!(why("memory", json!(-1)), Why::Wrong);
    assert_eq!(why("threads", json!(1_u64 << 32)), Why::Wrong);
    assert_eq!(why("program", json!("git")), Why::Program);
    assert_eq!(why("program", json!("/system/../secret")), Why::Program);
    assert_eq!(why("in", json!("work")), Why::Folder);
}

#[test]
fn no_word_holds_what_would_cut_it_short() {
    assert_eq!(why("arguments", json!(["a\0b"])), Why::Wrong);
    assert_eq!(why("environment", json!([["A", "b\0c"]])), Why::Wrong);
    assert_eq!(why("environment", json!([["A=B", "c"]])), Why::Wrong);
    assert_eq!(why("environment", json!([["", "c"]])), Why::Wrong);
    assert_eq!(why("program", json!("/system/commands/git\0")), Why::Program);
}

/// What an app has not open, it does not get for its name.
#[test]
fn a_folder_that_is_only_named_is_refused() {
    let request = || read(asked().to_string().as_bytes()).unwrap();
    assert!(plan(request(), 4).is_ok());
    for descriptors in [0, 3, 5] {
        let refused = plan(request(), descriptors).unwrap_err();
        assert_eq!(refused.why, Why::Folder, "{descriptors}");
    }
}

/// A child's programs are the system's own, wherever its app would rather have
/// them.
#[test]
fn no_folder_goes_where_the_system_s_places_are() {
    for at in [
        "/",
        "/system",
        "/system/commands",
        "/system/else",
        "/devices",
        "/devices/null",
        "/processes/1",
        "/kernel",
        "/tmp",
        "/tmp/home",
        "/applications/commands",
        "work",
        "",
        "/work/",
        "/work//here",
        "/work/../system",
        "/work/.",
        "/work/\u{202e}here",
        "/work/a\nb",
    ] {
        assert_eq!(why("folders", json!([place(at)])), Why::Folder, "{at:?}");
    }
    for at in ["/systems", "/work", "/users/ana/a b", "/users/ana/Übung"] {
        assert!(with("folders", json!([place(at)])).is_ok(), "{at:?}");
    }
}

#[test]
fn no_folder_is_in_another_one_of_the_same_child() {
    for (one, other) in [("/work", "/work"), ("/work", "/work/in"), ("/work/in", "/work")] {
        assert_eq!(why("folders", json!([place(one), place(other)])), Why::Folder, "{one} {other}");
    }
    assert!(with("folders", json!([place("/work"), place("/workshop")])).is_ok());
}

#[test]
fn a_small_file_goes_below_tmp_and_into_no_other() {
    let file = |at: &str| json!({"at": at, "text": ""});
    for at in ["/tmp", "/tmp/home", "/work/a", "/tmp/../a", "/tmpa", "/tmp/a/"] {
        assert_eq!(why("files", json!([file(at)])), Why::Wrong, "{at}");
    }
    assert_eq!(why("files", json!([file("/tmp/a"), file("/tmp/a/b")])), Why::Wrong);
    assert_eq!(why("files", json!([file("/tmp/a"), file("/tmp/a")])), Why::Wrong);
    assert!(with("files", json!([file("/tmp/a"), file("/tmp/home/.config/a")])).is_ok());
}

#[test]
fn a_secret_is_in_no_refusal_and_in_nothing_that_is_printed() {
    let secret = "hunter2";
    let file = |at: &str| json!([{"at": at, "text": secret}]);
    let plan = with("files", file("/tmp/answers")).unwrap();
    assert!(!format!("{plan:?}").contains(secret));
    assert!(format!("{plan:?}").contains("7 bytes"));
    let refused = with("files", file("/work/answers")).unwrap_err();
    assert!(!format!("{refused:?} {refused}").contains(secret));
    // One that does not read at the very place where the secret stands.
    let broken = [
        json!({"files": [{"at": "/tmp/a", "text": "x", "hunter2": 1}]}),
        json!({"files": "hunter2"}),
        json!({"hunter2": "hunter2"}),
        json!({"files": [{"at": "/tmp/a", "text": ["hunter2"]}]}),
        json!({"program": {"hunter2": "hunter2"}}),
    ];
    for line in broken {
        let refused = read(line.to_string().as_bytes()).err().unwrap();
        assert!(!format!("{refused:?}").contains(secret), "{refused}");
    }
}

/// Random numbers that are the same at every run.
struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 16).unwrap() % below
    }
}

/// Whatever comes, a plan that is made is within the limits.
#[test]
fn a_request_that_was_broken_anywhere_is_refused_or_within_the_limits() {
    let whole = asked().to_string().into_bytes();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut made, mut refused) = (0, 0);
    for _ in 0..20_000 {
        let mut line = whole.clone();
        for _ in 0..=random.next(4) {
            let at = random.next(line.len());
            match random.next(4) {
                0 => line[at] = u8::try_from(random.next(256)).unwrap(),
                1 => line.truncate(at.max(1)),
                2 => drop(line.remove(at).min(1)),
                _ => {
                    let part = line[at..line.len().min(at + 40)].to_vec();
                    let to = random.next(line.len());
                    line.splice(to..to, part);
                }
            }
            if line.is_empty() {
                line.push(b'{');
            }
        }
        match read(&line).and_then(|request| plan(request, 4)) {
            Ok(plan) => {
                made += 1;
                assert_eq!(plan.folders.len(), 1);
                assert!((1..=MEMORY_MOST).contains(&plan.memory));
                assert!((1..=THREADS_MOST).contains(&plan.threads));
                assert!(plan.program.starts_with('/') && !plan.program.contains("/../"));
                assert!(plan.files.iter().all(|file| file.at.starts_with("/tmp/")));
            }
            Err(_) => refused += 1,
        }
    }
    assert!(made > 100 && refused > 1000, "{made} {refused}");
}

/// The reader takes a line in any pieces, and no more than its limit.
#[test]
fn a_line_comes_in_any_pieces_and_never_longer_than_it_may_be() {
    let mut random = Random(7);
    for _ in 0..200 {
        let (reads, mut writes) = UnixStream::pair().unwrap();
        let most = 1 + random.next(300);
        let length = random.next(400);
        let text: Vec<u8> = (0..length).map(|_| b"ab{}\"\0\xff"[random.next(7)]).collect();
        let mut line = Line::default();
        let mut came = Ok(None);
        let mut sent = [text.as_slice(), b"\n"].concat();
        while matches!(came, Ok(None)) && !sent.is_empty() {
            let part = 1 + random.next(sent.len());
            writes.write_all(&sent[..part]).unwrap();
            sent.drain(..part);
            came = line.read(&reads, most, 0);
            assert!(line.bytes.len() <= most + 1);
        }
        while matches!(came, Ok(None)) {
            came = line.read(&reads, most, 0);
        }
        let expected = if length <= most { Ok(Some(text)) } else { Err(Over::TooLong) };
        assert_eq!(came, expected, "{length} of {most}");
    }
}

#[test]
fn a_reader_that_has_nothing_to_read_does_not_wait_and_hears_the_end() {
    let (reads, writes) = UnixStream::pair().unwrap();
    let mut line = Line::default();
    assert_eq!(line.read(&reads, 10, 0), Ok(None));
    drop(writes);
    assert_eq!(line.read(&reads, 10, 0), Err(Over::Gone));
}

/// The null device of this computer.
fn null() -> File {
    File::options().read(true).write(true).open("/dev/null").unwrap()
}

fn null_number() -> u64 {
    null().metadata().unwrap().rdev()
}

/// What a child could type into or be handed something by is no stream of its.
#[test]
fn a_terminal_a_socket_and_a_folder_are_no_stream() {
    let folder = || OwnedFd::from(File::open("/").unwrap());
    let streams = |last: OwnedFd| {
        let (pipe, _) = sysapi::fd::pipe().unwrap();
        sort(vec![null().into(), pipe, last, folder()], null_number())
    };
    let file = File::open(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(streams(file.into()).unwrap().1.len(), 1);
    let terminal = File::options().read(true).write(true).open("/dev/ptmx").unwrap();
    let (socket, _other) = UnixStream::pair().unwrap();
    let zero = File::open("/dev/zero").unwrap();
    for refused in [terminal.into(), socket.into(), folder(), zero.into()] {
        assert_eq!(streams(refused).unwrap_err().why, Why::Wrong);
    }
}

/// A pipe in a folder's place.
#[test]
fn what_is_no_folder_is_not_taken_for_one() {
    let (pipe, _) = sysapi::fd::pipe().unwrap();
    let given = vec![null().into(), null().into(), null().into(), pipe];
    assert_eq!(sort(given, null_number()).unwrap_err().why, Why::Folder);
}

/// A child that the tests play.
#[derive(Debug, Default)]
struct Played {
    /// How its first process ended, once it has.
    ended: Option<Ended>,
    /// What else of it runs.
    left: bool,
    /// That ends when it is asked to.
    obeys: bool,
    signals: Vec<&'static str>,
}

/// What a start was given, as the played kernel saw it.
#[derive(Debug)]
struct Seen {
    program: String,
    /// The node numbers of the folders it was given.
    folders: Vec<u64>,
}

#[derive(Default)]
struct Plays {
    children: BTreeMap<usize, Played>,
    started: Vec<Seen>,
    /// What would end them if this process were killed is gone.
    unkept: bool,
}

struct Player {
    plays: Arc<Mutex<Plays>>,
    /// What happens between the look at a request and its start.
    between: Option<Box<dyn FnMut() + Send>>,
}

impl Children for Player {
    type Child = usize;

    fn start(&mut self, plan: &Plan, (_, folders): super::Given) -> Result<usize, Refused> {
        if let Some(between) = &mut self.between {
            between();
        }
        let folders =
            folders.iter().map(|folder| sysapi::dir::stat(folder).unwrap().st_ino).collect();
        let mut plays = self.plays.lock().unwrap();
        plays.started.push(Seen { program: plan.program.clone(), folders });
        if plan.program == "/missing" {
            return Err(Refused::new(Why::Program, "/missing: not found"));
        }
        let number = plays.started.len();
        plays.children.insert(number, Played { obeys: true, ..Played::default() });
        Ok(number)
    }

    fn signal(&mut self, child: &usize, signal: Signal) {
        self.play(*child, |played| {
            played.signals.push(match signal {
                Signal::Interrupt => "interrupt",
                Signal::End => "end",
                Signal::Kill => "kill",
            });
        });
    }

    fn ended(&mut self, child: &mut usize) -> Option<Ended> {
        self.play(*child, |played| played.ended)
    }

    fn end(&mut self, child: &usize) {
        self.play(*child, |played| {
            played.signals.push("asked");
            if played.obeys {
                played.left = false;
                played.ended.get_or_insert(Ended { signal: Some(15), ..Ended::default() });
            }
        });
    }

    fn stop(&mut self, child: &usize) {
        self.play(*child, |played| {
            played.signals.push("stopped");
            played.left = false;
            played.ended.get_or_insert(Ended { signal: Some(9), ..Ended::default() });
        });
    }

    fn is_empty(&mut self, child: &usize) -> bool {
        self.play(*child, |played| played.ended.is_some() && !played.left)
    }

    fn are_kept(&mut self) -> bool {
        !self.plays.lock().unwrap().unkept
    }
}

impl Player {
    fn play<T>(&self, child: usize, change: impl FnOnce(&mut Played) -> T) -> T {
        change(self.plays.lock().unwrap().children.get_mut(&child).unwrap())
    }
}

/// What serves an app, with children that are played, in a thread of a test.
struct Served {
    folder: PathBuf,
    plays: Arc<Mutex<Plays>>,
    woken: File,
    runner: Option<UnixStream>,
    thread: Option<JoinHandle<io::Result<()>>>,
}

const SHORT: Times = Times {
    request: Duration::from_millis(300),
    place: Duration::from_millis(300),
    end: Duration::from_millis(150),
    look: Duration::from_millis(5),
};

impl Served {
    fn new(name: &str) -> Served {
        Served::with(name, None)
    }

    fn with(name: &str, between: Option<Box<dyn FnMut() + Send>>) -> Served {
        let folder = std::env::temp_dir().join(format!("less-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let listener = UnixListener::bind(folder.join("start")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (runner, its) = UnixStream::pair().unwrap();
        let (read, woken) = sysapi::fd::pipe().unwrap();
        let plays = Arc::<Mutex<Plays>>::default();
        let mut player = Player { plays: Arc::clone(&plays), between };
        let thread = std::thread::spawn(move || {
            let ends = Ends { runner: its.as_fd(), woken: read.as_fd(), null: null_number() };
            serve(&listener, &ends, &mut player, &SHORT)
        });
        let (runner, thread) = (Some(runner), Some(thread));
        Served { folder, plays, woken: woken.into(), runner, thread }
    }

    fn start(&self, program: &str, folders: &[Folder<'_>]) -> Result<Running, Refused> {
        self.start_within(program, folders, None)
    }

    fn start_within(
        &self,
        program: &str,
        folders: &[Folder<'_>],
        seconds: Option<u32>,
    ) -> Result<Running, Refused> {
        let child = Child {
            program,
            arguments: &[],
            environment: &[],
            starts_in: None,
            folders,
            files: &[],
            network: false,
            memory: 1 << 30,
            threads: 16,
            seconds,
            gives_way: false,
        };
        let null = null();
        start_at(&self.folder.join("start"), &child, [null.as_fd(); 3])
    }

    fn change<T>(&self, child: usize, change: impl FnOnce(&mut Played) -> T) -> T {
        let changed = change(self.plays.lock().unwrap().children.get_mut(&child).unwrap());
        (&self.woken).write_all(&[17]).unwrap();
        changed
    }

    fn signals(&self, child: usize) -> Vec<&'static str> {
        self.plays.lock().unwrap().children[&child].signals.clone()
    }

    /// Waits until `holds` does, for as long as a slow computer may take.
    fn until(&self, what: &str, holds: impl Fn(&Plays) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !holds(&self.plays.lock().unwrap()) {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Ends the app's runner, and waits until nothing is served.
    fn end(&mut self) {
        drop(self.runner.take());
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap().unwrap();
        }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.end();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

const WELL: Ended =
    Ended { status: Some(0), signal: None, out_of_memory: false, out_of_time: false };

#[test]
fn an_app_hears_how_its_child_ended_once_nothing_of_it_is_left() {
    let served = Served::new("ends");
    let child = served.start("/a", &[]).unwrap();
    child.signal(Signal::Interrupt).unwrap();
    child.signal(Signal::End).unwrap();
    served.until("both signals come", |plays| plays.children[&1].signals.len() == 2);
    assert_eq!(served.signals(1), ["interrupt", "end"]);
    served.change(1, |child| child.ended = Some(WELL));
    assert_eq!(child.wait().unwrap(), WELL);
    assert_eq!(child.wait().unwrap(), WELL, "as often as it is asked");
    assert_eq!(served.signals(1), ["interrupt", "end", "stopped"]);
    child.signal(Signal::Kill).unwrap();
}

#[test]
fn an_app_hears_why_its_child_was_not_started() {
    let served = Served::new("refused");
    let refused = served.start("/missing", &[]).unwrap_err();
    assert_eq!(refused, Refused::new(Why::Program, "/missing: not found"));
    let root = File::open("/").unwrap();
    let folder = Folder { at: "/system/commands", change: false, open: root.as_fd() };
    assert_eq!(served.start("/a", &[folder]).unwrap_err().why, Why::Folder);
}

/// What the child left is asked to end, and stopped when it does not.
#[test]
fn what_a_child_leaves_behind_ends_with_it() {
    let served = Served::new("left");
    let child = served.start("/a", &[]).unwrap();
    served.change(1, |child| {
        (child.left, child.obeys, child.ended) = (true, false, Some(WELL));
    });
    let began = Instant::now();
    assert_eq!(child.wait().unwrap(), WELL);
    assert!(began.elapsed() >= Duration::from_millis(100), "it had its time to end");
    assert_eq!(served.signals(1)[..2], ["asked", "stopped"]);
}

#[test]
fn a_child_ends_when_its_app_lets_go_of_it() {
    let served = Served::new("dropped");
    drop(served.start("/a", &[]).unwrap());
    served.until("it was asked to end", |plays| plays.children[&1].signals.contains(&"stopped"));
    assert_eq!(served.signals(1)[0], "asked");
    let second = served.start("/a", &[]).unwrap();
    second.end();
    assert_eq!(second.wait().unwrap_err().kind(), ErrorKind::UnexpectedEof);
}

#[test]
fn a_child_whose_time_is_over_ends_and_its_app_hears_so() {
    let served = Served::new("time");
    let child = served.start_within("/a", &[], Some(1)).unwrap();
    let ended = child.wait().unwrap();
    assert_eq!(ended, Ended { signal: Some(15), out_of_time: true, ..Ended::default() });
}

#[test]
fn every_child_ends_with_the_app_s_runner() {
    let mut served = Served::new("runner");
    let (one, other) = (served.start("/a", &[]).unwrap(), served.start("/b", &[]).unwrap());
    served.change(2, |child| child.obeys = false);
    served.end();
    for child in [&one, &other] {
        assert_eq!(child.wait().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }
    assert_eq!(served.signals(1), ["asked", "stopped"]);
    assert_eq!(served.signals(2)[..2], ["asked", "stopped"]);
}

/// A child that nobody would end, should this process be killed, runs no
/// longer.
#[test]
fn no_child_runs_once_what_would_end_them_all_is_gone() {
    let mut served = Served::new("unkept");
    let child = served.start("/a", &[]).unwrap();
    served.change(1, |child| child.signals.clear());
    child.signal(Signal::Interrupt).unwrap();
    served.until("it is served still", |plays| plays.children[&1].signals.len() == 1);
    served.plays.lock().unwrap().unkept = true;
    served.change(1, |_| ());
    served.thread.take().unwrap().join().unwrap().unwrap_err();
    assert_eq!(child.wait().unwrap_err().kind(), ErrorKind::UnexpectedEof);
}

/// Sixteen run at once. The next one has the first place that is free in time,
/// and hears else that there is none.
#[test]
fn the_seventeenth_child_waits_for_a_place_and_then_hears_that_there_is_none() {
    let served = Served::new("places");
    let children: Vec<Running> = (0..16).map(|_| served.start("/a", &[]).unwrap()).collect();
    let began = Instant::now();
    assert_eq!(served.start("/late", &[]).unwrap_err().why, Why::Busy);
    assert!(began.elapsed() >= SHORT.place);
    assert_eq!(served.plays.lock().unwrap().started.len(), 16);
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| served.start("/next", &[]));
        std::thread::sleep(SHORT.place / 4);
        served.change(3, |child| child.ended = Some(WELL));
        waits.join().unwrap().unwrap();
    });
    assert_eq!(served.plays.lock().unwrap().started.last().unwrap().program, "/next");
    drop(children);
}

/// One that says nothing keeps nobody waiting, and is let go.
#[test]
fn who_never_asks_is_let_go_and_keeps_no_other_waiting() {
    let served = Served::new("silent");
    let path = served.folder.join("start");
    let mut silent: Vec<UnixStream> = (0..3).map(|_| UnixStream::connect(&path).unwrap()).collect();
    silent[1].write_all(b"{\"program\":").unwrap();
    let child = served.start("/a", &[]).unwrap();
    for stream in &mut silent {
        let mut said = String::new();
        stream.read_to_string(&mut said).unwrap();
        let Some(Answer::Refused(refused)) = Answer::read(&said) else { panic!("{said}") };
        assert_eq!(refused.why, Why::Wrong);
    }
    drop(child);
}

/// As many are heard out at once as there are children, and the next one waits
/// at the socket, so that the descriptors of them all are counted.
#[test]
fn no_more_callers_are_heard_at_once_than_may_ask() {
    let served = Served::new("asking");
    let began = Instant::now();
    let silent: Vec<UnixStream> =
        (0..16).map(|_| UnixStream::connect(served.folder.join("start")).unwrap()).collect();
    let _child = served.start("/a", &[]).unwrap();
    assert!(began.elapsed() >= SHORT.request, "it is heard once one of them is let go");
    drop(silent);
}

/// Too long, two at once, or a word that is none.
#[test]
fn a_caller_is_let_go_after_its_first_fault() {
    let served = Served::new("faults");
    let path = served.folder.join("start");
    let refused = |bytes: &[u8]| {
        let mut stream = UnixStream::connect(&path).unwrap();
        // It may be refused before all of it was sent.
        let _ = stream.write_all(bytes);
        let mut said = String::new();
        let _ = stream.read_to_string(&mut said);
        matches!(Answer::read(&said), Some(Answer::Refused(refused)) if refused.why == Why::Wrong)
    };
    assert!(refused(&vec![b'x'; LINE_MOST + 1]));
    assert!(refused(b"\n"));
    assert!(refused(b"{}\n"));
    // Two that are good each.
    let mut good = asked();
    good["folders"] = json!([]);
    let twice = format!("{good}\n{good}\n");
    let stream = UnixStream::connect(&path).unwrap();
    let null = null();
    sysapi::net::send_with_fds(&stream, twice.as_bytes(), &[null.as_fd(); 3]).unwrap();
    let mut said = String::new();
    io::BufReader::new(&stream).read_line(&mut said).unwrap();
    assert!(said.contains("more than one"), "{said}");
    let child = served.start("/a", &[]).unwrap();
    (&UnixStream::from(child.as_fd().try_clone_to_owned().unwrap()))
        .write_all(b"{\"signal\":\"stop\"}\n")
        .unwrap();
    served.until("its child ends", |plays| plays.children[&1].signals.contains(&"stopped"));
}

/// The folder is the one that was open, whatever takes its name after.
#[test]
fn a_folder_that_is_renamed_while_the_child_starts_is_still_the_same() {
    let folder = std::env::temp_dir().join(format!("less-renamed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("work")).unwrap();
    let open = File::open(folder.join("work")).unwrap();
    let node = open.metadata().unwrap().ino();
    let (swapped, swaps): (Sender<()>, Receiver<()>) = channel();
    let within = folder.clone();
    let between = move || {
        std::fs::rename(within.join("work"), within.join("else")).unwrap();
        symlink("/", within.join("work")).unwrap();
        swapped.send(()).unwrap();
    };
    let served = Served::with("swaps", Some(Box::new(between)));
    let given = Folder { at: "/work", change: true, open: open.as_fd() };
    let _child = served.start("/a", &[given]).unwrap();
    swaps.try_recv().unwrap();
    assert_eq!(served.plays.lock().unwrap().started[0].folders, [node]);
    drop(served);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_child_finds_nothing_of_the_system_s_that_its_app_does_not() {
    for (path, folder, write) in kernel::PLACES {
        let of_app = super::super::run::ALWAYS.iter().find(|(at, _)| *at == path);
        assert!(of_app.is_some_and(|(_, changes)| *changes == write), "{path}");
        assert_eq!(folder, !path.starts_with("/devices/"), "{path}");
    }
}

#[test]
fn what_an_app_sends_is_read_as_it_was_meant() {
    let served = Served::new("words");
    let odd = "a \"b\" \\ \n\t\u{1}\u{7f} ü 💡 \u{2028}".to_string();
    let child = Child {
        program: "/a",
        arguments: &[odd.clone(), String::new()],
        environment: &[("A".into(), odd.clone())],
        starts_in: Some("/tmp"),
        folders: &[],
        files: &[SmallFile { at: "/tmp/a".into(), text: odd.clone() }],
        network: true,
        memory: MEMORY_MOST,
        threads: THREADS_MOST,
        seconds: Some(1),
        gives_way: true,
    };
    // What takes a connection here keeps what it is sent.
    let path = served.folder.join("other");
    let listener = UnixListener::bind(&path).unwrap();
    let line = std::thread::scope(|scope| {
        let asks = scope.spawn(|| {
            let null = null();
            start_at(&path, &child, [null.as_fd(); 3])
        });
        let (stream, _) = listener.accept().unwrap();
        let mut line = Line::default();
        let whole = loop {
            if let Some(whole) = line.read(&stream, LINE_MOST, 4).unwrap() {
                break whole;
            }
        };
        let refused = Answer::Refused(Refused::new(Why::NotHere, odd.clone()));
        (&stream).write_all(refused.line().as_bytes()).unwrap();
        assert_eq!(asks.join().unwrap().unwrap_err(), Refused::new(Why::NotHere, odd.clone()));
        whole
    });
    let plan = plan(read(&line).unwrap(), 3).unwrap();
    assert_eq!(plan.arguments, [odd.clone(), String::new()]);
    assert_eq!(plan.environment, [("A".to_string(), odd.clone())]);
    assert_eq!(plan.files[0].text, odd);
    assert_eq!((plan.starts_in.as_str(), plan.network, plan.threads), ("/tmp", true, THREADS_MOST));
    assert!(plan.gives_way);
    // And serde reads an answer as this side wrote it.
    let ended = Answer::Ended(Ended { status: Some(-3), out_of_memory: true, ..Ended::default() });
    let read: Value = serde_json::from_str(&ended.line()).unwrap();
    assert_eq!((&read["status"], &read["out_of_memory"]), (&json!(-3), &json!(true)));
    assert_eq!(Answer::read(&ended.line()), Some(ended));
}

#[test]
fn the_runner_says_which_app_and_which_network() {
    let read = |words: &[&str]| {
        Asked::read(&mut Args::new("bundle", words.iter().map(Into::into).collect()))
    };
    let asked = read(&["org.example.code", "--local"]).unwrap();
    assert_eq!(asked, Asked { app: "org.example.code".into(), outbound: false, local: true });
    assert!(read(&[]).is_err());
    assert!(read(&["org.example.code", "more"]).is_err());
    assert!(read(&["org.example.code", "--else"]).is_err());
}
