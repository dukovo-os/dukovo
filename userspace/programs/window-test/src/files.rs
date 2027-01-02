// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What another program of the person's does beside an app that works in one
//! of their folders, for the test `atlas-in-place`.
//!
//! - `locks FILE` takes the lock of FILE, says `locked` and keeps it until FILE
//!   is gone.
//! - `takes-back APP FOLDER` has docd take FOLDER back from the app with the ID
//!   APP, as Settings does, and says `taken back` once docd says that the app
//!   has it no more, or why docd did not.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use serde_json::{Value, json};
use sysapi::process::euid;
use window_test::Outcome;

use crate::TURN;

/// Keeps the lock of `file` until its name is gone.
pub fn locks(file: &Path) -> Outcome {
    let locked = File::open(file).map_err(|err| format!("{}: {err}", file.display()))?;
    locked.lock().map_err(|err| format!("the lock: {err}"))?;
    println!("locked");
    while file.exists() {
        std::thread::sleep(TURN);
    }
    Ok(())
}

/// The line that asks docd for it.
fn asks(app: &str, folder: &str) -> Value {
    json!({"id": 1, "ask": {"manage": {"take-back": {"app": app, "files": [folder]}}}})
}

/// Has docd take `folder` back from `app`.
pub fn takes_back(app: &str, folder: &str) -> Outcome {
    let failed = |err: std::io::Error| format!("docd: {err}");
    let socket = format!("/system/live/authd/files/{}/files", euid());
    let mut docd = UnixStream::connect(socket).map_err(failed)?;
    writeln!(docd, "{}", json!({"version": 1})).map_err(failed)?;
    writeln!(docd, "{}", asks(app, folder)).map_err(failed)?;
    let mut lines = BufReader::new(docd).lines();
    let mut next = || lines.next().ok_or("docd went")?.map_err(failed);
    next()?;
    let said: Value = serde_json::from_str(&next()?).map_err(|err| format!("docd: {err}"))?;
    if said == json!({"id": 1, "answer": {"app": "ok"}}) {
        println!("taken back");
        return Ok(());
    }
    Err(format!("docd says {said}"))
}
