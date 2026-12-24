// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The unpacked pieces of the boot archive's packed files (ADR 0939).
//!
//! A read of a packed file unpacks each piece it touches. A program's
//! pages are read one fault at a time, 32 to a piece, so the pieces read
//! last are kept, [`KEPT`] of them. A piece is unpacked by the first
//! thread that wants it, while others that want the same one wait for it
//! and those that want another do not, and its bytes never change after,
//! so they are copied to the reader with no lock held: a copy to a
//! program's memory can fault, and the fault can read this archive.

use radix_sync::{Mutex, Once};

use crate::Result;
use crate::mem::{self, KArc, KVec};

/// Unpacks a zstd frame into the bytes it holds, all of them, or fails.
/// The kernel's decoder is Btrfs's, which stands above this crate, so
/// whoever mounts the archive brings it.
pub type Unpack = fn(frame: &[u8], out: &mut [u8]) -> Result<()>;

/// How many pieces are kept: 4 MiB of memory, less than a fiftieth of
/// what packing the system saves, and more pieces than a start has
/// programs that load at once.
pub(super) const KEPT: usize = 32;

/// The pieces of one archive.
pub(super) struct Pieces {
    unpack: Unpack,
    kept: Mutex<Kept>,
}

/// The pieces kept, and the count of finds that tells which was wanted
/// last.
struct Kept {
    /// At most [`KEPT`], with room for them all from the start.
    places: KVec<Place>,
    finds: u64,
}

struct Place {
    /// The file's node and the piece's index in it.
    of: (u64, usize),
    /// [`Kept::finds`] when it was last wanted.
    wanted: u64,
    piece: KArc<Unpacked>,
}

/// A piece's bytes, once a thread has unpacked them.
pub(super) struct Unpacked {
    /// Held while a thread unpacks it.
    unpacking: Mutex<()>,
    bytes: Once<KVec<u8>>,
}

impl Unpacked {
    /// Its bytes: none for a piece [`Pieces::get`] did not return.
    pub(super) fn bytes(&self) -> &[u8] {
        self.bytes.get().map_or(&[], |bytes| bytes)
    }
}

impl Kept {
    /// The piece `of`, if it is kept, wanted now.
    fn find(&mut self, of: (u64, usize)) -> Option<KArc<Unpacked>> {
        self.finds += 1;
        let place = self.places.iter_mut().find(|place| place.of == of)?;
        place.wanted = self.finds;
        Some(place.piece.clone())
    }

    /// Keeps `piece`, wanted now, in a free place or that of the piece not
    /// wanted for longest, which it returns.
    fn keep(&mut self, of: (u64, usize), piece: KArc<Unpacked>) -> Option<Place> {
        let new = Place { of, wanted: self.finds, piece };
        if self.places.len() < KEPT {
            // Room was made for them all.
            let _ = self.places.push_within_capacity(new);
            return None;
        }
        let place = self.places.iter_mut().min_by_key(|place| place.wanted)?;
        Some(core::mem::replace(place, new))
    }
}

impl Pieces {
    /// No pieces yet, and what unpacks them.
    pub(super) fn new(unpack: Unpack) -> Result<Pieces> {
        let kept = Kept { places: mem::vec_with_capacity(KEPT)?, finds: 0 };
        Ok(Pieces { unpack, kept: Mutex::new(kept) })
    }

    /// Piece `index` of the file `file`, `len` bytes, which `frame` unpacks
    /// to.
    pub(super) fn get(
        &self,
        (file, index): (u64, usize),
        frame: &[u8],
        len: usize,
    ) -> Result<KArc<Unpacked>> {
        let piece = self.place_for((file, index))?;
        if piece.bytes.get().is_none() {
            let _unpacking = piece.unpacking.lock();
            // Unless the thread this one waited for has unpacked it. One
            // that failed leaves it to the next.
            if piece.bytes.get().is_none() {
                let mut bytes = mem::zeroed(len)?;
                (self.unpack)(frame, &mut bytes)?;
                // Only the holder of the lock sets it.
                let _ = piece.bytes.set(bytes);
            }
        }
        Ok(piece)
    }

    /// The piece `of`, unpacked or not, kept from now on.
    fn place_for(&self, of: (u64, usize)) -> Result<KArc<Unpacked>> {
        let found = self.kept.lock().find(of);
        if let Some(piece) = found {
            return Ok(piece);
        }
        let new = mem::arc(Unpacked { unpacking: Mutex::new(()), bytes: Once::new() })?;
        let mut kept = self.kept.lock();
        // Another thread may have kept it meanwhile.
        if let Some(piece) = kept.find(of) {
            return Ok(piece);
        }
        let gone = kept.keep(of, new.clone());
        drop(kept);
        // Its memory is given back with the lock let go.
        drop(gone);
        Ok(new)
    }
}
