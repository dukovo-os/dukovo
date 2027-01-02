// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The test of programs that an app starts with less than it has itself (the
//! `bundle-less` boot test, ADR 1472). It is the command of a bundle that has
//! alice's files, and the program in the child as well:
//!
//! - `less-test app` is the app. It makes folders in its data, starts children
//!   with some of them, and checks what they find ([`child`]), what is refused,
//!   and how they end;
//! - `less-test ends` starts a child that leaves programs behind that take no
//!   SIGTERM, and runs on once they have ended;
//! - `less-test holds` starts such a child, which stays, and runs on with it.
//!   When what starts the children is gone it starts another.
//!
//! Like the C tests, it prints "less-test: <part>" before each part, a line for
//! each check that fails, and "less-test: every check passed"; it exits with
//! how many checks failed.

#![forbid(unsafe_code)]

mod child;

use std::error::Error;
use std::fs::{self, File};
use std::io::{self, IsTerminal, Read};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use sysapi::less::{self, Child, Ended, Folder, Refused, Running, Why};

/// The test's name, which every line it prints starts with.
pub(crate) const NAME: &str = "less-test";

/// Where a child finds the folder of this program, which has another path in
/// the app.
const PROGRAMS: &str = "/less-test";

/// Alice's home, which the app may read and change.
const HER_HOME: &str = "/users/alice";

/// How many checks have failed.
pub(crate) static FAILURES: AtomicUsize = AtomicUsize::new(0);

/// Says that a check failed, and counts it.
pub(crate) fn failed(file: &str, line: u32, what: &str) {
    println!("{NAME}: FAILED: {file}:{line}: {what}");
    FAILURES.fetch_add(1, Ordering::Relaxed);
}

/// Checks that a condition holds, and says `$shown` if it does not.
macro_rules! check {
    ($condition:expr) => {
        if !$condition {
            $crate::failed(file!(), line!(), stringify!($condition));
        }
    };
    ($condition:expr, $shown:expr) => {
        if !$condition {
            $crate::failed(file!(), line!(), &format!("{}: {:?}", stringify!($condition), $shown));
        }
    };
}
pub(crate) use check;

/// What a part returns: an error that it could not go on after.
pub(crate) type Outcome = Result<(), Box<dyn Error>>;

/// Runs part `name`, saying so first, so that a test that hangs shows where.
fn run(name: &str, part: impl FnOnce() -> Outcome) {
    println!("{NAME}: {name}");
    if let Err(error) = part() {
        println!("{NAME}: FAILED: {name} stopped: {error}");
        FAILURES.fetch_add(1, Ordering::Relaxed);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("child") => child::main(&args[1..]),
        Some("app") => app(),
        Some("ends") => run("ends", ends),
        Some("holds") => run("holds", holds),
        _ => {
            eprintln!("{NAME}: app, ends, holds, or child and what it is to do");
            process::exit(2);
        }
    }
    let failures = FAILURES.load(Ordering::Relaxed);
    if failures == 0 {
        println!("{NAME}: every check passed");
    } else {
        println!("{NAME}: {failures} checks failed");
    }
    process::exit(failures.min(125) as i32);
}

/// The app's checks, each part on its own.
fn app() {
    match Data::make() {
        Ok(data) => {
            run("streams", || streams(&data));
            run("walls", || walls(&data));
            run("folders", || folders(&data));
            run("programs", || programs(&data));
            run("limits", || limits(&data));
            run("times", || times(&data));
        }
        Err(error) => failed(file!(), line!(), &format!("the app's folders: {error}")),
    }
}

/// The app's folders: one that its child reads, one that it changes, and a
/// file beside them that no child is given.
struct Data {
    at: PathBuf,
    /// The folder of this program.
    programs: PathBuf,
    /// The program's path in a child.
    program: String,
}

