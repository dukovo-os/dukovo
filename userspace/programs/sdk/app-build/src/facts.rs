// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a built program says of itself, read from its ELF file without
//! running it, so that a program for another computer is read too.
//!
//! DukUI's derives write records into the section [`SECTION`], which no run
//! loads: each command an app has and each model it stores. A call such as
//! `cx.notify` leaves no record, since no macro sees it, so what the code
//! uses is read from the names of the functions the program holds: DukUI's
//! `notify` calls a function that exists to be found there, and a program
//! that opens a socket holds Rust's function for it. A release build of
//! the project's own may strip those names; [`Facts::named`] then says so.
//!
//! A program is a file from outside, so every size and count is bounded.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::{Context, Error, Result};

/// The section the derives write their records into, one a line, its fields
/// between tabs.
pub const SECTION: &str = ".dukovo.facts";
/// The section of an ELF file that holds the names of its functions.
const NAMES: &str = ".strtab";

/// The most section headers read: the linker writes a few dozen.
const SECTIONS_MAX: u16 = 4096;
/// The biggest table of section names.
const SECTION_NAMES_MAX: u64 = 1 << 20;
/// The biggest section of records: a record takes some 50 bytes.
const FACTS_MAX: u64 = 1 << 20;
/// The biggest table of function names: a large app's takes some tens of
/// MiB.
const NAMES_MAX: u64 = 256 << 20;
/// The most records read.
const RECORDS_MAX: usize = 1 << 16;
/// The longest record: a command's name and its package's.
const RECORD_MAX: usize = 512;

/// The function DukUI's `notify` calls, so that its name is in a program
/// that posts notifications.
const NOTIFIES: &str = "dukovo_posts_notifications";
/// The function DukUI's `WebPage::open` calls, for the same reason.
const SHOWS_WEB_PAGES: &str = "dukovo_shows_web_pages";
/// Parts of the names of functions that connect to other computers: Rust's
/// own and tokio's sockets, and DukUI's note that it is about to.
const CONNECTS: &[&str] = &[
    "9TcpStream7connect",
    "9TcpStream15connect_timeout",
    "9UdpSocket7send_to",
    "9UdpSocket7connect",
    "5dukui8outbound8outbound",
];
/// Parts of the names of functions that accept connections.
const LISTENS: &[&str] = &["11TcpListener4bind"];

/// What the code does that a person is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Use {
    /// It posts notifications.
    Notifications,
    /// It connects to other computers.
    NetworkOutbound,
    /// It accepts connections.
    NetworkListen,
}

impl Use {
    /// The permission that allows it.
    #[must_use]
    pub const fn permission(self) -> &'static str {
        match self {
            Use::Notifications => "notifications",
            Use::NetworkOutbound => "network.outbound",
            Use::NetworkListen => "network.listen",
        }
    }

    /// What the code does, to end "the code ...".
    #[must_use]
    pub const fn says(self) -> &'static str {
        match self {
            Use::Notifications => "shows notifications",
            Use::NetworkOutbound => "connects to other computers",
            Use::NetworkListen => "accepts connections",
        }
    }
}

/// What a program says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The version of DukUI it was built with, when a derive said.
    pub dukui: Option<String>,
    /// Its commands: the package that declares each, and its ID.
    pub commands: BTreeSet<(String, String)>,
    /// How the code declares each part of what the app offers AI clients:
    /// a hash, by the package that declares it and the part, such as
    /// `commands note`. A DukUI older than these says none.
    pub offers: BTreeMap<(String, String), String>,
    /// What it stores: each model's name and the version of its form.
    pub stored: BTreeSet<(String, u32)>,
    /// What it does that needs a permission.
    pub uses: BTreeSet<Use>,
    /// Whether it shows web pages, for which the system starts it an engine.
    pub web_pages: bool,
    /// Whether it has the names of its functions, without which
    /// [`Facts::uses`] and [`Facts::web_pages`] cannot be seen.
    pub named: bool,
}

