// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading ELF64 little-endian files: the kernel `ob` post-processes after
//! linking (its symbol table, `ksyms`, and its relocation table, `krelocs`),
//! and the libraries a bundle's programs ask the dynamic linker for
//! (`bundles`, ADR 0900). [`loaded`] reads a shared object as the dynamic
//! linker does, without its section headers, for the check of a wheel's
//! compiled files (ADR 0915).

pub mod loaded;

/// Section type of a symbol table.
pub const SHT_SYMTAB: u32 = 2;
/// Section type of a table of relocations with addends.
pub const SHT_RELA: u32 = 4;
/// Section flag: occupies memory when the program runs.
pub const SHF_ALLOC: u64 = 2;
/// Section flag: holds instructions.
pub const SHF_EXECINSTR: u64 = 4;
/// Program header type of a loadable segment.
const PT_LOAD: u32 = 1;
/// Dynamic tags: the end of the table, a library needed, the string table,
/// and the folders searched first, old and new.
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_RPATH: u64 = 15;
const DT_RUNPATH: u64 = 29;

/// One section header.
#[derive(Clone, Debug)]
pub struct Section {
    pub name: String,
    pub kind: u32,
    pub flags: u64,
    pub addr: u64,
    pub offset: u64,
    pub size: u64,
    pub link: u32,
    pub info: u32,
}

/// One loadable segment: where it is linked and where it is loaded.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub vaddr: u64,
    pub paddr: u64,
    pub memsz: u64,
}

/// What a file asks the dynamic linker for: the libraries it needs
/// (`DT_NEEDED`) and the folders searched for them first (`DT_RUNPATH`,
/// or `DT_RPATH` before it), each in the file's order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Dynamic {
    pub needed: Vec<String>,
    pub run_path: Vec<String>,
}

/// The parts of an ELF64 little-endian file `ob` reads.
pub struct Elf<'a> {
    pub bytes: &'a [u8],
    pub sections: Vec<Section>,
    pub segments: Vec<Segment>,
}

pub fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

pub fn c_string(bytes: &[u8], at: usize) -> Option<&str> {
    let tail = bytes.get(at..)?;
    let len = tail.iter().position(|&b| b == 0)?;
    std::str::from_utf8(&tail[..len]).ok()
}

