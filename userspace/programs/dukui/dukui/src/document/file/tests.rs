// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::super::{Edit, Encoding, LegacyEncoding, LineEnding, TextDocument};
use crate::Reason as _;
use crate::i18n::Translations;

fn legacy(label: &str) -> LegacyEncoding {
    LegacyEncoding::named(label).unwrap()
}

#[test]
fn a_label_names_a_legacy_encoding_as_the_standard_does() {
    assert_eq!(legacy("windows-1252").name(), "windows-1252");
    assert_eq!(legacy("  LATIN1 ").name(), "windows-1252");
    assert_eq!(legacy("sjis").name(), "Shift_JIS");
    assert_eq!(legacy("windows-1252").to_string(), "windows-1252");
    assert_eq!(LegacyEncoding::default(), legacy("windows-1252"));
}

#[test]
fn a_label_that_is_no_legacy_encoding_names_none() {
    for label in ["utf-8", "UTF8", "utf-16", "utf-16le", "utf-16be", "iso-2022-kr", "nonsense", ""]
    {
        assert_eq!(LegacyEncoding::named(label), None, "{label:?}");
    }
}

#[test]
fn the_defaults_are_what_an_untitled_document_is_saved_with() {
    assert_eq!(Encoding::default(), Encoding::Utf8);
    assert_eq!(LineEnding::default(), LineEnding::Lf);
}

#[test]
fn a_line_ending_is_what_the_text_uses() {
    for (text, found) in [
        ("", LineEnding::Lf),
        ("one line", LineEnding::Lf),
        ("a\nb\n", LineEnding::Lf),
        ("a\r\nb\r\n", LineEnding::CrLf),
        ("a\rb\r", LineEnding::Cr),
        ("a\r\nb\n", LineEnding::Mixed),
        ("a\rb\n", LineEnding::Mixed),
        ("a\r\nb\r", LineEnding::Mixed),
    ] {
        assert_eq!(LineEnding::of(text), found, "{text:?}");
    }
}

#[test]
fn plain_utf8_is_read_as_it_is() {
    let decoded = TextDocument::decode("héllo\nwörld\n".as_bytes());
    assert_eq!(decoded.document().to_string(), "héllo\nwörld\n");
    assert_eq!(decoded.encoding(), Encoding::Utf8);
    assert_eq!(decoded.line_ending(), LineEnding::Lf);
    assert!(!decoded.lossy());
    assert_eq!(decoded.into_document().to_string(), "héllo\nwörld\n");
}

#[test]
fn an_empty_file_is_an_empty_utf8_document() {
    let decoded = TextDocument::decode(b"");
    assert!(decoded.document().is_empty());
    assert_eq!(
        (decoded.encoding(), decoded.line_ending(), decoded.lossy()),
        (Encoding::Utf8, LineEnding::Lf, false)
    );
}

#[test]
fn a_byte_order_mark_names_the_encoding_and_is_not_text() {
    let utf8 = TextDocument::decode(b"\xEF\xBB\xBFhi");
    assert_eq!((utf8.encoding(), utf8.document().to_string()), (Encoding::Utf8Bom, "hi".into()));
    let little = TextDocument::decode(b"\xFF\xFEh\0i\0");
    assert_eq!(
        (little.encoding(), little.document().to_string()),
        (Encoding::Utf16Le, "hi".into())
    );
    let big = TextDocument::decode(b"\xFE\xFF\0h\0i");
    assert_eq!((big.encoding(), big.document().to_string()), (Encoding::Utf16Be, "hi".into()));
    assert!(!utf8.lossy() && !little.lossy() && !big.lossy());
}

#[test]
fn utf16_reads_characters_outside_the_basic_plane() {
    let decoded = TextDocument::decode(b"\xFF\xFE\x3D\xD8\x4D\xDC");
    assert_eq!(decoded.document().to_string(), "👍");
}

#[test]
fn bytes_that_are_not_utf8_are_read_as_windows_1252() {
    let decoded = TextDocument::decode(b"caf\xE9 \x80 \x81");
    assert_eq!(decoded.document().to_string(), "café € \u{81}");
    assert_eq!(decoded.encoding(), Encoding::Legacy(legacy("windows-1252")));
    assert!(!decoded.lossy());
}