/// What the program at `path` says of itself. A file that is no ELF file,
/// such as a script, says nothing.
///
/// # Errors
///
/// If it cannot be read, or its headers are damaged.
pub fn read(path: &Path) -> Result<Facts> {
    let Some(mut elf) = Elf::open(path)? else { return Ok(Facts::default()) };
    let mut facts = Facts::default();
    if let Some(records) = elf.section(SECTION, FACTS_MAX)? {
        records_into(&mut facts, &records);
    }
    if let Some(names) = elf.section(NAMES, NAMES_MAX)? {
        facts.named = true;
        let has = |part: &str| names.windows(part.len()).any(|window| window == part.as_bytes());
        facts.web_pages = has(SHOWS_WEB_PAGES);
        if has(NOTIFIES) {
            facts.uses.insert(Use::Notifications);
        }
        if CONNECTS.iter().any(|part| has(part)) {
            facts.uses.insert(Use::NetworkOutbound);
        }
        if LISTENS.iter().any(|part| has(part)) {
            facts.uses.insert(Use::NetworkListen);
        }
    }
    Ok(facts)
}

/// The table of names of the functions of the program at `path`; none for
/// one that has been stripped of it, or is no ELF file.
///
/// # Errors
///
/// If it cannot be read, or its headers are damaged.
pub fn names(path: &Path) -> Result<Option<Vec<u8>>> {
    match Elf::open(path)? {
        Some(mut elf) => elf.section(NAMES, NAMES_MAX),
        None => Ok(None),
    }
}

/// Reads the records of the facts section. A record it does not know, or
/// that is damaged, says nothing: a newer DukUI may write kinds that this
/// reader does not have.
fn records_into(facts: &mut Facts, section: &[u8]) {
    for line in section.split(|&b| b == b'\n').take(RECORDS_MAX) {
        if line.len() > RECORD_MAX {
            continue;
        }
        let Ok(line) = std::str::from_utf8(line) else { continue };
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.iter().any(|field| field.chars().any(char::is_control)) {
            continue;
        }
        match fields[..] {
            ["dukui", version] => facts.dukui = Some(version.to_string()),
            ["command", package, id] => {
                facts.commands.insert((package.to_string(), id.to_string()));
            }
            ["offers", package, part, declared] => {
                facts.offers.insert((package.to_string(), part.to_string()), declared.to_string());
            }
            ["stored", name, version] => {
                if let Ok(version) = version.parse() {
                    facts.stored.insert((name.to_string(), version));
                }
            }
            _ => {}
        }
    }
}

/// An ELF64 little-endian file, read a section at a time.
struct Elf {
    file: File,
    /// The file as an error names it.
    shown: String,
    length: u64,
    /// The names of the sections, each up to a byte of 0.
    names: Vec<u8>,
    /// Of each section where its name begins in `names`, its offset in the
    /// file and its size.
    sections: Vec<(usize, u64, u64)>,
}

