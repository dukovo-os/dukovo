// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading and rebuilding PE32+ images, the format of UEFI programs (ADR 0961).
//!
//! [`sections`] reads a section table, either from a file or from the image as
//! the firmware loaded it: the stub reads its own `.about`, `.flags`,
//! `.modules` and `.sbat` that way. [`with_sections`] is what `ob` uses to turn
//! the stub into a startup image: it adds sections and changes nothing else, so
//! no address in the stub moves and the same inputs give the same bytes.
//!
//! Every offset and size in the input is checked against the buffer, so any
//! input gives a result or a [`PeError`], never a panic. A damaged image names
//! the part that does not hold together; `ob` shows the message, and the stub
//! only meets one if the firmware loaded a broken file.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::le::{u16_at, u32_at, u32_field};

// Offsets and sizes in a PE file are u32 values and are added together as
// `usize` below. With 64 bits such a sum cannot overflow, so only the sums
// that involve a caller's lengths are checked.
const _: () = assert!(usize::BITS >= 64);

const DOS_SIGNATURE: &[u8; 2] = b"MZ";
/// `PE\0\0` as a little-endian number.
const PE_SIGNATURE: u32 = 0x0000_4550;
const PE32_PLUS_MAGIC: u16 = 0x20b;
/// Where the DOS header holds the offset of the PE signature.
const LFANEW: usize = 0x3c;
const SIGNATURE_SIZE: usize = 4;
const COFF_HEADER_SIZE: usize = 20;
const SECTION_HEADER_SIZE: usize = 40;
/// The optional header's bytes before its data directories.
const OPTIONAL_FIXED_SIZE: usize = 112;
const DIRECTORY_SIZE: usize = 8;
const DEBUG_ENTRY_SIZE: usize = 28;
/// Where a debug directory entry holds the file offset of its data.
const DEBUG_ENTRY_RAW_POINTER: usize = 24;

// Offsets inside the COFF file header.
const COFF_NUMBER_OF_SECTIONS: usize = 2;
const COFF_TIME_DATE_STAMP: usize = 4;
const COFF_POINTER_TO_SYMBOL_TABLE: usize = 8;
const COFF_SIZE_OF_OPTIONAL_HEADER: usize = 16;

// Offsets inside the optional header.
const OPTIONAL_SIZE_OF_INITIALIZED_DATA: usize = 8;
const OPTIONAL_SECTION_ALIGNMENT: usize = 32;
const OPTIONAL_FILE_ALIGNMENT: usize = 36;
const OPTIONAL_SIZE_OF_IMAGE: usize = 56;
const OPTIONAL_SIZE_OF_HEADERS: usize = 60;
const OPTIONAL_CHECKSUM: usize = 64;
const OPTIONAL_DLL_CHARACTERISTICS: usize = 70;
const OPTIONAL_NUMBER_OF_DIRECTORIES: usize = 108;

// Offsets inside a section header.
const SECTION_VIRTUAL_SIZE: usize = 8;
const SECTION_VIRTUAL_ADDRESS: usize = 12;
const SECTION_RAW_SIZE: usize = 16;
const SECTION_RAW_POINTER: usize = 20;
const SECTION_RELOCATIONS_POINTER: usize = 24;
const SECTION_LINE_NUMBERS_POINTER: usize = 28;
const SECTION_CHARACTERISTICS: usize = 36;

// Indexes of the data directories this module looks at.
const CERTIFICATE_TABLE: usize = 4;
const DEBUG_DIRECTORY: usize = 6;

/// `IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ`: what every added
/// section is, never writable or executable.
const ADDED_CHARACTERISTICS: u32 = 0x0000_0040 | 0x4000_0000;

/// Where the bytes of a section are: in the file, or in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The image as stored in a file: a section's bytes are at its
    /// `PointerToRawData`.
    File,
    /// The image as the firmware loaded it: a section's bytes are at its
    /// `VirtualAddress`, counted from the image's base.
    Loaded,
}

/// One section of an image.
#[derive(Clone, Debug)]
pub struct Section<'a> {
    /// The section's name, without the padding NULs.
    pub name: String,
    /// Where the section starts in memory, counted from the image's base.
    pub virtual_address: u32,
    /// The section's `IMAGE_SCN_*` flags.
    pub characteristics: u32,
    /// The section's bytes: its `VirtualSize` of them, or fewer where the
    /// file holds fewer (the rest of a section is zeros once loaded).
    pub data: &'a [u8],
}