#[test]
fn bytes_that_are_not_utf8_are_read_as_the_encoding_the_caller_names() {
    let bytes = b"\x83e\x83X\x83g";
    let decoded = TextDocument::decode_with_fallback(bytes, legacy("shift_jis"));
    assert_eq!(decoded.document().to_string(), "テスト");
    assert_eq!(decoded.encoding(), Encoding::Legacy(legacy("shift_jis")));
    assert!(!decoded.lossy());
}

#[test]
fn utf8_is_read_as_utf8_whatever_the_caller_names() {
    let decoded = TextDocument::decode_with_fallback("é".as_bytes(), legacy("shift_jis"));
    assert_eq!((decoded.encoding(), decoded.document().to_string()), (Encoding::Utf8, "é".into()));
}

#[test]
fn bytes_no_encoding_reads_become_replacement_marks_and_say_so() {
    let broken_shift_jis = TextDocument::decode_with_fallback(b"a\x83", legacy("shift_jis"));
    assert_eq!(broken_shift_jis.document().to_string(), "a\u{FFFD}");
    assert!(broken_shift_jis.lossy());
    let broken_utf8 = TextDocument::decode(b"\xEF\xBB\xBFa\xFFb");
    assert_eq!(broken_utf8.document().to_string(), "a\u{FFFD}b");
    assert_eq!(broken_utf8.encoding(), Encoding::Utf8Bom);
    assert!(broken_utf8.lossy());
    let odd_utf16 = TextDocument::decode(b"\xFF\xFEa\0b");
    assert_eq!(odd_utf16.document().to_string(), "a\u{FFFD}");
    assert!(odd_utf16.lossy());
}

#[test]
fn a_file_says_which_line_ending_it_uses() {
    for (bytes, found) in [
        (&b"a\nb"[..], LineEnding::Lf),
        (b"a\r\nb\r\n", LineEnding::CrLf),
        (b"a\rb", LineEnding::Cr),
        (b"a\r\nb\nc\r", LineEnding::Mixed),
    ] {
        assert_eq!(TextDocument::decode(bytes).line_ending(), found, "{bytes:?}");
    }
}

#[test]
fn a_decoded_document_holds_the_breaks_the_file_had() {
    let decoded = TextDocument::decode(b"a\r\nb\nc");
    assert_eq!(decoded.document().to_string(), "a\r\nb\nc");
    assert_eq!(decoded.document().lines().collect::<Vec<_>>(), ["a", "b", "c"]);
}

#[test]
fn every_encoding_reads_back_what_it_wrote() {
    let text = "naïve — ünï\ncode\r\n";
    let document = TextDocument::from(text);
    for encoding in [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be] {
        let bytes = document.encode(encoding, LineEnding::Mixed).unwrap();
        let decoded = TextDocument::decode(&bytes);
        assert_eq!(
            decoded.encoding(),
            if encoding == Encoding::Utf8 { Encoding::Utf8 } else { encoding }
        );
        assert_eq!(decoded.document().to_string(), text, "{encoding:?}");
    }
}

#[test]
fn a_legacy_encoding_reads_back_what_it_wrote() {
    let document = TextDocument::from("café € ñ\n");
    let encoding = Encoding::Legacy(legacy("windows-1252"));
    let bytes = document.encode(encoding, LineEnding::Lf).unwrap();
    assert_eq!(bytes, b"caf\xE9 \x80 \xF1\n");
    let decoded = TextDocument::decode(&bytes);
    assert_eq!(decoded.encoding(), encoding);
    assert_eq!(decoded.document().to_string(), "café € ñ\n");
}

#[test]
fn the_encodings_with_a_byte_order_mark_write_it() {
    let document = TextDocument::from("hi");
    assert_eq!(document.encode(Encoding::Utf8, LineEnding::Lf).unwrap(), b"hi");
    assert_eq!(document.encode(Encoding::Utf8Bom, LineEnding::Lf).unwrap(), b"\xEF\xBB\xBFhi");
    assert_eq!(document.encode(Encoding::Utf16Le, LineEnding::Lf).unwrap(), b"\xFF\xFEh\0i\0");
    assert_eq!(document.encode(Encoding::Utf16Be, LineEnding::Lf).unwrap(), b"\xFE\xFF\0h\0i");
}

