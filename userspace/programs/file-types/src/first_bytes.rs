// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the first bytes of a file say, compared at fixed places.

/// The fewest bytes that tell the kind of a file that is all text.
const TEXT_LEAST: usize = 5;

/// How many bytes of `head` the pattern `pattern` tells, if `head` is so. Of
/// two patterns that fit, the one that tells more says more. In a pattern
/// each run of bytes is its place in two bytes, its length in one, and itself.
pub(crate) fn weight(mut pattern: &[u8], head: &[u8]) -> Option<usize> {
    let mut weight = 0;
    while let Some(([low, high, length], rest)) = pattern.split_first_chunk() {
        let (run, rest) = rest.split_at_checked(usize::from(*length))?;
        let at = usize::from(u16::from_le_bytes([*low, *high]));
        if !head.get(at..)?.starts_with(run) {
            return None;
        }
        weight += run.len();
        pattern = rest;
    }
    Some(weight)
}

/// Whether a pattern of this `weight` says something of a file that is all
/// text, which may begin with any short word.
pub(crate) fn tells_of_text(weight: usize) -> bool {
    weight >= TEXT_LEAST
}

/// The name of the program that the first line of a script names, without
/// its folder: `python3` of `#!/usr/bin/env -S python3 -u`.
pub(crate) fn interpreter(head: &[u8]) -> Option<String> {
    let line = head.strip_prefix(b"#!")?.split(|byte| *byte == b'\n').next()?;
    let line = String::from_utf8_lossy(line);
    let mut words = line.split_ascii_whitespace();
    let name = |word: &str| word.rsplit('/').next().unwrap_or_default().to_owned();
    let mut program = name(words.next()?);
    if program == "env" {
        // Its options and the variables it sets stand before the program.
        program = name(words.find(|word| !word.starts_with('-') && !word.contains('='))?);
    }
    (!program.is_empty()).then_some(program)
}

/// The address in a web link as Windows writes one: the line `URL=` under
/// `[InternetShortcut]`, if the whole of it is in `head`. One with anything
/// but the plain characters that an address is written in is none.
pub(crate) fn address(head: &[u8]) -> Option<String> {
    let text = text(head)?;
    let (under, lines) = text.whole.split_once('\n')?;
    if !under.trim().eq_ignore_ascii_case("[InternetShortcut]") {
        return None;
    }
    let mut lines = lines.split_inclusive('\n').take_while(|line| !line.starts_with('['));
    let address = lines.find_map(|line| {
        let (key, address) = line.strip_suffix('\n')?.split_once('=')?;
        key.trim().eq_ignore_ascii_case("URL").then(|| address.trim().to_owned())
    })?;
    let is_plain = address.bytes().all(|byte| byte.is_ascii_graphic());
    (!address.is_empty() && is_plain).then_some(address)
}

/// The beginning of a file that is text.
pub(crate) struct Text {
    whole: String,
    /// Where it goes on after what every document of XML may begin with: a
    /// declaration and comments.
    begins: usize,
}

impl Text {
    /// How far into the text `start` reaches, if the text begins with it, in
    /// any case. What stands after a declaration says more than that does.
    pub(crate) fn weight(&self, start: &str) -> Option<usize> {
        let ends = |at: usize| {
            let there = self.whole.as_bytes()[at..].get(..start.len())?;
            there.eq_ignore_ascii_case(start.as_bytes()).then_some(at + start.len())
        };
        ends(self.begins).or_else(|| ends(0))
    }
}

