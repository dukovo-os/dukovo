// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's clipboard data, read by kind: bytes held in a MIME type, which
//! another app or a window server gives, are read as the kind the type
//! names. Each read either gives data whose accessors agree with its
//! kinds or fails with its reason, and none panics. A list of files
//! gives only the paths of its `file://` lines, and the paths a list
//! gives, put into a list again and read, come back the same, so no
//! escape in a path is lost or made up; a drag of those paths offers
//! files. What a drop serves is read in the crate's own tests, as only a
//! drag session in a window serves it. `ob test fuzz` runs it under a
//! cap on any one allocation, so a reader that sizes a buffer from what
//! the bytes claim fails the run.
//!
//! The first byte picks the MIME type, from a list that holds each type
//! of each kind, a spelling of one that differs in case and spaces, and
//! types no kind is read from; the rest are the bytes read.

#![forbid(unsafe_code)]
#![no_main]

use dukui::clipboard::{ClipboardData, DataKind, PasteError};
use dukui::drag::DragData;
use libfuzzer_sys::fuzz_target;

/// The MIME types a read is made as.
const MIMES: [&str; 10] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "text/html",
    "image/png",
    "text/uri-list",
    "TEXT/PLAIN; Charset=UTF-8",
    "text/uri-list ",
    "application/octet-stream",
    "",
];

fuzz_target!(|data: &[u8]| {
    let Some((first, bytes)) = data.split_first() else { return };
    let mime = MIMES[usize::from(*first) % MIMES.len()];
    let read = match ClipboardData::from_mime(mime, bytes.to_vec()) {
        Ok(read) => read,
        Err(error) => {
            assert!(
                matches!(error, PasteError::NothingFits | PasteError::Unreadable),
                "a read of {} bytes fails as {error:?}",
                bytes.len()
            );
            return;
        }
    };
    let kinds = read.kinds();
    assert!(!kinds.is_empty(), "a read that succeeded holds a kind");
    assert!(kinds.iter().all(|kind| read.has(*kind)));
    assert_eq!(read.as_text().is_some(), read.has(DataKind::Text));
    assert_eq!(read.as_rich().is_some(), read.has(DataKind::Rich));
    assert_eq!(read.as_image().is_some(), read.has(DataKind::Image));
    assert_eq!(read.as_files().is_some(), read.has(DataKind::Files));
    // Text of any kind is whole UTF-8 and holds what was read.
    if let Some(text) = read.as_text() {
        assert_eq!(text.as_bytes(), bytes);
    }
    if let Some(image) = read.as_image() {
        assert_eq!(image, bytes);
    }
    if let Some(paths) = read.as_files() {
        // The lines of the list that name files are the most it gives.
        assert!(paths.len() <= bytes.split(|byte| *byte == b'\n').count());
        let again = ClipboardData::files(&paths);
        assert_eq!(again.as_files().as_deref(), Some(paths.as_slice()));
        // A drag of the files carries the same kinds as the clipboard's.
        assert!(format!("{:?}", DragData::files(&paths)).contains("Files"));
    }
});