impl Elf {
    /// The file at `path`, or none when it is no 64-bit little-endian ELF
    /// file.
    fn open(path: &Path) -> Result<Option<Elf>> {
        let shown = path.display().to_string();
        let mut file = File::open(path).context(|| format!("reading {shown}"))?;
        let length = file.metadata().context(|| format!("reading {shown}"))?.len();
        let mut header = [0u8; 64];
        if length < 64 {
            return Ok(None);
        }
        file.read_exact(&mut header).context(|| format!("reading {shown}"))?;
        if !header.starts_with(b"\x7fELF\x02\x01") {
            return Ok(None);
        }
        let damaged = || Error::new(format!("{shown} is a damaged ELF file"));
        let table = u64_at(&header, 0x28);
        let entry = u16_at(&header, 0x3a);
        let count = u16_at(&header, 0x3c);
        let names_index = u16_at(&header, 0x3e);
        if count == 0 {
            let (names, sections) = (Vec::new(), Vec::new());
            return Ok(Some(Elf { file, shown, length, names, sections }));
        }
        if entry != 64 || count > SECTIONS_MAX || names_index >= count {
            return Err(damaged());
        }
        let size = usize::from(count) * 64;
        let headers = read_at(&mut file, length, table, size as u64).ok_or_else(damaged)?;
        let header_at = |index: u16| &headers[usize::from(index) * 64..][..64];
        let names = header_at(names_index);
        let (names_at, names_size) = (u64_at(names, 24), u64_at(names, 32));
        if names_size > SECTION_NAMES_MAX {
            return Err(damaged());
        }
        let names = read_at(&mut file, length, names_at, names_size).ok_or_else(damaged)?;
        let mut sections = Vec::with_capacity(usize::from(count));
        for index in 0..count {
            let header = header_at(index);
            let start = usize::try_from(u32_at(header, 0)).map_err(|_| damaged())?;
            if start >= names.len() {
                return Err(damaged());
            }
            // The name stays in the table: many headers may name one that is
            // as long as the table.
            sections.push((start, u64_at(header, 24), u64_at(header, 32)));
        }
        Ok(Some(Elf { file, shown, length, names, sections }))
    }

    /// The bytes of the section `name`, of at most `most` bytes.
    fn section(&mut self, name: &str, most: u64) -> Result<Option<Vec<u8>>> {
        let is_it = |start: usize| {
            let rest = self.names[start..].strip_prefix(name.as_bytes());
            rest.is_some_and(|rest| rest.first() == Some(&0))
        };
        let Some(&(_, at, size)) = self.sections.iter().find(|(start, _, _)| is_it(*start)) else {
            return Ok(None);
        };
        let damaged = |why: String| Error::new(format!("{}: its section {name} {why}", self.shown));
        if size > most {
            return Err(damaged(format!("is bigger than {most} bytes")));
        }
        read_at(&mut self.file, self.length, at, size)
            .map(Some)
            .ok_or_else(|| damaged("is not in the file".into()))
    }
}