/// The sections of an image, in the order of its section table.
#[derive(Clone, Debug)]
pub struct Sections<'a> {
    list: Vec<Section<'a>>,
}

impl<'a> Sections<'a> {
    /// The section named `name`, if the image has one.
    pub fn get(&self, name: &str) -> Option<&Section<'a>> {
        self.list.iter().find(|section| section.name == name)
    }

    /// Every section, in table order.
    pub fn iter(&self) -> core::slice::Iter<'_, Section<'a>> {
        self.list.iter()
    }
}

/// Why an image could not be read or rebuilt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeError {
    /// The bytes do not start a PE file: no `MZ`, or no `PE` signature where
    /// the DOS header says.
    NotPe,
    /// A PE file, but not PE32+, which UEFI programs for x86-64 are.
    NotPe32Plus,
    /// A header or table points outside the image, or holds a value no image
    /// has. The text says which part.
    Damaged(&'static str),
    /// The stub has a certificate table: signing comes after the sections
    /// are added, and a signature over fewer sections would not hold.
    Signed,
    /// A section of this name is there already, or was given twice.
    DuplicateSection(String),
    /// A section name that is empty, longer than 8 bytes or holds a NUL.
    BadSectionName(String),
    /// The image would be larger than a PE file can say.
    TooLarge,
}

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeError::NotPe => f.write_str("not a PE file"),
            PeError::NotPe32Plus => f.write_str("a PE file, but not PE32+ (64-bit)"),
            PeError::Damaged(part) => write!(f, "damaged PE file: {part}"),
            PeError::Signed => {
                f.write_str("the stub is signed already; sections are added before signing")
            }
            PeError::DuplicateSection(name) => write!(f, "the image has a section {name} already"),
            PeError::BadSectionName(name) => {
                write!(f, "section name {name:?} is not 1 to 8 bytes without a NUL")
            }
            PeError::TooLarge => f.write_str("the image would be larger than a PE file can say"),
        }
    }
}

impl core::error::Error for PeError {}

/// What the COFF and optional headers say that this module uses.
struct Headers {
    /// Offset of the COFF file header, just after the `PE` signature.
    coff: usize,
    optional: usize,
    /// Offset of the section table.
    table: usize,
    count: usize,
    /// How many data directories the optional header has.
    directories: usize,
    section_alignment: usize,
    file_alignment: usize,
    size_of_image: usize,
    size_of_headers: usize,
}

struct SectionHeader {
    name: [u8; 8],
    virtual_size: u32,
    virtual_address: u32,
    raw_size: u32,
    raw_pointer: u32,
    characteristics: u32,
}

impl SectionHeader {
    fn name(&self) -> &[u8] {
        let end = self.name.iter().position(|&byte| byte == 0).unwrap_or(self.name.len());
        &self.name[..end]
    }

