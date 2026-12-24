// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! file-worker as docd(8) starts it, asked by `file_inside`.

use std::fs::File;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use file_inside::{Worker, Workers};
use file_work::inside::{Fact, Nothing};

const PROGRAM: &str = env!("CARGO_BIN_EXE_file-worker");

fn workers() -> Workers {
    Workers::with(Box::new(|| Worker::start(Path::new(PROGRAM))))
}

fn open(name: &str) -> File {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files");
    File::open(folder.join(name)).unwrap()
}

#[test]
fn a_picture_comes_out_of_its_file() {
    let workers = workers();
    workers.keep_ready(1);
    for _ in 0..3 {
        let shown = workers.picture(&open("green.jpg"), "green.jpg", 48).unwrap();
        assert_eq!((shown.picture.width, shown.picture.height), (48, 24));
        assert_eq!(shown.bytes.len(), 48 * 24 * 4);
    }
    let look = workers.preview(&open("green.jpg"), "green.jpg", 1000).unwrap();
    assert_eq!(look.preview.facts, [Fact::Size { width: 96, height: 48 }]);
    let nothing = workers.words(&open("green.jpg"), "green.jpg", 1000);
    assert_eq!(nothing, Err(Nothing::Unknown));
}

#[test]
fn a_worker_that_nobody_asks_any_more_ends() {
    // Its standard input closes with `Worker`, before the process is ended
    // there: here nobody ends it.
    let (here, there) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut process =
        Command::new(PROGRAM).stdin(std::os::fd::OwnedFd::from(there)).spawn().unwrap();
    drop(here);
    let until = Instant::now() + Duration::from_secs(20);
    let ended = loop {
        if let Some(status) = process.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < until, "it goes on");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(ended.success());
}

#[test]
fn it_says_that_nobody_starts_it_by_hand() {
    let output = Command::new(PROGRAM).stdin(std::process::Stdio::null()).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr).unwrap().contains("the system's programs start it"));
}
