// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watches whose builds and machine are the test's own: it hands over the
//! news, and says of each run how that goes.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

use app_build::Error;
use dkv::develop::{News as Said, Refused};

use super::super::tests::{Bench, ended, started, without_times};
use super::*;
use crate::advice::Advice;
use crate::machine::Stop;
use crate::say::hold;

/// Anything happens within this time on the slowest computer that tests.
const COMES: Duration = Duration::from_secs(60);

/// How a run goes on the machine.
#[derive(Clone, Copy)]
enum Goes {
    /// It shows its window and runs until it is told to end.
    Well,
    /// It shows its window, and panics when it is told to end.
    PanicsAtItsEnd,
    /// It starts, and ends with this code and reason.
    Ends(i32, Option<&'static str>),
    /// `bundle develop` does not start it.
    Refused,
    /// The connection is lost.
    Lost,
    /// A later run of the app takes its place.
    Taken,
}

/// A machine that is told how each run goes, and runs one at a time.
struct Desk {
    goes: Mutex<VecDeque<Goes>>,
    /// Told when a run has shown what it shows.
    there: mpsc::Sender<()>,
    sent: AtomicUsize,
    running: AtomicBool,
    /// Where the latest run of the app is kept.
    turn: PathBuf,
}

impl Machine for Desk {
    fn name(&self) -> &str {
        "the test machine"
    }

    fn is_test_machine(&self) -> bool {
        true
    }

    fn send(&self, _: &Path, _: &str) -> Result<u64> {
        self.sent.fetch_add(1, Ordering::SeqCst);
        Ok(0)
    }