    /// How many bytes of the section there are in memory.
    fn memory_size(&self) -> u32 {
        if self.virtual_size == 0 { self.raw_size } else { self.virtual_size }
    }
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// `value` rounded up to a multiple of `alignment`, a power of two.
fn align_up(value: usize, alignment: usize) -> Result<usize, PeError> {
    let rounded = value.checked_add(alignment - 1).ok_or(PeError::TooLarge)?;
    Ok(rounded & !(alignment - 1))
}

fn to_u32(value: usize) -> Result<u32, PeError> {
    u32::try_from(value).map_err(|_| PeError::TooLarge)
}

fn read_headers(image: &[u8]) -> Result<Headers, PeError> {
    if !image.starts_with(DOS_SIGNATURE) {
        return Err(PeError::NotPe);
    }
    let lfanew = u32_at(image, LFANEW).ok_or(PeError::NotPe)? as usize;
    if u32_at(image, lfanew) != Some(PE_SIGNATURE) {
        return Err(PeError::NotPe);
    }
    let coff = lfanew + SIGNATURE_SIZE;
    let optional = coff + COFF_HEADER_SIZE;
    let (Some(count), Some(optional_size), Some(magic), Some(directories)) = (
        u16_at(image, coff + COFF_NUMBER_OF_SECTIONS),
        u16_at(image, coff + COFF_SIZE_OF_OPTIONAL_HEADER),
        u16_at(image, optional),
        u32_at(image, optional + OPTIONAL_NUMBER_OF_DIRECTORIES),
    ) else {
        return Err(PeError::Damaged("the image ends inside the headers"));
    };
    if magic != PE32_PLUS_MAGIC {
        return Err(PeError::NotPe32Plus);
    }
    let (count, optional_size, directories) =
        (usize::from(count), usize::from(optional_size), directories as usize);
    if optional_size < OPTIONAL_FIXED_SIZE
        || directories > (optional_size - OPTIONAL_FIXED_SIZE) / DIRECTORY_SIZE
    {
        return Err(PeError::Damaged("the optional header is too short for its data directories"));
    }
    let table = optional + optional_size;
    if table + count * SECTION_HEADER_SIZE > image.len() {
        return Err(PeError::Damaged("the section table lies outside the image"));
    }
    let alignment = |offset, what| match u32_field(image, optional + offset) as usize {
        value if value.is_power_of_two() => Ok(value),
        _ => Err(PeError::Damaged(what)),
    };
    Ok(Headers {
        coff,
        optional,
        table,
        count,
        directories,
        section_alignment: alignment(OPTIONAL_SECTION_ALIGNMENT, "the section alignment")?,
        file_alignment: alignment(OPTIONAL_FILE_ALIGNMENT, "the file alignment")?,
        size_of_image: u32_field(image, optional + OPTIONAL_SIZE_OF_IMAGE) as usize,
        size_of_headers: u32_field(image, optional + OPTIONAL_SIZE_OF_HEADERS) as usize,
    })
}

fn read_section_headers(image: &[u8], headers: &Headers) -> Vec<SectionHeader> {
    let table = &image[headers.table..headers.table + headers.count * SECTION_HEADER_SIZE];
    table
        .as_chunks::<SECTION_HEADER_SIZE>()
        .0
        .iter()
        .map(|raw| {
            let mut name = [0u8; 8];
            name.copy_from_slice(&raw[..8]);
            SectionHeader {
                name,
                virtual_size: u32_field(raw, SECTION_VIRTUAL_SIZE),
                virtual_address: u32_field(raw, SECTION_VIRTUAL_ADDRESS),
                raw_size: u32_field(raw, SECTION_RAW_SIZE),
                raw_pointer: u32_field(raw, SECTION_RAW_POINTER),
                characteristics: u32_field(raw, SECTION_CHARACTERISTICS),
            }
        })
        .collect()
}

/// The data directory `index`: its first word (an RVA, or for the
/// certificate table a file offset) and its size, if the image has one.
fn directory(image: &[u8], headers: &Headers, index: usize) -> Option<(u32, u32)> {
    if index >= headers.directories {
        return None;
    }
    let at = headers.optional + OPTIONAL_FIXED_SIZE + index * DIRECTORY_SIZE;
    Some((u32_field(image, at), u32_field(image, at + 4)))
}

fn section_data<'a>(
    image: &'a [u8],
    header: &SectionHeader,
    layout: Layout,
) -> Result<&'a [u8], PeError> {
    let (start, size) = match layout {
        // Beyond SizeOfRawData the loader fills with zeros, so the file has
        // fewer bytes than the section has in memory.
        Layout::File => (header.raw_pointer, header.memory_size().min(header.raw_size)),
        Layout::Loaded => (header.virtual_address, header.memory_size()),
    };
    // An empty section has no data to find where its pointer says (0).
    if size == 0 {
        return Ok(&[]);
    }
    let start = start as usize;
    image
        .get(start..start + size as usize)
        .ok_or(PeError::Damaged("a section's data lies outside the image"))
}

/// Reads the sections of `image`, which is a file or a loaded image as
/// `layout` says.
///
/// # Errors
///
/// [`PeError`] when the image is not a PE32+ file or a header, the section
/// table or a section's data lies outside `image`.
pub fn sections(image: &[u8], layout: Layout) -> Result<Sections<'_>, PeError> {
    let headers = read_headers(image)?;
    let mut list = Vec::with_capacity(headers.count);
    for header in read_section_headers(image, &headers) {
        list.push(Section {
            name: String::from_utf8_lossy(header.name()).into_owned(),
            virtual_address: header.virtual_address,
            characteristics: header.characteristics,
            data: section_data(image, &header, layout)?,
        });
    }
    Ok(Sections { list })
}

