// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const FILE_ALIGNMENT: usize = 0x200;
const SECTION_ALIGNMENT: usize = 0x1000;
const TEXT_ADDRESS: usize = 0x1000;
const DATA_ADDRESS: usize = 0x2000;
/// Where the test stub's debug directory entry is, inside `.data`.
const DEBUG_OFFSET_IN_DATA: usize = 0x40;
/// A time stamp that `with_sections` must clear.
const STUB_TIME_STAMP: u32 = 0x5f5e_1000;

fn put16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32_at(bytes, offset).expect("the test reads inside its file")
}

/// A PE32+ file made from bytes: DOS header, `PE` signature, COFF and
/// optional headers with 16 data directories, and two sections, `.text` and
/// `.data`, whose bytes follow a pattern. `size_of_headers` is the room the
/// headers have: 0x200 has none for four more section headers, 0x400 has.
/// The debug directory points at an entry in `.data` whose file offset must
/// follow the data when the headers grow.
fn stub(size_of_headers: usize) -> Vec<u8> {
    let table = 0x40 + 4 + 20 + 240;
    let text_raw = size_of_headers;
    let data_raw = size_of_headers + FILE_ALIGNMENT;
    let mut file = vec![0u8; size_of_headers + 2 * FILE_ALIGNMENT];
    file[..2].copy_from_slice(b"MZ");
    put32(&mut file, 0x3c, 0x40);
    file[0x40..0x44].copy_from_slice(b"PE\0\0");
    let coff = 0x44;
    put16(&mut file, coff, 0x8664);
    put16(&mut file, coff + 2, 2);
    put32(&mut file, coff + 4, STUB_TIME_STAMP);
    put16(&mut file, coff + 16, 240);
    put16(&mut file, coff + 18, 0x22);
    let optional = coff + 20;
    put16(&mut file, optional, 0x20b);
    put32(&mut file, optional + 4, 0x200);
    put32(&mut file, optional + 8, 0x200);
    put32(&mut file, optional + 16, TEXT_ADDRESS as u32);
    put32(&mut file, optional + 20, TEXT_ADDRESS as u32);
    put32(&mut file, optional + 32, SECTION_ALIGNMENT as u32);
    put32(&mut file, optional + 36, FILE_ALIGNMENT as u32);
    put32(&mut file, optional + 56, 0x3000);
    put32(&mut file, optional + 60, size_of_headers as u32);
    // A checksum the stub was not built with: it must not count as part of
    // the file when the new one is made.
    put32(&mut file, optional + 64, 0xdead_beef);
    put16(&mut file, optional + 68, 10);
    put32(&mut file, optional + 108, 16);
    let debug_rva = DATA_ADDRESS + DEBUG_OFFSET_IN_DATA;
    put32(&mut file, optional + 112 + 6 * 8, debug_rva as u32);
    put32(&mut file, optional + 112 + 6 * 8 + 4, 28);

    for (index, (name, address, virtual_size, raw, flags)) in [
        (b".text\0\0\0", TEXT_ADDRESS, 0x180, text_raw, 0x6000_0020u32),
        (b".data\0\0\0", DATA_ADDRESS, 0x100, data_raw, 0xc000_0040u32),
    ]
    .into_iter()
    .enumerate()
    {
        let at = table + index * 40;
        file[at..at + 8].copy_from_slice(name);
        put32(&mut file, at + 8, virtual_size);
        put32(&mut file, at + 12, address as u32);
        put32(&mut file, at + 16, FILE_ALIGNMENT as u32);
        put32(&mut file, at + 20, raw as u32);
        put32(&mut file, at + 36, flags);
    }
    for (offset, multiplier) in [(text_raw, 7usize), (data_raw, 11)] {
        for index in 0..FILE_ALIGNMENT {
            file[offset + index] = (index * multiplier + 3) as u8;
        }
    }
    // One CodeView-type debug directory entry, with its data 0x80 bytes into
    // `.data`.
    let entry = data_raw + DEBUG_OFFSET_IN_DATA;
    put32(&mut file, entry + 12, 2);
    put32(&mut file, entry + 16, 0x20);
    put32(&mut file, entry + 20, (DATA_ADDRESS + 0x80) as u32);
    put32(&mut file, entry + 24, (data_raw + 0x80) as u32);
    file
}

