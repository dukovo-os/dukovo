// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program as DukUI starts it, for what needs no network.

#![forbid(unsafe_code)]

use std::io::Write as _;
use std::process::{Command, Stdio};

/// What web-picture answers to `line`.
fn answered(line: &str) -> String {
    let mut process = Command::new(env!("CARGO_BIN_EXE_web-picture"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    process.stdin.take().unwrap().write_all(line.as_bytes()).unwrap();
    let ended = process.wait_with_output().unwrap();
    assert!(ended.status.success(), "{:?}", ended.status);
    String::from_utf8(ended.stdout).unwrap()
}

#[test]
fn what_is_not_on_the_internet_is_refused_with_a_word() {
    assert_eq!(answered("http://example.org/a.png\n"), "address\n");
    assert_eq!(answered("https://127.0.0.1/a.png\n"), "local\n");
    assert_eq!(answered("https://[::1]/a.png\n"), "local\n");
    assert_eq!(answered(""), "address\n");
}