/// The image's `DllCharacteristics` flags, which say whether it may be loaded
/// at any address (`DYNAMIC_BASE`, 0x0040) and runs with no page both writable
/// and executable (`NX_COMPAT`, 0x0100). `ob` checks both on each program it
/// builds.
///
/// # Errors
///
/// [`PeError`] when `image` is not a PE32+ file or ends inside its headers.
pub fn dll_characteristics(image: &[u8]) -> Result<u16, PeError> {
    let headers = read_headers(image)?;
    u16_at(image, headers.optional + OPTIONAL_DLL_CHARACTERISTICS)
        .ok_or(PeError::Damaged("the image ends inside the optional header"))
}

/// Where the parts of a PE file lie that an Authenticode signature covers
/// or leaves out, as Microsoft's "Windows Authenticode Portable Executable
/// Signature Format" names them. The `authenticode` crate hashes and signs
/// Dukovo's boot programs from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLayout {
    /// The offset of the optional header's 4-byte `CheckSum`.
    pub checksum: usize,
    /// The offset of the certificate table's 8-byte entry among the data
    /// directories; `None` when the image has fewer than five.
    pub certificate_entry: Option<usize>,
    /// What that entry says: the certificate table's file offset and size,
    /// (0, 0) when the image has none.
    pub certificate_table: (u32, u32),
    /// `SizeOfHeaders`: the headers' bytes, from the file's start.
    pub size_of_headers: usize,
    /// Each section's raw data, as its offset in the file and its size, in
    /// ascending order of offset. Sections with no raw data are left out.
    pub sections: Vec<(usize, usize)>,
}

/// Where the parts of the PE file `image` lie for its signature: its
/// headers, the checksum and certificate table's entry in them, and its
/// sections' raw data.
///
/// # Errors
///
/// [`PeError`] when `image` is not a PE32+ file, `SizeOfHeaders` does not
/// cover the section table or lies past the file's end, or a section's raw
/// data lies in the headers or past the file's end.
pub fn file_layout(image: &[u8]) -> Result<FileLayout, PeError> {
    let headers = read_headers(image)?;
    let table_end = headers.table + headers.count * SECTION_HEADER_SIZE;
    if headers.size_of_headers < table_end || headers.size_of_headers > image.len() {
        return Err(PeError::Damaged("SizeOfHeaders does not cover the section table"));
    }
    let mut sections = Vec::with_capacity(headers.count);
    for section in read_section_headers(image, &headers) {
        if section.raw_size == 0 {
            continue;
        }
        let (start, size) = (section.raw_pointer as usize, section.raw_size as usize);
        if start < headers.size_of_headers || start + size > image.len() {
            return Err(PeError::Damaged("a section's data lies outside the file's body"));
        }
        sections.push((start, size));
    }
    sections.sort_unstable();
    let entry = headers.optional + OPTIONAL_FIXED_SIZE + CERTIFICATE_TABLE * DIRECTORY_SIZE;
    Ok(FileLayout {
        checksum: headers.optional + OPTIONAL_CHECKSUM,
        certificate_entry: (CERTIFICATE_TABLE < headers.directories).then_some(entry),
        certificate_table: directory(image, &headers, CERTIFICATE_TABLE).unwrap_or((0, 0)),
        size_of_headers: headers.size_of_headers,
        sections,
    })
}

