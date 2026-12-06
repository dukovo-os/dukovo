// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shared object for x86-64 as the dynamic linker loads it, which `ob
//! wheels` checks each compiled file of a wheel by (ADR 0915): read from
//! the program headers and the dynamic segment alone. The loader never
//! reads the section headers, so a file may leave them out (`llvm-objcopy
//! --strip-sections`) or make them say what it likes, and nothing here
//! reads them either.
//!
//! Each table that the dynamic segment names is found by its address, in
//! the bytes of the loadable segment that holds it, as the loader finds it
//! once the file is mapped. Reading fails, rather than leave something
//! unseen, when a table is not wholly in the bytes of one loadable
//! segment, when two loadable segments overlap, when a string runs past
//! the string table or holds a control character, when a table the loader
//! takes one of is named twice, when the symbol table has no hash table to
//! give its length or two that disagree, or when a relocation names a
//! symbol past that length.

use std::collections::BTreeMap;

/// What the header says of the file.
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EV_CURRENT: u8 = 1;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;
/// The program header count that says the real count is in a section
/// header.
const PN_XNUM: u16 = 0xffff;
const HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: u16 = 56;

/// Program header types and flags.
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PF_X: u32 = 1;
const PF_W: u32 = 2;

/// Dynamic tags.
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_PLTRELSZ: u64 = 2;
const DT_HASH: u64 = 4;
const DT_STRTAB: u64 = 5;
const DT_SYMTAB: u64 = 6;
const DT_RELA: u64 = 7;
const DT_RELASZ: u64 = 8;
const DT_RELAENT: u64 = 9;
const DT_STRSZ: u64 = 10;
const DT_SYMENT: u64 = 11;
const DT_RPATH: u64 = 15;
const DT_REL: u64 = 17;
const DT_RELSZ: u64 = 18;
const DT_RELENT: u64 = 19;
const DT_PLTREL: u64 = 20;
const DT_TEXTREL: u64 = 22;
const DT_JMPREL: u64 = 23;
const DT_RUNPATH: u64 = 29;
const DT_FLAGS: u64 = 30;
const DT_GNU_HASH: u64 = 0x6fff_fef5;
const DT_FLAGS_1: u64 = 0x6fff_fffb;
const DF_TEXTREL: u64 = 4;
const DF_1_PIE: u64 = 0x0800_0000;

/// The tags of the tables the loader takes one of, with their names.
const ONCE: &[(u64, &str)] = &[
    (DT_PLTRELSZ, "DT_PLTRELSZ"),
    (DT_HASH, "DT_HASH"),
    (DT_STRTAB, "DT_STRTAB"),
    (DT_SYMTAB, "DT_SYMTAB"),
    (DT_RELA, "DT_RELA"),
    (DT_RELASZ, "DT_RELASZ"),
    (DT_RELAENT, "DT_RELAENT"),
    (DT_STRSZ, "DT_STRSZ"),
    (DT_SYMENT, "DT_SYMENT"),
    (DT_REL, "DT_REL"),
    (DT_RELSZ, "DT_RELSZ"),
    (DT_RELENT, "DT_RELENT"),
    (DT_PLTREL, "DT_PLTREL"),
    (DT_JMPREL, "DT_JMPREL"),
    (DT_GNU_HASH, "DT_GNU_HASH"),
];

/// The sizes of a symbol and of the two kinds of relocation, in ELF64.
const SYMBOL_SIZE: u64 = 24;
const RELA_SIZE: u64 = 24;
const REL_SIZE: u64 = 16;

/// A symbol's binding (`st_info`'s high four bits) and visibility
/// (`st_other`'s low two).
pub const STB_GLOBAL: u8 = 1;
pub const STB_WEAK: u8 = 2;
pub const STB_GNU_UNIQUE: u8 = 10;
pub const STV_DEFAULT: u8 = 0;
pub const STV_PROTECTED: u8 = 3;

/// What the dynamic linker reads of a shared object.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Whether it is a program rather than a library: it names an
    /// interpreter (`PT_INTERP`) or says it is a position-independent
    /// executable (`DF_1_PIE`).
    pub program: bool,
    /// Whether it has a dynamic segment, without which the loader links
    /// nothing to it.
    pub dynamic: bool,
    /// The libraries it needs (`DT_NEEDED`), in its order.
    pub needed: Vec<String>,
    /// The folders of its `DT_RPATH` and `DT_RUNPATH` entries, each as
    /// written, in its order.
    pub run_path: Vec<String>,
    /// Its dynamic symbols, but the first, which stands for none.
    pub symbols: Vec<Symbol>,
    /// Whether it asks for an executable stack, or says nothing of its
    /// stack (no `PT_GNU_STACK`), which gets one on some systems.
    pub exec_stack: bool,
    /// Whether a loadable segment is both writable and executable.
    pub wx_segment: bool,
    /// Whether the loader must write into its code (`DT_TEXTREL`, or
    /// `DF_TEXTREL` in `DT_FLAGS`).
    pub textrel: bool,
}

