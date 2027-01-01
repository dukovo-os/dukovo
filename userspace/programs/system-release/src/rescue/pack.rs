// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing the files of Rescue's boot archive, and unpacking them to read
//! a copy back (ADR 0939).
//!
//! `ob` and a running system must pack a file to the same bytes, as a
//! release's `startup/live.efi` names the archive by its hash. zstd gives
//! the same bytes for the same library, settings and piece, whatever the
//! machine; so this crate pins the library to one version for whoever
//! builds it, and [`LEVEL`] is part of the format: a change of either
//! changes the hash of every release, and `the_archive_has_not_changed`
//! says so.

use std::io::Read as _;
use std::path::Path;

use radix_bootfs::write::Packer;
use radix_bootfs::{PIECE, Packed, Piece};
use zstd::bulk::{Compressor, Decompressor};

use crate::list::hex;

/// How hard zstd tries: the least that finds matches in a tree at pieces
/// of [`PIECE`] bytes, which gets within a few percent of the levels that
/// take many times as long. Below it, matches are found in tables whose
/// hashes depend on what the compressor did before.
const LEVEL: i32 = 11;

/// The most pieces packed at once, each with its own compressor of some
/// 3 MiB.
const MAX_LANES: usize = 8;

/// Packs one file after another, as many pieces of it at once as the
/// machine has processors, and keeps its memory between them. A file's
/// packed form is held whole, as its size comes before it in the archive.
pub(super) struct Packing {
    lanes: Vec<Lane>,
    packer: Packer,
}

/// What packs one piece.
struct Lane {
    compressor: Compressor<'static>,
    plain: Vec<u8>,
    frame: Vec<u8>,
    /// How packing went on a thread of its own, if it had one.
    packed: Option<std::io::Result<()>>,
}

impl Lane {
    fn new() -> std::io::Result<Lane> {
        Ok(Lane {
            compressor: Compressor::new(LEVEL)?,
            plain: Vec::with_capacity(PIECE),
            frame: Vec::with_capacity(zstd::zstd_safe::compress_bound(PIECE)),
            packed: None,
        })
    }

    /// Packs `plain` into `frame`.
    fn pack(&mut self) -> std::io::Result<()> {
        self.compressor.compress_to_buffer(&self.plain, &mut self.frame).map(|_| ())
    }
}

impl Packing {
    /// Ready for the first file.
    pub(super) fn new() -> Result<Packing, String> {
        let processors = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let lanes: std::io::Result<Vec<Lane>> =
            (0..processors.min(MAX_LANES)).map(|_| Lane::new()).collect();
        Ok(Packing { lanes: lanes.map_err(|err| format!("zstd: {err}"))?, packer: Packer::new() })
    }

    /// Packs the file at `from`, checking as it goes that it is the `size`
    /// bytes of SHA-256 `sha256` the release lists for `path`.
    pub(super) fn file(
        &mut self,
        from: &Path,
        sha256: &str,
        size: u64,
        path: &str,
    ) -> Result<&Packer, String> {
        let unread = |err: std::io::Error| format!("{}: {err}", from.display());
        let unpacked = |why: &dyn std::fmt::Display| format!("packing /system/{path}: {why}");
        let mut input = std::fs::File::open(from).map_err(unread)?;
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        self.packer.clear();
        // To the file's end, or the first pieces past the listed size.
        let mut ended = false;
        while !ended && self.packer.size() <= size {
            let mut filled = 0;
            for lane in &mut self.lanes {
                lane.plain.clear();
                input.by_ref().take(PIECE as u64).read_to_end(&mut lane.plain).map_err(unread)?;
                digest.update(&lane.plain);
                filled += usize::from(!lane.plain.is_empty());
                ended = lane.plain.len() < PIECE;
                if ended {
                    break;
                }
            }
            let lanes = &mut self.lanes[..filled];
            pack(lanes).map_err(|err| unpacked(&err))?;
            for lane in lanes {
                self.packer.add(&lane.plain, &lane.frame).map_err(|err| unpacked(&err))?;
            }
        }
        if self.packer.size() != size || hex(digest.finish().as_ref()) != sha256 {
            return Err(super::not_listed(from, path));
        }
        Ok(&self.packer)
    }
}

/// A file of `data` packed as Rescue's are, for another archive that the
/// boot loader keeps in memory.
///
/// # Errors
///
/// If zstd fails, or the file is too big to pack.
pub fn packed(data: &[u8]) -> Result<Packer, String> {
    let mut lane = Lane::new().map_err(|err| format!("zstd: {err}"))?;
    let mut packer = Packer::new();
    for piece in data.chunks(PIECE) {
        lane.plain.clear();
        lane.plain.extend_from_slice(piece);
        lane.pack().map_err(|err| format!("zstd: {err}"))?;
        packer.add(piece, &lane.frame).map_err(|err| err.to_string())?;
    }
    Ok(packer)
}

/// Packs the piece of each of `lanes`, each but the first on a thread of
/// its own.
fn pack(lanes: &mut [Lane]) -> std::io::Result<()> {
    std::thread::scope(|scope| {
        let mut lanes = lanes.iter_mut();
        let first = lanes.next();
        for lane in lanes {
            // A thread that cannot be made leaves its lane for below.
            let _ =
                std::thread::Builder::new().spawn_scoped(scope, || lane.packed = Some(lane.pack()));
        }
        if let Some(first) = first {
            first.packed = Some(first.pack());
        }
    });
    lanes.iter_mut().try_for_each(|lane| lane.packed.take().unwrap_or_else(|| lane.pack()))
}

/// Unpacks one packed file after another.
pub(super) struct Unpacking {
    decompressor: Decompressor<'static>,
    plain: Vec<u8>,
}

impl Unpacking {
    /// Ready for the first file.
    pub(super) fn new() -> Result<Unpacking, String> {
        Ok(Unpacking {
            decompressor: Decompressor::new().map_err(|err| format!("zstd: {err}"))?,
            plain: Vec::with_capacity(PIECE),
        })
    }

    /// The SHA-256 of the file `packed`, in lowercase hex.
    pub(super) fn sha256(&mut self, packed: &Packed<'_>) -> Result<String, String> {
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        for (index, piece) in packed.pieces().enumerate() {
            match piece {
                Piece::Plain(bytes) => digest.update(bytes),
                Piece::Zstd(frame) => {
                    self.decompressor
                        .decompress_to_buffer(frame, &mut self.plain)
                        .map_err(|err| format!("a piece does not unpack: {err}"))?;
                    if self.plain.len() != packed.piece_len(index) {
                        return Err("a piece unpacks to another length".into());
                    }
                    digest.update(&self.plain);
                }
            }
        }
        Ok(hex(digest.finish().as_ref()))
    }
}
