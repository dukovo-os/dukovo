// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use super::sink::Sink;
use super::{Counts, Frame, counts, cpus_named};
use crate::prelude::*;
use crate::render::Record;
use crate::testing::TestApp;
use crate::{Attributes, Commands};

/// A folder of its own for one test's socket, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("dukui-measure-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn socket(&self) -> PathBuf {
        self.0.join("frames")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Left behind, it is a folder of the temporary files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn frame() -> Frame {
    let record = Record {
        number: 7,
        input: Some(123),
        build: Some((100, 140)),
        render: 150,
        commit: 190,
        predicted: 200,
        presented: Some(201),
        damage: 640,
        layers: 2,
        ..Record::default()
    };
    let counts = Counts {
        views: 3,
        elements: 40,
        nodes: 5,
        shaped: 1,
        pixels: 640,
        copied: 2560,
        allocations: 90,
        allocated: 4096,
        urgent: 1,
        urgent_jobs: 2,
        pictures: 3,
        ..Counts::default()
    };
    Frame { window: 1, record, counts, lost: 0 }
}

#[test]
fn a_frame_s_line_reads_back_as_the_frame() {
    let line = frame().to_string();
    assert_eq!(
        line,
        "frame window=1 number=7 input=123 configured=- built=100,140 render=150 commit=190 \
         predicted=200 presented=201 discarded=0 damage=640 made=0 layers=2 views=3 elements=40 \
         nodes=5 shaped=1 glyphs=0 pixels=640 copied=2560 allocations=90 allocated=4096 lock_ns=0 \
         urgent=1 patient=0 blocking_urgent=0 blocking_patient=0 urgent_jobs=2 patient_jobs=0 \
         blocking_urgent_jobs=0 blocking_patient_jobs=0 pictures=3"
    );
    assert_eq!(line.parse(), Ok(frame()));
    let other = Frame {
        record: Record { input: None, build: None, discarded: true, ..frame().record },
        lost: 3,
        ..frame()
    };
    assert!(other.to_string().ends_with(" lost=3"));
    assert_eq!(other.to_string().parse(), Ok(other));
}

#[test]
fn a_line_that_is_not_a_frame_s_is_refused() {
    let line = frame().to_string();
    for wrong in [
        String::new(),
        line.replace("frame ", "frames "),
        line.replace(" nodes=5", ""),
        line.replace("nodes=5", "nodes=many"),
        line.replace("built=100,140", "built=100"),
        format!("{line} nodes=5"),
        format!("{line} other=1"),
    ] {
        assert!(wrong.parse::<Frame>().is_err(), "{wrong:?}");
    }
}

#[test]
fn a_pool_s_cpus_are_named_by_a_number_above_nothing() {
    assert_eq!(cpus_named(Some("8")), Some(8));
    for none in [None, Some(""), Some("0"), Some("-1"), Some("four")] {
        assert_eq!(cpus_named(none), None, "{none:?}");
    }
}

#[test]
fn with_no_socket_named_nothing_is_opened() {
    assert!(!Sink::open(None).is_open());
    assert!(!Sink::open(Some(OsStr::new(""))).is_open());
}

#[test]
fn a_socket_nobody_reads_holds_nothing_up_and_the_lost_lines_are_counted() {
    let folder = Folder::new("unread");
    let listener = UnixListener::bind(folder.socket()).unwrap();
    let mut sink = Sink::open(Some(folder.socket().as_os_str()));
    let (mut reader, _) = listener.accept().unwrap();
    // Far more lines than a socket holds: a sink that waited would hang here.
    for _ in 0..20_000 {
        sink.send(&frame());
    }
    assert!(sink.is_open());
    // The reader catches up, and the next line says what it missed.
    reader.set_nonblocking(true).unwrap();
    let mut read = Vec::new();
    // Nothing more to read ends it with an error.
    let _ = reader.read_to_end(&mut read);
    sink.send(&frame());
    let _ = reader.read_to_end(&mut read);
    let text = String::from_utf8(read).unwrap();
    let frames: Vec<Frame> = text.lines().map(|line| line.parse().unwrap()).collect();
    let lost: u64 = frames.iter().map(|frame| frame.lost).sum();
    assert!(lost > 0, "no line was lost");
    assert_eq!(frames.len() as u64 + lost, 20_001);
}

