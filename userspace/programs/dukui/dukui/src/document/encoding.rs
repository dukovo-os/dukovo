// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a file's bytes spell its text: the encoding and the line ending
//! (section 14.6 of the design). A document opens with the ones it was
//! found with and saves with them again.

use std::fmt;

/// Says how a file spells its characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Encoding {
    /// UTF-8 with no byte order mark: what an untitled document is saved
    /// with.
    #[default]
    Utf8,
    /// UTF-8 behind a byte order mark.
    Utf8Bom,
    /// Little-endian UTF-16 behind a byte order mark.
    Utf16Le,
    /// Big-endian UTF-16 behind a byte order mark.
    Utf16Be,
    /// A legacy encoding, which cannot spell every character.
    Legacy(LegacyEncoding),
}

/// Names a legacy encoding of the WHATWG Encoding Standard, such as
/// `windows-1252` or `shift_jis`: one that spells some characters and not
/// others. UTF-8 and UTF-16 are [`Encoding`]s of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LegacyEncoding(pub(super) &'static encoding_rs::Encoding);

impl LegacyEncoding {
    /// The encoding the Standard gives `label`, in any case and with its
    /// aliases (`latin1` is `windows-1252`); `None` for a label the
    /// Standard does not know and for the labels of UTF-8 and UTF-16.
    #[must_use]
    pub fn named(label: &str) -> Option<LegacyEncoding> {
        let found = encoding_rs::Encoding::for_label(label.as_bytes())?;
        // The Standard maps the labels of encodings browsers refuse to
        // `replacement`, which reads as an empty document.
        let own = [encoding_rs::UTF_8, encoding_rs::UTF_16LE, encoding_rs::UTF_16BE];
        let refused = own.contains(&found) || found == encoding_rs::REPLACEMENT;
        (!refused).then_some(LegacyEncoding(found))
    }

    /// The Standard's name for the encoding: `windows-1252`.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.0.name()
    }
}

/// `windows-1252`, which browsers read a file with when it is not UTF-8.
impl Default for LegacyEncoding {
    fn default() -> LegacyEncoding {
        LegacyEncoding(encoding_rs::WINDOWS_1252)
    }
}

impl fmt::Display for LegacyEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Says how a file ends its lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LineEnding {
    /// `\n`, as Unix writes it: what an untitled document is saved with.
    #[default]
    Lf,
    /// `\r\n`, as Windows writes it.
    CrLf,
    /// `\r`, as the oldest Mac systems wrote it.
    Cr,
    /// More than one of these in one file. Saved as `Mixed`, each line
    /// keeps the ending it has.
    Mixed,
}

impl LineEnding {
    /// The break's text, or `None` for `Mixed`, which has no one.
    pub(super) fn text(self) -> Option<&'static str> {
        match self {
            LineEnding::Lf => Some("\n"),
            LineEnding::CrLf => Some("\r\n"),
            LineEnding::Cr => Some("\r"),
            LineEnding::Mixed => None,
        }
    }

    /// The ending `text` uses: `Mixed` when it uses more than one, and `Lf`
    /// when it has no line break.
    pub(super) fn of(text: &str) -> LineEnding {
        let (mut lf, mut crlf, mut cr) = (false, false, false);
        let mut bytes = text.bytes().peekable();
        while let Some(byte) = bytes.next() {
            match byte {
                b'\n' => lf = true,
                b'\r' if bytes.next_if_eq(&b'\n').is_some() => crlf = true,
                b'\r' => cr = true,
                _ => {}
            }
        }
        match (lf, crlf, cr) {
            (_, false, false) => LineEnding::Lf,
            (false, true, false) => LineEnding::CrLf,
            (false, false, true) => LineEnding::Cr,
            _ => LineEnding::Mixed,
        }
    }
}