/// The four sections of a startup image, with contents of different sizes.
fn added() -> [(&'static str, &'static [u8]); 4] {
    [
        (".about", b"format=1\nkind=slot\nversion=1.2.0\n"),
        (".flags", b"quiet"),
        (
            ".modules",
            b"kernel 0000000000000000000000000000000000000000000000000000000000000000 radix\n",
        ),
        (".sbat", b"sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\n"),
    ]
}

/// The image as a firmware loads it: headers, then each section's bytes at
/// its virtual address, the rest zeros.
fn loaded(file: &[u8]) -> Vec<u8> {
    let headers = read_headers(file).unwrap();
    let mut memory = vec![0; headers.size_of_image];
    memory[..headers.size_of_headers].copy_from_slice(&file[..headers.size_of_headers]);
    for section in read_section_headers(file, &headers) {
        let size = section.memory_size().min(section.raw_size) as usize;
        let (from, to) = (section.raw_pointer as usize, section.virtual_address as usize);
        memory[to..to + size].copy_from_slice(&file[from..from + size]);
    }
    memory
}

/// The checksum of the file `with_sections(&stub(size), &added())` makes,
/// the same for headers with room (0x400) and headers that must grow
/// (0x200), since the files come out the same. It was computed with
/// `pefile` 2024.8.26, an implementation of the PE checksum that shares no
/// code with this one: the file's bytes were written out and
/// `pefile.PE(file).generate_checksum()` read, and `verify_checksum()` of the
/// written file agrees.
const CHECKSUM: u32 = 0xb1d0;

#[test]
fn pe_sections_added_keep_the_stub() {
    for size_of_headers in [0x400, 0x200] {
        let original = stub(size_of_headers);
        let out = with_sections(&original, &added()).unwrap();

        let before = sections(&original, Layout::File).unwrap();
        let after = sections(&out, Layout::File).unwrap();
        // The headers grew to 0x400 or were there already, so the data moved
        // up by this much, and the debug entry's file offset with it.
        let shift = 0x400 - size_of_headers;
        for name in [".text", ".data"] {
            let (old, new) = (before.get(name).unwrap(), after.get(name).unwrap());
            let mut expected = old.data.to_vec();
            if name == ".data" {
                let pointer = (size_of_headers + FILE_ALIGNMENT + 0x80 + shift) as u32;
                expected[DEBUG_OFFSET_IN_DATA + 24..][..4].copy_from_slice(&pointer.to_le_bytes());
            }
            assert_eq!(new.data, &expected[..], "{name}'s bytes");
            assert_eq!(new.virtual_address, old.virtual_address, "{name}'s address");
            assert_eq!(new.characteristics, old.characteristics, "{name}'s flags");
        }
        for (index, (name, data)) in added().into_iter().enumerate() {
            let section = after.get(name).unwrap();
            assert_eq!(section.data, data, "{name}'s bytes");
            assert_eq!(
                section.virtual_address as usize,
                0x3000 + index * 0x1000,
                "{name}'s address"
            );
            // Initialized data that is readable, and nothing else.
            assert_eq!(section.characteristics, 0x4000_0040, "{name}'s flags");
        }
        assert_eq!(after.iter().count(), 6);

        let headers = read_headers(&out).unwrap();
        assert_eq!(headers.count, 6);
        // The last section ends at 0x6000 + 4096, a multiple of 4096.
        assert_eq!(headers.size_of_image, 0x7000);
        // Room for six section headers does not fit 0x200; the headers
        // double there, and stay put at 0x400.
        assert_eq!(headers.size_of_headers, 0x400);
        assert_eq!(word(&out, headers.coff + 4), 0, "TimeDateStamp");
        assert_eq!(
            word(&out, headers.optional + OPTIONAL_SIZE_OF_INITIALIZED_DATA),
            0x200 + 4 * 0x200
        );
        assert_eq!(out.len() % FILE_ALIGNMENT, 0);
        assert_eq!(word(&out, headers.optional + OPTIONAL_CHECKSUM), CHECKSUM);

        // The firmware's view: the same bytes at the same addresses.
        let memory = loaded(&out);
        let in_memory = sections(&memory, Layout::Loaded).unwrap();
        for section in after.iter() {
            let found = in_memory.get(&section.name).unwrap();
            assert_eq!(found.data, section.data, "{} loaded", section.name);
            assert_eq!(found.virtual_address, section.virtual_address);
        }
    }
}

