// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs send notifyd(8) on its sockets (the `notifications` crate,
//! ADR 1205), sandboxed ones too: any bytes are refused or read, nothing
//! panics, how the bytes were cut on their way changes nothing, and a request
//! that was read is written and reads as the same.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use notifications::{Item, Lines, PICTURE_MAX, Request};

/// What of `lines` is whole, as notifyd takes it: whether more can come.
fn taken(lines: &mut Lines, items: &mut Vec<Item>) -> bool {
    loop {
        match lines.take_next() {
            Ok(Some(Item::Line(line))) => {
                if let Ok(Request::Send(send)) = serde_json::from_slice(&line)
                    && send.check().is_ok()
                    && let Some(picture) = send.picture
                {
                    assert!((1..=PICTURE_MAX).contains(&picture.bytes));
                    lines.expect(picture.bytes);
                }
                items.push(Item::Line(line));
            }
            Ok(Some(item)) => items.push(item),
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&piece, data)) = data.split_first() else { return };
    let (mut whole, mut at_once) = (Lines::default(), Vec::new());
    whole.push(data);
    let more = taken(&mut whole, &mut at_once);
    let (mut cut, mut in_pieces) = (Lines::default(), Vec::new());
    let goes_on = data.chunks(usize::from(piece).max(1)).all(|bytes| {
        cut.push(bytes);
        taken(&mut cut, &mut in_pieces)
    });
    assert_eq!((more, &at_once), (goes_on, &in_pieces));
    for item in at_once {
        let Item::Line(line) = item else { continue };
        let Ok(request) = serde_json::from_slice::<Request>(&line) else { continue };
        let written = serde_json::to_string(&request).expect("a request that was read is written");
        assert_eq!(serde_json::from_str::<Request>(&written).ok(), Some(request));
    }
});
