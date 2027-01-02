// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Children with less than the app, as a test plays them, and what an app may
//! rely on when it waits for one.

use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

use super::{PlayedChild, TestChildren};
use crate::child::{Ended, Less, Net, NotStarted, Said, Signal};
use crate::{Access, FileRef};

fn well() -> PlayedChild {
    PlayedChild::ends(Ended::Status(0))
}

#[test]
fn what_an_app_asked_for_is_there_to_read() {
    let mut children = TestChildren::new(|_| Ok(well().output("out").errors("err")));
    let mut child = Less::new("/system/commands/git")
        .args(["fetch", "-q"])
        .arg("origin")
        .env("GIT_TERMINAL_PROMPT", "0")
        .starts_in("/work")
        .folder(&FileRef::at("/work"), Access::Read)
        .file("/tmp/answers", "token-1")
        .input("names")
        .net(Net::AsThisApp)
        .memory(5)
        .threads(6)
        .within(Duration::from_millis(1500))
        .gives_way()
        .start_blocking()
        .unwrap();
    let said = Said { output: b"out".to_vec(), errors: b"err".to_vec() };
    assert_eq!(child.read_to_end_blocking().unwrap(), said);
    assert_eq!(child.wait_blocking().unwrap(), Ended::Status(0));

    let asked = children.take_asked();
    let [asked] = asked.as_slice() else { panic!("{asked:?}") };
    assert_eq!(asked.program(), "/system/commands/git");
    assert_eq!(asked.args(), ["fetch", "-q", "origin"]);
    assert_eq!((asked.env("GIT_TERMINAL_PROMPT"), asked.env("HOME")), (Some("0"), None));
    assert_eq!(asked.starts_in(), Some("/work"));
    assert_eq!(asked.folders(), [("/work".into(), Access::Read)]);
    assert_eq!(asked.file("/tmp/answers"), Some("token-1"));
    assert_eq!((asked.input(), asked.net()), (b"names".as_slice(), Net::AsThisApp));
    assert_eq!((asked.memory(), asked.threads()), (5, 6));
    assert_eq!(asked.within(), Some(Duration::from_millis(1500)));
    assert!(asked.gives_way());
    assert!(asked.shows("origin") && asked.shows("/work") && !asked.shows("token-1"));
    assert!(children.take_asked().is_empty());
}

#[test]
fn the_text_of_a_small_file_is_in_nothing_that_is_printed() {
    let mut children = TestChildren::new(|_| Ok(well()));
    let less = Less::new("/a").file("/tmp/answers", "token-1");
    assert!(!format!("{less:?}").contains("token-1"));
    let child = less.start_blocking().unwrap();
    assert!(!format!("{child:?} {children:?}").contains("token-1"));
    assert!(!format!("{:?}", children.take_asked()).contains("token-1"));
    let reads = format!("{:?}", Less::new("/a").input("token-1"));
    assert!(reads.contains("7 bytes that are not shown") && !reads.contains("116, 111"), "{reads}");
}

#[test]
fn a_child_has_no_more_than_was_asked_for() {
    let mut children = TestChildren::new(|_| Ok(well()));
    Less::new("/a").start_blocking().unwrap();
    let asked = children.take_asked().remove(0);
    assert_eq!(asked.net(), Net::None);
    assert!(asked.folders().is_empty() && asked.args().is_empty() && asked.input().is_empty());
    assert_eq!((asked.memory(), asked.threads(), asked.within()), (1 << 30, 256, None));
    assert!(!asked.gives_way());
}

#[test]
fn an_app_hears_why_no_child_was_started() {
    let children = TestChildren::new(|_| Err(NotStarted::Busy));
    assert_eq!(Less::new("/a").start_blocking().unwrap_err(), NotStarted::Busy);
    drop(children);
    // Nobody plays them, and this computer has no sandbox.
    let _nobody_else = super::children::nobody_plays();
    assert_eq!(Less::new("/a").start_blocking().unwrap_err(), NotStarted::NotHere);
    let append = Less::new("/a").folder(&FileRef::at("/"), Access::Append);
    assert!(matches!(append.start_blocking().unwrap_err(), NotStarted::Folder(_)));
    let missing = Less::new("/a").folder(&FileRef::at("/no/such/folder"), Access::Read);
    assert!(matches!(missing.start_blocking().unwrap_err(), NotStarted::Folder(_)));
}

