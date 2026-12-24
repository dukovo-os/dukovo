// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an operand names: a file, a folder, a link, or a kind of them.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use file_types::{ANYTHING, Kinds};
use manifest::bundle::opens::check_scheme;
use manifest::unseen::hides_characters;

use crate::util;

/// What is to be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Thing {
    /// The folder with this path.
    Folder(String),
    /// The file with this path.
    File(String),
    /// A link, whose scheme is in lowercase.
    Link { scheme: String, link: String },
}

/// What `word` names. A file with this name comes before a link that is
/// written so.
///
/// # Errors
///
/// When it is nothing that could be opened, saying why.
pub(super) fn thing(word: &OsStr) -> Result<Thing, String> {
    let not_there = match real(Path::new(word)) {
        Ok(thing) => return Ok(thing),
        Err(why) => why,
    };
    let Some((scheme, rest)) = word.to_str().and_then(as_link) else { return Err(not_there) };
    if scheme == "file" {
        return real(Path::new(&path_of(rest)?));
    }
    check_scheme(&scheme)?;
    let link = word.to_string_lossy().into_owned();
    if hides_characters(&link) {
        return Err("a link has no characters that nobody sees".into());
    }
    Ok(Thing::Link { scheme, link })
}

/// The file or folder at `path`, a link followed, by its own whole path.
fn real(path: &Path) -> Result<Thing, String> {
    let path = fs::canonicalize(path).map_err(|e| util::strip_os_error(&e))?;
    let is_folder = path.is_dir();
    let path = path.into_os_string().into_string().map_err(|_| "its name is not UTF-8")?;
    Ok(if is_folder { Thing::Folder(path) } else { Thing::File(path) })
}

/// The scheme of the link `word`, in lowercase, and what is after its colon,
/// if `word` looks like one: `mailto:dana@example.org`.
fn as_link(word: &str) -> Option<(String, &str)> {
    let (scheme, rest) = word.split_once(':')?;
    let is_scheme = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'));
    is_scheme.then(|| (scheme.to_ascii_lowercase(), rest))
}

/// The path in a `file:` link, from what stands after the colon.
fn path_of(rest: &str) -> Result<String, String> {
    let path = match rest.strip_prefix("//") {
        Some(rest) => {
            let (host, _) = rest.split_once('/').unwrap_or((rest, ""));
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return Err("it is on another computer".into());
            }
            &rest[host.len()..]
        }
        None => rest,
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let wrong = || "it is no link to a file".to_owned();
    if !path.starts_with('/') {
        return Err(wrong());
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [byte, after @ ..] = rest {
        rest = after;
        bytes.push(match (byte, after) {
            (b'%', [high, low, after @ ..]) => {
                rest = after;
                let digit = |byte: &u8| char::from(*byte).to_digit(16);
                let byte = digit(high).zip(digit(low)).map(|(high, low)| high << 4 | low);
                byte.and_then(|byte| u8::try_from(byte).ok()).ok_or_else(wrong)?
            }
            (b'%', _) => return Err(wrong()),
            _ => *byte,
        });
    }
    String::from_utf8(bytes).map_err(|_| wrong())
}

/// The kind that `word` names, and, if that is by an ending, a file's name
/// with it, by which bundled finds the kinds that apps bring: a media type,
/// an ending such as `.png` or `png`, or a scheme such as `https`.
pub(super) fn kind(word: &str, kinds: &Kinds) -> (String, Option<String>) {
    let word = word.to_ascii_lowercase();
    if word.contains('/') && !word.contains(':') {
        return (word, None);
    }
    let bare = word.strip_prefix("*.").or_else(|| word.strip_prefix('.'));
    let ending = bare.or_else(|| kinds.by_ending(&word).map(|_| word.as_str()));
    let Some(ending) = ending else {
        let scheme = word.split_once(':').map_or(word.as_str(), |(scheme, _)| scheme);
        return (scheme.to_owned(), None);
    };
    let kind = kinds.by_ending(ending).map_or(ANYTHING, file_types::Kind::name);
    (kind.to_owned(), Some(format!("a.{ending}")))
}
