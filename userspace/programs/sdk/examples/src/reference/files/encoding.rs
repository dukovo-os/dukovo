// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text file read and written as it was made.

use dukui::TextDocument;
use dukui::document::{Decoded, Encoding, LegacyEncoding, LineEnding, Unencodable};

#[test]
fn a_file_is_saved_in_the_form_it_was_read_in() -> Result<(), Unencodable> {
    let bytes = b"Arrived.\r\nSlept.\r\n";
    // ANCHOR: Decoded
    // ANCHOR: LineEnding
    let read: Decoded = TextDocument::decode(bytes);
    let (encoding, ends) = (read.encoding(), read.line_ending());
    let document = read.into_document();
    let written = document.encode(encoding, ends)?;
    // ANCHOR_END: LineEnding
    // ANCHOR_END: Decoded
    assert_eq!((encoding, ends), (Encoding::Utf8, LineEnding::CrLf));
    assert_eq!(written, bytes);
    Ok(())
}

#[test]
fn an_old_file_is_read_in_the_encoding_the_person_names() {
    // ANCHOR: LegacyEncoding
    let western = LegacyEncoding::named("windows-1252").unwrap_or_default();
    let read = TextDocument::decode_with_fallback(b"Caf\xe9", western);
    assert_eq!(read.encoding(), Encoding::Legacy(western));
    // ANCHOR_END: LegacyEncoding
    assert_eq!(read.document().line(0).as_deref(), Some("Café"));
}

#[test]
fn a_character_the_encoding_cannot_spell_is_named() {
    let read = TextDocument::decode("Tokyo 東京".as_bytes());
    // ANCHOR: Encoding
    // ANCHOR: Unencodable
    let western = Encoding::Legacy(LegacyEncoding::default());
    let refused = read.document().encode(western, LineEnding::Lf);
    let said = refused.map_err(|error: Unencodable| (error.character(), error.line()));
    // ANCHOR_END: Unencodable
    // ANCHOR_END: Encoding
    assert_eq!(said, Err(('東', 1)));
}
