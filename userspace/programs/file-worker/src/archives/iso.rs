// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ISO 9660 images of discs (ECMA-119), with Rock Ridge's names, modes and
//! links (IEEE P1282) or Joliet's names.
//!
//! All folders are read when the image is opened. Folders that lead into one
//! another are cut off: each place on the disc is read once.

use std::collections::{HashSet, VecDeque};
use std::fs::File;
use std::io::Read;
use std::rc::Rc;

use super::{Failed, NAME_MOST, Section, Source, Stream, Thing, What, bytes_at, little};

const SECTOR: u64 = 2048;
/// The first of the descriptors of the volume.
const DESCRIPTORS: u64 = 16 * SECTOR;
/// The largest folder, all folders together, the most things and the
/// deepest folder that are read.
const FOLDER_MOST: u64 = 8 << 20;
const FOLDERS_MOST: u64 = 64 << 20;
const THINGS_MOST: usize = 100_000;
const DEPTH_MOST: usize = 64;
/// How many continuations of a record's extra fields are followed.
const CONTINUED_MOST: usize = 8;

/// Whether the file holds a volume descriptor of ISO 9660.
pub fn is_one(file: &File) -> bool {
    bytes_at(file, DESCRIPTORS, 6).is_ok_and(|start| start.ends_with(b"CD001"))
}

/// One record of a folder.
struct Record {
    /// Where its contents are, and how long they are.
    at: u64,
    length: u64,
    flags: u8,
    name: Vec<u8>,
    changed: Option<i64>,
    /// Its extra fields, which Rock Ridge uses.
    system: Vec<u8>,
}

/// What Rock Ridge says of a record.
#[derive(Default)]
struct Ridge {
    name: Vec<u8>,
    mode: Option<u64>,
    link: Vec<u8>,
    /// A folder that was moved here from too deep down.
    moved: Option<u64>,
    /// Where such a folder was put, which is not shown.
    hidden: bool,
}

/// A thing of the image and the stretches of its contents.
struct Listed {
    thing: Thing,
    extents: Vec<(u64, u64)>,
}

/// An image and what is on it.
pub struct Iso {
    file: Rc<Source>,
    listed: VecDeque<Listed>,
    /// Whether there was a folder that is not in the file any more.
    is_cut: bool,
    /// What is left of the thing given last.
    open: VecDeque<(u64, u64)>,
}

/// The seven bytes of a record's time.
fn time(bytes: &[u8]) -> Option<i64> {
    let [year, month, day, hour, minute, second, zone] = *bytes.first_chunk::<7>()?;
    if !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let (year, month) = (1900 + i64::from(year) - i64::from(month <= 2), i64::from(month));
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + day_of_year - 719_468;
    let seconds = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    // The zone is in quarters of an hour east of Greenwich.
    Some(days * 86_400 + seconds - i64::from(zone.cast_signed()) * 900)
}

impl Record {
    fn read(bytes: &[u8]) -> Result<Record, Failed> {
        let number = |at| little::<4>(bytes, at);
        let length = usize::from(*bytes.get(32).ok_or(Failed::Damaged)?);
        let name = bytes.get(33..33 + length).ok_or(Failed::Damaged)?.to_vec();
        // A byte of padding makes the name's field even.
        let system = bytes.get(33 + length + (length + 1) % 2..).unwrap_or_default().to_vec();
        // The extent's first sector may hold attributes.
        let skipped = u64::from(*bytes.get(1).ok_or(Failed::Damaged)?);
        Ok(Record {
            at: (number(2)? + skipped) * SECTOR,
            length: number(10)?,
            flags: *bytes.get(25).ok_or(Failed::Damaged)?,
            name,
            changed: bytes.get(18..25).and_then(time),
            system,
        })
    }

