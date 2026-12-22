// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A path as text: the percent-encoding of a `file://` URI's path, which
//! the clipboard's list of files and a kept [`FileToken`](super::FileToken)
//! write, since a path need not be UTF-8.

use std::fmt::Write;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// Percent-encodes `path` as the path of a `file://` URI.
pub(crate) fn escaped(path: &[u8]) -> String {
    let mut encoded = String::new();
    for byte in path {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
            encoded.push(char::from(*byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// The path the `file://` URI `text` names, or none when it is none.
pub(crate) fn path_of(text: &str) -> Option<PathBuf> {
    let rest = text.strip_prefix("file://")?;
    unescaped(rest.strip_prefix("localhost").unwrap_or(rest)).filter(|path| path.is_absolute())
}

/// The path a `file://` URI's path part names, or none when its escapes
/// are not whole.
pub(crate) fn unescaped(encoded: &str) -> Option<PathBuf> {
    let bytes = encoded.as_bytes();
    let mut path = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = encoded.get(at + 1..at + 3)?;
            path.push(u8::from_str_radix(pair, 16).ok()?);
            at += 3;
        } else {
            path.push(bytes[at]);
            at += 1;
        }
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(path)))
}
