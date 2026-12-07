// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The start request: what the boot manager tells the stub (ADR 0961).
//!
//! The boot manager starts a startup image with `LoadImage` and `StartImage`
//! and gives it the request in the child's `LoadOptions`: UTF-16LE text, one
//! `key=value` line each, separated by U+000A, the first `dukovo-start=1`.
//! The kernel's command line the request makes is in [`crate::cmdline`], and
//! the builders there make the request for each kind of start.
//!
//! An empty `LoadOptions` is the empty request: the firmware's own menu or a
//! shell started the image, and it starts with its own flags alone. Keys this
//! module does not know are ignored, so either side may be newer. The format
//! is a promise of the system (dukovo-start(5)).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// The first line's key, and the number it must have.
const FIRST_KEY: &str = "dukovo-start";
const FORMAT: &str = "1";

/// What the boot manager asks of the stub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Kernel words before the image's flags (`before=`).
    pub before: String,
    /// Kernel words after them (`after=`), which may hold a lone `--`.
    pub after: String,
    /// Whether the image's own `.flags` are on the command line; `false` is
    /// `image-flags=no`, for a `given` try.
    pub image_flags: bool,
    /// Paths that replace a module's name in `.modules`, by the module's word
    /// (`file.<word>=`); the word `kernel` is the kernel. Paths are from the
    /// partition's root and `\`-separated.
    pub files: BTreeMap<String, String>,
    /// The path of an unsigned microcode module (`microcode=`).
    pub microcode: Option<String>,
    /// The boot manager's version (`manager=`), unless a person or the
    /// firmware started the image.
    pub manager: Option<String>,
}

impl Default for Request {
    /// The empty request: nothing before or after, the image's flags, no
    /// other files.
    fn default() -> Self {
        Request {
            before: String::new(),
            after: String::new(),
            image_flags: true,
            files: BTreeMap::new(),
            microcode: None,
            manager: None,
        }
    }
}

/// Why a request could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestError {
    /// The bytes are not whole UTF-16 units.
    OddLength,
    /// The text has an unpaired surrogate.
    NotUtf16,
    /// The first line is not `dukovo-start=`.
    MissingFirstLine,
    /// The first line names a format other than 1.
    UnknownFormat,
    /// A line, counted from 1, that has no `=`.
    BadLine(usize),
    /// A key or value that cannot be written as a line: a line feed in
    /// either, or an `=` or nothing at all in a file's word. Holds the key.
    Unwritable(String),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RequestError::OddLength => {
                f.write_str("the start request is not whole UTF-16 characters")
            }
            RequestError::NotUtf16 => f.write_str("the start request is not valid UTF-16"),
            RequestError::MissingFirstLine => {
                write!(f, "the start request does not begin with {FIRST_KEY}={FORMAT}")
            }
            RequestError::UnknownFormat => {
                write!(
                    f,
                    "the start request is not {FIRST_KEY}={FORMAT}, the only format this reads"
                )
            }
            RequestError::BadLine(line) => write!(f, "line {line} of the start request has no ="),
            RequestError::Unwritable(key) => {
                write!(
                    f,
                    "{key:?} cannot be written to a start request: no line feeds, and no = in a key"
                )
            }
        }
    }
}

impl core::error::Error for RequestError {}

/// The request as UTF-16LE bytes, for `LoadOptions`. Empty `before`, `after`
/// and `microcode`, and an image's flags left on, are not written.
///
/// # Errors
///
/// [`RequestError::Unwritable`] when a value has a line feed, which would
/// start a line the reader takes for another key, or a file's word cannot be
/// a key.
pub fn encode(request: &Request) -> Result<Vec<u8>, RequestError> {
    let mut text = format!("{FIRST_KEY}={FORMAT}");
    let mut push = |key: &str, value: &str| {
        if value.contains('\n') || key.contains('\n') {
            return Err(RequestError::Unwritable(key.into()));
        }
        text.push('\n');
        text.push_str(key);
        text.push('=');
        text.push_str(value);
        Ok(())
    };
    if !request.before.is_empty() {
        push("before", &request.before)?;
    }
    if !request.after.is_empty() {
        push("after", &request.after)?;
    }
    if !request.image_flags {
        push("image-flags", "no")?;
    }
    for (word, path) in &request.files {
        if word.is_empty() || word.contains('=') {
            return Err(RequestError::Unwritable(word.clone()));
        }
        push(&format!("file.{word}"), path)?;
    }
    if let Some(path) = &request.microcode {
        push("microcode", path)?;
    }
    if let Some(version) = &request.manager {
        push("manager", version)?;
    }
    Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect())
}

/// Reads the `LoadOptions` of a start. Empty bytes are the empty request.
/// Trailing NULs are dropped: a firmware shell counts the NUL that ends the
/// command line it passes. A key given twice takes its last value.
///
/// # Errors
///
/// [`RequestError`] for bytes that are not UTF-16, a first line that is not
/// `dukovo-start=1`, or a line with no `=`.
pub fn decode(bytes: &[u8]) -> Result<Request, RequestError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(RequestError::OddLength);
    }
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair));
    let text: String =
        char::decode_utf16(units).collect::<Result<_, _>>().map_err(|_| RequestError::NotUtf16)?;
    let text = text.trim_end_matches('\0');
    if text.is_empty() {
        return Ok(Request::default());
    }
    let mut lines = text.split('\n');
    match lines.next().and_then(|line| line.split_once('=')) {
        Some((FIRST_KEY, FORMAT)) => {}
        Some((FIRST_KEY, _)) => return Err(RequestError::UnknownFormat),
        _ => return Err(RequestError::MissingFirstLine),
    }
    let mut request = Request::default();
    for (index, line) in lines.enumerate() {
        // A request that ends in a line feed has an empty last line.
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(RequestError::BadLine(index + 2))?;
        match key {
            "before" => request.before = value.into(),
            "after" => request.after = value.into(),
            "image-flags" => request.image_flags = value != "no",
            "microcode" => request.microcode = Some(value.into()),
            "manager" => request.manager = Some(value.into()),
            _ => {
                if let Some(word) = key.strip_prefix("file.").filter(|word| !word.is_empty()) {
                    request.files.insert(word.into(), value.into());
                }
            }
        }
    }
    Ok(request)
}

/// Reads a start's load options (design 3.3): the boot manager's request,
/// or none for a start by hand. No options, a firmware shell's command line
/// and a boot entry's own data are not a request (no first line
/// `dukovo-start=`, or not text at all), and the image then starts with its
/// own flags.
///
/// # Errors
///
/// [`RequestError::UnknownFormat`] or [`RequestError::BadLine`]: a request
/// in a format this stub does not know, or a damaged one, which a stub
/// refuses rather than start with words it cannot read.
pub fn from_load_options(bytes: &[u8]) -> Result<Option<Request>, RequestError> {
    match decode(bytes) {
        Ok(_) if bytes.iter().all(|&byte| byte == 0) => Ok(None),
        Ok(request) => Ok(Some(request)),
        Err(RequestError::OddLength | RequestError::NotUtf16 | RequestError::MissingFirstLine) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
