// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A bundle's label (ADR 1280): a `.dkv` file without the bundle's files.
//!
//! It is a zip of four files. `manifest.json`, `files.sha256` and
//! `signature` are those of the bundle, so a label is checked as a bundle
//! is. `layout` says where the bytes of each file lie in the whole `.dkv`,
//! so that a file can be fetched and checked by itself:
//!
//! ```text
//! dukovo-layout 1 BYTES-OF-THE-DKV
//! PLACE PACKED SIZE PACKING KIND PATH
//! ```
//!
//! with a line for each file of the list, in the list's order. KIND is
//! `program` for a file that can be run and `file` for any other, which the
//! `.dkv` says of it and the signed list does not. The layout is not signed.
//! A wrong one can only lead to bytes that do not have the SHA-256 the signed
//! list has, or to a file with another mode, as a `.dkv` that somebody
//! changed can; and it is held to what a `.dkv` can be, so that nobody is
//! made to fetch or hold more than that.
//!
//! A label comes from a catalog or a web server and is taken for hostile.
//! [`read`] says what it refuses.

use std::fmt::Write as _;

use manifest::bundle::Manifest;

use crate::MANIFEST;
use crate::minisign::PublicKey;
use crate::signed::{self, LIST_MAX, MANIFEST_MAX, SIGNATURE_MAX};
use crate::sums::{self, LIST, SIGNATURE};
use crate::zip::{self, Archive, Source};

/// The layout's name in a label.
pub const LAYOUT: &str = "layout";

/// What the layout's first line begins with: the format and its version.
const HEAD: &str = "dukovo-layout 1 ";

/// The most bytes a layout takes, as the list's bound does.
const LAYOUT_MAX: u64 = LIST_MAX;

/// How a file's bytes are packed in the `.dkv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packing {
    /// As they are.
    Stored,
    /// With deflate.
    Deflate,
    /// With zstd.
    Zstd,
}

impl Packing {
    fn word(self) -> &'static str {
        match self {
            Packing::Stored => "stored",
            Packing::Deflate => "deflate",
            Packing::Zstd => "zstd",
        }
    }
}

/// One file of the bundle, and where it lies in the `.dkv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Its path in the bundle.
    pub path: String,
    /// The SHA-256 of its bytes, from the signed list.
    pub sha256: [u8; 32],
    /// Where its packed bytes start in the `.dkv`.
    pub place: u64,
    /// How many bytes it takes there.
    pub packed: u64,
    /// How many bytes it is.
    pub size: u64,
    /// How it is packed.
    pub packing: Packing,
    /// Whether the `.dkv` has it as one that can be run.
    pub executable: bool,
}

/// A label that was read and checked: it is signed by `key`, and is
/// `manifest`'s.
#[derive(Debug)]
pub struct Label {
    /// The key the signature proves made it.
    pub key: PublicKey,
    /// The signature's trusted comment.
    pub trusted: String,
    /// The manifest, read and checked.
    pub manifest: Manifest,
    /// How many bytes the `.dkv` has.
    pub dkv: u64,
    /// The files, in the list's order.
    pub files: Vec<Placed>,
}

impl Label {
    /// The bytes the files take once unpacked.
    pub fn bytes(&self) -> u64 {
        // The sum is bounded as the label is read.
        self.files.iter().map(|file| file.size).sum()
    }
}

/// The word for a file that can be run, and for any other.
fn kind(executable: bool) -> &'static str {
    if executable { "program" } else { "file" }
}

/// The label of the `.dkv` in `dkv`, which is one that was checked
/// ([`signed::check_archive`]). The same `.dkv` makes the same label.
///
/// # Errors
///
/// If the `.dkv` cannot be read or lacks its list, signature or manifest.
pub fn of<S: Source + ?Sized>(dkv: &S) -> Result<Vec<u8>, String> {
    let archive = Archive::read(dkv)?;
    let small = |name: &str, max: u64| {
        let entry = archive.file(name).ok_or_else(|| format!("it has no {name}"))?;
        archive.read_small(entry, max)
    };
    let manifest = small(MANIFEST, MANIFEST_MAX)?;
    let list = small(LIST, LIST_MAX)?;
    let signature = small(SIGNATURE, SIGNATURE_MAX)?;
    let (_, _, listed) = signed::check_list(&list, &signature)?;
    let length = dkv.len().map_err(|why| format!("cannot read it: {why}"))?;
    let mut layout = format!("{HEAD}{length}\n");
    for file in &listed {
        let entry = archive.file(&file.path).ok_or_else(|| format!("{}: not in it", file.path))?;
        let packing = match entry.method {
            0 => Packing::Stored,
            8 => Packing::Deflate,
            // Reading the archive lets no other method through.
            _ => Packing::Zstd,
        };
        let (place, packed, size) = (entry.place(), entry.packed, entry.size);
        let (packing, kind) = (packing.word(), kind(entry.executable));
        // Writing to a string cannot fail.
        let _ = writeln!(layout, "{place} {packed} {size} {packing} {kind} {}", file.path);
    }
    let mut writer = zip::Writer::new(Vec::new());
    let parts = [
        (MANIFEST, &manifest[..]),
        (SIGNATURE, &signature),
        (LIST, &list),
        (LAYOUT, layout.as_bytes()),
    ];
    for (path, data) in parts {
        writer
            .add(&zip::Input { path, executable: false, data })
            .map_err(|why| format!("{path}: {why}"))?;
    }
    writer.finish().map_err(|why| format!("writing the label: {why}"))
}

