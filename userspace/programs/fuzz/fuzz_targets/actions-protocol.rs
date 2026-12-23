// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames of the actions protocol (dukui-actions-protocol, ADR 1098),
//! which an app and actionsd(8) read from each other: any bytes, read as
//! messages of either direction and cut at any places. Nothing panics, the
//! cuts make no difference, and a message that was read is written and reads
//! as the same.
//!
//! The first byte is how many bytes after it, up to 15, name the lengths of
//! the pieces the rest is handed over in, a byte each, round and round.

#![forbid(unsafe_code)]
#![no_main]

use std::fmt::Debug;

use dukui_actions_protocol::frame::{Frames, frame};
use dukui_actions_protocol::{FromApp, ToApp};
use libfuzzer_sys::fuzz_target;
use serde::Serialize;
use serde::de::DeserializeOwned;

fuzz_target!(|data: &[u8]| {
    let Some((count, rest)) = data.split_first() else { return };
    let (cuts, stream) = rest.split_at(rest.len().min(usize::from(*count % 16)));
    both::<ToApp>(cuts, stream);
    both::<FromApp>(cuts, stream);
});

/// Takes `stream` whole and in pieces, and holds the two to the same end.
fn both<M: Serialize + DeserializeOwned + PartialEq + Debug>(cuts: &[u8], stream: &[u8]) {
    // With no cuts named, a byte at a time.
    let mut lengths = cuts.iter().cycle();
    let mut left = stream;
    let pieces = std::iter::from_fn(|| {
        let length = lengths.next().map_or(1, |length| usize::from(*length).max(1));
        let (piece, rest) = left.split_at(length.min(left.len()));
        left = rest;
        (!piece.is_empty()).then_some(piece)
    });
    assert_eq!(read::<M>([stream].into_iter()), read::<M>(pieces));
}

/// The messages of the stream that comes in `pieces`, up to its end or the
/// first fault, and whether it was a fault.
fn read<'a, M: Serialize + DeserializeOwned + PartialEq + Debug>(
    pieces: impl Iterator<Item = &'a [u8]>,
) -> (Vec<M>, bool) {
    let mut frames = Frames::<M>::default();
    let mut messages = Vec::new();
    for piece in pieces {
        frames.take(piece);
        loop {
            match frames.message() {
                Ok(Some(message)) => {
                    is_written_as_read(&message);
                    messages.push(message);
                }
                Ok(None) => break,
                Err(_) => return (messages, true),
            }
        }
    }
    (messages, false)
}

fn is_written_as_read<M: Serialize + DeserializeOwned + PartialEq + Debug>(message: &M) {
    // Inputs are far below what a frame holds, however they are written.
    let bytes = frame(message).expect("a message that was read is written");
    let mut frames = Frames::<M>::default();
    frames.take(&bytes);
    assert_eq!(frames.message().expect("and reads").as_ref(), Some(message));
}