impl Data {
    fn make() -> Result<Data, Box<dyn Error>> {
        let home = std::env::var_os("HOME").ok_or("the app has no HOME")?;
        let at = PathBuf::from(home).join("less");
        if at.exists() {
            fs::remove_dir_all(&at)?;
        }
        for folder in ["given", "change"] {
            fs::create_dir_all(at.join(folder))?;
        }
        fs::write(at.join("secret"), "eat me")?;
        fs::write(at.join("given/kept"), "drink me")?;
        let program = std::env::current_exe()?;
        let programs = program.parent().ok_or("the program is in no folder")?;
        let name = program.file_name().ok_or("the program has no name")?;
        let in_a_child = Path::new(PROGRAMS).join(name).display().to_string();
        Ok(Data { at, programs: programs.to_owned(), program: in_a_child })
    }

    fn path(&self, name: &str) -> String {
        self.at.join(name).display().to_string()
    }
}

/// How a child ended, and what it said.
struct Told {
    ended: Ended,
    said: String,
}

/// What a child may have, beside this program's folder.
#[derive(Clone, Copy)]
struct Has<'a> {
    /// Folders by their paths, and whether it may change them.
    folders: &'a [(&'a str, bool)],
    /// What it reads; nothing if there is none.
    input: Option<&'a File>,
    memory: u64,
    threads: u32,
    gives_way: bool,
}

const NOTHING: Has<'static> =
    Has { folders: &[], input: None, memory: 256 << 20, threads: 64, gives_way: false };

fn open(path: impl AsRef<Path>) -> Result<File, Refused> {
    let path = path.as_ref();
    File::open(path)
        .map_err(|error| Refused::new(Why::Failed, format!("{}: {error}", path.display())))
}