/// One dynamic symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// Its name as the string table has it. A version, if it has one, is
    /// in the version tables, not in the name.
    pub name: String,
    /// `STB_*`.
    pub binding: u8,
    /// `STV_*`.
    pub visibility: u8,
    /// Whether it is defined here: its section index is not `SHN_UNDEF`.
    pub defined: bool,
}

impl Symbol {
    /// Whether the loader must find it in another file: it is undefined,
    /// and not weak. Every other binding counts, those that no linker
    /// writes too.
    pub fn needed(&self) -> bool {
        !self.defined && self.binding != STB_WEAK
    }

    /// Whether other files may link to it: it is defined, global, weak or
    /// unique, and of default or protected visibility.
    pub fn exported(&self) -> bool {
        self.defined
            && matches!(self.binding, STB_GLOBAL | STB_WEAK | STB_GNU_UNIQUE)
            && matches!(self.visibility, STV_DEFAULT | STV_PROTECTED)
    }
}

/// One program header.
#[derive(Clone, Copy)]
struct Segment {
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
}

fn bytes_at<const N: usize>(bytes: &[u8], at: u64) -> Option<[u8; N]> {
    let at = usize::try_from(at).ok()?;
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(bytes: &[u8], at: u64) -> Option<u16> {
    bytes_at(bytes, at).map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], at: u64) -> Option<u32> {
    bytes_at(bytes, at).map(u32::from_le_bytes)
}

fn u64_at(bytes: &[u8], at: u64) -> Option<u64> {
    bytes_at(bytes, at).map(u64::from_le_bytes)
}

/// The file's loadable segments, which no two of overlap, and what the
/// loader finds at an address in them.
struct Image<'a> {
    bytes: &'a [u8],
    loads: Vec<Segment>,
}

impl<'a> Image<'a> {
    /// The file offset of the `len` bytes the loader maps at `addr`,
    /// which the bytes in the file of one loadable segment must hold.
    fn offset(&self, addr: u64, len: u64, what: &str) -> Result<u64, String> {
        let end = addr.checked_add(len);
        end.and_then(|end| {
            self.loads.iter().find(|load| load.vaddr <= addr && end <= load.vaddr + load.filesz)
        })
        .map(|load| load.offset + (addr - load.vaddr))
        .ok_or_else(|| {
            format!(
                "its {what} ({len} bytes at {addr:#x}) is not in the bytes of a loadable segment"
            )
        })
    }