impl<'a> Elf<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Elf<'a>> {
        if bytes.get(..4)? != b"\x7fELF" || bytes[4] != 2 || bytes[5] != 1 {
            return None;
        }
        let shoff = usize::try_from(read_u64(bytes, 0x28)?).ok()?;
        let shentsize = usize::from(read_u16(bytes, 0x3a)?);
        let shnum = usize::from(read_u16(bytes, 0x3c)?);
        let shstrndx = usize::from(read_u16(bytes, 0x3e)?);
        let header = |index: usize| -> Option<(u32, Section)> {
            let at = shoff + index * shentsize;
            let section = Section {
                name: String::new(),
                kind: read_u32(bytes, at + 4)?,
                flags: read_u64(bytes, at + 8)?,
                addr: read_u64(bytes, at + 16)?,
                offset: read_u64(bytes, at + 24)?,
                size: read_u64(bytes, at + 32)?,
                link: read_u32(bytes, at + 40)?,
                info: read_u32(bytes, at + 44)?,
            };
            Some((read_u32(bytes, at)?, section))
        };
        let (_, names) = header(shstrndx)?;
        let mut sections = Vec::with_capacity(shnum);
        for index in 0..shnum {
            let (name_offset, mut section) = header(index)?;
            section.name =
                c_string(bytes, usize::try_from(names.offset + u64::from(name_offset)).ok()?)?
                    .to_string();
            sections.push(section);
        }
        let phoff = usize::try_from(read_u64(bytes, 0x20)?).ok()?;
        let phentsize = usize::from(read_u16(bytes, 0x36)?);
        let phnum = usize::from(read_u16(bytes, 0x38)?);
        let mut segments = Vec::new();
        for index in 0..phnum {
            let at = phoff + index * phentsize;
            if read_u32(bytes, at)? == PT_LOAD {
                segments.push(Segment {
                    vaddr: read_u64(bytes, at + 16)?,
                    paddr: read_u64(bytes, at + 24)?,
                    memsz: read_u64(bytes, at + 40)?,
                });
            }
        }
        Some(Elf { bytes, sections, segments })
    }

    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name == name)
    }

    pub fn data(&self, section: &Section) -> Option<&'a [u8]> {
        let start = usize::try_from(section.offset).ok()?;
        self.bytes.get(start..start + usize::try_from(section.size).ok()?)
    }

    /// The load (physical) address of linked address `vaddr`.
    pub fn physical(&self, vaddr: u64) -> Option<u64> {
        self.segments
            .iter()
            .find(|s| (s.vaddr..s.vaddr + s.memsz).contains(&vaddr))
            .map(|s| s.paddr + (vaddr - s.vaddr))
    }

    /// The file offset holding linked address `vaddr`, if a section with
    /// contents in the file covers it.
    pub fn file_offset(&self, vaddr: u64) -> Option<usize> {
        let section = self.sections.iter().find(|s| {
            s.flags & SHF_ALLOC != 0 && s.kind != 8 && (s.addr..s.addr + s.size).contains(&vaddr)
        })?;
        usize::try_from(section.offset + (vaddr - section.addr)).ok()
    }

    /// Its `.dynamic` section's needs, none for a file without one (a
    /// static program); `None` if the section or its strings are not
    /// where it says. A file with both run paths is searched by
    /// `DT_RUNPATH` alone, as ld.so and glibc's do.
    pub fn dynamic(&self) -> Option<Dynamic> {
        let Some(section) = self.section(".dynamic") else {
            return Some(Dynamic::default());
        };
        let table = self.data(section)?;
        let mut entries = Vec::new();
        for entry in table.as_chunks::<16>().0 {
            let (tag, value) = (read_u64(entry, 0)?, read_u64(entry, 8)?);
            if tag == DT_NULL {
                break;
            }
            entries.push((tag, value));
        }
        let (_, strings) = entries.iter().find(|(tag, _)| *tag == DT_STRTAB)?;
        let strings = self.file_offset(*strings)?;
        let text = |value: u64| -> Option<String> {
            let at = strings.checked_add(usize::try_from(value).ok()?)?;
            Some(c_string(self.bytes, at)?.to_string())
        };
        let mut dynamic = Dynamic::default();
        let mut rpath = Vec::new();
        for &(tag, value) in &entries {
            match tag {
                DT_NEEDED => dynamic.needed.push(text(value)?),
                DT_RUNPATH => dynamic.run_path.extend(text(value)?.split(':').map(String::from)),
                DT_RPATH => rpath.extend(text(value)?.split(':').map(String::from)),
                _ => {}
            }
        }
        if dynamic.run_path.is_empty() {
            dynamic.run_path = rpath;
        }
        Some(dynamic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shared library with `.dynstr`, `.dynamic` and `.shstrtab`
    /// sections, its dynamic table holding `entries`, which name strings
    /// of `strings` by their offsets in it, and its `DT_STRTAB`.
    fn library(strings: &[u8], entries: &[(u64, u64)]) -> Vec<u8> {
        const BASE: u64 = 0x1000;
        let names = b"\0.dynstr\0.dynamic\0.shstrtab\0";
        let dynstr_at = 64;
        let dynamic_at = dynstr_at + strings.len();
        let mut table = Vec::new();
        for &(tag, value) in entries.iter().chain(&[(DT_STRTAB, BASE + 64), (DT_NULL, 0)]) {
            table.extend(tag.to_le_bytes());
            table.extend(value.to_le_bytes());
        }
        let names_at = dynamic_at + table.len();
        let headers_at = names_at + names.len();
        let mut bytes = vec![0u8; 64];
        bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
        bytes[0x28..0x30].copy_from_slice(&(headers_at as u64).to_le_bytes());
        bytes[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
        bytes[0x3c..0x3e].copy_from_slice(&4u16.to_le_bytes());
        bytes[0x3e..0x40].copy_from_slice(&3u16.to_le_bytes());
        bytes.extend(strings);
        bytes.extend(&table);
        bytes.extend(names);
        let sections: [(u32, u32, u64, usize, usize); 4] = [
            (0, 0, 0, 0, 0),
            (1, 3, SHF_ALLOC, dynstr_at, strings.len()),
            (9, 6, SHF_ALLOC, dynamic_at, table.len()),
            (18, 3, 0, names_at, names.len()),
        ];
        for (name, kind, flags, at, size) in sections {
            let mut header = [0u8; 64];
            header[..4].copy_from_slice(&name.to_le_bytes());
            header[4..8].copy_from_slice(&kind.to_le_bytes());
            header[8..16].copy_from_slice(&flags.to_le_bytes());
            let addr = if flags == 0 { 0 } else { BASE + at as u64 };
            header[16..24].copy_from_slice(&addr.to_le_bytes());
            header[24..32].copy_from_slice(&(at as u64).to_le_bytes());
            header[32..40].copy_from_slice(&(size as u64).to_le_bytes());
            bytes.extend(header);
        }
        bytes
    }

    #[test]
    fn a_library_names_what_it_needs_and_where_to_look() {
        let bytes = library(
            b"\0libc++.so.1\0libc.so\0$ORIGIN:$ORIGIN/..\0",
            &[(DT_NEEDED, 1), (DT_NEEDED, 13), (DT_RUNPATH, 21)],
        );
        let dynamic = Elf::parse(&bytes).and_then(|elf| elf.dynamic());
        assert_eq!(
            dynamic,
            Some(Dynamic {
                needed: vec!["libc++.so.1".into(), "libc.so".into()],
                run_path: vec!["$ORIGIN".into(), "$ORIGIN/..".into()],
            })
        );
    }

    #[test]
    fn the_old_run_path_counts_only_without_the_new_one() {
        let strings = b"\0libc.so\0/old\0$ORIGIN\0";
        let old = library(strings, &[(DT_NEEDED, 1), (DT_RPATH, 9)]);
        let both = library(strings, &[(DT_NEEDED, 1), (DT_RPATH, 9), (DT_RUNPATH, 14)]);
        let run_path =
            |bytes: &[u8]| Elf::parse(bytes).and_then(|elf| elf.dynamic()).map(|d| d.run_path);
        assert_eq!(run_path(&old), Some(vec!["/old".to_string()]));
        assert_eq!(run_path(&both), Some(vec!["$ORIGIN".to_string()]));
    }

    #[test]
    fn a_string_past_the_end_of_the_file_is_no_dynamic_table() {
        let bytes = library(b"\0libc.so\0", &[(DT_NEEDED, 4096)]);
        assert_eq!(Elf::parse(&bytes).and_then(|elf| elf.dynamic()), None);
    }
}