/// Starts `program` in a child that has `folders`, and what else `has` says:
/// the child, and the end that its output comes from.
fn start_program(
    program: &str,
    arguments: &[&str],
    folders: &[Folder<'_>],
    has: Has<'_>,
) -> Result<(Running, File), Refused> {
    let arguments: Vec<String> = arguments.iter().copied().map(str::to_owned).collect();
    let asked = Child {
        program,
        arguments: &arguments,
        environment: &[],
        starts_in: None,
        folders,
        files: &[],
        network: false,
        memory: has.memory,
        threads: has.threads,
        seconds: Some(120),
        gives_way: has.gives_way,
    };
    let (output, its_output) =
        sysapi::fd::pipe().map_err(|error| Refused::new(Why::Failed, error.to_string()))?;
    let null = open("/devices/null")?;
    let input = has.input.unwrap_or(&null);
    let running = less::start(&asked, [input.as_fd(), its_output.as_fd(), its_output.as_fd()])?;
    Ok((running, File::from(output)))
}

/// Starts this program in a child, which does what `does` says.
fn start(data: &Data, does: &[&str], has: Has<'_>) -> Result<(Running, File), Refused> {
    let opened =
        has.folders.iter().map(|(path, _)| open(path)).collect::<Result<Vec<_>, Refused>>()?;
    let programs = open(&data.programs)?;
    let mut folders = vec![Folder { at: PROGRAMS, change: false, open: programs.as_fd() }];
    folders.extend(has.folders.iter().zip(&opened).map(|(&(at, change), open)| Folder {
        at,
        change,
        open: open.as_fd(),
    }));
    let arguments = [&["child"], does].concat();
    start_program(&data.program, &arguments, &folders, has)
}

/// Starts a child, and waits for its end. What it says of a check that
/// failed is said here too, and counts.
fn told(data: &Data, does: &[&str], has: Has<'_>) -> Result<Told, Box<dyn Error>> {
    let (running, mut output) = start(data, does, has)?;
    let mut said = String::new();
    output.read_to_string(&mut said)?;
    let ended = running.wait()?;
    for line in said.lines().filter(|line| line.contains("FAILED")) {
        println!("{line}");
        FAILURES.fetch_add(1, Ordering::Relaxed);
    }
    Ok(Told { ended, said })
}

/// Why a child was refused; none if it started.
fn refusal(data: &Data, does: &[&str], has: Has<'_>) -> Option<Why> {
    start(data, does, has).err().map(|refused| refused.why)
}

/// The terminal that the app was started from goes to no child.
fn streams(data: &Data) -> Outcome {
    let terminal = io::stdin();
    check!(terminal.is_terminal());
    let terminal = File::from(terminal.as_fd().try_clone_to_owned()?);
    let has = Has { input: Some(&terminal), ..NOTHING };
    let why = refusal(data, &["nothing"], has);
    check!(why == Some(Why::Wrong), why);
    check!(refusal(data, &["nothing"], NOTHING).is_none());
    Ok(())
}

/// What the child can neither read, change nor reach is tried in it
/// ([`child::walls`]).
fn walls(data: &Data) -> Outcome {
    let (given, change) = (data.path("given"), data.path("change"));
    let input = File::open(data.at.join("given/kept"))?;
    let has = Has { folders: &[(&given, false), (&change, true)], input: Some(&input), ..NOTHING };
    // A way to the app, for who may take it.
    let listens = data.path("change/listens");
    let _listener = UnixListener::bind(&listens)?;
    UnixStream::connect(&listens)?;
    let app = process::id().to_string();
    let Told { ended, said } = told(data, &["walls", &data.path(""), &app], has)?;
    check!(ended.status == Some(0), (ended, &said));
    check!(said.contains("the walls hold"), said);
    check!(fs::read_to_string(data.at.join("given/kept"))? == "drink me");
    check!(fs::read_to_string(data.at.join("change/made"))? == "made");
    check!(!data.at.join("change/second").exists());
    Ok(())
}

/// A folder is the one that the app has open, and holds nothing that is kept
/// from the app.
fn folders(data: &Data) -> Outcome {
    // Whatever has the folder's name meanwhile, the child has the one that is
    // open.
    for (folder, who) in [("mine", "mine"), ("other", "other")] {
        fs::create_dir_all(data.at.join(folder))?;
        fs::write(data.at.join(folder).join("who"), who)?;
    }
    let mine = data.path("mine");
    let goes_on = AtomicBool::new(true);
    thread::scope(|scope| -> Outcome {
        // It is opened once, before any name changes.
        let opened = File::open(&mine)?;
        let swaps = scope.spawn(|| swap(&data.at, &goes_on));
        let read = (0..10).map(|_| reads_who(&mine, &opened)).collect::<Vec<_>>();
        goes_on.store(false, Ordering::Relaxed);
        let swapped = swaps.join().map_err(|_| "what swaps the names panicked")??;
        check!(swapped > 0);
        for who in read {
            let who = who?;
            check!(who == "mine", who);
        }
        Ok(())
    })?;

    // A folder that holds places which are covered for the app, or are
    // another's, is refused, and one of alice's beside them is not.
    for (folder, why) in [
        ("", Some(Why::Folder)),
        ("/.config", Some(Why::Folder)),
        ("/.local", Some(Why::Folder)),
        ("/work", None),
    ] {
        let at = format!("{HER_HOME}{folder}");
        let opened = File::open(&at)?;
        let given = [Folder { at: &at, change: false, open: opened.as_fd() }];
        let refused = start_program("/system/commands/true", &[], &given, NOTHING).err();
        let refused = refused.map(|refused| refused.why);
        check!(refused == why, (at, refused));
    }
    Ok(())
}

/// Has `mine` and `other` in `folder` take each other's names over and over,
/// and leaves each with its own: how often.
fn swap(folder: &Path, goes_on: &AtomicBool) -> io::Result<u32> {
    let [mine, other, aside] = ["mine", "other", "aside"].map(|name| folder.join(name));
    let mut count = 0;
    while goes_on.load(Ordering::Relaxed) {
        for _ in 0..2 {
            fs::rename(&mine, &aside)?;
            fs::rename(&other, &mine)?;
            fs::rename(&aside, &other)?;
        }
        count += 1;
    }
    Ok(count)
}

/// What the file `who` says, at the path `at`, in a child that has `folder`
/// there.
fn reads_who(at: &str, folder: &File) -> Result<String, Box<dyn Error>> {
    let given = [Folder { at, change: false, open: folder.as_fd() }];
    let who = format!("{at}/who");
    let (running, mut output) = start_program("/system/commands/cat", &[&who], &given, NOTHING)?;
    let mut said = String::new();
    output.read_to_string(&mut said)?;
    running.wait()?;
    Ok(said)
}

/// A program is found where the child finds it, or not at all.
fn programs(data: &Data) -> Outcome {
    let (hers, keys) = (format!("{HER_HOME}/run.sh"), format!("{HER_HOME}/.ssh/run.sh"));
    for program in [hers.as_str(), &keys, &data.path("secret"), "/system/commands"] {
        let refused = start_program(program, &[], &[], NOTHING).err().map(|refused| refused.why);
        check!(refused == Some(Why::Program), (program, refused));
    }
    // The app itself has the first of them.
    check!(Path::new(&hers).exists());
    Ok(())
}

/// Each limit holds for the child that reaches it, and another child starts
/// meanwhile.
fn limits(data: &Data) -> Outcome {
    let few = Has { threads: 16, ..NOTHING };
    let (many, mut output) = start(data, &["many"], few)?;
    // It has said so once it can start no more, and stays.
    let mut first = [0; 64];
    let read = output.read(&mut first)?;
    let said = String::from_utf8_lossy(&first[..read]).into_owned();
    check!(said.starts_with("full"), said);
    check!(told(data, &["nothing"], NOTHING)?.ended.status == Some(0));
    drop(many);

    let small = Has { memory: 64 << 20, ..NOTHING };
    let Told { ended, said } = told(data, &["eats"], small)?;
    check!(ended.out_of_memory && ended.status != Some(0), (ended, said));
    let Told { ended, said } = told(data, &["fills"], small)?;
    check!(ended.status == Some(0) && said.contains("/tmp is full"), (ended, said));

    // One that gives way has its turn too.
    let calm = Has { gives_way: true, ..NOTHING };
    let Told { ended, said } = told(data, &["nothing"], calm)?;
    check!(ended.status == Some(0), (ended, said));
    Ok(())
}

/// Says how long a child takes from the request to its start, as the middle
/// of some. No limit is checked: an emulated computer is slow.
fn times(data: &Data) -> Outcome {
    let mut times = Vec::new();
    for _ in 0..21 {
        let begins = Instant::now();
        let (running, _output) = start(data, &["nothing"], NOTHING)?;
        times.push(begins.elapsed());
        running.wait()?;
    }
    times.sort();
    println!("{NAME}: a child starts in {} us", times[times.len() / 2].as_micros());
    Ok(())
}

/// What a child leaves behind ends with it, whatever it did to stay. The app
/// runs on, so that alice's shell can look.
fn ends() -> Outcome {
    let data = Data::make()?;
    let begins = Instant::now();
    let Told { ended, said } = told(&data, &["leaves"], NOTHING)?;
    check!(ended.status == Some(0), (ended, &said));
    check!(said.contains("it stays"), said);
    check!(begins.elapsed() < Duration::from_secs(60));
    println!("{NAME}: it has ended");
    thread::sleep(Duration::from_secs(600));
    Ok(())
}

/// Alice's shell ends this app, its runner, or what starts its children, and
/// looks for what the child started. In the last case the app hears of it, and
/// starts another.
fn holds() -> Outcome {
    let data = Data::make()?;
    let (running, mut output) = start(&data, &["stays"], NOTHING)?;
    let mut first = [0; 64];
    let read = output.read(&mut first)?;
    check!(first[..read].starts_with(b"it stays"));
    println!("{NAME}: it stays");
    let ended = running.wait();
    check!(ended.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::UnexpectedEof), ended);
    // What was waiting while the runner saw to it was turned away.
    let until = Instant::now() + Duration::from_secs(30);
    while let Some(why) = refusal(&data, &["nothing"], NOTHING) {
        if Instant::now() > until {
            return Err(format!("no other child starts: {why:?}").into());
        }
        thread::sleep(Duration::from_millis(200));
    }
    println!("{NAME}: another starts");
    Ok(())
}