#[test]
fn a_socket_that_goes_away_is_done_without() {
    let folder = Folder::new("gone");
    let listener = UnixListener::bind(folder.socket()).unwrap();
    let mut sink = Sink::open(Some(folder.socket().as_os_str()));
    drop(listener.accept().unwrap());
    sink.send(&frame());
    assert!(!sink.is_open());
    sink.send(&frame());
}

/// A window of one label, which a command changes.
struct Label(String);

#[derive(Clone, Debug, PartialEq)]
enum LabelCommand {
    Show(&'static str),
}

impl Commands for LabelCommand {
    fn id(&self) -> &'static str {
        "tests-label.show"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Label {
    type Command = LabelCommand;

    fn run(&mut self, command: LabelCommand, _: &mut Cx<Label>) {
        match command {
            LabelCommand::Show(label) => self.0 = label.into(),
        }
    }

    fn view(&self) -> Element<LabelCommand> {
        col![text(&self.0), text(String::from("Below"))]
    }
}

/// The environment variable that has the test below run its app.
const RUNS_THE_APP: &str = "DUKUI_MEASURE_TEST_APP";

/// The app of the test below, in a process of its own: the counters are the
/// process's, so nothing else may run beside it.
fn run_the_app() {
    let mut app = TestApp::new(App::new("org.dukovo.test").window(|| Label("One".into()))).frames();
    app.settle();
    app.resize(400, 300);
    app.settle();
    let before = counts();
    app.settle();
    let unchanged = counts();
    assert_eq!(
        (unchanged.views, unchanged.elements, unchanged.shaped, unchanged.pixels),
        (before.views, before.elements, before.shaped, before.pixels),
        "nothing changed"
    );
    app.run(LabelCommand::Show("Two words"));
    app.settle();
    let after = counts();
    assert!(after.views > unchanged.views, "{after:?}");
    assert!(after.elements > unchanged.elements, "{after:?}");
    assert!(after.nodes > unchanged.nodes, "{after:?}");
    assert!(after.shaped > unchanged.shaped, "{after:?}");
    assert!(after.glyphs > unchanged.glyphs, "{after:?}");
    assert!(after.pixels > unchanged.pixels, "{after:?}");
    assert!(after.copied > unchanged.copied, "{after:?}");
}

#[expect(clippy::disallowed_methods, reason = "a test runs on Linux, whose sockets take a limit")]
#[test]
fn a_running_app_tells_each_frame_and_the_counters_follow_what_changed() {
    if std::env::var_os(RUNS_THE_APP).is_some() {
        run_the_app();
        return;
    }
    let folder = Folder::new("app");
    let listener = UnixListener::bind(folder.socket()).unwrap();
    let this =
        "measure::tests::a_running_app_tells_each_frame_and_the_counters_follow_what_changed";
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([this, "--exact", "--nocapture"])
        .env(RUNS_THE_APP, "1")
        .env("DUKUI_MEASURE", folder.socket())
        .spawn()
        .unwrap();
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(child.try_wait().unwrap().is_none(), "the app ended without connecting");
        assert!(Instant::now() < deadline, "the app did not connect");
        std::thread::sleep(Duration::from_millis(10));
    };
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let frames: Vec<Frame> =
        BufReader::new(stream).lines().map(|line| line.unwrap().parse().unwrap()).collect();
    assert!(child.wait().unwrap().success());
    assert!(frames.len() >= 2, "{frames:?}");
    let [.., last_but_one, last] = frames.as_slice() else { unreachable!("two frames or more") };
    assert!(last.record.number > last_but_one.record.number);
    assert!(last.record.presented.is_some() && last.record.damage > 0, "{last}");
    assert!(last.counts.views > last_but_one.counts.views, "{last}");
    assert!(last.counts.shaped > last_but_one.counts.shaped, "{last}");
    assert!(last.counts.pixels > last_but_one.counts.pixels, "{last}");
    // The frame after the resize says when its size came; the label's none.
    assert!(frames.iter().any(|frame| frame.record.configured.is_some()), "{frames:?}");
    assert_eq!(last.record.configured, None, "{last}");
}
