// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TAR, as POSIX has it: a block of 512 bytes with what there is to say of
//! a file, and then its content, filled up to whole blocks. What does not
//! fit into the block, such as a long name, comes before it in a file of
//! its own kind.

use super::{Entry, What};

const BLOCK: usize = 512;
/// The most that eleven, and seven, digits of eight hold.
const SIZE_MOST: u64 = 0o777_7777_7777;
const NUMBER_MOST: u32 = 0o777_7777;

/// Writes what comes before the content of `entry`, which is `size` bytes
/// long.
pub(super) fn head(out: &mut Vec<u8>, entry: &Entry, size: u64) {
    let mut path = entry.path.clone();
    let (kind, target) = match &entry.what {
        What::Folder => {
            path.push('/');
            (b'5', "")
        }
        What::File => (b'0', ""),
        What::Link(target) => (b'2', &**target),
    };
    // Names that are not ASCII are in UTF-8 only where they are said there.
    let fits = |name: &str| name.len() <= 100 && name.is_ascii();
    let mut more = Vec::new();
    if !fits(&path) {
        record(&mut more, "path", &path);
    }
    if !fits(target) {
        record(&mut more, "linkpath", target);
    }
    let (uid, gid) = entry.owner;
    let numbers =
        [("uid", uid.into(), NUMBER_MOST.into()), ("gid", gid.into(), NUMBER_MOST.into())];
    for (key, value, most) in numbers.into_iter().chain([("size", size, SIZE_MOST)]) {
        if value > most {
            record(&mut more, key, &value.to_string());
        }
    }
    let changed = u64::try_from(entry.changed).ok().filter(|changed| *changed <= SIZE_MOST);
    if changed.is_none() {
        record(&mut more, "mtime", &entry.changed.to_string());
    }
    let block = Block { name: &path, kind, size, target, entry, changed: changed.unwrap_or(0) };
    if !more.is_empty() {
        let size = more.len() as u64;
        out.extend(Block { name: "more", kind: b'x', size, target: "", ..block }.bytes());
        out.extend(&more);
        fill(out, size);
    }
    out.extend(block.bytes());
}

/// Fills a file that is `size` bytes long up to a whole block.
pub(super) fn fill(out: &mut Vec<u8>, size: u64) {
    let over = (size % BLOCK as u64) as usize;
    if over > 0 {
        out.resize(out.len() + BLOCK - over, 0);
    }
}

/// Writes the two empty blocks that end an archive.
pub(super) fn finish(out: &mut Vec<u8>) {
    out.resize(out.len() + 2 * BLOCK, 0);
}

/// Writes `key` and `value` with their length before them, of which the
/// digits of that length are a part.
fn record(out: &mut Vec<u8>, key: &str, value: &str) {
    let rest = key.len() + value.len() + 3;
    let mut length = rest;
    while length != rest + length.to_string().len() {
        length = rest + length.to_string().len();
    }
    out.extend(format!("{length} {key}={value}\n").into_bytes());
}

/// What is in a block before a file.
#[derive(Clone, Copy)]
struct Block<'a> {
    name: &'a str,
    kind: u8,
    size: u64,
    target: &'a str,
    entry: &'a Entry,
    changed: u64,
}

impl Block<'_> {
    fn bytes(&self) -> [u8; BLOCK] {
        let mut block = [0; BLOCK];
        // What does not fit is said before.
        let mut words = |at: usize, most: usize, words: &str| {
            let end = words.floor_char_boundary(most);
            block[at..at + end].copy_from_slice(&words.as_bytes()[..end]);
        };
        words(0, 100, self.name);
        words(157, 100, self.target);
        words(257, 8, "ustar\u{0}00");
        let mut number = |at: usize, digits: usize, value: u64, most: u64| {
            let value = if value > most { 0 } else { value };
            let text = format!("{value:0digits$o}");
            block[at..at + digits].copy_from_slice(text.as_bytes());
        };
        let most = u64::from(NUMBER_MOST);
        number(100, 7, (self.entry.mode & 0o777).into(), most);
        number(108, 7, self.entry.owner.0.into(), most);
        number(116, 7, self.entry.owner.1.into(), most);
        number(124, 11, self.size, SIZE_MOST);
        number(136, 11, self.changed, SIZE_MOST);
        block[156] = self.kind;
        // The sum counts its own field as blanks.
        block[148..156].fill(b' ');
        let sum: u32 = block.iter().map(|&byte| u32::from(byte)).sum();
        block[148..154].copy_from_slice(format!("{sum:06o}").as_bytes());
        block[154] = 0;
        block
    }
}