#[test]
fn pe_headers_that_grow_move_every_file_offset_with_the_data() {
    let original = stub(0x200);
    let out = with_sections(&original, &added()).unwrap();
    let (old, new) = (read_headers(&original).unwrap(), read_headers(&out).unwrap());
    assert_eq!((old.size_of_headers, new.size_of_headers), (0x200, 0x400));
    // `.text` was at 0x200 and `.data` at 0x400; the data moves up 0x200.
    for (index, expected) in [0x400, 0x600].into_iter().enumerate() {
        let at = new.table + index * SECTION_HEADER_SIZE + SECTION_RAW_POINTER;
        assert_eq!(word(&out, at), expected);
    }
    // The debug entry's data was at `.data`'s 0x80 and still is.
    let entry = 0x600 + DEBUG_OFFSET_IN_DATA;
    assert_eq!(word(&out, entry + 24), 0x600 + 0x80);
    // The rest of `.data` is as it was: only the pointer moved.
    let mut expected = original[0x400..0x600].to_vec();
    expected[DEBUG_OFFSET_IN_DATA + 24..][..4].copy_from_slice(&(0x600u32 + 0x80).to_le_bytes());
    assert_eq!(&out[0x600..0x800], &expected[..]);
    // With room to spare, nothing moves and nothing is patched.
    let roomy = stub(0x400);
    let kept = with_sections(&roomy, &added()).unwrap();
    assert_eq!(read_headers(&kept).unwrap().size_of_headers, 0x400);
    assert_eq!(&kept[0x400..0x800], &roomy[0x400..0x800]);
    assert_eq!(word(&kept, 0x400 + 0x200 + DEBUG_OFFSET_IN_DATA + 24), 0x400 + 0x200 + 0x80);
}

#[test]
fn pe_same_inputs_same_bytes() {
    let original = stub(0x200);
    let first = with_sections(&original, &added()).unwrap();
    let second = with_sections(&original, &added()).unwrap();
    assert_eq!(first, second);
    // Adding nothing leaves the stub as it was, but for the checksum and the
    // time stamp, which are made from the file.
    let same = with_sections(&original, &[]).unwrap();
    assert_eq!(same.len(), original.len());
    assert_eq!(&same[0x200..], &original[0x200..]);
}

#[test]
fn pe_refuses_signed_stub() {
    let mut signed = stub(0x400);
    // The certificate table is data directory 4; its first word is a file
    // offset.
    put32(&mut signed, 0x44 + 20 + 112 + 4 * 8, 0x800);
    put32(&mut signed, 0x44 + 20 + 112 + 4 * 8 + 4, 0x100);
    assert_eq!(with_sections(&signed, &added()), Err(PeError::Signed));
    // It is the table that counts: a stub with no directory 4 is fine.
    assert!(with_sections(&stub(0x400), &added()).is_ok());
}