    fn run(
        &self,
        _: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32> {
        assert!(!self.running.swap(true, Ordering::SeqCst), "one run at a time");
        let goes = self.goes.lock().unwrap().pop_front().expect("no more runs than that");
        let mut say = |news: Said| hear(Stream::Out, format!("{}\n", news.line()).as_bytes());
        let code = match goes {
            Goes::Well => {
                say(started());
                say(Said::Refused(Refused {
                    permission: Some("notifications".into()),
                    what: "1 notification not shown".into(),
                    asked: false,
                    frames: Vec::new(),
                }));
                say(Said::Shown { after_ms: 41, width: 760, height: 480 });
                self.there.send(()).unwrap();
                stop.blocking_recv();
                say(ended(143, None));
                Ok(143)
            }
            Goes::PanicsAtItsEnd => {
                say(started());
                say(Said::Shown { after_ms: 41, width: 760, height: 480 });
                self.there.send(()).unwrap();
                stop.blocking_recv();
                say(ended(101, Some("panicked: too late")));
                Ok(101)
            }
            Goes::Ends(code, why) => {
                say(started());
                say(ended(code, why));
                Ok(code)
            }
            Goes::Refused => Ok(1),
            Goes::Taken => {
                say(started());
                std::fs::write(&self.turn, "another run").unwrap();
                say(ended(143, None));
                Ok(143)
            }
            Goes::Lost => Err(Error::new("the connection was lost")),
        };
        self.running.store(false, Ordering::SeqCst);
        code
    }

    fn interrupted(&self) -> bool {
        false
    }

    fn read(&self, _: &str, _: u64) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

/// What a test does to a watch while that goes on.
struct Hands {
    events: SyncSender<Event>,
    there: Mutex<mpsc::Receiver<()>>,
    /// Told when the watch hears that a run ended.
    ended: Mutex<mpsc::Receiver<()>>,
    desk: Arc<Desk>,
    folder: PathBuf,
    /// Whether the bundle's folder cannot be made.
    unfit: AtomicBool,
}

impl Hands {
    fn news(&self, news: News) {
        self.events.send(Event::News(news)).unwrap();
    }

    fn files(&self, names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|name| self.folder.join(name)).collect()
    }

    fn begins(&self, names: &[&str]) {
        self.news(News::Building { files: self.files(names), saved: SystemTime::now() });
    }

    fn assets(&self, names: &[&str]) {
        self.news(News::Assets { files: self.files(names), saved: SystemTime::now() });
    }

    fn ends_well(&self) {
        self.news(News::Built {
            programs: vec![self.folder.join("target/notes")],
            saved: SystemTime::now(),
            took: Duration::from_millis(900),
            warnings: Vec::new(),
        });
    }

    fn builds(&self, names: &[&str]) {
        self.begins(names);
        self.ends_well();
    }

    fn fails(&self, problems: Vec<Problem>) {
        self.news(News::Failed { problems, saved: SystemTime::now() });
    }

    /// Waits until the next run is there.
    fn runs(&self) {
        self.there.lock().unwrap().recv_timeout(COMES).expect("the next run");
    }

    /// Waits until the next run has ended.
    fn run_ends(&self) {
        self.ended.lock().unwrap().recv_timeout(COMES).expect("the end of the run");
    }

    fn sent(&self) -> usize {
        self.desk.sent.load(Ordering::SeqCst)
    }

    fn stop(&self) {
        self.events.send(Event::Stop).unwrap();
    }
}

/// Follows an app of `kind` whose runs go as `goes` says, on a machine that
/// is there from the beginning unless it is `late`, while `act` goes on.
/// Gives what the watch ended with and what was said.
fn follow(
    bench: &Bench,
    kind: Kind,
    late: bool,
    goes: &[Goes],
    act: impl FnOnce(&Hands) + Send,
) -> (Result<Option<u8>>, Vec<String>) {
    let (events, heard) = sync_channel(EVENTS);
    let (tell, there) = mpsc::channel();
    let (tell_end, ended) = mpsc::channel();
    let desk = Arc::new(Desk {
        goes: Mutex::new(goes.iter().copied().collect()),
        there: tell,
        sent: AtomicUsize::new(0),
        running: AtomicBool::new(false),
        turn: bench.kept("latest-run-the-test-machine"),
    });
    let folder = bench.folder.path();
    let hands = Hands {
        events: events.clone(),
        there: Mutex::new(there),
        ended: Mutex::new(ended),
        desk: Arc::clone(&desk),
        folder: folder.into(),
        unfit: AtomicBool::new(false),
    };
    let mut stage = |program: &Path| {
        if hands.unfit.load(Ordering::SeqCst) {
            return Err(Error::new("1 to fix before the app can be run"));
        }
        let app = App { program: Some(program.into()), ..bench.app(kind) };
        Ok((app, bench.making()))
    };
    // What the runs say passes here, where the test learns of their ends.
    let (of_runs, passing) = sync_channel(EVENTS);
    std::thread::spawn(move || {
        for event in passing {
            let is_end = matches!(event, Event::Ended(_));
            if events.send(event).is_ok() && is_end {
                // A test that is over listens no more.
                let _ = tell_end.send(());
            }
        }
    });
    std::thread::scope(|scope| {
        scope.spawn(|| act(&hands));
        hold(|| {
            let options = Options::default();
            let machine = (!late).then_some(desk as Arc<dyn Machine>);
            let mut follower =
                Follower::new(&bench.env, &options, folder, &mut stage, of_runs, machine);
            let ended = follower.follow(&heard);
            follower.end_run(&heard);
            ended
        })
    })
}

fn problem(file: Option<PathBuf>) -> Problem {
    Problem {
        level: Level::Error,
        code: Some("E0308".into()),
        message: "`text` needs a `Text`".into(),
        file,
        line: 52,
        column: 14,
        text: "        text(\"No notes yet\")".into(),
        marked: (13, 27),
        rendered: "error: `text` needs a `Text`\n\nCaused by:\n  a reason".into(),
    }
}

/// A line without how many seconds it says, which a test does not know.
fn without_seconds(line: &str) -> &str {
    line.split_once(" in ").map_or(line, |(before, _)| before)
}

#[test]
fn each_version_takes_the_place_of_the_one_before_and_all_are_one_run() {
    let bench = Bench::new("watch-runs");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well; 3], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.builds(&["src/editor.rs"]);
        hands.runs();
        hands.builds(&["src/editor.rs", "src/library.rs", "src/main.rs"]);
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = without_times(&said);
    let folder = shown_path(bench.folder.path(), std::env::home_dir().as_deref());
    assert_eq!(said[0], format!("running  Counter on the test machine, following {folder}"));
    assert_eq!(said[1], "refused: notifications, 1 notification not shown");
    assert_eq!(without_seconds(said[2]), "src/editor.rs      shown", "the refusal is said once");
    assert_eq!(without_seconds(said[3]), "src/editor.rs and 2 more  shown");
    assert!(said[4].contains("Counter was refused 1 thing"), "{said:?}");
    assert_eq!(said.iter().filter(|line| line.contains("was refused")).count(), 1);
    let kept = Advice::read(bench.folder.path(), Some(&bench.folder.path().join("target")));
    assert_eq!(kept.unwrap().unwrap().runs.len(), 1);
    assert!(bench.reports().is_empty(), "a version that was replaced is no bad end");
}

#[test]
fn code_that_does_not_build_leaves_the_app_and_says_what_is_wrong_where() {
    let bench = Bench::new("watch-wrong");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.begins(&["src/editor.rs"]);
        let file = hands.folder.join("src/editor.rs");
        hands.fails(vec![problem(Some(file)), problem(None)]);
        hands.news(News::Unchanged);
        hands.news(News::Unchanged);
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = without_times(&said);
    assert_eq!(
        said[2..11],
        [
            "src/editor.rs      does not build, the app stays as it is",
            "",
            "error: `text` needs a `Text`",
            "  src/editor.rs:52    text(\"No notes yet\")",
            "                           ^^^^^^^^^^^^^^",
            "error: `text` needs a `Text`",
            "  Caused by:",
            "    a reason",
            "as it was built before",
        ]
    );
    assert!(said[11].contains("was refused"), "it is said once: {said:?}");
}

#[test]
fn what_the_app_reads_is_sent_at_once_or_with_the_build_that_goes_on() {
    let bench = Bench::new("watch-assets");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well; 4], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.assets(&["i18n/de/main.ftl"]);
        hands.runs();
        assert_eq!(hands.sent(), 2);
        hands.begins(&["src/main.rs"]);
        hands.assets(&["i18n/de/main.ftl"]);
        hands.ends_well();
        hands.runs();
        assert_eq!(hands.sent(), 3);
        // The build that goes on turns out to change nothing.
        hands.begins(&["src/main.rs"]);
        hands.assets(&["icon.svg"]);
        hands.news(News::Unchanged);
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = without_times(&said);
    let shown: Vec<_> = said[2..5].iter().map(|line| without_seconds(line)).collect();
    assert_eq!(
        shown,
        [
            "i18n/de/main.ftl   shown",
            "i18n/de/main.ftl and 1 more  shown",
            "icon.svg           shown"
        ]
    );
}

