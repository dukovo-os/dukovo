// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The letters of names that do not say what they are written in: archives
//! of old have the bytes of the computer that they were packed on.

use std::borrow::Cow;

use encoding_rs::Encoding;

/// Code page 437, from 0x80: that of the first PC, which PKZIP's names have.
const CODE_PAGE: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐\
     └┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

/// How such names are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Names {
    /// As UTF-8, with a mark for each letter that is none.
    #[default]
    Unicode,
    /// As code page 437.
    CodePage437,
    /// As this.
    Other(&'static Encoding),
}

impl Names {
    /// The one that `label` is of, or what is likely without one: the names
    /// of a ZIP file are in code page 437 where nobody knows better.
    #[must_use]
    pub fn of(label: Option<&str>, is_zip: bool) -> Names {
        let asked = label.and_then(|label| match label {
            "cp437" => Some(Names::CodePage437),
            label => Encoding::for_label(label.as_bytes()).map(Names::Other),
        });
        asked.unwrap_or(if is_zip { Names::CodePage437 } else { Names::Unicode })
    }

    /// The name in `bytes`, which is `unicode` by the archive's word. One
    /// that is UTF-8 is taken for that: by chance hardly any is.
    #[must_use]
    pub fn read(self, bytes: Vec<u8>, unicode: bool) -> String {
        let bytes = match String::from_utf8(bytes) {
            Ok(name) => return name,
            Err(error) => error.into_bytes(),
        };
        let letter = |&byte: &u8| match byte.checked_sub(0x80) {
            None => Some(char::from(byte)),
            Some(high) => CODE_PAGE.chars().nth(high.into()),
        };
        let as_437 = || bytes.iter().filter_map(letter).collect();
        match self {
            _ if unicode => String::from_utf8_lossy(&bytes).into_owned(),
            Names::Unicode => String::from_utf8_lossy(&bytes).into_owned(),
            Names::CodePage437 => as_437(),
            Names::Other(encoding) => encoding
                .decode_without_bom_handling_and_without_replacement(&bytes)
                .map_or_else(as_437, Cow::into_owned),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Names;

    #[test]
    fn a_name_is_read_as_what_it_was_written_in() {
        let zip = |label| Names::of(label, true);
        for (names, bytes, name) in [
            (zip(None), &b"\x9cmlaut"[..], "£mlaut"),
            (zip(None), "Übung".as_bytes(), "Übung"),
            (zip(Some("ibm866")), b"\x8f\xe0\xa8\xa2\xa5\xe2", "Привет"),
            (zip(Some("shift_jis")), b"\x93\xfa\x96\x7b", "日本"),
            // Two bytes that are no letter of it.
            (zip(Some("shift_jis")), b"\x81\xff", "ü\u{a0}"),
            (zip(Some("no such")), b"\x81", "ü"),
            (Names::of(None, false), b"a\xff", "a\u{fffd}"),
            (Names::of(Some("windows-1252"), false), b"\xfc", "ü"),
        ] {
            assert_eq!(names.read(bytes.to_vec(), false), name, "{names:?}");
        }
        assert_eq!(zip(None).read(b"\x81".to_vec(), true), "\u{fffd}");
    }
}