    fn ridge(&self, file: &File) -> Ridge {
        let mut ridge = Ridge::default();
        let mut fields = self.system.clone();
        for _ in 0..CONTINUED_MOST {
            let mut continued = None;
            let mut rest = fields.as_slice();
            while let Some(&[first, second, length]) = rest.first_chunk() {
                let Some(field) = rest.get(..usize::from(length)).filter(|_| length >= 4) else {
                    break;
                };
                rest = rest.get(field.len()..).unwrap_or_default();
                let number = |at| little::<4>(field, at).unwrap_or(0);
                match &[first, second] {
                    b"NM" => ridge.name.extend(field.get(5..).unwrap_or_default()),
                    b"PX" => ridge.mode = Some(number(4)),
                    b"SL" => link(&mut ridge.link, field.get(5..).unwrap_or_default()),
                    b"CL" => ridge.moved = Some(number(4) * SECTOR),
                    b"RE" => ridge.hidden = true,
                    b"CE" => continued = Some((number(4) * SECTOR + number(12), number(20))),
                    _ => {}
                }
                if ridge.name.len() as u64 > NAME_MOST || ridge.link.len() as u64 > NAME_MOST {
                    return Ridge::default();
                }
            }
            let next = continued.and_then(|(at, length)| {
                (length <= SECTOR).then(|| bytes_at(file, at, length as usize).ok()).flatten()
            });
            let Some(next) = next else { break };
            fields = next;
        }
        ridge
    }
}

/// Adds the parts of a symbolic link's target to `link`.
fn link(link: &mut Vec<u8>, mut parts: &[u8]) {
    while let Some(&[flags, length]) = parts.first_chunk() {
        let Some(part) = parts.get(2..2 + usize::from(length)) else { return };
        parts = parts.get(2 + part.len()..).unwrap_or_default();
        match flags {
            f if f & 2 != 0 => link.push(b'.'),
            f if f & 4 != 0 => link.extend(b".."),
            f if f & 8 != 0 => {}
            _ => link.extend(part),
        }
        // A part that goes on has no slash after it.
        if flags & 1 == 0 && !parts.is_empty() {
            link.push(b'/');
        }
        if flags & 8 != 0 && link.is_empty() {
            link.push(b'/');
        }
    }
}

/// The names of the volume: which root folder to read and how.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    Ridge,
    Joliet,
    Plain,
}

/// The records of the folder at `at`, without the two of itself and its
/// parent.
fn records(file: &File, at: u64, length: u64) -> Result<Vec<Record>, Failed> {
    let bytes = bytes_at(file, at, length as usize)?;
    let mut records = Vec::new();
    // No record goes over the end of a sector: zeros fill it.
    for sector in bytes.chunks(SECTOR as usize) {
        let mut rest = sector;
        while let Some(&size) = rest.first().filter(|&&size| size != 0) {
            let record = rest.get(..usize::from(size)).ok_or(Failed::Damaged)?;
            rest = rest.get(record.len()..).unwrap_or_default();
            let record = Record::read(record)?;
            if record.name != [0] && record.name != [1] {
                records.push(record);
            }
        }
    }
    Ok(records)
}

/// The name of a record without Rock Ridge: Joliet's is UTF-16, and both
/// end with a version number.
fn plain_name(name: &[u8], names: Names) -> Vec<u8> {
    let mut name = if names == Names::Joliet {
        let units = name.as_chunks::<2>().0.iter().map(|&pair| u16::from_be_bytes(pair));
        let letters = char::decode_utf16(units).map(|letter| letter.unwrap_or('\u{fffd}'));
        letters.collect::<String>().into_bytes()
    } else {
        name.to_vec()
    };
    if let Some(at) = name.iter().rposition(|&byte| byte == b';') {
        name.truncate(at);
    }
    if names == Names::Plain && name.ends_with(b".") {
        name.pop();
    }
    name
}

/// The root folder to read, by the descriptors of the volume.
fn root(file: &File) -> Result<(Names, Record), Failed> {
    let mut primary = None;
    let mut joliet = None;
    for index in 0..32 {
        let descriptor = bytes_at(file, DESCRIPTORS + index * SECTOR, SECTOR as usize)?;
        if descriptor.get(1..6) != Some(b"CD001") {
            return Err(Failed::Damaged);
        }
        let root = descriptor.get(156..190).ok_or(Failed::Damaged)?;
        match descriptor.first() {
            Some(1) => primary = Some(Record::read(root)?),
            Some(2) if descriptor.get(88..90) == Some(b"%/") => joliet = Some(Record::read(root)?),
            Some(255) => break,
            _ => {}
        }
    }
    let primary = primary.ok_or(Failed::Damaged)?;
    // Rock Ridge shows in the first record of the root, that of itself.
    let start = bytes_at(file, primary.at, SECTOR as usize)?;
    let itself = start.get(..start.first().map_or(0, |&size| usize::from(size)));
    let system = itself.and_then(|record| Record::read(record).ok()).map(|record| record.system);
    let is_ridge = system.is_some_and(|system| {
        [b"SP", b"RR", b"PX"].iter().any(|mark| system.windows(2).any(|two| two == *mark))
    });
    Ok(match (is_ridge, joliet) {
        (false, Some(joliet)) => (Names::Joliet, joliet),
        (true, _) => (Names::Ridge, primary),
        (false, None) => (Names::Plain, primary),
    })
}