#[test]
fn pe_refuses_duplicate_section() {
    let original = stub(0x400);
    assert_eq!(
        with_sections(&original, &[(".text", b"x")]),
        Err(PeError::DuplicateSection(".text".into()))
    );
    assert_eq!(
        with_sections(&original, &[(".about", b"x"), (".sbat", b"y"), (".about", b"z")]),
        Err(PeError::DuplicateSection(".about".into()))
    );
    // Added to the output, the name is taken the next time.
    let once = with_sections(&original, &[(".about", b"x")]).unwrap();
    assert_eq!(
        with_sections(&once, &[(".about", b"y")]),
        Err(PeError::DuplicateSection(".about".into()))
    );
}

#[test]
fn pe_refuses_names_a_section_table_cannot_hold() {
    let original = stub(0x400);
    for name in ["", "nine-char", "a\0b"] {
        assert_eq!(
            with_sections(&original, &[(name, b"x")]),
            Err(PeError::BadSectionName(name.into()))
        );
    }
    // Eight bytes fill the field, with no NUL after them.
    let eight = with_sections(&original, &[(".eightch", b"x")]).unwrap();
    assert!(sections(&eight, Layout::File).unwrap().get(".eightch").is_some());
}

#[test]
fn pe_empty_section_is_there_with_no_data() {
    let out = with_sections(&stub(0x400), &[(".flags", b""), (".about", b"format=1\n")]).unwrap();
    let found = sections(&out, Layout::File).unwrap();
    let (flags, about) = (found.get(".flags").unwrap(), found.get(".about").unwrap());
    assert!(flags.data.is_empty());
    assert_eq!(about.data, b"format=1\n");
    // No two sections start at one address.
    assert_eq!((flags.virtual_address, about.virtual_address), (0x3000, 0x4000));
    assert!(
        sections(&loaded(&out), Layout::Loaded).unwrap().get(".flags").unwrap().data.is_empty()
    );
}

#[test]
fn pe_checksum_folds_carries_and_counts_an_odd_byte() {
    // One byte is a word of its own, and the length is added.
    assert_eq!(checksum(&[1]), Ok(1 + 1));
    // 0xffff + 0x0001 carries into the low half; three bytes long.
    assert_eq!(checksum(&[0xff, 0xff, 0x01]), Ok(1 + 3));
    assert_eq!(checksum(&[]), Ok(0));
}

#[test]
fn pe_reads_files_and_loaded_images_alike_and_refuses_what_is_not_pe() {
    assert_eq!(sections(b"", Layout::File).unwrap_err(), PeError::NotPe);
    assert_eq!(sections(b"MZ", Layout::File).unwrap_err(), PeError::NotPe);
    let mut not_pe = stub(0x400);
    not_pe[0x40] = b'Q';
    assert_eq!(sections(&not_pe, Layout::File).unwrap_err(), PeError::NotPe);
    let mut thirty_two_bit = stub(0x400);
    put16(&mut thirty_two_bit, 0x44 + 20, 0x10b);
    assert_eq!(sections(&thirty_two_bit, Layout::File).unwrap_err(), PeError::NotPe32Plus);
    let mut past_the_end = stub(0x400);
    // `.data`'s raw data starts beyond the file.
    put32(&mut past_the_end, 0x40 + 4 + 20 + 240 + 40 + 20, 0x9000);
    assert!(matches!(sections(&past_the_end, Layout::File), Err(PeError::Damaged(_))));
    let mut odd_alignment = stub(0x400);
    put32(&mut odd_alignment, 0x44 + 20 + 36, 0x300);
    assert!(matches!(sections(&odd_alignment, Layout::File), Err(PeError::Damaged(_))));
    let mut too_many = stub(0x400);
    put16(&mut too_many, 0x44 + 2, 200);
    assert!(matches!(sections(&too_many, Layout::File), Err(PeError::Damaged(_))));
}

