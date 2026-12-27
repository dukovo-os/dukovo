// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which bytes are text, and how they spell it: Unicode where they can,
//! what the text itself names, or else the encoding that its letters are
//! most likely of.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, REPLACEMENT, UTF_8, UTF_16BE, UTF_16LE};

/// How far into a text it may name its encoding, as HTML has it.
const NAMED_WITHIN: usize = 1024;

/// How `bytes`, the first of a file that may have `more`, spell text; none
/// where they are none.
pub fn of(bytes: &[u8], more: bool) -> Option<&'static Encoding> {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return Some(encoding);
    }
    if bytes.contains(&0) {
        return if more || bytes.len().is_multiple_of(2) { utf_16(bytes) } else { None };
    }
    // A text has hardly any marks that are neither letters nor lines.
    let odd = |byte: &&u8| matches!(byte, 0..=6 | 0x0e..=0x1a | 0x1c..=0x1f);
    if bytes.is_empty() || bytes.iter().filter(odd).count() > bytes.len() / 200 {
        return None;
    }
    if is_utf_8(bytes, more) {
        return Some(UTF_8);
    }
    let encoding = named(bytes).unwrap_or_else(|| {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
        detector.feed(bytes, true);
        detector.guess(None, Utf8Detection::Deny)
    });
    // Bytes that are no text are no letters of it either.
    let text = decoded(bytes, encoding, more);
    let is_none = |letter: &char| matches!(letter, '\u{80}'..='\u{9f}' | '\u{fffd}');
    (text.chars().filter(is_none).count() <= text.len() / 1000).then_some(encoding)
}

/// UTF-16 without a mark at its start, by the zeros of its spaces, digits
/// and lines' ends.
fn utf_16(bytes: &[u8]) -> Option<&'static Encoding> {
    let pairs = bytes.as_chunks::<2>().0;
    let is_plain = |byte: u8| matches!(byte, b'\t' | b'\n' | b'\r' | 0x20..=0x7e);
    let little = pairs.iter().filter(|pair| pair[1] == 0 && is_plain(pair[0])).count();
    let big = pairs.iter().filter(|pair| pair[0] == 0 && is_plain(pair[1])).count();
    let (encoding, most, least) =
        if little > big { (UTF_16LE, little, big) } else { (UTF_16BE, big, little) };
    // Numbers of a program's have zeros in both places, and zeros alone.
    let zeros = pairs.iter().filter(|pair| **pair == [0, 0]).count();
    (zeros == 0 && least == 0 && most >= pairs.len().div_ceil(20)).then_some(encoding)
}

/// Whether `bytes` are UTF-8, or were before a few of them were lost.
fn is_utf_8(bytes: &[u8], more: bool) -> bool {
    let (mut good, mut bad) = (0, 0);
    let mut chunks = bytes.utf8_chunks().peekable();
    while let Some(chunk) = chunks.next() {
        good += chunk.valid().chars().filter(|letter| !letter.is_ascii()).count();
        // The last letter may be cut short.
        let is_cut = more
            && chunks.peek().is_none()
            && str::from_utf8(chunk.invalid()).is_err_and(|error| error.error_len().is_none());
        bad += usize::from(!chunk.invalid().is_empty() && !is_cut);
    }
    bad == 0 || good > bad * 4
}

/// The encoding that the text names itself: HTML's and XML's, and what
/// Python and Emacs write into a remark.
fn named(bytes: &[u8]) -> Option<&'static Encoding> {
    const MARKS: [&[u8]; 3] = [b"charset=", b"encoding=", b"coding:"];
    let start = bytes.get(..NAMED_WITHIN).unwrap_or(bytes).to_ascii_lowercase();
    let after = MARKS.iter().find_map(|mark| {
        let at = start.windows(mark.len()).position(|part| part == *mark)?;
        start.get(at + mark.len()..)
    })?;
    let after = after.trim_ascii_start();
    let after = after.strip_prefix(b"\"").or(after.strip_prefix(b"'")).unwrap_or(after);
    let is_letter = |byte: &u8| byte.is_ascii_alphanumeric() || b"-_:.".contains(byte);
    let length = after.iter().take_while(|byte| is_letter(byte)).count();
    // A text that could be read as ASCII so far is not of two bytes a
    // letter, whatever it says.
    Encoding::for_label(&after[..length])
        .filter(|named| ![REPLACEMENT, UTF_16BE, UTF_16LE, UTF_8].contains(named))
}