#[test]
fn a_folder_that_became_a_link_is_not_given() {
    let _nobody_else = super::children::nobody_plays();
    let work = std::env::temp_dir().join(format!("dukui-child-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("project/in")).unwrap();
    let work = work.canonicalize().unwrap();
    let start = |folder: &str| {
        let folder = FileRef::at(work.join(folder));
        Less::new("/a").folder(&folder, Access::Read).start_blocking().unwrap_err()
    };
    // As far as this computer, which starts none, goes.
    assert_eq!(start("project/in"), NotStarted::NotHere);
    std::fs::remove_dir(work.join("project/in")).unwrap();
    std::os::unix::fs::symlink("/", work.join("project/in")).unwrap();
    assert!(matches!(start("project/in"), NotStarted::Folder(_)));
    assert!(matches!(start("project/in/etc"), NotStarted::Folder(_)));
    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn what_a_child_said_is_read_once_and_never_taken_for_nothing() {
    let _children = TestChildren::new(|_| Ok(well().output("out").errors("err")));
    let start = || Less::new("/a").start_blocking().unwrap();
    let mut waited = start();
    assert_eq!(waited.wait_blocking().unwrap(), Ended::Status(0));
    assert_eq!(waited.read_to_end_blocking().unwrap_err().kind(), ErrorKind::NotFound);
    let mut half = start();
    let _output = half.take_output().unwrap();
    assert_eq!(half.read_to_end_blocking().unwrap().errors, b"err");
}

#[test]
fn a_child_that_says_much_keeps_nobody_waiting() {
    // More than a pipe holds, to both, and read by nobody.
    let much = vec![b'x'; 300 << 10];
    let plays = much.clone();
    let _children =
        TestChildren::new(move |_| Ok(well().output(plays.clone()).errors(plays.clone())));
    let start = || Less::new("/a").input(vec![b'y'; 300 << 10]).start_blocking().unwrap();
    assert_eq!(start().wait_blocking().unwrap(), Ended::Status(0));
    let said = start().read_to_end_blocking().unwrap();
    assert!(said.output == much && said.errors == much);
}

#[test]
fn a_child_runs_until_it_is_told_to_end_or_let_go_of() {
    let _children = TestChildren::new(|_| Ok(PlayedChild::runs().output("ready\n")));
    let mut child = Less::new("/a").start_blocking().unwrap();
    let mut output = child.take_output().unwrap();
    let mut ready = [0; 6];
    output.read_exact(&mut ready).unwrap();
    child.take_input().unwrap().write_all(b"hello").unwrap();
    assert!(child.take_input().is_none() && child.take_output().is_none());
    child.signal(Signal::End).unwrap();
    assert_eq!(child.wait_blocking().unwrap(), Ended::Signal(15));
    assert_eq!(output.read(&mut ready).unwrap(), 0);

    let mut left = Less::new("/a").start_blocking().unwrap();
    let mut output = left.take_output().unwrap();
    drop(left);
    let mut said = String::new();
    output.read_to_string(&mut said).unwrap();
    assert_eq!(said, "ready\n");
}

#[test]
fn a_child_that_a_thread_waits_for_is_signaled_by_another() {
    let _children = TestChildren::new(|_| Ok(PlayedChild::runs()));
    let mut child = Less::new("/a").start_blocking().unwrap();
    let signals = child.signals();
    let waits = std::thread::spawn(move || child.wait_blocking().unwrap());
    signals.send(Signal::End).unwrap();
    assert_eq!(waits.join().unwrap(), Ended::Signal(15));
    signals.send(Signal::Kill).unwrap();
}

#[test]
fn a_task_waits_for_a_child_and_lets_go_of_it() {
    let _children = TestChildren::new(|asked| {
        Ok(if asked.program() == "/runs" { PlayedChild::runs() } else { well().output("out") })
    });
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_time().build().unwrap();
    runtime.block_on(async {
        let mut child = Less::new("/a").start().await.unwrap();
        assert_eq!(child.read_to_end().await.unwrap().output, b"out");
        assert_eq!(child.wait().await.unwrap(), Ended::Status(0));
        let mut runs = Less::new("/runs").start().await.unwrap();
        let began = Instant::now();
        let waits = tokio::time::timeout(Duration::from_millis(50), runs.wait());
        waits.await.unwrap_err();
        assert!(began.elapsed() < Duration::from_secs(20));
        drop(runs);
    });
}
