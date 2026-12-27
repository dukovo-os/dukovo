// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of a program's functions, packed (ADR 1359).
//!
//! A crash report names the functions a program was in (ADR 0531). An ELF
//! file has their names in its symbol table, which takes a quarter of a
//! large program; packed they take a twentieth of that. `ob` puts them in
//! the section [`SECTION`] of each program of the system's image, in place
//! of the symbol table, and reportd reads them there.
//!
//! What is packed is, after [`MAGIC`] and its own length in four bytes,
//! little-endian, compressed as one zstd frame: how many functions there
//! are, then for each, by address, how far it starts from the one before,
//! its size and the length of its name, then all their names. Each number
//! is written seven bits to a byte, the lowest first, with the eighth bit
//! set in all bytes but its last.

/// The section of a program that has the names.
pub const SECTION: &str = ".dukovo.names";

/// What the section begins with: the format and its version.
const MAGIC: &[u8; 4] = b"DFN1";

/// How much zstd tries: more makes the names a tenth smaller in twenty times
/// the time.
const LEVEL: i32 = 9;

/// Where a function starts, how long it is, and its name, as the linker has
/// them.
pub type Function = (u64, u64, String);

/// `functions` by address, each address once: of several names there, one
/// that covers the most.
pub fn sorted(mut functions: Vec<Function>) -> Vec<Function> {
    functions.sort_by_key(|f| (f.0, std::cmp::Reverse(f.1)));
    functions.dedup_by_key(|f| f.0);
    functions
}

/// `functions` as the section has them.
///
/// # Errors
///
/// If they do not fit a section, which no program's do.
pub fn pack(functions: Vec<Function>) -> std::io::Result<Vec<u8>> {
    let functions = sorted(functions);
    let mut plain = Vec::new();
    write(&mut plain, functions.len() as u64);
    let mut before = 0;
    for (start, size, name) in &functions {
        for number in [start - before, *size, name.len() as u64] {
            write(&mut plain, number);
        }
        before = *start;
    }
    plain.extend(functions.iter().flat_map(|(_, _, name)| name.bytes()));
    let length = u32::try_from(plain.len()).map_err(std::io::Error::other)?;
    let mut packed = MAGIC.to_vec();
    packed.extend(length.to_le_bytes());
    packed.extend(zstd::bulk::compress(&plain, LEVEL)?);
    Ok(packed)
}

/// The functions that `section` holds, by address; none where it is damaged,
/// or would take more than `most` bytes.
pub fn unpack(section: &[u8], most: usize) -> Option<Vec<Function>> {
    let (length, packed) = section.strip_prefix(MAGIC)?.split_first_chunk()?;
    let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
    if length > most {
        return None;
    }
    let plain = zstd::bulk::decompress(packed, length).ok()?;
    let mut rest = plain.as_slice();
    let count = usize::try_from(read(&mut rest)?).ok()?;
    // Each takes three bytes or more before its name.
    let fits = count <= rest.len() / 3 && count.checked_mul(size_of::<Function>())? <= most;
    let mut functions = Vec::with_capacity(fits.then_some(count)?);
    let mut start = 0u64;
    let mut lengths = Vec::with_capacity(count);
    for _ in 0..count {
        start = start.checked_add(read(&mut rest)?)?;
        functions.push((start, read(&mut rest)?, String::new()));
        lengths.push(usize::try_from(read(&mut rest)?).ok()?);
    }
    for (function, length) in functions.iter_mut().zip(lengths) {
        let name;
        (name, rest) = rest.split_at_checked(length)?;
        function.2 = std::str::from_utf8(name).ok()?.to_owned();
    }
    Some(functions)
}

fn write(to: &mut Vec<u8>, mut number: u64) {
    while number > 0x7f {
        to.push(number as u8 | 0x80);
        number >>= 7;
    }
    to.push(number as u8);
}

/// The number that `from` begins with, which it is then past.
fn read(from: &mut &[u8]) -> Option<u64> {
    let mut number = 0u64;
    for shift in (0..u64::BITS).step_by(7) {
        let (&byte, rest) = from.split_first()?;
        *from = rest;
        let bits = u64::from(byte & 0x7f);
        if bits << shift >> shift != bits {
            return None;
        }
        number |= bits << shift;
        if byte & 0x80 == 0 {
            return Some(number);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Function> {
        let named = |(start, size, name): (u64, u64, &str)| (start, size, name.to_owned());
        let all = [(0x4000, 300, "main"), (0x1000, 0, "_start"), (u64::MAX, 1, "größer")];
        all.map(named).to_vec()
    }

    #[test]
    fn what_was_packed_comes_back_by_address() {
        let mut expected = some();
        expected.swap(0, 1);
        assert_eq!(unpack(&pack(some()).unwrap(), 1 << 20), Some(expected));
        assert_eq!(unpack(&pack(Vec::new()).unwrap(), 1 << 20), Some(Vec::new()));
    }

    #[test]
    fn of_several_names_at_an_address_the_one_that_covers_the_most_stays() {
        let functions = vec![(8, 0, "x".to_owned()), (8, 4, "y".into()), (8, 2, "z".into())];
        let packed = pack(functions).unwrap();
        assert_eq!(unpack(&packed, 1 << 20), Some(vec![(8, 4, "y".into())]));
    }

    #[test]
    fn what_is_damaged_or_too_large_has_no_functions() {
        let packed = pack(some()).unwrap();
        for end in 0..packed.len() {
            assert_eq!(unpack(&packed[..end], 1 << 20), None, "{end}");
        }
        assert_eq!(unpack(&packed, 10), None);
        // Of a frame that says less, or more, than it holds.
        let plain = |bytes: &[u8]| {
            let mut section = MAGIC.to_vec();
            section.extend((bytes.len() as u32).to_le_bytes());
            section.extend(zstd::bulk::compress(bytes, 1).unwrap());
            unpack(&section, 1 << 20)
        };
        assert_eq!(plain(&[1, 5, 5, 2, b'o', b'k']), Some(vec![(5, 5, "ok".into())]));
        let no_functions: [&[u8]; 6] = [
            &[],
            &[2, 5, 5, 2, b'o', b'k'],
            &[1, 5, 5, 3, b'o', b'k'],
            &[1, 5, 5, 1, 0xff],
            &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f],
            &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
        ];
        for bytes in no_functions {
            assert_eq!(plain(bytes), None, "{bytes:?}");
        }
    }
}