/// Reads and checks a label: the signature of the list, the manifest
/// against the list, and the layout against the list and against what a
/// `.dkv` of its size can hold.
///
/// # Errors
///
/// For a label that holds anything but its four files, that is not signed,
/// whose manifest is not the one signed, or whose layout names other files
/// than the list, puts a file outside the `.dkv` or two files at one place,
/// or says that the files unpack to more than a `.dkv` of that size may.
pub fn read<S: Source + ?Sized>(label: &S) -> Result<Label, String> {
    let archive = Archive::read(label)?;
    if let Some(other) = archive
        .entries
        .iter()
        .find(|e| e.folder || ![MANIFEST, SIGNATURE, LIST, LAYOUT].contains(&e.path.as_str()))
    {
        return Err(format!("{}: a label has no such file", other.path.escape_debug()));
    }
    let small = |name: &str, max: u64| {
        let entry = archive.file(name).ok_or_else(|| format!("it has no {name}"))?;
        archive.read_small(entry, max)
    };
    let signature = small(SIGNATURE, SIGNATURE_MAX)?;
    let list = small(LIST, LIST_MAX)?;
    let (key, trusted, listed) = signed::check_list(&list, &signature)?;
    let manifest = signed::manifest_of(&small(MANIFEST, MANIFEST_MAX)?, &listed)?;
    let layout = small(LAYOUT, LAYOUT_MAX)?;
    let (dkv, files) = read_layout(&layout, &listed)?;
    let size = |path: &str| {
        let at = files.binary_search_by(|file| file.path.as_str().cmp(path)).ok()?;
        Some(files[at].size)
    };
    signed::check_skills(&manifest, &listed, size)?;
    Ok(Label { key, trusted, manifest, dkv, files })
}

/// A number as the layout writes it: digits alone.
fn number(text: &str) -> Option<u64> {
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok())?
}

/// The layout `bytes`, for the files of the signed list.
fn read_layout(bytes: &[u8], listed: &[sums::Entry]) -> Result<(u64, Vec<Placed>), String> {
    let wrong = |why: &str| format!("{LAYOUT}: {why}");
    let text = std::str::from_utf8(bytes).map_err(|_| wrong("not text"))?;
    let text = text.strip_suffix('\n').ok_or_else(|| wrong("its last line has no line break"))?;
    let mut lines = text.split('\n');
    let dkv = lines
        .next()
        .and_then(|line| line.strip_prefix(HEAD))
        .and_then(number)
        .ok_or_else(|| wrong("its first line is not that of a layout"))?;
    // As many as the list has, and no more, whatever the layout holds.
    let mut files = Vec::with_capacity(listed.len());
    let mut whole = 0u64;
    for file in listed {
        let line = lines.next().ok_or_else(|| wrong("it has fewer files than the list"))?;
        let other = || wrong(&format!("its line for {} is wrong", file.path.escape_debug()));
        let mut words = line.splitn(6, ' ');
        let mut next = || words.next().ok_or_else(other);
        let place = number(next()?).ok_or_else(other)?;
        let packed = number(next()?).ok_or_else(other)?;
        let size = number(next()?).ok_or_else(other)?;
        let packing = match next()? {
            "stored" if packed == size => Packing::Stored,
            "deflate" => Packing::Deflate,
            "zstd" => Packing::Zstd,
            _ => return Err(other()),
        };
        let word = next()?;
        let executable = word == kind(true);
        if word != kind(executable) {
            return Err(other());
        }
        if next()? != file.path {
            return Err(wrong("it names other files than the list"));
        }
        if place.checked_add(packed).is_none_or(|end| end > dkv) {
            return Err(wrong(&format!("{} lies outside the .dkv", file.path.escape_debug())));
        }
        whole = whole.checked_add(size).ok_or_else(|| wrong("the sizes are too large"))?;
        let (path, sha256) = (file.path.clone(), file.sha256);
        files.push(Placed { path, sha256, place, packed, size, packing, executable });
    }
    if lines.next().is_some() {
        return Err(wrong("it has more files than the list"));
    }
    if whole > zip::most_unpacked(dkv) {
        return Err(wrong("the files unpack to more than a .dkv of that size may"));
    }
    let mut by_place: Vec<&Placed> = files.iter().collect();
    by_place.sort_by_key(|file| (file.place, file.packed));
    // Each ends within the .dkv, so the sum cannot overflow.
    if let Some(pair) =
        by_place.windows(2).find(|pair| pair[0].place + pair[0].packed > pair[1].place)
    {
        return Err(wrong(&format!("{} lies on another file", pair[1].path.escape_debug())));
    }
    Ok((dkv, files))
}

#[cfg(test)]
mod tests;
