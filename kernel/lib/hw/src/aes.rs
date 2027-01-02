// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! XTS-AES with the processor's own instructions, for encrypted volumes
//! (`radix-crypt`): AES-NI, which every x86-64 processor of the last ten
//! years has, eight blocks at a time, and where the processor has them
//! VAES and VPCLMULQDQ, sixteen. They take the same time whatever the key
//! and the data are, and a tenth or less of what AES takes in software.
//!
//! XTS (IEEE 1619) encrypts each *unit* of a volume, a sector or a page,
//! by its number. Its first tweak is the number encrypted with the second
//! key, and each block's tweak is the last one's times x in GF(2^128); a
//! block is XORed with its tweak, encrypted with the first key, and XORed
//! with the tweak again.
//!
//! The instructions work in the vector registers, which the kernel's code
//! has only while they are lent to it: each function asks for the proof
//! ([`Vectors`]).

mod piece;

pub use self::piece::Piece;
use crate::vectors::Vectors;

/// The least bytes encrypted together, which a unit is whole times of: the
/// sixteen blocks that VAES takes at once.
pub const LEAST: usize = 256;

/// A key's round keys: eleven for 128 bits, fifteen for 256.
type Schedule = [u128; 15];

/// How the blocks are encrypted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    /// Not at all: no key is set.
    None,
    /// AES-NI, eight at a time.
    #[cfg(target_arch = "x86_64")]
    Eight,
    /// VAES in 256-bit registers, sixteen at a time.
    #[cfg(target_arch = "x86_64")]
    Sixteen,
}

/// An XTS-AES key, its two keys expanded. It is of 752 bytes, and made in
/// its place ([`XtsKey::set`]), so that no copy of it stays on a stack.
#[repr(C, align(16))]
pub struct XtsKey {
    /// The first key's, to encrypt with.
    encrypt: Schedule,
    /// The first key's, to decrypt with.
    decrypt: Schedule,
    /// The second key's, which encrypts the tweaks.
    tweak: Schedule,
    /// How many rounds each block goes through: 10 or 14.
    rounds: usize,
    engine: Engine,
}

impl Default for XtsKey {
    fn default() -> XtsKey {
        XtsKey::new()
    }
}

impl XtsKey {
    /// Room for a key: no key yet.
    pub const fn new() -> XtsKey {
        XtsKey {
            encrypt: [0; 15],
            decrypt: [0; 15],
            tweak: [0; 15],
            rounds: 0,
            engine: Engine::None,
        }
    }

    /// Makes it the key `key`: XTS-AES's two keys, 32 bytes for AES-128 and
    /// 64 for AES-256. Returns false, and holds none, for a key of another
    /// length and on a processor without the instructions.
    pub fn set(&mut self, vectors: &Vectors, key: &[u8]) -> bool {
        self.wipe();
        let engine = engine();
        if engine == Engine::None || !matches!(key.len(), 32 | 64) {
            return false;
        }
        let (data, tweak) = key.split_at(key.len() / 2);
        self.rounds = data.len() / 4 + 6;
        expand(vectors, data, &mut self.encrypt, self.rounds);
        expand(vectors, tweak, &mut self.tweak, self.rounds);
        // Decryption takes the keys from last to first, each but the two
        // at the ends with its columns unmixed (FIPS 197, 5.3.5).
        for (at, key) in self.decrypt[..=self.rounds].iter_mut().enumerate() {
            let from = self.encrypt[self.rounds - at];
            *key = if at == 0 || at == self.rounds { from } else { unmix(vectors, from) };
        }
        self.engine = engine;
        true
    }

    /// Encrypts `piece`, whole units of `unit` bytes each, a multiple of
    /// [`LEAST`]: the first is the unit numbered `first`, and each next one
    /// `step` further.
    pub fn encrypt(&self, vectors: &Vectors, piece: Piece<'_>, unit: usize, first: u64, step: u64) {
        self.units(vectors, piece, unit, first, step, true);
    }

    /// Decrypts `piece`, as [`XtsKey::encrypt`] encrypted it.
    pub fn decrypt(&self, vectors: &Vectors, piece: Piece<'_>, unit: usize, first: u64, step: u64) {
        self.units(vectors, piece, unit, first, step, false);
    }

