// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Dukovo measures and into which register, in one place for who
//! measures (the stub) and who predicts or explains (ADR 0973). The list is a
//! promise of the system (dukovo-start(5)): what is sealed to these values
//! stops opening when they change.
//!
//! | PCR | What |
//! | --- | --- |
//! | 8 | the kernel's whole command line |
//! | 9 | each file the stub loads beside the startup image |
//! | 11 | the startup image's own parts, and the request's odd words |
//!
//! A digest is what the firmware makes of [`Measurement::hashed`], and the
//! log holds [`Measurement::event`].

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use startup_image::hash::Sha256;
use startup_image::pe::Sections;
use startup_image::request::Request;

use crate::log::extend;

/// The register of the kernel's command line.
pub const PCR_COMMAND_LINE: u32 = 8;

/// The register of the files beside the startup image.
pub const PCR_FILES: u32 = 9;

/// The register of the startup image and what was asked of it.
pub const PCR_IMAGE: u32 = 11;

/// The event type of everything Dukovo measures.
pub const EV_IPL: u32 = 0xD;

/// The startup image's sections that are measured, in this order.
pub const SECTIONS: [&str; 4] = [".about", ".flags", ".modules", ".sbat"];

/// The name the odd words are measured by, after the sections.
pub const WORDS: &str = "words";

/// What is extended into PCR 11 as the system starts, after the stub's
/// measurements and in this order, so that a secret sealed to the stub's
/// value is no longer given out from then on. A TPM's `PCR_Event` of the
/// text's bytes extends it, and the firmware's log does not hold it.
pub const PHASES: [&str; 1] = ["dukovo:root-open"];

/// One thing to measure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measurement<'a> {
    /// The register.
    pub pcr: u32,
    /// The bytes whose digest extends it.
    pub hashed: Cow<'a, [u8]>,
    /// What the log says of it: a name, a path or a command line, with a
    /// zero byte at its end.
    pub event: Vec<u8>,
}

/// `name` and a zero byte.
fn terminated(name: &str) -> Vec<u8> {
    let mut event = Vec::with_capacity(name.len() + 1);
    event.extend_from_slice(name.as_bytes());
    event.push(0);
    event
}

/// A part of the startup image or of its request: the digest is of the name,
/// a zero byte and the bytes, so that no part can be taken for another.
fn part<'a>(name: &str, bytes: &[u8]) -> Measurement<'a> {
    let event = terminated(name);
    let mut hashed = event.clone();
    hashed.extend_from_slice(bytes);
    Measurement { pcr: PCR_IMAGE, hashed: hashed.into(), event }
}

/// What goes into PCR 11: each of the image's [`SECTIONS`] it has, then
/// `words`, which are the odd words of the request ([`odd_words`]). The words
/// are measured when there are none too.
pub fn image<'a>(
    sections: &Sections<'_>,
    words: &str,
) -> impl Iterator<Item = Measurement<'a>> + use<'a> {
    let mut list: Vec<Measurement<'a>> = SECTIONS
        .iter()
        .filter_map(|name| sections.get(name).map(|section| part(name, section.data)))
        .collect();
    list.push(part(WORDS, words.as_bytes()));
    list.into_iter()
}

/// A file the stub loaded from `path`, for PCR 9.
pub fn file<'a>(path: &str, bytes: &'a [u8]) -> Measurement<'a> {
    Measurement { pcr: PCR_FILES, hashed: Cow::Borrowed(bytes), event: terminated(path) }
}

/// The kernel's command line, for PCR 8.
pub fn command_line(line: &str) -> Measurement<'_> {
    Measurement {
        pcr: PCR_COMMAND_LINE,
        hashed: Cow::Borrowed(line.as_bytes()),
        event: terminated(line),
    }
}

/// PCR 11 as the stub leaves it for the startup image `image` started with
/// the odd words `words`.
pub fn expected(image_sections: &Sections<'_>, words: &str) -> [u8; 32] {
    image(image_sections, words)
        .fold([0; 32], |value, measurement| extend(&value, &sha256(&measurement.hashed)))
}

/// The SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut sha256 = Sha256::default();
    sha256.update(bytes);
    sha256.finish()
}

/// What a start request asks for that is not ordinary, joined by single
/// spaces. Ordinary are the words the boot manager writes for any start of an
/// installed system, which change from start to start with nothing to hide,
/// each at most once; the consoles alone may be several. Any other word may
/// come from someone with the disk, by the machine's flags on the ESP or the
/// menu's editor, or asks for a start that must not open what is sealed, as
/// `startup-trouble` does, whose menu resets a password (ADR 0253). A request
/// that leaves out the image's own flags is odd too: the register holds those
/// flags as if they were used.
pub fn odd_words(request: &Request) -> String {
    let words = || {
        let parts = [request.before.as_str(), &request.after];
        parts.into_iter().flat_map(str::split_ascii_whitespace)
    };
    let mut odd = String::new();
    let mut push = |word: &str| {
        if !odd.is_empty() {
            odd.push(' ');
        }
        odd.push_str(word);
    };
    if !request.image_flags {
        push("image-flags=no");
    }
    for (index, word) in words().enumerate() {
        let repeated = || words().take(index).any(|earlier| key(earlier) == key(word));
        if !ordinary(word) || (key(word) != CONSOLE && repeated()) {
            push(word);
        }
    }
    odd
}

/// The key of a console's word, which may be given more than once.
const CONSOLE: &str = "console";

/// What comes before a word's `=`, or the whole word.
fn key(word: &str) -> &str {
    word.split_once('=').map_or(word, |(key, _)| key)
}

fn ordinary(word: &str) -> bool {
    const FIXED: [&str; 4] = ["essentials", "no-desktop", "panic=10", "quiet"];
    if FIXED.contains(&word) {
        return true;
    }
    let Some((key, value)) = word.split_once('=') else {
        return false;
    };
    match key {
        "fallback" | "firmware-from" | "slot" => matches!(value, "a" | "b"),
        "root" => value.strip_prefix("UUID=").is_some_and(is_uuid),
        // A serial port's or a virtual terminal's name, with its speed.
        CONSOLE => {
            value.starts_with("tty")
                && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b',')
        }
        _ => false,
    }
}

/// Whether `text` is a UUID as Btrfs's is written: 32 hexadecimal digits in
/// groups of 8, 4, 4, 4 and 12.
fn is_uuid(text: &str) -> bool {
    text.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && text.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

#[cfg(test)]
mod tests;