/// `stub` with the sections `added` (name and bytes) put after its own, as
/// readable, initialized data that is never writable or executable.
///
/// The stub's headers and sections are copied as they are: the new sections
/// take virtual addresses after the stub's `SizeOfImage`, so no address in
/// the stub changes, and their bytes follow the stub's in the file. Where the
/// larger section table does not fit in `SizeOfHeaders`, the headers grow by
/// whole file-alignment units and the raw data after them moves up, with
/// every file offset in the headers. `NumberOfSections`, `SizeOfImage`,
/// `SizeOfInitializedData`, `SizeOfHeaders` and `CheckSum` are set (the
/// checksum is the one `CheckSumMappedFile` of Windows' `imagehlp` makes) and
/// `TimeDateStamp` is 0, so the same inputs always give the same bytes.
///
/// # Errors
///
/// [`PeError`] when `stub` is not a whole PE32+ file, [`PeError::Signed`]
/// when it has a certificate table, [`PeError::DuplicateSection`] when a
/// name is in `stub` or in `added` twice, and [`PeError::BadSectionName`]
/// for a name a section table cannot hold.
pub fn with_sections(stub: &[u8], added: &[(&str, &[u8])]) -> Result<Vec<u8>, PeError> {
    let headers = read_headers(stub)?;
    // Refuses a stub whose sections lie outside the file before anything is
    // copied.
    sections(stub, Layout::File)?;
    let existing = read_section_headers(stub, &headers);
    if directory(stub, &headers, CERTIFICATE_TABLE).is_some_and(|(offset, size)| offset | size != 0)
    {
        return Err(PeError::Signed);
    }
    check_names(&existing, added)?;
    let total = u16::try_from(existing.len() + added.len()).map_err(|_| PeError::TooLarge)?;

    let table_end = headers.table + existing.len() * SECTION_HEADER_SIZE;
    if headers.size_of_headers < table_end || headers.size_of_headers > stub.len() {
        return Err(PeError::Damaged("SizeOfHeaders does not cover the section table"));
    }
    if !headers.size_of_headers.is_multiple_of(headers.file_alignment) {
        return Err(PeError::Damaged("SizeOfHeaders is not a multiple of the file alignment"));
    }
    if existing.iter().any(|section| {
        section.raw_size != 0 && (section.raw_pointer as usize) < headers.size_of_headers
    }) {
        return Err(PeError::Damaged("a section's data overlaps the headers"));
    }
    let new_table_end = headers.table + usize::from(total) * SECTION_HEADER_SIZE;
    // The new section headers go where the table ends. Some linkers keep
    // other data there (an old bound-import table); writing over it would
    // break the stub, so that room must be empty.
    let room = &stub[table_end..new_table_end.min(headers.size_of_headers)];
    if room.iter().any(|&byte| byte != 0) {
        return Err(PeError::Damaged("the headers hold data after the section table"));
    }
    let new_size_of_headers = if new_table_end <= headers.size_of_headers {
        headers.size_of_headers
    } else {
        align_up(new_table_end, headers.file_alignment)?
    };

    // Everything after the headers, the stub's sections and whatever follows
    // them, moves up by the growth of the headers.
    let mut out = Vec::with_capacity(stub.len() + new_size_of_headers - headers.size_of_headers);
    out.extend_from_slice(&stub[..headers.size_of_headers]);
    out.resize(new_size_of_headers, 0);
    out.extend_from_slice(&stub[headers.size_of_headers..]);
    let shift = new_size_of_headers - headers.size_of_headers;
    if shift != 0 {
        shift_file_offsets(&mut out, stub, &headers, &existing, shift)?;
    }
    let initialized = append_sections(&mut out, &headers, &existing, added)?;

    let optional = headers.optional;
    put_u16(&mut out, headers.coff + COFF_NUMBER_OF_SECTIONS, total);
    put_u32(&mut out, headers.coff + COFF_TIME_DATE_STAMP, 0);
    put_u32(&mut out, optional + OPTIONAL_SIZE_OF_HEADERS, to_u32(new_size_of_headers)?);
    let initialized_data = u32_field(&out, optional + OPTIONAL_SIZE_OF_INITIALIZED_DATA);
    let initialized_data = initialized_data.checked_add(initialized).ok_or(PeError::TooLarge)?;
    put_u32(&mut out, optional + OPTIONAL_SIZE_OF_INITIALIZED_DATA, initialized_data);
    put_u32(&mut out, optional + OPTIONAL_CHECKSUM, 0);
    let checksum = checksum(&out)?;
    put_u32(&mut out, optional + OPTIONAL_CHECKSUM, checksum);
    Ok(out)
}

fn check_names(existing: &[SectionHeader], added: &[(&str, &[u8])]) -> Result<(), PeError> {
    for (index, (name, _)) in added.iter().enumerate() {
        if name.is_empty() || name.len() > 8 || name.contains('\0') {
            return Err(PeError::BadSectionName((*name).into()));
        }
        let taken = existing.iter().any(|section| section.name() == name.as_bytes())
            || added[..index].iter().any(|(earlier, _)| earlier == name);
        if taken {
            return Err(PeError::DuplicateSection((*name).into()));
        }
    }
    Ok(())
}

