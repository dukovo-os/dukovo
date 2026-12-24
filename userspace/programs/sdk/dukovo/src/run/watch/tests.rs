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
    /// It starts, as an app does that tells nothing of its window, and runs
    /// until it is told to end.
    Starts,
    /// The same, and it says that it hears what it is told.
    Hears,
    /// The same, after it said this of the recording it begins with.
    Plays(&'static str),
    /// It hears too, and asks for a test of a recording of this many bytes
    /// and more.
    AsksForATest(usize),
    /// It hears too, and says as it ends why its recording could not be left.
    Loses(&'static str),
    /// It shows its window, and panics when it is told to end.
    PanicsAtItsEnd,
    /// It shows its window, and ends when it is told so for the second time.
    WhenToldTwice,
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
    /// The versions whose sending has begun.
    sent: AtomicUsize,
    /// Sending goes on while a test has this.
    sending: Mutex<()>,
    /// How often the app was told to read its words again.
    told: AtomicUsize,
    /// Whether it cannot be told any more.
    gone: AtomicBool,
    /// What each run was asked of its past.
    asks: Mutex<Vec<String>>,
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
        // A test that failed meanwhile says so itself.
        drop(self.sending.lock());
        Ok(0)
    }

    fn run(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32> {
        if words[0] == "kill" {
            assert_eq!(words, ["kill", "-USR1", "77"]);
            self.told.fetch_add(1, Ordering::SeqCst);
            return Ok(i32::from(self.gone.load(Ordering::SeqCst)));
        }
        if words[0] == "env" {
            self.asks.lock().unwrap().push(words[1].clone());
        }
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
            Goes::Starts
            | Goes::Hears
            | Goes::Plays(_)
            | Goes::AsksForATest(_)
            | Goes::Loses(_) => {
                let Said::Started { id, name, version, .. } = started() else { unreachable!() };
                say(Said::Started { id, name, version, process: Some(77) });
                if let Goes::Plays(played) = goes {
                    say(Said::Err { text: format!("dukovo-played: {played}\n") });
                }
                if !matches!(goes, Goes::Starts) {
                    say(Said::Err { text: "dukovo-hears: SIGUSR1\n".into() });
                }
                if let Goes::AsksForATest(size) = goes {
                    let recording = recording_of(size);
                    let asks = json!({ "step": 118, "recording": recording });
                    let line = format!("dukovo-test: {asks}\nand goes on\n");
                    // As it is read there.
                    for piece in line.as_bytes().chunks(16 << 10) {
                        say(Said::Err { text: String::from_utf8(piece.to_vec()).unwrap() });
                    }
                }
                self.there.send(()).unwrap();
                stop.blocking_recv();
                if let Goes::Loses(why) = goes {
                    let text = format!("dukovo-played: {{\"unkept\":\"{why}\"}}\n");
                    say(Said::Err { text });
                }
                say(ended(0, None));
                Ok(0)
            }
            Goes::PanicsAtItsEnd => {
                say(started());
                say(Said::Shown { after_ms: 41, width: 760, height: 480 });
                self.there.send(()).unwrap();
                stop.blocking_recv();
                say(ended(101, Some("panicked: too late")));
                Ok(101)
            }
            Goes::WhenToldTwice => {
                say(started());
                say(Said::Shown { after_ms: 41, width: 760, height: 480 });
                self.there.send(()).unwrap();
                stop.blocking_recv();
                stop.blocking_recv();
                Ok(137)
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
    key: key::Key,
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
        self.news(built(&self.folder, Vec::new()));
    }

    fn builds(&self, names: &[&str]) {
        self.begins(names);
        self.ends_well();
    }

    /// Builds another program, in a folder that no run is being made of.
    fn builds_another(&self) {
        self.has("bin/counter", &format!("#!/bin/sh\n# {}\n", self.sent()));
        self.builds(&["src/editor.rs"]);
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

    /// Has the next version's folder hold the file `name` with `text`.
    fn has(&self, name: &str, text: &str) {
        let bundle = self.folder.join("bundle");
        let file = bundle.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
        pack::sign(&bundle, self.key.secret(), 0).unwrap();
    }

    /// What the runs so far were asked of their past.
    fn asks(&self) -> Vec<String> {
        self.desk.asks.lock().unwrap().clone()
    }

    /// Waits until the app was told `times` times to read its words again.
    fn is_told(&self, times: usize) {
        until("the word that there are others", || self.desk.told.load(Ordering::SeqCst) == times);
    }

    fn sent(&self) -> usize {
        self.desk.sent.load(Ordering::SeqCst)
    }

    /// Waits until the sending of version `number` has begun.
    fn sends(&self, number: usize) {
        until("the next version", || self.sent() == number);
    }

    /// Has the app that runs write `line`, for which there is room as soon
    /// as the watch hears what was written before.
    fn writes(&self, line: &str) {
        let line = format!("{}\n", Said::Out { text: format!("{line}\n") }.line());
        until("room for a line of the app", || {
            self.events.try_send(Event::Heard(Stream::Out, line.clone().into())).is_ok()
        });
    }

    fn stop(&self) {
        self.events.send(Event::Stop).unwrap();
    }
}

/// The text of a recording of `size` bytes and more.
fn recording_of(size: usize) -> String {
    "{\"runs\":\"notes.new\"}\n".repeat(size / 20)
}

/// Waits for `what`, which is there once `is_there` says so.
fn until(what: &str, is_there: impl Fn() -> bool) {
    let began = Instant::now();
    while !is_there() {
        assert!(began.elapsed() < COMES, "{what} does not come");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn built(folder: &Path, warnings: Vec<Problem>) -> News {
    News::Built {
        programs: vec![folder.join("target/notes")],
        saved: SystemTime::now(),
        took: Duration::from_millis(900),
        warnings,
    }
}

/// A desk whose runs go as `goes` says, and what hears that one is there.
fn desk(bench: &Bench, goes: &[Goes]) -> (Arc<Desk>, mpsc::Receiver<()>) {
    let (tell, there) = mpsc::channel();
    let desk = Desk {
        goes: Mutex::new(goes.iter().copied().collect()),
        there: tell,
        sent: AtomicUsize::new(0),
        sending: Mutex::new(()),
        told: AtomicUsize::new(0),
        gone: AtomicBool::new(false),
        asks: Mutex::new(Vec::new()),
        running: AtomicBool::new(false),
        turn: bench.kept("latest-run-the-test-machine"),
    };
    (Arc::new(desk), there)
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
    let (tell_end, ended) = mpsc::channel();
    let (desk, there) = desk(bench, goes);
    let folder = bench.folder.path();
    // All events pass here in one order, and the test learns of the ends of
    // the runs.
    let (passes, passing) = sync_channel(EVENTS);
    let hands = Hands {
        events: passes.clone(),
        there: Mutex::new(there),
        ended: Mutex::new(ended),
        desk: Arc::clone(&desk),
        folder: folder.into(),
        key: key::get(&bench.env).unwrap(),
        unfit: AtomicBool::new(false),
    };
    let mut stage = |program: &Path| {
        if hands.unfit.load(Ordering::SeqCst) {
            return Err(Error::new("1 to fix before the app can be run"));
        }
        let app = App { program: Some(program.into()), ..bench.app(kind) };
        Ok((app, bench.making()))
    };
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
        scope.spawn(|| {
            if let Err(why) = catch_unwind(AssertUnwindSafe(|| act(&hands))) {
                // The watch would wait for ever for the rest of a test that
                // failed.
                hands.stop();
                resume_unwind(why);
            }
        });
        hold(|| {
            let options = Options { watched: true, ..Options::default() };
            let machine = (!late).then_some(desk as Arc<dyn Machine>);
            let mut follower =
                Follower::new(&bench.env, &options, folder, &mut stage, passes, heard, machine);
            let ended = follower.follow();
            follower.end_run();
            ended
        })
    })
}

/// Has `act` hand each event to the watch of an app whose runs go as `goes`
/// says, so that what they tell is heard when `act` wants it. Gives what was
/// said.
fn by_hand(
    bench: &Bench,
    goes: &[Goes],
    act: impl FnOnce(&mut Follower<'_>, &Desk, &mpsc::Receiver<()>),
) -> Vec<String> {
    let (events, heard) = sync_channel(EVENTS);
    let (desk, there) = desk(bench, goes);
    let (options, folder) = (Options::default(), bench.folder.path());
    let mut stage = |_: &Path| Ok((bench.app(Kind::App), bench.making()));
    let machine = Some(Arc::clone(&desk) as Arc<dyn Machine>);
    let mut follower =
        Follower::new(&bench.env, &options, folder, &mut stage, events, heard, machine);
    let ((), said) = hold(|| act(&mut follower, &desk, &there));
    said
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
fn a_version_says_what_it_kept_of_where_the_one_before_it_stood() {
    let bench = Bench::new("watch-plays");
    let runs = [
        Goes::Hears,
        Goes::Plays(r#"{"steps":230,"of":230}"#),
        Goes::Plays(r#"{"steps":214,"of":230,"why":"`AddNote` takes one thing more"}"#),
        Goes::Plays(r#"{"error":"it is of another app"}"#),
    ];
    let (code, said) = follow(&bench, Kind::App, false, &runs, |hands| {
        hands.builds(&[]);
        hands.runs();
        for _ in 1..runs.len() {
            hands.builds_another();
            hands.runs();
        }
        let next = "DUKUI_RECORD=next";
        assert_eq!(hands.asks(), ["DUKUI_RECORD=1", next, next, next]);
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = &without_times(&said)[1..];
    assert_eq!(without_seconds(said[0]), "src/editor.rs      shown");
    assert!(said[0].ends_with(" s, everything kept"), "{said:?}");
    assert_eq!(said[1], "src/editor.rs      kept up to step 214 of 230:");
    assert_eq!(said[2].trim(), "`AddNote` takes one thing more");
    assert_eq!(said[3], "src/editor.rs      begun anew:");
    assert_eq!(said[4].trim(), "it is of another app");
    assert!(!said.iter().any(|line| line.contains("dukovo-played")), "{said:?}");
}

#[test]
fn why_nothing_was_left_is_said_by_the_version_that_did_not_leave_it() {
    let bench = Bench::new("watch-unkept");
    let runs = [Goes::Loses("the disk is full"), Goes::Plays(r#"{"error":"nothing was left"}"#)];
    let (code, said) = follow(&bench, Kind::App, false, &runs, |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.builds_another();
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = &without_times(&said)[1..];
    assert_eq!(said[0], "src/editor.rs      begun anew:");
    assert_eq!(said[1].trim(), "the disk is full");
}

#[test]
fn a_version_goes_on_where_one_stood_that_was_ended_for_it_and_only_there() {
    let bench = Bench::new("watch-goes-on");
    let runs = [
        // It leaves its recording,
        Goes::Hears,
        // which this one has not taken before the next one comes.
        Goes::Starts,
        Goes::Hears,
        // This one ends by itself, perhaps for what it was given to play.
        Goes::Ends(101, Some("panicked: oh no")),
        Goes::Hears,
    ];
    let (code, _) = follow(&bench, Kind::App, false, &runs, |hands| {
        hands.builds(&[]);
        hands.runs();
        for _ in 0..2 {
            hands.builds_another();
            hands.runs();
        }
        (0..2).for_each(|_| hands.run_ends());
        hands.builds_another();
        (0..2).for_each(|_| hands.run_ends());
        hands.builds_another();
        hands.runs();
        let (first, next) = ("DUKUI_RECORD=1", "DUKUI_RECORD=next");
        assert_eq!(hands.asks(), [first, next, next, next, first]);
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
}

#[test]
fn an_app_that_asks_for_a_test_gets_it_in_the_project() {
    let bench = Bench::new("watch-test");
    let project = |file: &str| bench.folder.path().join(file);
    std::fs::create_dir(project("src")).unwrap();
    for (file, text) in [
        ("Cargo.toml", "[package]\nname = \"counter\"\n"),
        ("src/main.rs", "fn counter() -> App {}\n#[cfg(test)]\nmod tests;\n"),
        ("src/tests.rs", "use super::*;\n"),
    ] {
        std::fs::write(project(file), text).unwrap();
    }
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::AsksForATest(900_000)], |hands| {
        hands.builds(&[]);
        hands.runs();
        until("the test", || {
            let tests = std::fs::read_to_string(project("src/tests.rs"));
            tests.is_ok_and(|tests| tests.contains("fn after_step_118() {"))
        });
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let file = Path::new("src").join("tests.rs");
    let made = "made     the test after_step_118, whose last line you write: ";
    assert!(said.contains(&format!("{made}{}:14", file.display())), "{said:?}");
    assert!(!said.iter().any(|line| line.contains("dukovo-test")), "it is no word of the app's");
    assert!(said.iter().any(|line| line.ends_with("  and goes on")), "{said:?}");
    let recording = std::fs::read_to_string(project("tests/recordings/step-118.jsonl"));
    assert!(recording.unwrap() == recording_of(900_000), "the recording is another");
}

#[test]
fn an_app_that_tells_nothing_of_its_window_is_said_to_have_started() {
    let bench = Bench::new("watch-silent");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Starts; 2], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.builds(&["src/editor.rs"]);
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    assert_eq!(without_seconds(without_times(&said)[1]), "src/editor.rs      started");
}

#[test]
fn an_app_that_hears_it_reads_other_words_and_runs_on() {
    let bench = Bench::new("watch-words");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Hears; 3], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.has("i18n/de/main.ftl", "title = Zähler\n");
        hands.assets(&["i18n/de/main.ftl"]);
        hands.is_told(1);
        // Another program with the same words begins, as it always does.
        hands.has("bin/counter", "#!/bin/sh\ntrue\n");
        hands.builds(&["src/main.rs"]);
        hands.runs();
        // An app that is gone cannot be told.
        hands.desk.gone.store(true, Ordering::SeqCst);
        hands.has("i18n/de/main.ftl", "title = Zählwerk\n");
        hands.assets(&["i18n/de/main.ftl"]);
        hands.runs();
        assert_eq!((hands.sent(), hands.desk.told.load(Ordering::SeqCst)), (4, 2));
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = &without_times(&said)[1..];
    let shown: Vec<_> = said[..3].iter().map(|line| without_seconds(line)).collect();
    assert_eq!(
        shown,
        ["i18n/de/main.ftl   shown", "src/main.rs        shown", "i18n/de/main.ftl   shown"]
    );
    assert!(!said.iter().any(|line| line.contains("dukovo-hears")), "{said:?}");
}

#[test]
fn an_app_that_does_not_hear_it_is_started_again_for_other_words() {
    let bench = Bench::new("watch-deaf");
    let (code, _) = follow(&bench, Kind::App, false, &[Goes::Well; 2], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.has("i18n/de/main.ftl", "title = Zähler\n");
        hands.assets(&["i18n/de/main.ftl"]);
        hands.runs();
        assert_eq!(hands.desk.told.load(Ordering::SeqCst), 0);
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
}

#[test]
fn code_that_does_not_build_leaves_the_app_and_says_what_is_wrong_where() {
    let bench = Bench::new("watch-wrong");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.begins(&["src/editor.rs"]);
        let file = hands.folder.join("src/editor.rs");
        let of_cargo = Problem {
            level: Level::Warning,
            message: "unused manifest key: dependecies".into(),
            rendered: "warning: unused manifest key: dependecies".into(),
            ..problem(None)
        };
        let of_the_code = Problem { level: Level::Warning, ..problem(Some(file.clone())) };
        hands.fails(vec![problem(Some(file)), problem(None), of_cargo, of_the_code]);
        hands.news(News::Unchanged);
        hands.news(News::Unchanged);
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = without_times(&said);
    assert_eq!(
        said[2..12],
        [
            "src/editor.rs      does not build, the app stays as it is",
            "",
            "error: `text` needs a `Text`",
            "  src/editor.rs:52    text(\"No notes yet\")",
            "                           ^^^^^^^^^^^^^^",
            "error: `text` needs a `Text`",
            "  Caused by:",
            "    a reason",
            "warning: unused manifest key: dependecies",
            "as it was built before",
        ]
    );
    assert!(said[12].contains("was refused"), "it is said once: {said:?}");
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
    assert!(said.contains("src/main.rs        started in "), "{said}");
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
        hands.events.send(Event::Opened(Ok(machine))).unwrap();
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    assert_eq!(said[0], "waiting  for the test machine");
    assert!(said[1].starts_with("running  Counter"), "{said:?}");
    let (code, _) = follow(&bench, Kind::App, true, &[], |hands| {
        hands.builds(&[]);
        let why = Err(Error::new("no QEMU"));
        hands.events.send(Event::Opened(why)).unwrap();
    });
    assert_eq!(code.unwrap_err().message, "no QEMU");
}

#[test]
fn what_a_starting_machine_says_waits_for_the_first_build() {
    let bench = Bench::new("watch-starting");
    let said = by_hand(&bench, &[], |follower, _, _| {
        follower.machine = None;
        let starting = Arc::clone(&follower.starting);
        starting.during(|| bench.env.say.news(Tone::Good, "starting", "it", &[]));
        bench.env.say.news(Tone::Faint, "building", "it", &[]);
        follower.hear(Event::News(built(bench.folder.path(), Vec::new()))).unwrap();
    });
    assert_eq!(said, ["building it", "starting it"], "and nothing says that it is waited for");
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
        hands.stop();
        hands.run_ends();
        assert_eq!(hands.sent(), 1);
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
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well, Goes::Lost], |hands| {
        hands.builds(&[]);
        hands.runs();
        hands.builds(&["src/main.rs"]);
    });
    assert_eq!(code.unwrap_err().message, "the connection was lost");
    let refused = said.iter().any(|line| line.contains("was refused"));
    assert!(refused, "what the first run showed is told: {said:?}");
}

/// Both go over one connection, which stands still while nobody takes what
/// the app writes.
#[test]
fn what_the_app_writes_is_shown_while_the_next_version_is_sent() {
    let bench = Bench::new("watch-talks");
    let lines: Vec<String> = (0..4 * EVENTS).map(|line| format!("line {line}")).collect();
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well; 2], |hands| {
        hands.builds(&[]);
        hands.runs();
        let sending = hands.desk.sending.lock().unwrap();
        hands.builds(&["src/main.rs"]);
        hands.sends(2);
        // A save meanwhile is heard after the version that is sent.
        hands.begins(&["src/editor.rs"]);
        lines.iter().for_each(|line| hands.writes(line));
        drop(sending);
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let said = without_times(&said);
    let from = said.iter().position(|line| *line == "line 0").unwrap();
    assert_eq!(said[from..from + lines.len()], lines);
    assert_eq!(without_seconds(said[from + lines.len()]), "src/main.rs        shown");
}

#[test]
fn ctrl_c_while_a_version_is_sent_ends_the_app_at_once_and_starts_none() {
    let bench = Bench::new("watch-sent-over");
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well], |hands| {
        hands.builds(&[]);
        hands.runs();
        let sending = hands.desk.sending.lock().unwrap();
        hands.builds(&["src/main.rs"]);
        hands.sends(2);
        hands.stop();
        hands.run_ends();
        drop(sending);
    });
    assert_eq!(code.unwrap(), None);
    assert!(said.last().unwrap().contains("was refused"), "{said:?}");
    let (code, _) = follow(&bench, Kind::App, false, &[], |hands| {
        let sending = hands.desk.sending.lock().unwrap();
        hands.builds(&[]);
        hands.sends(1);
        hands.stop();
        drop(sending);
    });
    assert_eq!(code.unwrap(), Some(130));
}

#[test]
fn the_app_stays_as_it_is_is_said_only_of_one_that_stays() {
    let bench = Bench::new("watch-stays");
    let said = by_hand(&bench, &[Goes::Well], |follower, _, there| {
        let folder = bench.folder.path();
        follower.hear(Event::News(built(folder, Vec::new()))).unwrap();
        there.recv_timeout(COMES).unwrap();
        let fails = |follower: &mut Follower<'_>| {
            let files = vec![folder.join("src/main.rs")];
            let saved = SystemTime::now();
            follower.hear(Event::News(News::Building { files, saved })).unwrap();
            let problems = Vec::new();
            follower.hear(Event::News(News::Failed { problems, saved })).unwrap();
        };
        fails(follower);
        // The next version is there, for which the app is told to end.
        follower.hear(Event::News(built(folder, Vec::new()))).unwrap();
        fails(follower);
        follower.hear(Event::Stop).unwrap();
        fails(follower);
        follower.end_run();
    });
    let said = without_times(&said);
    let fails: Vec<_> = said.iter().filter(|line| line.contains("does not build")).collect();
    assert_eq!(
        fails,
        [
            &"src/main.rs        does not build, the app stays as it is",
            &"src/main.rs        does not build",
        ],
        "and nothing after Ctrl+C"
    );
}

#[test]
fn ctrl_c_while_the_app_is_waited_for_ends_it_at_once() {
    let bench = Bench::new("watch-deaf");
    by_hand(&bench, &[Goes::WhenToldTwice], |follower, desk, there| {
        follower.hear(Event::News(built(bench.folder.path(), Vec::new()))).unwrap();
        there.recv_timeout(COMES).unwrap();
        follower.events.send(Event::Stop).unwrap();
        follower.end_run();
        assert!(!desk.running.load(Ordering::SeqCst));
    });
}

#[cfg(unix)]
#[test]
fn a_second_ctrl_c_ends_dukovo_and_the_watch_though_nobody_hears_it() {
    let test = std::env::current_exe().unwrap();
    let out = std::process::Command::new(test)
        .args(["--exact", "run::watch::tests::pressed_twice", "--ignored", "--nocapture"])
        .env("PRESSED_TWICE", "1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(130), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("the watch ends"), "{out:?}");
}

/// A `dukovo` that waits for something else when Ctrl+C is pressed.
#[cfg(unix)]
#[test]
#[ignore = "a program of another test, which starts it itself"]
fn pressed_twice() {
    use rustix::process::{Signal, getpid, kill_process};

    if std::env::var_os("PRESSED_TWICE").is_none() {
        return;
    }
    let press = || kill_process(getpid(), Signal::INT).unwrap();
    // Ctrl+C ends no program that hears it, which the watch does a little
    // after it was asked to.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let kind = tokio::signal::unix::SignalKind::interrupt();
    let _heard = runtime.block_on(async { tokio::signal::unix::signal(kind).unwrap() });
    let (events, heard) = sync_channel(1);
    hear_ctrl_c(events.clone(), || println!("the watch ends"));
    until("the first Ctrl+C", || {
        press();
        matches!(heard.recv_timeout(Duration::from_millis(500)), Ok(Event::Stop))
    });
    // There is no room for another event.
    events.send(Event::Done).unwrap();
    press();
    std::thread::sleep(COMES);
}

#[test]
fn a_warning_is_said_again_only_of_another_file() {
    let bench = Bench::new("watch-warnings");
    let warning = |file: &str, number: usize, line| Problem {
        level: Level::Warning,
        message: format!("unused variable: `x{number}`"),
        line,
        ..problem(Some(bench.folder.path().join(file)))
    };
    let warnings = |line| (0..10).map(|number| warning("src/main.rs", number, line)).collect();
    let (code, said) = follow(&bench, Kind::App, false, &[Goes::Well; 3], |hands| {
        hands.news(built(&hands.folder, warnings(52)));
        hands.runs();
        hands.news(built(&hands.folder, warnings(53)));
        hands.runs();
        let mut more: Vec<Problem> = warnings(53);
        more.push(warning("src/editor.rs", 3, 7));
        hands.news(built(&hands.folder, more));
        hands.runs();
        hands.stop();
    });
    assert_eq!(code.unwrap(), None);
    let of = |start: &str| said.iter().filter(|line| line.starts_with(start)).count();
    assert_eq!(of("warning: unused variable"), PROBLEMS_SHOWN + 1, "{said:?}");
    assert_eq!((of("and 2 more"), of("and ")), (1, 1), "{said:?}");
    assert_eq!(of("  src/editor.rs:7 "), 1, "{said:?}");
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
