// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's settings file desktop.json(5) (the `settings-file` crate,
//! ADR 1207): any text is read as the system's file and as the person's,
//! and nothing panics; what is said of it is short and fits a terminal. A
//! key changed in the text or taken away has it hold, as JSON, what it
//! held with that key alone different, and a text that is no settings file
//! is refused.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::{Map, Value};
use settings_file::desktop::{Desktop, Whose};
use settings_file::{with, without};

/// The longest line said of a mistake.
const LINE_MOST: usize = 600;

/// The object in the objects `within` of `root`, if each is one or can be
/// made.
fn object_in<'a>(root: &'a mut Value, within: &[&str]) -> Option<&'a mut Map<String, Value>> {
    let mut at = root.as_object_mut()?;
    for name in within {
        let made = || Value::Object(Map::new());
        at = at.entry(*name).or_insert_with(made).as_object_mut()?;
    }
    Some(at)
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut desktop = Desktop::default();
    let system = desktop.lay("system", &text, Whose::System);
    let fixed = desktop.clone();
    let person = desktop.lay("person", &text, Whose::Person);
    for line in system.iter().chain(&person) {
        assert!(line.len() <= LINE_MOST && !line.chars().any(char::is_control), "{line:?}");
    }
    for (key, same) in [
        ("main_screen", desktop.main_screen == fixed.main_screen),
        ("taskbar.pinned", desktop.taskbar == fixed.taskbar),
        ("wallpaper.screens", desktop.wallpaper.screens == fixed.wallpaper.screens),
    ] {
        assert!(same || !desktop.is_fixed(key), "{key} is fixed, and the person's file set it");
    }

    let value = Value::from("fit");
    // A file with nothing in it is like none.
    let is_blank = text.trim().is_empty();
    let read =
        if is_blank { Some(Value::Object(Map::new())) } else { serde_json::from_str(&text).ok() };
    for (within, key) in [
        (&[][..], "main_screen"),
        (&["wallpaper"][..], "fit"),
        (&["wallpaper", "screens", "DEL U2720Q"][..], "fit"),
    ] {
        let mut held = read.clone();
        let object = held.as_mut().and_then(|root| object_in(root, within));
        let changed = with(Some(&text), within, key, &value);
        let Some(object) = object else {
            assert!(!changed.expect_err("a text it cannot be put into").is_empty());
            continue;
        };
        object.insert(key.to_owned(), value.clone());
        let changed = changed.expect("the key can be put into the text");
        assert_eq!(serde_json::from_str::<Value>(&changed).ok(), held);
        // Once more, it is there already.
        assert_eq!(with(Some(&changed), within, key, &value).as_ref(), Ok(&changed));
        let object = held.as_mut().and_then(|root| object_in(root, within));
        object.expect("it was made").remove(key);
        let gone = without(&changed, within, key).expect("a settings file");
        assert_eq!(serde_json::from_str::<Value>(&gone).ok(), held);
    }
});
