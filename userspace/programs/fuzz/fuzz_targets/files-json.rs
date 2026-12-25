// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings file of the file manager files.json(5) (the
//! `settings-file` crate, ADR 1207): any text is read as the system's file
//! and as the person's, and nothing panics; what is said of it is short and
//! fits a terminal. What the system's file fixes stays as it is, and the
//! value of each key is read as the same once it is written back.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::json;
use settings_file::desktop::Whose;
use settings_file::files::Files;

/// The longest line said of a mistake.
const LINE_MOST: usize = 600;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut files = Files::default();
    let system = files.lay("system", &text, Whose::System);
    let fixed = files.clone();
    let person = files.lay("person", &text, Whose::Person);
    for line in system.iter().chain(&person) {
        assert!(line.len() <= LINE_MOST && !line.chars().any(char::is_control), "{line:?}");
    }
    for key in Files::keys().filter(|key| files.is_fixed(key)) {
        assert_eq!(files.value(key), fixed.value(key), "{key} is fixed, and the person set it");
    }

    // As the page of Settings writes what it shows of each key.
    let mut again = Files::default();
    for key in Files::keys() {
        let value = files.value(key);
        let file = match key.split_once('.') {
            Some((group, within)) => json!({ group: { within: value } }),
            None => json!({ key: value }),
        };
        assert_eq!(again.lay("again", &file.to_string(), Whose::System), [""; 0], "{key}");
        assert_eq!(again.value(key), files.value(key), "{key}");
    }
});