impl Iso {
    /// Reads all folders of the image in `file`, which has `length` bytes.
    pub fn open(file: Rc<Source>, length: u64) -> Result<Iso, Failed> {
        let (names, root) = root(&file)?;
        let is_inside = |at: u64, size: u64| at.checked_add(size).is_some_and(|end| end <= length);
        let mut listed = VecDeque::new();
        let mut visited = HashSet::from([root.at]);
        if !is_inside(root.at, root.length) {
            return Err(Failed::Damaged);
        }
        let (mut read, mut is_cut) = (0u64, false);
        let mut folders = vec![(root.at, root.length, Vec::new(), 0)];
        while let Some((at, size, path, depth)) = folders.pop() {
            read = read.saturating_add(size);
            if size > FOLDER_MOST || read > FOLDERS_MOST {
                return Err(Failed::TooLarge);
            }
            // Of an image that was cut short, what it still has is listed; a
            // file that is not in it any more says so when it is read, and a
            // folder at the end.
            if !is_inside(at, size) {
                is_cut = true;
                continue;
            }
            // A large file has a record for each of its stretches.
            let mut stretches = Vec::new();
            let mut inner = Vec::new();
            for record in records(&file, at, size)? {
                stretches.push((record.at, record.length));
                if record.flags & 0x80 != 0 {
                    continue;
                }
                let extents = std::mem::take(&mut stretches);
                let ridge =
                    if names == Names::Ridge { record.ridge(&file) } else { Ridge::default() };
                if ridge.hidden {
                    continue;
                }
                let name = if ridge.name.is_empty() {
                    plain_name(&record.name, names)
                } else {
                    ridge.name
                };
                let mut path: Vec<u8> = path.clone();
                if !path.is_empty() {
                    path.push(b'/');
                }
                path.extend(name);
                let moved = ridge.moved.and_then(|at| {
                    let start = bytes_at(&file, at, 34).ok()?;
                    Some((at, little::<4>(&start, 10).ok()?))
                });
                let folder =
                    moved.or((record.flags & 2 != 0).then_some((record.at, record.length)));
                let what = if folder.is_some() {
                    What::Folder
                } else {
                    match ridge.mode.map(|mode| mode & 0o170_000) {
                        Some(0o120_000) => What::Link(ridge.link),
                        Some(0o100_000) | None => What::File,
                        Some(_) => What::Special,
                    }
                };
                if path.len() as u64 > NAME_MOST || listed.len() >= THINGS_MOST {
                    return Err(Failed::TooLarge);
                }
                if let Some((at, size)) = folder
                    && depth < DEPTH_MOST
                    && visited.insert(at)
                {
                    inner.push((at, size, path.clone(), depth + 1));
                }
                let size = extents.iter().fold(0u64, |sum, extent| sum.saturating_add(extent.1));
                let mode = ridge.mode.and_then(|mode| u32::try_from(mode).ok());
                let extents = if what == What::File { extents } else { Vec::new() };
                let size = (what != What::Folder).then_some(size);
                let unicode = str::from_utf8(&path).is_ok();
                let changed = record.changed;
                let thing = Thing { path, unicode, what, size, changed, mode, locked: false };
                listed.push_back(Listed { thing, extents });
            }
            folders.extend(inner.into_iter().rev());
        }
        Ok(Iso { file, listed, is_cut, open: VecDeque::new() })
    }
}

impl Stream for Iso {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        let next = self.listed.pop_front();
        if next.is_none() && self.is_cut {
            return Err(Failed::Damaged);
        }
        self.open = next.as_ref().map_or_default(|listed| listed.extents.clone().into());
        Ok(next.map(|listed| listed.thing))
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        while let Some((at, length)) = self.open.front_mut() {
            if *length == 0 {
                self.open.pop_front();
                continue;
            }
            let count = Section::new(&self.file, *at, *length).read(into)?;
            if count == 0 && !into.is_empty() {
                return Err(Failed::Damaged);
            }
            *at += count as u64;
            *length -= count as u64;
            return Ok(count);
        }
        Ok(0)
    }
}
