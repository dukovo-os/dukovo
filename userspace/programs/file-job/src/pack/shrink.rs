// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What makes a piece smaller. What is packed already, such as a photo, is
//! found out by a try at a little of it and goes in as it is, which takes
//! next to no time.

use std::io::Write;

use lzma_rust2::{Lzma2Options, Lzma2Writer};
use zlib_rs::{Deflate, DeflateFlush, Status};

/// How hard deflate and Zstandard try: as their own programs do when they
/// are not told.
const DEFLATE_LEVEL: i32 = 6;
const ZSTD_LEVEL: i32 = 3;
/// How hard LZMA2 does: twice the time makes files that are a tenth smaller.
const LZMA_LEVEL: u32 = 4;
/// How much is tried, at the start, in the middle and at the end of a piece.
const TRY: usize = 16 << 10;
/// The largest block that deflate, and LZMA2, keep as it is.
const STORED: usize = 0xFFFF;
const KEPT: usize = 1 << 16;
/// How far back an LZMA2 stream looks, as a power of two.
const LZMA_REACH: u32 = if cfg!(test) { 12 } else { 22 };

/// The byte by which a 7Z archive says how far back its stream looks.
pub(super) const LZMA_REACH_BYTE: u8 = ((LZMA_REACH - 12) * 2) as u8;

/// Whether it is worth packing `raw`.
fn shrinks(raw: &[u8]) -> bool {
    if raw.len() < 4 * TRY {
        return true;
    }
    let parts = [0, (raw.len() - TRY) / 2, raw.len() - TRY];
    let packed = parts.map(|at| match zstd::bulk::compress(&raw[at..at + TRY], 1) {
        Ok(packed) => packed.len(),
        Err(_) => 0,
    });
    packed.iter().sum::<usize>() < 3 * TRY / 100 * 98
}

/// `raw` as a part of a deflate stream that ends at a whole byte. The last
/// one ends the stream.
pub(super) fn deflate(raw: &[u8], is_last: bool) -> Vec<u8> {
    if !shrinks(raw) {
        return stored(raw, is_last);
    }
    let mut deflate = Deflate::new(DEFLATE_LEVEL, false, 15);
    let flush = if is_last { DeflateFlush::Finish } else { DeflateFlush::SyncFlush };
    // Room for blocks that are kept, so that it is done at once.
    let mut out = vec![0; raw.len() + raw.len() / 1000 + 64];
    loop {
        let (taken, made) = (deflate.total_in() as usize, deflate.total_out() as usize);
        let status = deflate.compress(&raw[taken..], &mut out[made..], flush);
        let made = deflate.total_out() as usize;
        let is_done = match status {
            Ok(Status::StreamEnd) => true,
            Ok(_) => !is_last && deflate.total_in() as usize == raw.len() && made < out.len(),
            Err(_) => return stored(raw, is_last),
        };
        if is_done {
            out.truncate(made);
            return out;
        }
        out.resize(out.len() * 2, 0);
    }
}

/// `raw` as it is, in blocks of a deflate stream.
fn stored(raw: &[u8], is_last: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + raw.len() / STORED * 5 + 5);
    let mut blocks = raw.chunks(STORED).peekable();
    if raw.is_empty() {
        out.extend([u8::from(is_last), 0, 0, 0xFF, 0xFF]);
    }
    while let Some(block) = blocks.next() {
        let length = block.len() as u16;
        out.push(u8::from(is_last && blocks.peek().is_none()));
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(block);
    }
    out
}

/// `raw` as a frame of Zstandard with a check of its own.
pub(super) fn zstd(raw: &[u8]) -> Vec<u8> {
    let packed = zstd::bulk::Compressor::new(ZSTD_LEVEL).and_then(|mut packer| {
        packer.include_checksum(true)?;
        packer.compress(raw)
    });
    // It fails only for want of memory.
    packed.expect("Zstandard packs any bytes")
}

/// `raw` as a part of an LZMA2 stream that begins anew.
pub(super) fn lzma2(raw: &[u8]) -> Vec<u8> {
    if !shrinks(raw) {
        return kept(raw);
    }
    let mut options = Lzma2Options::with_preset(LZMA_LEVEL);
    options.lzma_options.dict_size = 1 << LZMA_REACH;
    let mut writer = Lzma2Writer::new(Vec::with_capacity(raw.len() / 2), options);
    let packed = writer.write_all(raw).and_then(|()| writer.finish());
    match packed {
        Ok(mut packed) => {
            // The byte that ends the stream comes after the last piece.
            packed.pop();
            packed
        }
        Err(_) => kept(raw),
    }
}

/// `raw` as it is, in chunks of an LZMA2 stream, of which the first forgets
/// what was before it.
fn kept(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + raw.len() / KEPT * 3 + 3);
    for (number, chunk) in raw.chunks(KEPT).enumerate() {
        out.push(if number == 0 { 1 } else { 2 });
        out.extend(((chunk.len() - 1) as u16).to_be_bytes());
        out.extend(chunk);
    }
    out
}