/// `head` as text, unless it is none: in UTF-8, in UTF-16 with its mark, or
/// in one of the older character sets that ASCII is a part of.
pub(crate) fn text(head: &[u8]) -> Option<Text> {
    let whole = match head {
        [0xff, 0xfe, rest @ ..] => utf_16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf_16(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => utf_8(rest)?,
        _ => utf_8(head)?,
    };
    let is_no_text = |c: char| c.is_ascii_control() && !matches!(c, '\t'..='\r' | '\x1b' | '\x08');
    if whole.contains(is_no_text) {
        return None;
    }
    let whole = whole.trim_start().to_owned();
    let mut rest = whole.as_str();
    loop {
        let ends = match rest {
            _ if rest.starts_with("<?") => "?>",
            _ if rest.starts_with("<!--") => "-->",
            _ => break,
        };
        let Some((_, after)) = rest.split_once(ends) else { break };
        rest = after.trim_start();
    }
    let begins = whole.len() - rest.len();
    Some(Text { begins, whole })
}

fn utf_16(head: &[u8], unit: impl Fn([u8; 2]) -> u16) -> String {
    let units = head.as_chunks().0.iter().map(|pair| unit(*pair));
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// `head` as UTF-8 whose last character may be cut off, or as an older
/// text: of that, a letter in four at most is outside ASCII.
fn utf_8(head: &[u8]) -> Option<String> {
    let is_utf_8 = match str::from_utf8(head) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    };
    let others = head.iter().filter(|byte| !byte.is_ascii()).count();
    (is_utf_8 || others * 4 <= head.len()).then(|| String::from_utf8_lossy(head).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_fits_where_all_its_runs_are() {
        let webp = b"\0\0\x04RIFF\x08\0\x04WEBP";
        assert_eq!(weight(webp, b"RIFF\x01\x02\x03\x04WEBPVP8 "), Some(8));
        assert_eq!(weight(webp, b"RIFF\x01\x02\x03\x04WEB"), None);
        assert_eq!(weight(webp, b"RIFF\x01\x02\x03\x04WAVEfmt "), None);
        assert_eq!(weight(webp, b"RIFF"), None);
        assert_eq!(weight(b"\0\x01\x01a", &[b'a'; 257]), Some(1));
        assert!(tells_of_text(5) && !tells_of_text(4), "MZ begins a letter too");
    }

    #[test]
    fn a_script_names_what_runs_it() {
        let named = |line: &str| interpreter(line.as_bytes());
        for (line, name) in [
            ("#!/bin/sh\necho", "sh"),
            ("#! /usr/bin/perl -w\n", "perl"),
            ("#!/usr/bin/env python3\r\n", "python3"),
            ("#!/usr/bin/env -S LANG=C ruby --yjit\n", "ruby"),
            ("#!nu", "nu"),
        ] {
            assert_eq!(named(line).as_deref(), Some(name), "{line}");
        }
        for line in ["#!\n", "#! \n/bin/sh", "#!/usr/bin/env\n", "#!/bin/\n", "# a note", ""] {
            assert_eq!(named(line), None, "{line}");
        }
    }

    #[test]
    fn text_is_told_from_what_is_none() {
        for is in [
            &b""[..],
            b"a line\n\tand another\r\n",
            "gr\u{fc}n".as_bytes(),
            b"\xef\xbb\xbfwith a mark",
            b"\xff\xfeh\0i\0",
            b"\xfe\xff\0h\0i",
            b"gr\xfcn, wei\xdf",
            b"cut in a letter \xc3",
        ] {
            assert!(text(is).is_some(), "{}", is.escape_ascii());
        }
        for is_not in [&b"a\0b"[..], b"\x01\x02", b"\x89\xe4\xf6\xfc", b"\xff\xfe\x01\0"] {
            assert!(text(is_not).is_none(), "{}", is_not.escape_ascii());
        }
    }

    #[test]
    fn what_follows_a_declaration_says_more_than_it() {
        let svg =
            text(b"\n<?xml version=\"1.0\"?>\n<!-- a -- drawing -->\n<SVG width").expect("text");
        assert!(svg.weight("<svg") > svg.weight("<?xml"));
        assert!(svg.weight("<?xml").is_some());
        assert_eq!(svg.weight("<html"), None);
        let cut = text(b"<?xml version=").expect("text");
        assert_eq!((cut.weight("<?xml"), cut.weight("<?xml version=\"")), (Some(5), None));
    }
}
