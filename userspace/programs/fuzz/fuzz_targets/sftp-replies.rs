// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an SFTP server sends, which is another computer's to choose: a
//! packet without its length, read by sftp as the answer to `INIT`, as the
//! answer to a request, and as what OpenSSH's extensions answer. Bytes
//! either read or are refused; they never panic, and a list of names is no
//! longer than the packet has room for.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use sftp::wire::{Extensions, Limits, Reply, Statvfs};

fuzz_target!(|data: &[u8]| {
    let _ = Extensions::read(data);
    let Ok((_, reply)) = Reply::read(data) else {
        return;
    };
    match reply {
        // A name takes 12 bytes at least.
        Reply::Names(names) => assert!(names.len() <= data.len() / 12),
        Reply::Extended(answer) => {
            let _ = Statvfs::read(&answer);
            let _ = Limits::read(&answer);
        }
        _ => {}
    }
});
