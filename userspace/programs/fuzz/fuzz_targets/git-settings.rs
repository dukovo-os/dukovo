// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8)'s reading of the person's Git settings (`git.settings`): the
//! parser of git's format and the following of includes, on files that any
//! program of the person's can write. Nothing panics, and the answer keeps
//! to its size.
//!
//! The input is the files, each ended by a zero byte. Which of them is at a
//! path, the length of the path says.

#![forbid(unsafe_code)]
#![no_main]

use std::path::Path;

use docd::git_settings::{Files, settings};
use file_work::git_settings::ANSWER_MAX;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let files: Vec<&[u8]> = data.split(|byte| *byte == 0).collect();
    let read = |path: &Path| {
        let at = path.as_os_str().len() % files.len();
        Ok(Some(files[at].to_vec()))
    };
    if let Ok(told) = settings(&mut Files::new(Path::new("/h"), &read)) {
        assert!(serde_json::to_vec(&told).expect("it is JSON").len() <= ANSWER_MAX);
    }
});
