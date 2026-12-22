// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bounds on an SVG, checked before the file is parsed (`markup`, and
//! the entities here) and before it is drawn (`cost`).
//!
//! `roxmltree`, which `usvg` parses with, expands the entities of a
//! document's internal DTD wherever they are referenced, and limits how
//! deep and how many references one reference makes, but not how many
//! bytes the document grows to: a small file whose entity of 64 KiB is
//! referenced a few thousand times grows to gigabytes. So the expansion of
//! every reference in the file is counted here first, over-counting where
//! in doubt, and a file past [`ENTITY_BYTES`] is refused. A declaration
//! this reader does not follow, such as an external entity, refuses the
//! file too. When an SVG with a DTD is refused that should not be, look
//! at [`expansion`].

use std::collections::HashMap;

mod cost;
mod markup;

pub(super) use cost::affordable;

/// The most bytes an SVG's entity references may expand to, far more than
/// the namespaces some editors declare as entities.
pub(super) const ENTITY_BYTES: usize = 1 << 20;

/// The most entities an SVG may declare: each reference is looked for among
/// them one by one, here and by `roxmltree`.
const ENTITIES: usize = 256;

/// How deep `roxmltree` follows a reference within references.
const DEPTH: usize = 10;

/// Whether the SVG `bytes` takes little to parse: its markup is
/// [`markup::ordinary`], and the entities it declares expand, wherever they
/// are referenced, to at most [`ENTITY_BYTES`].
pub(super) fn bounded(bytes: &[u8]) -> bool {
    markup::ordinary(bytes) && expansion(bytes).is_some_and(|bytes| bytes <= ENTITY_BYTES)
}

/// The bytes every entity reference in `bytes` expands to, each counted
/// at least once; `None` where a declaration cannot be followed or the
/// count passes [`ENTITY_BYTES`].
fn expansion(bytes: &[u8]) -> Option<usize> {
    // Entities are declared only in a document type's internal subset.
    if find(bytes, b"<!DOCTYPE").is_none() {
        return Some(0);
    }
    let declared = declarations(bytes)?;
    if declared.is_empty() {
        return Some(0);
    }
    let mut sizes = HashMap::new();
    // Every reference in the file, inside declarations and markup alike,
    // so a reference counted once too often only refuses sooner.
    let mut total = 0usize;
    for name in references(bytes) {
        total = total.checked_add(size(name, &declared, &mut sizes, 0)?)?;
        if total > ENTITY_BYTES {
            return None;
        }
    }
    Some(total)
}

/// The entities `bytes` declares, by name and literal value, in the order
/// declared; `None` where a declaration is not a quoted literal, or for more
/// than [`ENTITIES`].
fn declarations(bytes: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    const DECLARE: &[u8] = b"<!ENTITY";
    let mut declared = Vec::new();
    let mut from = 0;
    while let Some(found) = find(&bytes[from..], DECLARE) {
        let mut rest = &bytes[from + found + DECLARE.len()..];
        rest = rest.trim_ascii_start();
        // A parameter entity's name is after a `%`; its references are
        // counted as a general entity's.
        if let Some(after) = rest.strip_prefix(b"%") {
            rest = after.trim_ascii_start();
        }
        let name_end = rest.iter().position(|&byte| byte.is_ascii_whitespace())?;
        let (name, after) = rest.split_at(name_end);
        let after = after.trim_ascii_start();
        let (&quote, value) = after.split_first()?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let value_end = value.iter().position(|&byte| byte == quote)?;
        let value = &value[..value_end];
        // A character reference in a value is not followed here.
        if find(value, b"&#").is_some() || value.contains(&b'%') {
            return None;
        }
        if declared.len() == ENTITIES {
            return None;
        }
        declared.push((name, value));
        from += found + DECLARE.len();
    }
    Some(declared)
}

/// The names of the references `&name;` in `text`.
fn references(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|&byte| byte == b'&').skip(1).filter_map(|after| {
        let end = after.iter().position(|&byte| byte == b';')?;
        let name = &after[..end];
        let plain = !name.is_empty()
            && name.iter().all(|&byte| !byte.is_ascii_whitespace() && byte != b'<' && byte != b'&');
        plain.then_some(name)
    })
}

/// The bytes a reference to `name` expands to, at least 1, as `roxmltree`
/// finds the first declaration of a name.
fn size<'a>(
    name: &'a [u8],
    declared: &[(&'a [u8], &'a [u8])],
    sizes: &mut HashMap<&'a [u8], usize>,
    depth: usize,
) -> Option<usize> {
    if let Some(&known) = sizes.get(name) {
        return Some(known);
    }
    let Some(&(_, value)) = declared.iter().find(|(declared, _)| *declared == name) else {
        // The predefined entities, and names `roxmltree` refuses.
        return Some(1);
    };
    if depth >= DEPTH {
        return None;
    }
    let mut total = value.len().max(1);
    for inner in references(value) {
        total = total.checked_add(size(inner, declared, sizes, depth + 1)?)?;
        if total > ENTITY_BYTES {
            return None;
        }
    }
    sizes.insert(name, total);
    Some(total)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}