/// Adds `shift` to every file offset in the headers that points past them:
/// sections' data, relocations and line numbers, the symbol table, and the
/// data the debug directory names. The certificate table has been refused.
fn shift_file_offsets(
    out: &mut [u8],
    stub: &[u8],
    headers: &Headers,
    existing: &[SectionHeader],
    shift: usize,
) -> Result<(), PeError> {
    let shift = to_u32(shift)?;
    shift_offset(out, headers.coff + COFF_POINTER_TO_SYMBOL_TABLE, shift)?;
    for index in 0..existing.len() {
        let section = headers.table + index * SECTION_HEADER_SIZE;
        for pointer in
            [SECTION_RAW_POINTER, SECTION_RELOCATIONS_POINTER, SECTION_LINE_NUMBERS_POINTER]
        {
            shift_offset(out, section + pointer, shift)?;
        }
    }
    let Some((rva, size)) =
        directory(stub, headers, DEBUG_DIRECTORY).filter(|&(_, size)| size != 0)
    else {
        return Ok(());
    };
    let damaged = PeError::Damaged("the debug directory lies outside its section");
    // The directory's entries are in a section of the stub; their own file
    // offsets are after the headers too.
    let section = existing
        .iter()
        .find(|section| {
            let start = section.virtual_address as usize;
            (rva as usize) >= start && (rva as usize) - start < section.raw_size as usize
        })
        .ok_or(damaged.clone())?;
    let first = section.raw_pointer as usize + (rva as usize - section.virtual_address as usize);
    let entries = size as usize / DEBUG_ENTRY_SIZE;
    let end = first + entries * DEBUG_ENTRY_SIZE;
    if end > section.raw_pointer as usize + section.raw_size as usize || end > stub.len() {
        return Err(damaged);
    }
    for entry in 0..entries {
        let at = first + entry * DEBUG_ENTRY_SIZE + DEBUG_ENTRY_RAW_POINTER;
        shift_offset(out, at + shift as usize, shift)?;
    }
    Ok(())
}

/// Adds `shift` to the file offset at `at`, unless it is 0, which means
/// "none".
fn shift_offset(out: &mut [u8], at: usize, shift: u32) -> Result<(), PeError> {
    let offset = u32_field(out, at);
    if offset != 0 {
        put_u32(out, at, offset.checked_add(shift).ok_or(PeError::TooLarge)?);
    }
    Ok(())
}

/// Appends the data of `added` to `out` and writes their headers after the
/// stub's own, and sets `SizeOfImage`. Returns the bytes of initialized data
/// they add.
fn append_sections(
    out: &mut Vec<u8>,
    headers: &Headers,
    existing: &[SectionHeader],
    added: &[(&str, &[u8])],
) -> Result<u32, PeError> {
    // The first new section goes after everything the stub maps, whatever
    // its own SizeOfImage says.
    let mapped_end = existing
        .iter()
        .map(|section| section.virtual_address as usize + section.memory_size() as usize)
        .fold(headers.size_of_image, usize::max);
    let mut next_address = align_up(mapped_end, headers.section_alignment)?;
    let mut initialized = 0u32;
    let first_new = existing.len();
    out.resize(align_up(out.len(), headers.file_alignment)?, 0);
    for (index, (name, data)) in added.iter().enumerate() {
        let raw_size = align_up(data.len(), headers.file_alignment)?;
        let raw_pointer = if data.is_empty() { 0 } else { out.len() };
        out.extend_from_slice(data);
        out.resize(out.len() + raw_size - data.len(), 0);

        let mut header = [0u8; SECTION_HEADER_SIZE];
        header[..name.len()].copy_from_slice(name.as_bytes());
        put_u32(&mut header, SECTION_VIRTUAL_SIZE, to_u32(data.len())?);
        put_u32(&mut header, SECTION_VIRTUAL_ADDRESS, to_u32(next_address)?);
        put_u32(&mut header, SECTION_RAW_SIZE, to_u32(raw_size)?);
        put_u32(&mut header, SECTION_RAW_POINTER, to_u32(raw_pointer)?);
        put_u32(&mut header, SECTION_CHARACTERISTICS, ADDED_CHARACTERISTICS);
        let at = headers.table + (first_new + index) * SECTION_HEADER_SIZE;
        out[at..at + SECTION_HEADER_SIZE].copy_from_slice(&header);

        initialized = initialized.checked_add(to_u32(raw_size)?).ok_or(PeError::TooLarge)?;
        // An empty section still takes a unit of address space, so no two
        // sections start at the same address.
        next_address = align_up(next_address + data.len().max(1), headers.section_alignment)?;
    }
    put_u32(out, headers.optional + OPTIONAL_SIZE_OF_IMAGE, to_u32(next_address)?);
    Ok(initialized)
}

