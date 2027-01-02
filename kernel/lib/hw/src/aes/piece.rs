// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is encrypted or decrypted at once, and where the result goes.

use core::marker::PhantomData;

use crate::Page;

/// Bytes to encrypt or decrypt, and where the result goes: to where they
/// are, or to other memory.
///
/// Others may be reading and writing either side meanwhile, as a program
/// does whose memory is lent for a request. So no slice of it is made, and
/// each byte is read once: what comes out then is some bytes encrypted,
/// which are the program's own fault, and nothing else goes wrong.
pub struct Piece<'a> {
    from: *const u8,
    to: *mut u8,
    len: usize,
    lent: PhantomData<&'a mut [u8]>,
}

impl<'a> Piece<'a> {
    /// The `len` bytes at `from`, with the result at `to`.
    ///
    /// # Safety
    ///
    /// For `'a`, the bytes at `from` must be mapped readable and those at
    /// `to` writable. The two are the same bytes, or have none in common.
    /// No slice of `to` is read or written, and no slice of `from` written,
    /// while the value lives.
    #[allow(unsafe_code)]
    pub unsafe fn new(from: *const u8, to: *mut u8, len: usize) -> Piece<'a> {
        Piece { from, to, len, lent: PhantomData }
    }

    /// `bytes`, with the result in their place.
    #[allow(unsafe_code)]
    pub fn in_place(bytes: &'a mut [u8]) -> Piece<'a> {
        let (at, len) = (bytes.as_mut_ptr(), bytes.len());
        // SAFETY: the mutable borrow, which the value holds on to, makes
        // the bytes its own.
        unsafe { Piece::new(at, at, len) }
    }

    /// The bytes from `at` of `from`, which a program may have mapped and be
    /// changing, with the result in `to`, as many.
    #[allow(unsafe_code)]
    pub fn of_page(from: &'a Page, at: usize, to: &'a mut [u8]) -> Piece<'a> {
        let (from, len) = (from.at(at, to.len()), to.len());
        // SAFETY: `Page::at` checked that the bytes are inside the page,
        // which is mapped RAM while it is borrowed, and `to` is other
        // memory, as its own borrow says.
        unsafe { Piece::new(from as *const u8, to.as_mut_ptr(), len) }
    }

    /// Its length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Copies what is to be encrypted from `at` into `out`.
    #[allow(unsafe_code)]
    pub fn read(&self, at: usize, out: &mut [u8]) {
        self.check(at, out.len());
        // SAFETY: `check` keeps to the bytes that `new`'s contract makes
        // readable; `out` is other memory, as no slice of them lives.
        unsafe { core::ptr::copy_nonoverlapping(self.from.add(at), out.as_mut_ptr(), out.len()) }
    }

    /// Copies `result` to `at` of where the result goes.
    #[allow(unsafe_code)]
    pub fn write(&mut self, at: usize, result: &[u8]) {
        self.check(at, result.len());
        // SAFETY: as in `read`, writing.
        unsafe { core::ptr::copy_nonoverlapping(result.as_ptr(), self.to.add(at), result.len()) }
    }

    /// Where the `len` bytes from `at` are, and where they go.
    #[cfg(target_arch = "x86_64")]
    #[allow(unsafe_code)]
    pub(super) fn pointers(&mut self, at: usize, len: usize) -> (*const u8, *mut u8) {
        self.check(at, len);
        // SAFETY: inside both, as `check` found.
        unsafe { (self.from.add(at), self.to.add(at)) }
    }

    /// What [`Piece::new`] makes of the `to.len()` bytes at the fake physical
    /// address `phys`, which a test lent and keeps alive, and `to`.
    #[cfg(any(test, feature = "fake"))]
    #[allow(unsafe_code)]
    pub fn fake_into(phys: u64, to: &mut [u8]) -> Piece<'_> {
        // SAFETY: as in `fake_memory`: live host memory, by what the caller
        // promises.
        unsafe { Piece::new(phys as *const u8, to.as_mut_ptr(), to.len()) }
    }

    /// The same, with the result in the place of the `len` bytes.
    #[cfg(any(test, feature = "fake"))]
    #[allow(unsafe_code)]
    pub fn fake_in_place(phys: u64, len: usize) -> Piece<'static> {
        // SAFETY: as in `fake_into`.
        unsafe { Piece::new(phys as *const u8, phys as *mut u8, len) }
    }

    fn check(&self, at: usize, len: usize) {
        assert!(at <= self.len && len <= self.len - at, "{len} bytes at {at} of {}", self.len);
    }
}