/// The text of `bytes` in `encoding`, a mark at its start left out. Where
/// there are `more` bytes, a letter that is cut short at the end is too.
pub fn decoded(bytes: &[u8], encoding: &'static Encoding, more: bool) -> String {
    let bytes = match Encoding::for_bom(bytes) {
        Some((_, length)) => &bytes[length..],
        None => bytes,
    };
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let room = decoder.max_utf8_buffer_length(bytes.len()).unwrap_or(0);
    let mut text = String::with_capacity(room);
    // All fits the room, which was asked for the whole.
    let _ = decoder.decode_to_string(bytes, &mut text, !more);
    text
}

#[cfg(test)]
mod tests {
    use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

    use super::{decoded, of};

    const CYRILLIC: &str = "Съешь ещё этих мягких французских булок, да выпей чаю.\n";

    fn name(bytes: &[u8]) -> Option<&'static str> {
        of(bytes, false).map(Encoding::name)
    }

    #[test]
    fn unicode_is_known_with_a_mark_and_without() {
        assert_eq!(name(b"plain"), Some("UTF-8"));
        assert_eq!(name("na\u{ef}ve".as_bytes()), Some("UTF-8"));
        // Cut within a letter, and with another letter there.
        assert_eq!(of(b"na\xc3", true), Some(UTF_8));
        assert_ne!(of(b"na\xc3", false), Some(UTF_8));
        let little =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let big =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        assert_eq!(name(&little("Hello\r\n")), Some("UTF-16LE"));
        assert_eq!(name(&big(CYRILLIC)), Some("UTF-16BE"));
        let marked = [b"\xff\xfe".to_vec(), little("日本")].concat();
        assert_eq!(name(&marked), Some("UTF-16LE"));
        assert_eq!(decoded(&marked, UTF_16LE, false), "日本");
        assert_eq!(decoded(&big("ab"), UTF_16BE, false), "ab");
        // One letter that was lost makes no other text of the rest.
        let broken = [CYRILLIC.as_bytes(), b"\xff", CYRILLIC.as_bytes()].concat();
        assert_eq!(name(&broken), Some("UTF-8"));
    }

    #[test]
    fn older_encodings_are_named_or_guessed() {
        for (text, label) in [
            (CYRILLIC, "windows-1251"),
            (CYRILLIC, "KOI8-R"),
            ("Zażółć gęślą jaźń, a potem idź do domu. Święta są już blisko.\n", "windows-1250"),
            ("Les élèves français étaient déjà à l'école, où ils ont mangé.\n", "windows-1252"),
            ("これは日本語の文章です。漢字とかなが混ざっています。\n", "Shift_JIS"),
            ("这是一个用中文写的句子，里面有很多汉字。\n", "GBK"),
        ] {
            let encoding = Encoding::for_label(label.as_bytes()).unwrap();
            let bytes = encoding.encode(text).0.into_owned();
            let found = of(&bytes, false).unwrap();
            assert_eq!(decoded(&bytes, found, false), text, "{label} as {}", found.name());
        }
        let page = b"<html><meta charset='iso-8859-7'><p>\xe1\xe2\xe3";
        assert_eq!(
            decoded(page, of(page, false).unwrap(), false),
            "<html><meta charset='iso-8859-7'><p>αβγ"
        );
        assert_eq!(name(b"# -*- coding: latin-1 -*-\n\xe9"), Some("windows-1252"));
        // One that names what it is not.
        assert_ne!(name(b"<?xml version='1.0' encoding='utf-16'?>\xe9t\xe9"), Some("UTF-16LE"));
    }

    #[test]
    fn what_is_no_text_is_none() {
        assert_eq!(name(b""), None);
        assert_eq!(name(b"\x7fELF\x02\x01\x01\0\0\0\0\0"), None);
        assert_eq!(name(&[0; 64]), None);
        let every: Vec<u8> = (0..=255).cycle().take(4096).collect();
        assert_eq!(name(&every), None);
        let without_zeros: Vec<u8> = (1..=255).cycle().take(4096).collect();
        assert_eq!(name(&without_zeros), None);
        let numbers: Vec<u8> = (0u32..500).flat_map(u32::to_le_bytes).collect();
        assert_eq!(name(&numbers), None);
    }

    #[test]
    fn a_letter_that_is_cut_short_is_left_out() {
        let bytes = "aß".as_bytes();
        assert_eq!(decoded(&bytes[..2], UTF_8, true), "a");
        assert_eq!(decoded(&bytes[..2], UTF_8, false), "a\u{fffd}");
    }
}