/// `image`, an unsigned PE file, with the bytes of its section `name` in
/// the file replaced by `bytes`, which must be as many: nothing else moves,
/// and the checksum is made again as [`with_sections`] makes it. A startup
/// image's `.modules` is rewritten so when Rescue's archive is named anew
/// ([`crate::modules::with_hash`]).
///
/// # Errors
///
/// [`PeError::Signed`] when `image` has a certificate table, which the
/// change would break; [`PeError::Damaged`] when it has no such section or
/// the section's bytes in the file are not as many as `bytes`; and as
/// [`file_layout`].
pub fn with_section_bytes(image: &[u8], name: &str, bytes: &[u8]) -> Result<Vec<u8>, PeError> {
    let layout = file_layout(image)?;
    if layout.certificate_table != (0, 0) {
        return Err(PeError::Signed);
    }
    let headers = read_headers(image)?;
    let section = read_section_headers(image, &headers)
        .into_iter()
        .find(|section| section.name() == name.as_bytes())
        .ok_or(PeError::Damaged("the image has no section of that name"))?;
    // The section's bytes as `sections` gives them for the file: those
    // the loader copies, the rest of the raw data being padding.
    let start = section.raw_pointer as usize;
    let size = section.memory_size().min(section.raw_size) as usize;
    if size != bytes.len() {
        return Err(PeError::Damaged("the new bytes are not as many as the section's"));
    }
    let mut out = image.to_vec();
    out.get_mut(start..start + size)
        .ok_or(PeError::Damaged("a section's data lies outside the image"))?
        .copy_from_slice(bytes);
    put_u32(&mut out, layout.checksum, 0);
    let sum = checksum(&out)?;
    put_u32(&mut out, layout.checksum, sum);
    Ok(out)
}

/// The PE checksum of `image`, whose checksum field is 0: the 16-bit
/// one's-complement sum of its words plus its length, as `CheckSumMappedFile`
/// of Windows' `imagehlp` computes it. A last odd byte counts as a word with
/// a high byte of 0.
fn checksum(image: &[u8]) -> Result<u32, PeError> {
    let mut sum: u64 = image
        .chunks(2)
        .map(|pair| u64::from(pair[0]) | pair.get(1).map_or(0, |&high| u64::from(high) << 8))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    // At most 0xffff, by the loop above.
    (sum as u32).checked_add(to_u32(image.len())?).ok_or(PeError::TooLarge)
}

/// A tiny PE32+ file, as the stub is before `ob` adds its sections: one
/// `.text` section, and room in the headers for four more. For other
/// crates' tests of startup images (the `test-stub` feature); it runs
/// nothing.
#[cfg(any(test, feature = "test-stub"))]
#[must_use]
pub fn test_stub() -> Vec<u8> {
    let mut file = alloc::vec![0u8; 0x400 + 0x200];
    let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"MZ");
    put(0x3c, &0x40u32.to_le_bytes());
    put(0x40, b"PE\0\0");
    put(0x44, &0x8664u16.to_le_bytes());
    put(0x46, &1u16.to_le_bytes());
    put(0x54, &240u16.to_le_bytes());
    put(0x56, &0x22u16.to_le_bytes());
    let optional = 0x58;
    put(optional, &0x20bu16.to_le_bytes());
    put(optional + 32, &0x1000u32.to_le_bytes());
    put(optional + 36, &0x200u32.to_le_bytes());
    put(optional + 56, &0x2000u32.to_le_bytes());
    put(optional + 60, &0x400u32.to_le_bytes());
    put(optional + 68, &10u16.to_le_bytes());
    put(optional + 108, &16u32.to_le_bytes());
    let section = 0x40 + 4 + 20 + 240;
    put(section, b".text\0\0\0");
    put(section + 8, &0x100u32.to_le_bytes());
    put(section + 12, &0x1000u32.to_le_bytes());
    put(section + 16, &0x200u32.to_le_bytes());
    put(section + 20, &0x400u32.to_le_bytes());
    put(section + 36, &0x6000_0020u32.to_le_bytes());
    file
}

#[cfg(test)]
mod tests;
