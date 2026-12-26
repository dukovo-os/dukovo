// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the programs that work on files read of each other, and of a drive
//! that anyone may have written (docd(8), ADRs 1220 and 1224): a line between a
//! program, docd and a job, the note about something in a Trash, and names.
//!
//! Whatever comes, nothing panics, and a line that is taken is the same
//! once it was written and read again. A note leads to no place above the
//! drive that its Trash is on. A name that is made up for a file is one that
//! the drive takes, and another than the one that was taken.

#![forbid(unsafe_code)]
#![no_main]

use std::fmt::Debug;

use file_work::ask::{Answered, Asked};
use file_work::names::{NAME_MAX, Names, aside, is_part_of, next, part};
use file_work::plan::Plan;
use file_work::trash::Info;
use file_work::{is_in, is_plain, lines};
use libfuzzer_sys::fuzz_target;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The drive that a Trash is on.
const DRIVE: &str = "/drives/STICK";

/// Reads `data` as a line of `T`.
fn line<T: Serialize + DeserializeOwned + PartialEq + Debug>(data: &[u8]) {
    let Ok(Some(said)) = lines::read::<T>(&mut &*data) else { return };
    let mut again = Vec::new();
    // One that has grown past what a line may have is refused.
    if lines::write(&mut again, &said).is_ok() {
        assert_eq!(lines::read(&mut &*again).ok(), Some(Some(said)));
    }
}

fn note(text: &str) {
    let Some(info) = Info::from_text(text) else { return };
    assert_eq!(Info::from_text(&info.to_text()).as_ref(), Some(&info));
    for top in [None, Some(DRIVE)] {
        if let Some(path) = info.whole_path(top) {
            assert!(is_plain(&path) && is_in(&path, top.unwrap_or("/")), "{path:?}");
        }
    }
}

fn name(name: &str) {
    for names in [Names::Any, Names::Windows] {
        if let Some(instead) = names.instead(name) {
            assert_eq!(names.check(&instead), Ok(()), "{instead:?}");
        }
        if names.check(name).is_err() {
            continue;
        }
        let made = [next(name, false), next(name, true), aside(name, 7), part(name, 1, 2)];
        for made in &made {
            assert_eq!(names.check(made), Ok(()), "{made:?}");
            assert!(made != name && made.len() <= NAME_MAX, "{made:?}");
        }
        assert!(is_part_of(&made[3], 1));
    }
}

fuzz_target!(|data: &[u8]| {
    line::<Asked>(data);
    line::<Answered>(data);
    line::<Plan>(data);
    let text = String::from_utf8_lossy(data);
    note(&text);
    name(&text);
});
