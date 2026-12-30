// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A wall of Rubble Rebound, which people send each other as `.rubble`
//! files: read by `read` of the game's `walls/wall.rs`, and looked at by
//! `faults`, as the game does before anybody plays it. Any bytes are a wall
//! or are refused with a line of theirs; a wall that is read is small, has a
//! name that can be shown, and reads the same when it is written out; and
//! what is found wrong with it is about bricks that it has.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../games/rubble/src/walls/cells.rs"]
#[allow(dead_code, reason = "the game's window and builder use more of it")]
mod cells;
#[path = "../../games/rubble/src/walls/faults.rs"]
mod faults;
#[path = "../../games/rubble/src/walls/wall.rs"]
#[allow(dead_code, reason = "the game's window and builder use more of it")]
mod wall;

use dukui::text::safe_name;
use faults::faults;
use wall::{MOST_BYTES, NAME_LETTERS, read};

fuzz_target!(|data: &[u8]| {
    let wall = match read(data) {
        Ok(wall) => wall,
        Err(wrong) => {
            assert!((1..=data.split(|&byte| byte == b'\n').count().max(5)).contains(&wrong.line));
            assert!(!wrong.to_string().is_empty());
            return;
        }
    };
    assert!(safe_name(wall.name(), NAME_LETTERS).as_deref() == Some(wall.name()));
    assert!(!wall.name().chars().any(char::is_control));
    let text = wall.text();
    assert!(text.len() < 3 * 1024 && data.len() <= MOST_BYTES, "{} bytes", text.len());
    assert_eq!(read(text.as_bytes()).as_ref(), Ok(&wall));
    for fault in faults(&wall) {
        assert!(fault.bricks.iter().all(|&cell| wall.brick(cell).is_some()), "{fault:?}");
    }
});