#[test]
fn a_file_is_saved_as_it_was_found() {
    let files: [&[u8]; 8] = [
        b"plain\nlines\n",
        b"windows\r\nlines\r\n",
        b"old mac\rlines\r",
        b"mixed\r\nand\nand\rall\r\n",
        b"\xEF\xBB\xBFbom\r\nlines",
        b"\xFF\xFEa\0\r\0\n\0b\0",
        b"\xFE\xFF\0a\0\n\0b",
        b"caf\xE9\r\n\x80\r\n",
    ];
    for file in files {
        let decoded = TextDocument::decode(file);
        let saved = decoded.document().encode(decoded.encoding(), decoded.line_ending()).unwrap();
        assert_eq!(saved, file, "{file:?}");
    }
}

#[test]
fn every_break_is_written_as_the_ending_asked_for() {
    let document = TextDocument::from("a\r\nb\nc\rd\u{2028}e");
    for (ending, written) in [
        (LineEnding::Lf, "a\nb\nc\nd\u{2028}e"),
        (LineEnding::CrLf, "a\r\nb\r\nc\r\nd\u{2028}e"),
        (LineEnding::Cr, "a\rb\rc\rd\u{2028}e"),
        (LineEnding::Mixed, "a\r\nb\nc\rd\u{2028}e"),
    ] {
        assert_eq!(document.encode(Encoding::Utf8, ending).unwrap(), written.as_bytes());
    }
}

#[test]
fn a_line_typed_into_a_file_takes_the_ending_of_the_file() {
    let decoded = TextDocument::decode(b"one\r\ntwo\r\n");
    let mut document = decoded.into_document();
    document.apply(Edit::replace(3..3, "\nnew")).unwrap();
    let saved = document.encode(Encoding::Utf8, LineEnding::CrLf).unwrap();
    assert_eq!(saved, b"one\r\nnew\r\ntwo\r\n");
}

#[test]
fn breaks_are_rewritten_in_every_piece_of_a_long_document() {
    let text = "line\r\n".repeat(50_000);
    let document = TextDocument::from(text.as_str());
    let saved = document.encode(Encoding::Utf16Be, LineEnding::Lf).unwrap();
    let decoded = TextDocument::decode(&saved);
    assert_eq!(decoded.document().to_string(), "line\n".repeat(50_000));
}

#[test]
fn a_character_a_legacy_encoding_lacks_is_refused_with_its_place() {
    let document = TextDocument::from("café\nsmile 😀 ă");
    let encoding = legacy("windows-1252");
    let error = document.encode(Encoding::Legacy(encoding), LineEnding::Lf).unwrap_err();
    assert_eq!(error.character(), '😀');
    assert_eq!(error.offset(), 12);
    assert_eq!(error.line(), 2);
    assert_eq!(error.encoding(), encoding);
    assert_eq!(&document.to_string()[error.offset()..], "😀 ă");
}

#[test]
fn the_place_of_an_unencodable_character_is_the_documents_not_the_files() {
    let document = TextDocument::from("a\nb\nă");
    let error =
        document.encode(Encoding::Legacy(legacy("windows-1252")), LineEnding::CrLf).unwrap_err();
    assert_eq!((error.character(), error.offset(), error.line()), ('ă', 4, 3));
}

#[test]
fn a_character_far_into_a_long_document_is_found_where_it_is() {
    let mut text = "plain line\n".repeat(20_000);
    let at = text.len();
    text.push_str("ă tail");
    let document = TextDocument::from(text.as_str());
    let error =
        document.encode(Encoding::Legacy(legacy("windows-1252")), LineEnding::Mixed).unwrap_err();
    assert_eq!((error.offset(), error.line()), (at, 20_001));
}

#[test]
fn a_stateful_legacy_encoding_returns_to_ascii_at_the_end() {
    let document = TextDocument::from("日本");
    let encoding = Encoding::Legacy(legacy("iso-2022-jp"));
    let bytes = document.encode(encoding, LineEnding::Lf).unwrap();
    assert_eq!(bytes, b"\x1B$BF|K\\\x1B(B");
}

#[test]
fn an_unencodable_character_has_a_reason_for_the_person() {
    let document = TextDocument::from("a\nb ă");
    let error =
        document.encode(Encoding::Legacy(legacy("windows-1252")), LineEnding::Lf).unwrap_err();
    // Fluent wraps each argument in direction isolates.
    let said =
        Translations::english().format(&error.reason()).replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(said, "windows-1252 cannot spell the character ă on line 2.");
    assert_eq!(error.to_string(), "\\u{103} has no spelling in windows-1252, at byte 4 on line 2");
}