#[test]
fn an_app_that_ends_says_why_and_starts_again_at_the_next_change() {
    let bench = Bench::new("watch-ends");
    let goes = [
        Goes::Ends(101, Some("panicked: no notes")),
        Goes::Ends(0, None),
        Goes::Refused,
        Goes::Well,
    ];
    let (code, said) = follow(&bench, Kind::App, false, &goes, |hands| {
        for _ in 0..3 {
            hands.builds(&["src/main.rs"]);
            hands.run_ends();
        }
        hands.builds(&["src/main.rs"]);
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = said.join("\n");
    assert!(said.contains("Counter 0.1.0 with code 101: panicked: no notes"), "{said}");
    assert!(said.contains("\nended    with code 0\nwaiting  for a change"), "{said}");
    assert!(said.contains("src/main.rs        shown in "), "{said}");
    assert_eq!(bench.reports().len(), 1);
}

#[test]
fn an_app_that_panics_as_the_next_version_comes_says_so() {
    let bench = Bench::new("watch-panics");
    let goes = [Goes::PanicsAtItsEnd, Goes::Well];
    let (code, said) = follow(&bench, Kind::App, false, &goes, |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.builds(&["src/main.rs"]);
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = said.join("\n");
    assert!(said.contains("Counter 0.1.0 with code 101: panicked: too late"), "{said}");
    assert!(!said.contains("waiting"), "the next one starts at once: {said}");
    assert!(said.contains("src/main.rs        shown in "), "{said}");
}

#[test]
fn a_command_and_a_service_are_there_when_they_start() {
    for kind in [Kind::Command, Kind::Service] {
        let bench = Bench::new("watch-command");
        let goes = [Goes::Well, Goes::Ends(3, None)];
        let (code, said) = follow(&bench, kind, false, &goes, |hands| {
            hands.builds(&[]);
            hands.runs();
            hands.builds(&["src/main.rs"]);
            hands.run_ends();
            hands.run_ends();
            hands.stop();
        });
        assert_eq!(code.unwrap(), None);
        let said = said.join("\n");
        assert!(said.contains("src/main.rs        started in "), "{said}");
        let quiet = said.contains("ended    with code 3\n");
        assert_eq!(quiet, kind == Kind::Command, "a service that ends has failed: {said}");
    }
}

#[test]
fn a_machine_that_is_late_is_waited_for_and_one_that_never_comes_ends_the_watch() {
    let bench = Bench::new("watch-late");
    let (code, said) = follow(&bench, Kind::App, true, &[Goes::Well], |hands| {
        hands.builds(&[]);
        let machine = Box::new(Shared(Arc::clone(&hands.desk)));
        hands.events.send(Event::Opened(Ok(machine), vec!["started  it".into()])).unwrap();
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    assert_eq!(said[..2], ["waiting  for the test machine", "started  it"]);
    assert!(said[2].starts_with("running  Counter"), "{said:?}");
    let (code, _) = follow(&bench, Kind::App, true, &[], |hands| {
        hands.builds(&[]);
        let why = Err(Error::new("no QEMU"));
        hands.events.send(Event::Opened(why, Vec::new())).unwrap();
    });
    assert_eq!(code.unwrap_err().message, "no QEMU");
}

/// The machine of the test in a box of its own, as opening one gives it.
struct Shared(Arc<Desk>);

impl Machine for Shared {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn is_test_machine(&self) -> bool {
        self.0.is_test_machine()
    }

    fn send(&self, from: &Path, to: &str) -> Result<u64> {
        self.0.send(from, to)
    }

    fn run(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32> {
        self.0.run(words, hear, stop)
    }

    fn interrupted(&self) -> bool {
        self.0.interrupted()
    }

    fn read(&self, path: &str, most: u64) -> Result<Vec<u8>> {
        self.0.read(path, most)
    }
}

#[test]
fn a_later_run_of_the_app_ends_the_watch() {
    let bench = Bench::new("watch-taken");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Taken], |hands| {
        hands.builds(&[]);
    });
    assert_eq!(code.unwrap(), None);
    assert_eq!(said.last().unwrap(), &format!("ended    {STARTED_BY_ANOTHER}"));
    assert!(bench.reports().is_empty());
}

#[test]
fn an_app_that_cannot_be_made_leaves_the_one_that_runs() {
    let bench = Bench::new("watch-unfit");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well; 2], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.unfit.store(true, Ordering::SeqCst);
        hands.assets(&["bundle.toml"]);
        hands.assets(&["bundle.toml"]);
        hands.news(News::Moved("libc 0.2.180 to 0.2.186".into()));
        assert_eq!(hands.sent(), 1);
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = without_times(&said);
    assert_eq!(said[2], "bundle.toml        cannot be run, the app stays as it is");
}

#[test]
fn ctrl_c_before_the_app_ran_and_a_machine_that_is_lost_end_the_watch() {
    let bench = Bench::new("watch-over");
    let (code, _) = follow(&bench, Kind::App, true, &[], |hands| {
        hands.begins(&[]);
        hands.stop();
    });
    assert_eq!(code.unwrap(), Some(130));
    let (code, _) = follow(&bench, Kind::App, false, &[Goes::Lost], |hands| hands.builds(&[]));
    assert_eq!(code.unwrap_err().message, "the connection was lost");
}

#[test]
fn a_later_build_says_only_what_the_last_one_did_not() {
    for (line, usual) in [
        ("   Compiling notes v0.1.0 (/home/alex/notes)", true),
        ("    Finished `dukovo-run` profile [optimized + debuginfo] target(s) in 0.51s", true),
        ("   Compiling serde v1.0.229", false),
        ("    Blocking waiting for file lock on build directory", false),
        (" Downloading crates ...", false),
    ] {
        assert_eq!(is_usual(line), usual, "{line}");
    }
}

#[test]
fn the_marks_stand_below_what_they_are_about() {
    let of =
        |text: &str, marked| marked_text(&Problem { text: text.into(), marked, ..problem(None) });
    let say = |text: &str, marks: &str| (text.to_string(), marks.to_string());
    assert_eq!(of("    let x = y;", (12, 13)), say("let x = y;", "        ^"));
    assert_eq!(of("\t\tx", (2, 3)), say("x", "^"));
    assert_eq!(of("    x", (0, 90)), say("x", "^"));
    assert_eq!(of("x", (1, 1)), say("x", " ^"), "what is missing at the end");
    assert_eq!(of("", (0, 0)), say("", ""));
}
