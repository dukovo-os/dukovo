// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The arguments of a DukUI command as they come from outside the app: a
//! script's, a client's or another language's. Any bytes are either read or
//! refused with a reason, in bounded memory and stack, and never a panic.
//! What was read is encoded again, and those bytes read back as the same
//! command, which has that one encoding. The first bytes hold the same
//! values in the same bytes, but may have other fields: a reader skips one
//! that it does not know and gives one that is missing its default.
//!
//! The first byte picks the command, and the rest are its arguments.

#![forbid(unsafe_code)]
#![no_main]

use dukui::dynamic::Command;
use libfuzzer_sys::fuzz_target;
use update_fuzz::value::{FuzzCommand, IDS, is_the_one_encoding};

fuzz_target!(|data: &[u8]| {
    let Some((first, args)) = data.split_first() else { return };
    let sent = Command::new(IDS[usize::from(*first) % IDS.len()], args);
    // How a developer reads it holds for any bytes.
    let shown = format!("{sent:?}");
    assert!(shown.starts_with(sent.id()));
    let read = match sent.read::<FuzzCommand>().expect("the group has the command") {
        Ok(read) => read,
        Err(why) => {
            assert!(!why.to_string().is_empty());
            return;
        }
    };
    let encoded = Command::of(&read).expect("what was read has an encoding");
    assert!(is_the_one_encoding(args, encoded.args()), "{sent:?} is read as {encoded:?}");
    let again = encoded.read::<FuzzCommand>().expect("the group has the command");
    let again = again.expect("what an app encodes is read");
    assert_eq!(again, read);
    // Values that are equal may differ, as zero and minus zero do.
    assert_eq!(Command::of(&again), Ok(encoded));
});