#[test]
fn pe_damaged_input_gives_an_error_never_a_panic() {
    let valid = with_sections(&stub(0x200), &added()).unwrap();
    // Every prefix of the file.
    for length in 0..valid.len() {
        let _ = sections(&valid[..length], Layout::File);
        let _ = sections(&valid[..length], Layout::Loaded);
        let _ = with_sections(&valid[..length], &added());
    }
    // Every byte of the headers and section table, made 0, 0xff and 0x80.
    for offset in 0..0x1f8 {
        for value in [0x00, 0xff, 0x80] {
            let mut bytes = valid.clone();
            bytes[offset] = value;
            let _ = sections(&bytes, Layout::File);
            let _ = sections(&bytes, Layout::Loaded);
            let _ = with_sections(&bytes, &added());
        }
    }
}

#[test]
fn pe_refuses_to_write_the_section_table_over_data_in_the_headers() {
    let mut file = stub(0x400);
    let table_end = 0x40 + 4 + 20 + 240 + 2 * 40;
    file[table_end + 3] = 0x5a;
    assert_eq!(
        with_sections(&file, &added()).unwrap_err(),
        PeError::Damaged("the headers hold data after the section table")
    );
}

#[test]
fn pe_refuses_headers_that_are_not_whole_file_alignment_units() {
    let mut file = stub(0x400);
    let optional = 0x44 + 20;
    put32(&mut file, optional + 60, 0x300);
    assert_eq!(
        with_sections(&file, &added()).unwrap_err(),
        PeError::Damaged("SizeOfHeaders is not a multiple of the file alignment")
    );
}

#[test]
fn pe_reads_the_dll_characteristics() {
    let mut file = stub(0x400);
    put16(&mut file, 0x44 + 20 + 70, 0x0140);
    assert_eq!(dll_characteristics(&file), Ok(0x0140));
    assert_eq!(dll_characteristics(b"not an image"), Err(PeError::NotPe));
}

#[test]
fn pe_file_layout_names_what_a_signature_covers() {
    let mut file = stub(0x200);
    let optional = 0x44 + 20;
    // The sections' table order is the reverse of their order in the file.
    let table = 0x40 + 4 + 20 + 240;
    put32(&mut file, table + 20, 0x400);
    put32(&mut file, table + 40 + 20, 0x200);
    let layout = file_layout(&file).unwrap();
    assert_eq!(
        layout,
        FileLayout {
            checksum: optional + 64,
            certificate_entry: Some(optional + 112 + 4 * 8),
            certificate_table: (0, 0),
            size_of_headers: 0x200,
            sections: vec![(0x200, 0x200), (0x400, 0x200)],
        }
    );
    put32(&mut file, optional + 112 + 4 * 8, 0x600);
    put32(&mut file, optional + 112 + 4 * 8 + 4, 0x18);
    assert_eq!(file_layout(&file).unwrap().certificate_table, (0x600, 0x18));
    // Four data directories: the certificate table has no entry.
    put32(&mut file, optional + 108, 4);
    assert_eq!(file_layout(&file).unwrap().certificate_entry, None);
}

#[test]
fn pe_file_layout_refuses_sections_outside_the_body() {
    let table = 0x40 + 4 + 20 + 240;
    let mut file = stub(0x200);
    put32(&mut file, table + 40 + 16, 0x400);
    assert_eq!(
        file_layout(&file).unwrap_err(),
        PeError::Damaged("a section's data lies outside the file's body")
    );
    let mut file = stub(0x200);
    put32(&mut file, table + 20, 0x100);
    assert_eq!(
        file_layout(&file).unwrap_err(),
        PeError::Damaged("a section's data lies outside the file's body")
    );
    let mut file = stub(0x200);
    put32(&mut file, 0x44 + 20 + 60, 0x100);
    assert_eq!(
        file_layout(&file).unwrap_err(),
        PeError::Damaged("SizeOfHeaders does not cover the section table")
    );
}