/// `size` bytes of `file` from `at`, or none when it has not that many.
fn read_at(file: &mut File, length: u64, at: u64, size: u64) -> Option<Vec<u8>> {
    if at.checked_add(size)? > length {
        return None;
    }
    let mut bytes = vec![0; usize::try_from(size).ok()?];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut field = [0; 8];
    field.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(field)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An ELF file with the sections `sections`, each a name and its bytes.
    pub(crate) fn elf(sections: &[(&str, &[u8])]) -> Vec<u8> {
        let mut names = vec![0];
        let mut bytes = vec![0; 64];
        let mut headers = vec![[0u8; 64]];
        let add = |bytes: &mut Vec<u8>, names: &mut Vec<u8>, name: &str, data: &[u8]| {
            let mut header = [0; 64];
            header[..4].copy_from_slice(&u32::try_from(names.len()).unwrap().to_le_bytes());
            header[24..32].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
            header[32..40].copy_from_slice(&(data.len() as u64).to_le_bytes());
            names.extend_from_slice(name.as_bytes());
            names.push(0);
            bytes.extend_from_slice(data);
            header
        };
        for (name, data) in sections {
            headers.push(add(&mut bytes, &mut names, name, data));
        }
        let mut header = add(&mut bytes, &mut names, ".shstrtab", &[]);
        header[24..32].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        header[32..40].copy_from_slice(&(names.len() as u64).to_le_bytes());
        headers.push(header);
        bytes.extend_from_slice(&names);
        let table = bytes.len() as u64;
        bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
        bytes[0x28..0x30].copy_from_slice(&table.to_le_bytes());
        bytes[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
        let count = u16::try_from(headers.len()).unwrap();
        bytes[0x3c..0x3e].copy_from_slice(&count.to_le_bytes());
        bytes[0x3e..0x40].copy_from_slice(&(count - 1).to_le_bytes());
        headers.iter().for_each(|header| bytes.extend_from_slice(header));
        bytes
    }

    fn read_bytes(name: &str, bytes: &[u8]) -> Result<Facts> {
        let path = std::env::temp_dir().join(format!("facts-{name}-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let facts = read(&path);
        let _ = std::fs::remove_file(&path);
        facts
    }

    #[test]
    fn records_and_names_say_what_the_app_is_and_does() {
        let records = b"dukui\t1.0.0\ncommand\tnotes\tnote.new\nstored\tprefs\t2\n\
                        offers\tnotes\tcommands note\t0f\nunknown\tx\nbad\x01\n";
        let names = b"\0_RNvNtCs1_5dukui12notification26dukovo_posts_notifications\0\
                      _RNvNtCs1_3std3net3tcpNtB5_9TcpStream7connect\0";
        let facts = read_bytes("records", &elf(&[(SECTION, records), (NAMES, names)])).unwrap();
        assert_eq!(facts.dukui.as_deref(), Some("1.0.0"));
        assert_eq!(facts.commands, [("notes".into(), "note.new".into())].into());
        assert_eq!(facts.stored, [("prefs".into(), 2)].into());
        let part = ("notes".into(), "commands note".into());
        assert_eq!(facts.offers, [(part, "0f".into())].into());
        assert_eq!(facts.uses, [Use::Notifications, Use::NetworkOutbound].into());
        assert!(facts.named && !facts.web_pages);
    }

    #[test]
    fn a_program_that_listens_is_seen_to_and_one_without_names_is_said_to_be_stripped() {
        let names = b"\0_RNvCs1_3std3net3tcpNtB5_11TcpListener4bind\0\
                      _RNvNtNtCs1_5dukui3web4page22dukovo_shows_web_pages\0";
        let facts = read_bytes("listen", &elf(&[(NAMES, names)])).unwrap();
        assert_eq!(facts.uses, [Use::NetworkListen].into());
        assert!(facts.web_pages);
        let facts = read_bytes("stripped", &elf(&[])).unwrap();
        assert!(!facts.named && facts.uses.is_empty());
        assert_eq!(read_bytes("script", b"#!/bin/sh\necho\n").unwrap(), Facts::default());
    }

    #[test]
    fn a_damaged_file_is_refused_and_never_read_past_its_end() {
        let good = elf(&[(SECTION, b"dukui\t1\n")]);
        for cut in [70, good.len() - 1, good.len() - 70] {
            assert!(read_bytes("cut", &good[..cut]).is_err(), "{cut}");
        }
        let mut wild = good.clone();
        wild[0x3c..0x3e].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(read_bytes("wild", &wild).is_err());
    }

    #[test]
    fn a_forged_size_place_or_name_of_a_section_is_an_error_that_names_the_file() {
        let good = elf(&[(SECTION, b"dukui\t1\n")]);
        let table = usize::try_from(u64_at(&good, 0x28)).unwrap();
        // The first header is that of no section, and the second the facts'.
        for (field, value) in [
            (24, u64::MAX),
            (24, good.len() as u64),
            (32, u64::MAX),
            (32, FACTS_MAX + 1),
            (32, good.len() as u64),
        ] {
            let mut forged = good.clone();
            forged[table + 64 + field..][..8].copy_from_slice(&value.to_le_bytes());
            let error = read_bytes("forged", &forged).unwrap_err();
            assert!(error.message.contains("facts-forged"), "{field} {value}: {error}");
        }
        let mut forged = good.clone();
        forged[table + 64..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_bytes("forged", &forged).is_err());
        // The last name has no end: it is none that is looked for.
        let mut endless = good;
        endless[table - 1] = b'x';
        assert!(read_bytes("endless", &endless).is_ok());
    }
}