    fn units(
        &self,
        vectors: &Vectors,
        mut piece: Piece<'_>,
        unit: usize,
        first: u64,
        step: u64,
        encrypt: bool,
    ) {
        assert!(self.engine != Engine::None, "encrypting without a key");
        assert!(
            unit >= LEAST && unit.is_multiple_of(LEAST) && piece.len().is_multiple_of(unit),
            "encrypting {} bytes in units of {unit}",
            piece.len()
        );
        let mut number = first;
        for at in (0..piece.len()).step_by(unit) {
            let tweak = self.first_tweak(vectors, number);
            self.unit(vectors, &mut piece, at..at + unit, tweak, encrypt);
            number = number.wrapping_add(step);
        }
    }

    fn wipe(&mut self) {
        for keys in [&mut self.encrypt, &mut self.decrypt, &mut self.tweak] {
            wipe(keys);
        }
        self.rounds = 0;
        self.engine = Engine::None;
    }
}

impl Drop for XtsKey {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Zeroes `keys`, though nothing reads them afterwards.
#[allow(unsafe_code)]
fn wipe(keys: &mut Schedule) {
    for key in keys.iter_mut() {
        // SAFETY: a reference to a word, valid and aligned; the write is
        // volatile so that the compiler does not leave it out.
        unsafe { core::ptr::write_volatile(key, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// Whether the processor has the instructions [`XtsKey`] needs.
pub fn present() -> bool {
    engine() != Engine::None
}

/// The round keys of `key`, of 16 or 32 bytes, into `out`: FIPS 197's key
/// expansion (5.2), whose S-box the processor has.
fn expand(vectors: &Vectors, key: &[u8], out: &mut Schedule, rounds: usize) {
    let words = key.len() / 4;
    let mut at = |index: usize, value: Option<u32>| {
        let (key, shift) = (&mut out[index / 4], index % 4 * 32);
        if let Some(value) = value {
            *key = *key & !(0xffff_ffff << shift) | u128::from(value) << shift;
        }
        (*key >> shift) as u32
    };
    for (index, word) in key.as_chunks::<4>().0.iter().enumerate() {
        at(index, Some(u32::from_le_bytes(*word)));
    }
    let mut constant = 1u32;
    for index in words..4 * (rounds + 1) {
        let mut word = at(index - 1, None);
        if index.is_multiple_of(words) {
            word = substitute(vectors, word.rotate_right(8)) ^ constant;
            // Times x in GF(2^8).
            constant = constant << 1 ^ if constant & 0x80 != 0 { 0x11b } else { 0 };
        } else if words > 6 && index % words == 4 {
            word = substitute(vectors, word);
        }
        let word = at(index - words, None) ^ word;
        at(index, Some(word));
    }
}

#[cfg(target_arch = "x86_64")]
use self::x86_64::{engine, substitute, unmix};

#[cfg(target_arch = "x86_64")]
mod x86_64 {
    #![allow(unsafe_code)]

    use core::arch::asm;
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    use core::ops::Range;
    use core::sync::atomic::{AtomicU8, Ordering};

    use super::{Engine, Piece, XtsKey};
    use crate::vectors::Vectors;

    /// What [`engine`] found: 0 not asked yet, 1 none, 2 and 3 the two.
    static FOUND: AtomicU8 = AtomicU8::new(0);

    /// The processor's engine, found once: CPUID can cost a trip to the
    /// hypervisor.
    pub(super) fn engine() -> Engine {
        match FOUND.load(Ordering::Relaxed) {
            1 => Engine::None,
            2 => Engine::Eight,
            3 => Engine::Sixteen,
            _ => {
                let engine = detect();
                let found = match engine {
                    Engine::None => 1,
                    Engine::Eight => 2,
                    Engine::Sixteen => 3,
                };
                FOUND.store(found, Ordering::Relaxed);
                engine
            }
        }
    }

    fn detect() -> Engine {
        let one = __cpuid(1);
        // AES-NI.
        if one.ecx & 1 << 25 == 0 {
            return Engine::None;
        }
        // AVX, with its registers turned on by the kernel (OSXSAVE, and the
        // SSE and AVX bits of XCR0).
        let avx = 1 << 28 | 1 << 27;
        if one.ecx & avx != avx || xcr0() & 0b110 != 0b110 || __cpuid(0).eax < 7 {
            return Engine::Eight;
        }
        // AVX2, VAES and VPCLMULQDQ.
        let seven = __cpuid_count(7, 0);
        let wide = 1 << 9 | 1 << 10;
        if seven.ebx & 1 << 5 != 0 && seven.ecx & wide == wide {
            Engine::Sixteen
        } else {
            Engine::Eight
        }
    }

    /// The low half of XCR0: the register state the kernel turned on.
    fn xcr0() -> u32 {
        let low: u32;
        // SAFETY: the caller checked OSXSAVE, with which XGETBV of register
        // 0 is allowed everywhere; it changes EAX and EDX alone.
        unsafe {
            asm!("xgetbv", in("ecx") 0, out("eax") low, out("edx") _,
                 options(nomem, nostack, preserves_flags));
        }
        low
    }

    /// The S-box of each byte of `word` (FIPS 197's SubWord).
    pub(super) fn substitute(_: &Vectors, word: u32) -> u32 {
        let out: u32;
        // SAFETY: the processor has AES-NI (`XtsKey::set` checked), and the
        // vector registers are lent. AESENCLAST with a key of zeros is the
        // S-box and a turn of the rows, which four equal columns do not
        // show.
        unsafe {
            asm!(
                "movd xmm0, eax",
                "pshufd xmm0, xmm0, 0",
                "pxor xmm1, xmm1",
                "aesenclast xmm0, xmm1",
                "movd eax, xmm0",
                inout("eax") word => out,
                clobber_abi("sysv64"),
                options(nomem, nostack),
            );
        }
        out
    }

    /// `key` with its columns unmixed (FIPS 197's InvMixColumns).
    pub(super) fn unmix(_: &Vectors, mut key: u128) -> u128 {
        // SAFETY: as in `substitute`; reads and writes `key`, 16 bytes.
        unsafe {
            asm!(
                "movdqu xmm0, [{key}]",
                "aesimc xmm0, xmm0",
                "movdqu [{key}], xmm0",
                key = in(reg) &raw mut key,
                clobber_abi("sysv64"),
                options(nostack),
            );
        }
        key
    }

    /// The tweaks of the blocks encrypted at once, which the assembly keeps
    /// until it XORs with them again.
    #[repr(C, align(32))]
    struct Tweaks([u128; 16]);

    /// The loop over a unit's blocks, eight at a time: `$round` and `$last`
    /// are AES-NI's instructions for a round and the last one.
    macro_rules! eight {
        ($round:literal, $last:literal, $keys:expr, $rounds:expr, $unit:expr, $tweak:expr) => {{
            let (from, to, len) = $unit;
            let mut tweaks = Tweaks([0; 16]);
            let batches = len / 128;
            // SAFETY: the processor has AES-NI (`Engine::Eight`), and the
            // vector registers are lent. The assembly reads the
            // `$rounds + 1` round keys at RDI, a schedule, which has room
            // for 15 and is aligned; reads the tweak at R8; writes the
            // first eight of `tweaks` at R9, aligned; and reads RCX times
            // 128 bytes from R10, each once, and writes as many from RDX,
            // which the unit's two sides have, RCX not 0.
            unsafe {
                asm!(
                    // XMM15: 0x87 and 1, what a bit that leaves the high
                    // and the low half comes back in as.
                    "mov eax, 0x87",
                    "movd xmm15, eax",
                    "mov eax, 1",
                    "movd xmm9, eax",
                    "punpcklqdq xmm15, xmm9",
                    "movdqu xmm8, [r8]",
                    "2:",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    "movdqa [r9 + 16 * \\i], xmm8",
                    "movdqu xmm\\i, [r10 + 16 * \\i]",
                    "pxor xmm\\i, xmm8",
                    // The next tweak: both halves shifted left by one, and
                    // XMM15's half for each top bit that left.
                    "pshufd xmm9, xmm8, 0x13",
                    "paddq xmm8, xmm8",
                    "psrad xmm9, 31",
                    "pand xmm9, xmm15",
                    "pxor xmm8, xmm9",
                    ".endr",
                    "movdqa xmm9, [rdi]",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    "pxor xmm\\i, xmm9",
                    ".endr",
                    "mov eax, 16",
                    "3:",
                    "movdqa xmm9, [rdi + rax]",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    concat!($round, " xmm\\i, xmm9"),
                    ".endr",
                    "add eax, 16",
                    "cmp eax, esi",
                    "jne 3b",
                    "movdqa xmm9, [rdi + rax]",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    concat!($last, " xmm\\i, xmm9"),
                    "pxor xmm\\i, [r9 + 16 * \\i]",
                    "movdqu [rdx + 16 * \\i], xmm\\i",
                    ".endr",
                    "add r10, 128",
                    "add rdx, 128",
                    "dec rcx",
                    "jnz 2b",
                    out("rax") _,
                    inout("rcx") batches => _,
                    inout("rdx") to => _,
                    inout("r10") from => _,
                    in("rsi") $rounds * 16,
                    in("rdi") $keys.as_ptr(),
                    in("r8") &raw const $tweak,
                    in("r9") tweaks.0.as_mut_ptr(),
                    clobber_abi("sysv64"),
                    options(nostack),
                );
            }
        }};
    }

    /// The same, sixteen at a time, two in each register.
    macro_rules! sixteen {
        ($round:literal, $last:literal, $keys:expr, $rounds:expr, $unit:expr, $tweak:expr) => {{
            let (from, to, len) = $unit;
            let mut tweaks = Tweaks([0; 16]);
            tweaks.0[0] = $tweak;
            tweaks.0[1] = double($tweak);
            let batches = len / 256;
            // SAFETY: as above, with the processor's VAES, VPCLMULQDQ and
            // AVX2 (`Engine::Sixteen`), all sixteen of `tweaks`, and 256
            // bytes of the unit's sides each time.
            unsafe {
                asm!(
                    "mov eax, 0x87",
                    "vmovd xmm15, eax",
                    "vinserti128 ymm15, ymm15, xmm15, 1",
                    "vmovdqa ymm8, [r9]",
                    "2:",
                    "vpxor ymm0, ymm8, [r10]",
                    "vmovdqa [r9], ymm8",
                    // The other pairs' tweaks, each the first's times
                    // x^(2i): both halves shifted left by 2i; what leaves
                    // the low half goes into the high one, and what leaves
                    // the high one comes back into the low times 0x87.
                    ".irp i, 1, 2, 3, 4, 5, 6, 7, 8",
                    "vpsrlq ymm9, ymm8, 64 - 2 * \\i",
                    "vpclmulqdq ymm10, ymm9, ymm15, 0x01",
                    "vpslldq ymm9, ymm9, 8",
                    "vpsllq ymm11, ymm8, 2 * \\i",
                    "vpxor ymm11, ymm11, ymm9",
                    "vpxor ymm11, ymm11, ymm10",
                    ".if \\i < 8",
                    "vmovdqa [r9 + 32 * \\i], ymm11",
                    "vpxor ymm\\i, ymm11, [r10 + 32 * \\i]",
                    ".endif",
                    ".endr",
                    // The ninth pair starts the next sixteen.
                    "vmovdqa ymm8, ymm11",
                    "vbroadcasti128 ymm9, [rdi]",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    "vpxor ymm\\i, ymm\\i, ymm9",
                    ".endr",
                    "mov eax, 16",
                    "3:",
                    "vbroadcasti128 ymm9, [rdi + rax]",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    concat!($round, " ymm\\i, ymm\\i, ymm9"),
                    ".endr",
                    "add eax, 16",
                    "cmp eax, esi",
                    "jne 3b",
                    "vbroadcasti128 ymm9, [rdi + rax]",
                    ".irp i, 0, 1, 2, 3, 4, 5, 6, 7",
                    concat!($last, " ymm\\i, ymm\\i, ymm9"),
                    "vpxor ymm\\i, ymm\\i, [r9 + 32 * \\i]",
                    "vmovdqu [rdx + 32 * \\i], ymm\\i",
                    ".endr",
                    "add r10, 256",
                    "add rdx, 256",
                    "dec rcx",
                    "jnz 2b",
                    "vzeroupper",
                    out("rax") _,
                    inout("rcx") batches => _,
                    inout("rdx") to => _,
                    inout("r10") from => _,
                    in("rsi") $rounds * 16,
                    in("rdi") $keys.as_ptr(),
                    in("r9") tweaks.0.as_mut_ptr(),
                    clobber_abi("sysv64"),
                    options(nostack),
                );
            }
        }};
    }

    /// `tweak` times x in GF(2^128).
    fn double(tweak: u128) -> u128 {
        // Without a branch on it.
        (tweak << 1) ^ ((tweak >> 127) * 0x87)
    }

    impl XtsKey {
        /// The first tweak of the unit numbered `number`: the number,
        /// little-endian, encrypted with the second key.
        pub(super) fn first_tweak(&self, _: &Vectors, number: u64) -> u128 {
            let mut block = u128::from(number);
            // SAFETY: as in `eight!`: reads the round keys, `rounds + 1` of
            // the schedule's 15, and reads and writes `block`'s 16 bytes.
            unsafe {
                asm!(
                    "movdqu xmm0, [rdx]",
                    "pxor xmm0, [rdi]",
                    "mov eax, 16",
                    "2:",
                    "aesenc xmm0, [rdi + rax]",
                    "add eax, 16",
                    "cmp eax, esi",
                    "jne 2b",
                    "aesenclast xmm0, [rdi + rax]",
                    "movdqu [rdx], xmm0",
                    out("rax") _,
                    in("rdx") &raw mut block,
                    in("rsi") self.rounds * 16,
                    in("rdi") self.tweak.as_ptr(),
                    clobber_abi("sysv64"),
                    options(nostack),
                );
            }
            block
        }

        /// Encrypts or decrypts the unit at `place` of `piece`, whose first
        /// tweak is `tweak`.
        pub(super) fn unit(
            &self,
            _: &Vectors,
            piece: &mut Piece<'_>,
            place: Range<usize>,
            tweak: u128,
            encrypt: bool,
        ) {
            let (from, to) = piece.pointers(place.start, place.len());
            let unit = (from, to, place.len());
            match (self.engine, encrypt) {
                (Engine::None, _) => {}
                (Engine::Eight, true) => {
                    eight!("aesenc", "aesenclast", self.encrypt, self.rounds, unit, tweak);
                }
                (Engine::Eight, false) => {
                    eight!("aesdec", "aesdeclast", self.decrypt, self.rounds, unit, tweak);
                }
                (Engine::Sixteen, true) => {
                    sixteen!("vaesenc", "vaesenclast", self.encrypt, self.rounds, unit, tweak);
                }
                (Engine::Sixteen, false) => {
                    sixteen!("vaesdec", "vaesdeclast", self.decrypt, self.rounds, unit, tweak);
                }
            }
        }

        /// Takes the eight at a time, for the tests of a processor that has
        /// both.
        #[cfg(test)]
        pub(super) fn narrow(&mut self) {
            self.engine = Engine::Eight;
        }
    }
}

/// Elsewhere there are none: no key is ever set.
#[cfg(not(target_arch = "x86_64"))]
mod none {
    use core::ops::Range;

    use super::{Engine, Piece, XtsKey};
    use crate::vectors::Vectors;

    pub(super) fn engine() -> Engine {
        Engine::None
    }

    pub(super) fn substitute(_: &Vectors, word: u32) -> u32 {
        word
    }

    pub(super) fn unmix(_: &Vectors, key: u128) -> u128 {
        key
    }

    #[expect(clippy::unused_self, reason = "with the methods there is no key to use")]
    impl XtsKey {
        pub(super) fn first_tweak(&self, _: &Vectors, _: u64) -> u128 {
            0
        }

        pub(super) fn unit(
            &self,
            _: &Vectors,
            _: &mut Piece<'_>,
            _: Range<usize>,
            _: u128,
            _: bool,
        ) {
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
use self::none::{engine, substitute, unmix};

#[cfg(test)]
mod tests;
