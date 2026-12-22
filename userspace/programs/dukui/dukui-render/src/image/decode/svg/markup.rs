// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bounds on an SVG's markup, checked before the file is parsed.
//!
//! `roxmltree` compares each attribute of an element with all those before
//! it, and an element that declares a namespace holds a list of its own of
//! all those around it, so a file of many of either takes minutes or
//! gigabytes to parse. [`ordinary`] goes over the tags as `roxmltree` does
//! and refuses a file with more than drawings have. It leaves a file that
//! is not well-formed to `roxmltree`, which reads no further than here.

use std::collections::HashSet;

use super::find;

/// The longest file read, far longer than drawings are.
const FILE_BYTES: usize = 16 << 20;

/// How deep elements may nest, those that draw nothing among them.
const DEPTH: usize = 256;

/// The most attributes of an element.
const ATTRIBUTES: usize = 128;

/// The most prefixes that a file declares namespaces for.
const NAMESPACES: usize = 64;

/// Whether the markup of the SVG `bytes` is within the bounds.
pub(super) fn ordinary(bytes: &[u8]) -> bool {
    if bytes.len() > FILE_BYTES {
        return false;
    }
    let mut depth = 0usize;
    let mut namespaces = HashSet::new();
    let mut rest = bytes;
    while let Some(start) = rest.iter().position(|&byte| byte == b'<') {
        rest = &rest[start + 1..];
        let opaque: [(&[u8], &[u8]); 3] = [(b"!--", b"-->"), (b"![CDATA[", b"]]>"), (b"?", b"?>")];
        if let Some((open, close)) = opaque.iter().find(|(open, _)| rest.starts_with(open)) {
            rest = &rest[open.len()..];
            let Some(end) = find(rest, close) else { return true };
            rest = &rest[end + close.len()..];
            continue;
        }
        if rest.starts_with(b"/") {
            depth = depth.saturating_sub(1);
            continue;
        }
        let declaration = rest.starts_with(b"!");
        let document_type = rest.starts_with(b"!DOCTYPE");
        // `roxmltree` goes over any other declaration to the first `>`,
        // whatever quotes are before it.
        let quotes = !declaration || document_type || rest.starts_with(b"!ENTITY");
        let mut attributes = 0;
        // Where the name of the next attribute begins, at the latest.
        let mut name = 0;
        let mut at = 0;
        loop {
            match rest.get(at) {
                None => return true,
                Some(b'>') => break,
                // The declarations within a document type's are read next.
                Some(b'[') if document_type => break,
                Some(&quote @ (b'"' | b'\'')) if quotes => {
                    let value = &rest[at + 1..];
                    let Some(end) = value.iter().position(|&byte| byte == quote) else {
                        return true;
                    };
                    // Markup here would hide what comes after it from one of
                    // the two readers.
                    if declaration && value[..end].iter().any(|byte| b"<>".contains(byte)) {
                        return false;
                    }
                    attributes += 1;
                    namespaces.extend(namespace(&rest[name..at]));
                    at += end + 2;
                    name = at;
                }
                Some(_) => at += 1,
            }
        }
        if !declaration && !rest[..at].ends_with(b"/") {
            depth += 1;
        }
        if depth > DEPTH || attributes > ATTRIBUTES || namespaces.len() > NAMESPACES {
            return false;
        }
        rest = &rest[at..];
    }
    true
}

/// The name that ends `text`, before the `=`, where it declares a namespace.
fn namespace(text: &[u8]) -> Option<&[u8]> {
    let name = text.trim_ascii_end().strip_suffix(b"=")?.trim_ascii_end();
    let name = name.rsplit(u8::is_ascii_whitespace).next()?;
    name.starts_with(b"xmlns").then_some(name)
}

#[cfg(test)]
mod tests;