    /// The `len` bytes the loader maps at `addr`.
    fn at(&self, addr: u64, len: u64, what: &str) -> Result<&'a [u8], String> {
        let start = self.offset(addr, len, what)?;
        // In the file, as each segment's bytes were checked to be.
        let (start, len) = (usize::try_from(start), usize::try_from(len));
        match (start, len) {
            (Ok(start), Ok(len)) => self.bytes.get(start..start + len),
            _ => None,
        }
        .ok_or_else(|| format!("its {what} at {addr:#x} is past the end of the file"))
    }

    fn u32(&self, addr: u64, what: &str) -> Result<u32, String> {
        let bytes = self.at(addr, 4, what)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// The program headers of the file whose ELF header is `bytes`' start.
fn segments(bytes: &[u8]) -> Result<Vec<Segment>, String> {
    let cut = || "its program headers run past the end of the file".to_string();
    let phoff = u64_at(bytes, 0x20).ok_or_else(cut)?;
    let phentsize = u16_at(bytes, 0x36).ok_or_else(cut)?;
    let phnum = u16_at(bytes, 0x38).ok_or_else(cut)?;
    if phnum == PN_XNUM {
        return Err("it counts its program headers in a section header".into());
    }
    if phnum > 0 && phentsize != PROGRAM_HEADER_SIZE {
        return Err(format!("its program headers are {phentsize} bytes, not 56"));
    }
    let mut segments = Vec::with_capacity(usize::from(phnum));
    for index in 0..u64::from(phnum) {
        let at = phoff.checked_add(index * u64::from(PROGRAM_HEADER_SIZE)).ok_or_else(cut)?;
        let field = |offset: u64| u64_at(bytes, at.saturating_add(offset)).ok_or_else(cut);
        segments.push(Segment {
            kind: u32_at(bytes, at).ok_or_else(cut)?,
            flags: u32_at(bytes, at.saturating_add(4)).ok_or_else(cut)?,
            offset: field(8)?,
            vaddr: field(16)?,
            filesz: field(32)?,
            memsz: field(40)?,
        });
    }
    Ok(segments)
}

/// The loadable segments of `segments`, each checked to have its bytes
/// in the file and to overlap no other in memory.
fn loads(bytes: &[u8], segments: &[Segment]) -> Result<Vec<Segment>, String> {
    let mut loads: Vec<Segment> = segments.iter().filter(|s| s.kind == PT_LOAD).copied().collect();
    for load in &loads {
        let in_file =
            load.offset.checked_add(load.filesz).is_some_and(|end| end <= bytes.len() as u64);
        if load.filesz > load.memsz || !in_file || load.vaddr.checked_add(load.memsz).is_none() {
            return Err(format!(
                "its loadable segment at {:#x} is not wholly in the file",
                load.vaddr
            ));
        }
    }
    loads.sort_by_key(|load| load.vaddr);
    for pair in loads.windows(2) {
        if pair[0].memsz > 0 && pair[0].vaddr + pair[0].memsz > pair[1].vaddr {
            return Err(format!(
                "its loadable segments at {:#x} and {:#x} overlap",
                pair[0].vaddr, pair[1].vaddr
            ));
        }
    }
    Ok(loads)
}

/// The number of entries of the symbol table, which the hash tables give:
/// `DT_HASH`'s count of chains, or the end of `DT_GNU_HASH`'s last chain.
fn symbol_count(image: &Image<'_>, hash: Option<u64>, gnu: Option<u64>) -> Result<u64, String> {
    let from_hash = hash
        .map(|addr| -> Result<u64, String> {
            let buckets = u64::from(image.u32(addr, "hash table")?);
            let chains = u64::from(image.u32(addr.saturating_add(4), "hash table")?);
            // The whole table, which the loader looks names up in.
            image.at(addr, 8 + 4 * (buckets + chains), "hash table")?;
            Ok(chains)
        })
        .transpose()?;
    let from_gnu = gnu.map(|addr| gnu_symbol_count(image, addr)).transpose()?;
    match (from_hash, from_gnu) {
        (Some(one), Some(other)) if one != other => {
            Err(format!("its hash tables count {one} and {other} symbols"))
        }
        (Some(count), _) | (None, Some(count)) => Ok(count),
        (None, None) => Err("it has a symbol table and no hash table to give its length".into()),
    }
}

/// The number of symbols `DT_GNU_HASH` at `addr` covers: those before the
/// first it hashes, and those to the end of the chain of the last bucket.
fn gnu_symbol_count(image: &Image<'_>, addr: u64) -> Result<u64, String> {
    const WHAT: &str = "GNU hash table";
    let buckets = u64::from(image.u32(addr, WHAT)?);
    let first = u64::from(image.u32(addr.saturating_add(4), WHAT)?);
    let bloom = u64::from(image.u32(addr.saturating_add(8), WHAT)?);
    // Addresses past the end of memory are in no segment, and refused.
    let buckets_at = addr.saturating_add(16 + 8 * bloom);
    let chains_at = buckets_at.saturating_add(4 * buckets);
    let mut last = None;
    for bucket in image.at(buckets_at, 4 * buckets, WHAT)?.as_chunks::<4>().0 {
        let index = u64::from(u32::from_le_bytes(*bucket));
        if index == 0 {
            continue;
        }
        if index < first {
            return Err(format!("its GNU hash table has a bucket at {index}, before {first}"));
        }
        last = last.max(Some(index));
    }
    let Some(mut index) = last else {
        return Ok(first);
    };
    // A chain's last hash has its low bit set; reading stops at the end
    // of the segment, if no hash does.
    while image.u32(chains_at.saturating_add(4 * (index - first)), WHAT)? & 1 == 0 {
        index += 1;
    }
    Ok(index + 1)
}

/// The entries of the dynamic segment `dynamic`, up to the `DT_NULL` that
/// ends them, read where the loader reads them: where the segment is
/// mapped, which must be where the file says it is.
fn dynamic_entries(image: &Image<'_>, dynamic: &Segment) -> Result<Vec<(u64, u64)>, String> {
    let at = image.offset(dynamic.vaddr, dynamic.filesz, "dynamic segment")?;
    if at != dynamic.offset {
        return Err(format!(
            "its dynamic segment is at {:#x} in the file, and is mapped from {at:#x}",
            dynamic.offset
        ));
    }
    let table = image.at(dynamic.vaddr, dynamic.filesz, "dynamic segment")?;
    let mut entries = Vec::new();
    for entry in table.as_chunks::<16>().0 {
        let tag = u64_at(entry, 0).unwrap_or_default();
        if tag == DT_NULL {
            return Ok(entries);
        }
        entries.push((tag, u64_at(entry, 8).unwrap_or_default()));
    }
    Err("its dynamic segment has no DT_NULL to end it".into())
}

/// Fails if a relocation, in any of the tables that `once` holds the
/// addresses of, refers to a symbol past the `count` of the symbol table.
fn check_relocations(
    image: &Image<'_>,
    once: &BTreeMap<u64, u64>,
    count: u64,
) -> Result<(), String> {
    let mut tables = vec![(DT_RELA, DT_RELASZ, Some(DT_RELAENT), RELA_SIZE, "DT_RELA")];
    tables.push((DT_REL, DT_RELSZ, Some(DT_RELENT), REL_SIZE, "DT_REL"));
    if once.contains_key(&DT_JMPREL) {
        let size = match once.get(&DT_PLTREL) {
            Some(&DT_RELA) => RELA_SIZE,
            Some(&DT_REL) => REL_SIZE,
            _ => return Err("its DT_PLTREL says neither DT_RELA nor DT_REL".into()),
        };
        tables.push((DT_JMPREL, DT_PLTRELSZ, None, size, "DT_JMPREL"));
    }
    for (tag, size_tag, entry_tag, entry, name) in tables {
        let Some(&addr) = once.get(&tag) else {
            continue;
        };
        let size = once.get(&size_tag).copied().ok_or_else(|| format!("its {name} has no size"))?;
        if let Some(said) = entry_tag.and_then(|tag| once.get(&tag))
            && *said != entry
        {
            return Err(format!("its {name} entries are {said} bytes, not {entry}"));
        }
        if size % entry != 0 {
            return Err(format!("its {name} ends inside a relocation"));
        }
        let relocations = image.at(addr, size, "relocations")?;
        for at in (0..size).step_by(entry as usize) {
            // r_info, after r_offset: the symbol in its high half.
            let symbol = u64_at(relocations, at + 8).unwrap_or_default() >> 32;
            if symbol != 0 && symbol >= count {
                return Err(format!(
                    "a relocation of its {name} names symbol {symbol}, past the {count} of its \
                     symbol table"
                ));
            }
        }
    }
    Ok(())
}

/// What the dynamic linker reads of the shared object `bytes`.
///
/// # Errors
///
/// If it is not a 64-bit little-endian shared object for x86-64, or any
/// of what the module's documentation lists.
pub fn read(bytes: &[u8]) -> Result<Loaded, String> {
    let header = bytes.get(..HEADER_SIZE).ok_or("it is too short for an ELF header")?;
    if !header.starts_with(b"\x7fELF") {
        return Err("it is not an ELF file".into());
    }
    if header[4] != ELFCLASS64 || header[5] != ELFDATA2LSB || header[6] != EV_CURRENT {
        return Err("it is not a 64-bit little-endian ELF file".into());
    }
    let kind = u16::from_le_bytes([header[0x10], header[0x11]]);
    let machine = u16::from_le_bytes([header[0x12], header[0x13]]);
    if machine != EM_X86_64 {
        return Err(format!("it is for machine {machine}, not x86-64 ({EM_X86_64})"));
    }
    if kind != ET_DYN {
        return Err(format!("its type is {kind}, not a shared object ({ET_DYN})"));
    }
    let segments = segments(bytes)?;
    let image = Image { bytes, loads: loads(bytes, &segments)? };
    let stacks: Vec<&Segment> = segments.iter().filter(|s| s.kind == PT_GNU_STACK).collect();
    let mut loaded = Loaded {
        program: segments.iter().any(|s| s.kind == PT_INTERP),
        exec_stack: stacks.is_empty() || stacks.iter().any(|s| s.flags & PF_X != 0),
        wx_segment: image.loads.iter().any(|s| s.flags & (PF_W | PF_X) == PF_W | PF_X),
        ..Loaded::default()
    };
    let mut dynamics = segments.iter().filter(|s| s.kind == PT_DYNAMIC);
    let Some(dynamic) = dynamics.next() else {
        return Ok(loaded);
    };
    if dynamics.next().is_some() {
        return Err("it has two dynamic segments".into());
    }
    loaded.dynamic = true;
    let entries = dynamic_entries(&image, dynamic)?;
    let mut once = BTreeMap::new();
    for &(tag, value) in &entries {
        if let Some((_, name)) = ONCE.iter().find(|(once, _)| *once == tag)
            && once.insert(tag, value).is_some()
        {
            return Err(format!("its dynamic segment names {name} twice"));
        }
        match tag {
            DT_TEXTREL => loaded.textrel = true,
            DT_FLAGS => loaded.textrel |= value & DF_TEXTREL != 0,
            DT_FLAGS_1 => loaded.program |= value & DF_1_PIE != 0,
            _ => {}
        }
    }
    let strings = match (once.get(&DT_STRTAB), once.get(&DT_STRSZ)) {
        (Some(&addr), Some(&size)) => image.at(addr, size, "string table")?,
        (None, None) => &[],
        _ => return Err("it has one of DT_STRTAB and DT_STRSZ without the other".into()),
    };
    let string = |offset: u64| -> Result<String, String> {
        let tail = usize::try_from(offset).ok().and_then(|at| strings.get(at..));
        let tail = tail.ok_or_else(|| {
            format!(
                "it names a string at {offset}, past its string table's {} bytes",
                strings.len()
            )
        })?;
        let end = tail.iter().position(|&b| b == 0).ok_or_else(|| {
            format!("its string at {offset} runs past the end of its string table")
        })?;
        let text = std::str::from_utf8(&tail[..end])
            .map_err(|_| format!("its string at {offset} is not UTF-8"))?;
        if text.chars().any(char::is_control) {
            return Err(format!("its string {text:?} holds a control character"));
        }
        Ok(text.to_string())
    };
    for &(tag, value) in &entries {
        match tag {
            DT_NEEDED => loaded.needed.push(string(value)?),
            DT_RPATH | DT_RUNPATH => {
                loaded.run_path.extend(string(value)?.split(':').map(str::to_string));
            }
            _ => {}
        }
    }
    let mut count = 0;
    if let Some(&addr) = once.get(&DT_SYMTAB) {
        if let Some(&size) = once.get(&DT_SYMENT)
            && size != SYMBOL_SIZE
        {
            return Err(format!("its symbols are {size} bytes, not {SYMBOL_SIZE}"));
        }
        count = symbol_count(&image, once.get(&DT_HASH).copied(), once.get(&DT_GNU_HASH).copied())?;
        let size = count.checked_mul(SYMBOL_SIZE).ok_or("its symbol table is too long")?;
        let table = image.at(addr, size, "symbol table")?;
        // The first entry stands for no symbol, and is never looked up.
        for entry in table.as_chunks::<24>().0.iter().skip(1) {
            let name = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
            let section = u16::from_le_bytes([entry[6], entry[7]]);
            loaded.symbols.push(Symbol {
                name: string(u64::from(name))?,
                binding: entry[4] >> 4,
                visibility: entry[5] & 3,
                defined: section != 0,
            });
        }
    }
    // Every symbol a relocation names must be one of those read.
    check_relocations(&image, &once, count)?;
    Ok(loaded)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// How a test file counts its symbols.
    #[derive(Clone, Copy, PartialEq)]
    pub enum Hash {
        None,
        Sysv,
        Gnu,
        Both,
    }

    /// A shared object for x86-64 with no section headers: one loadable
    /// segment holding the whole file at address 0, a dynamic segment and
    /// a stack header, made as each test says.
    pub struct Fixture {
        pub kind: u16,
        pub machine: u16,
        pub load_flags: u32,
        pub stack_flags: Option<u32>,
        pub interpreter: bool,
        pub hash: Hash,
        pub strings: Vec<u8>,
        pub symbols: Vec<[u8; 24]>,
        pub entries: Vec<(u64, u64)>,
        pub relocations: Vec<u64>,
    }

    impl Fixture {
        pub fn new() -> Fixture {
            Fixture {
                kind: ET_DYN,
                machine: EM_X86_64,
                load_flags: 4 | PF_W,
                stack_flags: Some(4 | PF_W),
                interpreter: false,
                hash: Hash::Sysv,
                strings: vec![0],
                symbols: vec![[0; 24]],
                entries: Vec::new(),
                relocations: Vec::new(),
            }
        }

        fn string(&mut self, text: &[u8]) -> u64 {
            let at = self.strings.len() as u64;
            self.strings.extend_from_slice(text);
            self.strings.push(0);
            at
        }

        pub fn needed(mut self, name: &[u8]) -> Fixture {
            let at = self.string(name);
            self.entries.push((DT_NEEDED, at));
            self
        }

        pub fn run_path(mut self, tag: u64, text: &[u8]) -> Fixture {
            let at = self.string(text);
            self.entries.push((tag, at));
            self
        }

        /// A symbol: its name, `st_info`, `st_other` and section index.
        pub fn symbol(mut self, name: &[u8], info: u8, other: u8, section: u16) -> Fixture {
            let at = self.string(name) as u32;
            let mut entry = [0u8; 24];
            entry[..4].copy_from_slice(&at.to_le_bytes());
            entry[4] = info;
            entry[5] = other;
            entry[6..8].copy_from_slice(&section.to_le_bytes());
            self.symbols.push(entry);
            self
        }

        pub fn undefined(self, name: &str) -> Fixture {
            self.symbol(name.as_bytes(), STB_GLOBAL << 4 | 2, STV_DEFAULT, 0)
        }

        pub fn defined(self, name: &str) -> Fixture {
            self.symbol(name.as_bytes(), STB_GLOBAL << 4 | 2, STV_DEFAULT, 9)
        }

        pub fn runpath(self, text: &[u8]) -> Fixture {
            self.run_path(DT_RUNPATH, text)
        }

        pub fn bytes(&self) -> Vec<u8> {
            let headers = 3 + usize::from(self.interpreter);
            let mut out = vec![0u8; HEADER_SIZE + 56 * headers];
            let mut entries = self.entries.clone();
            let strtab = out.len() as u64;
            out.extend_from_slice(&self.strings);
            entries.push((DT_STRTAB, strtab));
            entries.push((DT_STRSZ, self.strings.len() as u64));
            out.resize(out.len().next_multiple_of(8), 0);
            let symtab = out.len() as u64;
            for symbol in &self.symbols {
                out.extend_from_slice(symbol);
            }
            entries.push((DT_SYMTAB, symtab));
            let count = self.symbols.len() as u32;
            if matches!(self.hash, Hash::Sysv | Hash::Both) {
                entries.push((DT_HASH, out.len() as u64));
                for word in [1, count].into_iter().chain(std::iter::repeat_n(0, 1 + count as usize))
                {
                    out.extend_from_slice(&word.to_le_bytes());
                }
            }
            if matches!(self.hash, Hash::Gnu | Hash::Both) {
                out.resize(out.len().next_multiple_of(8), 0);
                entries.push((DT_GNU_HASH, out.len() as u64));
                // One bucket, the first hashed symbol 1, one word of bloom.
                for word in [1u32, 1, 1, 6, 0, 0, u32::from(count > 1)] {
                    out.extend_from_slice(&word.to_le_bytes());
                }
                for index in 1..count {
                    out.extend_from_slice(&u32::from(index + 1 == count).to_le_bytes());
                }
            }
            if !self.relocations.is_empty() {
                out.resize(out.len().next_multiple_of(8), 0);
                entries.push((DT_RELA, out.len() as u64));
                entries.push((DT_RELASZ, 24 * self.relocations.len() as u64));
                for info in &self.relocations {
                    out.extend_from_slice(&0u64.to_le_bytes());
                    out.extend_from_slice(&info.to_le_bytes());
                    out.extend_from_slice(&0u64.to_le_bytes());
                }
            }
            out.resize(out.len().next_multiple_of(8), 0);
            let dynamic = out.len() as u64;
            for (tag, value) in entries.iter().chain(&[(DT_NULL, 0)]) {
                out.extend_from_slice(&tag.to_le_bytes());
                out.extend_from_slice(&value.to_le_bytes());
            }
            let dynamic_size = out.len() as u64 - dynamic;
            let total = out.len() as u64;
            out[..4].copy_from_slice(b"\x7fELF");
            out[4..7].copy_from_slice(&[ELFCLASS64, ELFDATA2LSB, EV_CURRENT]);
            out[0x10..0x12].copy_from_slice(&self.kind.to_le_bytes());
            out[0x12..0x14].copy_from_slice(&self.machine.to_le_bytes());
            out[0x20..0x28].copy_from_slice(&(HEADER_SIZE as u64).to_le_bytes());
            out[0x34..0x36].copy_from_slice(&(HEADER_SIZE as u16).to_le_bytes());
            out[0x36..0x38].copy_from_slice(&PROGRAM_HEADER_SIZE.to_le_bytes());
            out[0x38..0x3a].copy_from_slice(&(headers as u16).to_le_bytes());
            let mut programs = vec![
                (PT_LOAD, self.load_flags, 0, total),
                (PT_DYNAMIC, 4 | PF_W, dynamic, dynamic_size),
                (PT_GNU_STACK, self.stack_flags.unwrap_or(0), 0, 0),
            ];
            if self.stack_flags.is_none() {
                // Another type of header in its place.
                programs[2].0 = 4;
            }
            if self.interpreter {
                programs.push((PT_INTERP, 4, 0, 1));
            }
            for (index, (kind, flags, at, size)) in programs.into_iter().enumerate() {
                let header = HEADER_SIZE + 56 * index;
                out[header..header + 4].copy_from_slice(&kind.to_le_bytes());
                out[header + 4..header + 8].copy_from_slice(&flags.to_le_bytes());
                for (field, value) in [(8, at), (16, at), (24, at), (32, size), (40, size)] {
                    out[header + field..header + field + 8].copy_from_slice(&value.to_le_bytes());
                }
            }
            out
        }

        pub fn read(&self) -> Result<Loaded, String> {
            read(&self.bytes())
        }
    }

    fn names(loaded: &Loaded, which: fn(&Symbol) -> bool) -> Vec<&str> {
        loaded.symbols.iter().filter(|s| which(s)).map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn a_library_without_section_headers_is_read_whole() {
        let file = Fixture::new()
            .needed(b"libc.so")
            .needed(b"libfoo.so.1")
            .run_path(DT_RUNPATH, b"$ORIGIN/../m.libs:/usr/lib")
            .undefined("strlen")
            .undefined("PyModule_Create2")
            .symbol(b"__gmon_start__", STB_WEAK << 4, STV_DEFAULT, 0)
            .symbol(b"PyInit__x", STB_GLOBAL << 4 | 2, STV_DEFAULT, 9)
            .symbol(b"weakly", STB_WEAK << 4 | 2, STV_DEFAULT, 9)
            .symbol(b"hidden", STB_GLOBAL << 4 | 2, 2, 9);
        let loaded = file.read().unwrap();
        assert_eq!(loaded.needed, ["libc.so", "libfoo.so.1"]);
        assert_eq!(loaded.run_path, ["$ORIGIN/../m.libs", "/usr/lib"]);
        assert_eq!(names(&loaded, Symbol::needed), ["strlen", "PyModule_Create2"]);
        assert_eq!(names(&loaded, Symbol::exported), ["PyInit__x", "weakly"]);
        assert!(loaded.dynamic && !loaded.program);
        assert!(!loaded.exec_stack && !loaded.wx_segment && !loaded.textrel);
        // Its bytes name no section header at all.
        let bytes = file.bytes();
        assert_eq!(u64_at(&bytes, 0x28), Some(0));
        assert_eq!(u16_at(&bytes, 0x3c), Some(0));
    }

    #[test]
    fn each_hash_table_counts_the_symbols() {
        for hash in [Hash::Sysv, Hash::Gnu, Hash::Both] {
            let file = Fixture { hash, ..Fixture::new() }.undefined("a").undefined("b").symbol(
                b"c",
                STB_GLOBAL << 4,
                STV_DEFAULT,
                9,
            );
            let loaded = file.read().unwrap();
            assert_eq!(names(&loaded, Symbol::needed), ["a", "b"]);
            assert_eq!(names(&loaded, Symbol::exported), ["c"]);
        }
        // Without one the length of the table is not known, and the file
        // is not read.
        let err = Fixture { hash: Hash::None, ..Fixture::new() }.undefined("a").read().unwrap_err();
        assert!(err.contains("no hash table"), "{err}");
    }

    #[test]
    fn hash_tables_that_disagree_are_refused() {
        let file = Fixture { hash: Hash::Both, ..Fixture::new() }.undefined("a").undefined("b");
        let mut bytes = file.bytes();
        // DT_HASH's count of chains, the second word of the table.
        let hash = (HEADER_SIZE + 56 * 3 + file.strings.len()).next_multiple_of(8) + 24 * 3;
        assert_eq!(u32_at(&bytes, hash as u64 + 4), Some(3));
        bytes[hash + 4] = 2;
        let err = read(&bytes).unwrap_err();
        assert!(err.contains("count 2 and 3 symbols"), "{err}");
    }

    #[test]
    fn a_symbol_with_other_bits_set_in_st_other_is_still_undefined() {
        // readelf prints such a symbol as `DEFAULT [<other: 0x10>] UND x`,
        // which moved its columns.
        let loaded = Fixture::new().symbol(b"hidden_use", STB_GLOBAL << 4, 0x10, 0).read().unwrap();
        assert_eq!(names(&loaded, Symbol::needed), ["hidden_use"]);
    }

    #[test]
    fn a_binding_no_linker_writes_is_undefined_unless_weak() {
        let loaded = Fixture::new()
            .symbol(b"three", 3 << 4, STV_DEFAULT, 0)
            .symbol(b"local", 0, STV_DEFAULT, 0)
            .symbol(b"unique", STB_GNU_UNIQUE << 4, STV_DEFAULT, 0)
            .symbol(b"weak", STB_WEAK << 4, STV_DEFAULT, 0)
            .read()
            .unwrap();
        assert_eq!(names(&loaded, Symbol::needed), ["three", "local", "unique"]);
    }

    #[test]
    fn a_name_is_what_the_string_table_holds() {
        // No version is cut from a name, and nothing else is either.
        let loaded =
            Fixture::new().needed(b"libc.so]").undefined("strlen@GLIBC_2.2.5").read().unwrap();
        assert_eq!(loaded.needed, ["libc.so]"]);
        assert_eq!(names(&loaded, Symbol::needed), ["strlen@GLIBC_2.2.5"]);
    }

    #[test]
    fn a_string_with_a_control_character_is_refused() {
        for file in [
            Fixture::new().run_path(DT_RUNPATH, b"$ORIGIN/../m.libs\n\nDynamic section:"),
            Fixture::new().run_path(DT_RPATH, b"/usr/lib\r"),
            Fixture::new().needed(b"libc.so\n  0x1 (NEEDED) [libz.so.1]"),
            Fixture::new().undefined("str\x1blen"),
            Fixture::new().undefined("str\u{85}len"),
        ] {
            let err = file.read().unwrap_err();
            assert!(err.contains("control character"), "{err}");
        }
        let err = Fixture::new().needed(b"libc.so\xff").read().unwrap_err();
        assert!(err.contains("not UTF-8"), "{err}");
    }

    #[test]
    fn a_string_past_the_string_table_is_refused() {
        let mut file = Fixture::new().needed(b"libc.so");
        file.entries.push((DT_NEEDED, 1 << 20));
        let err = file.read().unwrap_err();
        assert!(err.contains("past its string table"), "{err}");
        // DT_STRSZ cuts the last string, `libc.so`, short of its end.
        let mut bytes = Fixture::new().needed(b"libc.so").bytes();
        let strsz = find_entry(&bytes, DT_STRSZ);
        bytes[strsz..strsz + 8].copy_from_slice(&5u64.to_le_bytes());
        let err = read(&bytes).unwrap_err();
        assert!(err.contains("runs past the end of its string table"), "{err}");
    }

    #[test]
    fn a_table_named_twice_is_refused() {
        // The loader takes one; which one is the loader's choice.
        for tag in [DT_STRSZ, DT_SYMTAB, DT_HASH] {
            let mut file = Fixture::new().needed(b"libc.so");
            file.entries.push((tag, 0));
            let err = file.read().unwrap_err();
            assert!(err.contains("twice"), "{err}");
        }
    }

    /// The offset of the value of the dynamic entry `tag` in `bytes`.
    fn find_entry(bytes: &[u8], tag: u64) -> usize {
        let dynamic = u64_at(bytes, HEADER_SIZE as u64 + 56 + 8).unwrap() as usize;
        (dynamic..bytes.len())
            .step_by(16)
            .find(|&at| u64_at(bytes, at as u64) == Some(tag))
            .map(|at| at + 8)
            .unwrap()
    }

    #[test]
    fn a_table_outside_the_file_is_refused() {
        let file = Fixture::new().undefined("strlen");
        for (tag, what) in
            [(DT_SYMTAB, "symbol table"), (DT_STRTAB, "string table"), (DT_HASH, "hash table")]
        {
            let mut bytes = file.bytes();
            let at = find_entry(&bytes, tag);
            let end = bytes.len() as u64;
            bytes[at..at + 8].copy_from_slice(&(end - 4).to_le_bytes());
            let err = read(&bytes).unwrap_err();
            assert!(err.contains(what) && err.contains("not in the bytes"), "{err}");
        }
        // The loadable segment says it has more bytes than the file.
        let mut bytes = file.bytes();
        let filesz = HEADER_SIZE + 32;
        bytes[filesz..filesz + 8].copy_from_slice(&(1u64 << 40).to_le_bytes());
        assert!(read(&bytes).unwrap_err().contains("not wholly in the file"));
        // Its program headers past the end.
        let mut bytes = file.bytes();
        let end = bytes.len() as u64;
        bytes[0x20..0x28].copy_from_slice(&end.to_le_bytes());
        assert!(read(&bytes).unwrap_err().contains("program headers"));
    }

    #[test]
    fn a_dynamic_segment_mapped_from_elsewhere_is_refused() {
        let mut bytes = Fixture::new().needed(b"libc.so").bytes();
        // PT_DYNAMIC's offset no longer matches its address.
        let offset = HEADER_SIZE + 56 + 8;
        let at = u64_at(&bytes, offset as u64).unwrap() - 8;
        bytes[offset..offset + 8].copy_from_slice(&at.to_le_bytes());
        assert!(read(&bytes).unwrap_err().contains("mapped from"));
    }

    #[test]
    fn a_relocation_past_the_symbols_counted_is_refused() {
        let mut file = Fixture::new().undefined("strlen");
        file.relocations = vec![1 << 32 | 6, 8];
        assert!(file.read().is_ok());
        file.relocations.push(2 << 32 | 6);
        let err = file.read().unwrap_err();
        assert!(err.contains("names symbol 2, past the 2"), "{err}");
    }

    #[test]
    fn the_stack_the_segments_text_relocations_and_programs_are_seen() {
        let loaded = Fixture { stack_flags: Some(4 | PF_W | PF_X), ..Fixture::new() };
        assert!(loaded.read().unwrap().exec_stack);
        // No stack header: some systems give the program an executable one.
        assert!(Fixture { stack_flags: None, ..Fixture::new() }.read().unwrap().exec_stack);
        let loaded = Fixture { load_flags: 4 | PF_W | PF_X, ..Fixture::new() };
        assert!(loaded.read().unwrap().wx_segment);
        let mut file = Fixture::new();
        file.entries.push((DT_TEXTREL, 0));
        assert!(file.read().unwrap().textrel);
        let mut file = Fixture::new();
        file.entries.push((DT_FLAGS, DF_TEXTREL));
        assert!(file.read().unwrap().textrel);
        assert!(Fixture { interpreter: true, ..Fixture::new() }.read().unwrap().program);
        let mut file = Fixture::new();
        file.entries.push((DT_FLAGS_1, DF_1_PIE));
        assert!(file.read().unwrap().program);
    }

    #[test]
    fn only_a_shared_object_for_x86_64_is_read() {
        let err = Fixture { machine: 183, ..Fixture::new() }.read().unwrap_err();
        assert!(err.contains("machine 183"), "{err}");
        let err = Fixture { kind: 2, ..Fixture::new() }.read().unwrap_err();
        assert!(err.contains("not a shared object"), "{err}");
        let mut bytes = Fixture::new().bytes();
        bytes[4] = 1;
        assert!(read(&bytes).unwrap_err().contains("64-bit"));
        assert!(read(b"#!/bin/sh\n").is_err());
        assert!(read(&bytes[..40]).is_err());
    }
}
