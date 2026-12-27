// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cabinet files of Windows (Microsoft's [MS-CAB]). Their members are cut
//! out of folders, each a row of blocks of 32 KiB that are stored, packed
//! with MSZIP ([MS-MCI]) or with LZX, which `lzxd` unpacks. Quantum, the
//! fourth way, was hardly ever used and is not read.

use std::fs::File;
use std::rc::Rc;

use lzxd::{Lzxd, WindowSize};
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

use super::zip::dos;
use super::{Failed, Source, Stream, Thing, bytes_at, little};

/// The fixed part of the header, a folder's entry and a member's.
const HEADER: u64 = 36;
const FOLDER: usize = 8;
const MEMBER: usize = 16;

/// The most of the file that is read for the table at once: 65,535 members
/// with names of the longest.
const TABLE_MOST: u64 = 65_535 * (MEMBER as u64 + NAME_MOST as u64 + 1);
/// The longest name, in bytes.
const NAME_MOST: usize = 256;

/// The most that a block holds, packed and unpacked.
const PACKED_MOST: usize = 0x8000 + 6144;
const BLOCK_MOST: usize = 0x8000;

/// The bits of a member's attributes.
const RUNS: u64 = 0x40;
const UNICODE: u64 = 0x80;

/// A folder: blocks that are unpacked one after the other.
#[derive(Clone, Copy)]
struct Folder {
    at: u64,
    blocks: u64,
    method: u64,
}

/// A member, which is `size` bytes of a folder from `from`.
struct Member {
    thing: Thing,
    folder: usize,
    from: u64,
    size: u64,
}

/// How a folder is packed, with what the next block needs of the last.
enum Method {
    Stored,
    /// The window and the block being unpacked behind it.
    Zip(Vec<u8>),
    Lzx(Box<Lzxd>),
}

/// A folder as far as it was unpacked.
struct Open {
    index: usize,
    method: Method,
    /// Where the next block is, and how many are left.
    at: u64,
    blocks: u64,
    /// The block at hand, and where in it and in the folder one is.
    block: Vec<u8>,
    read: usize,
    from: u64,
    /// Why no more of it can be unpacked: each block builds on the one
    /// before, and where the next one belongs is known by the size of this.
    broken: Option<Failed>,
}

/// A cabinet file.
pub struct Cabinet {
    file: Rc<Source>,
    folders: Vec<Folder>,
    members: std::vec::IntoIter<Member>,
    /// How many bytes stand ahead of each block that are not its own.
    reserved: u64,
    /// The folder of the member given last.
    open: Option<Open>,
    /// What of that member was not read yet: its folder, from where, and
    /// how much.
    left: Option<(usize, u64, u64)>,
}

impl Method {
    fn new(said: u64) -> Result<Method, Failed> {
        Ok(match said & 15 {
            0 => Method::Stored,
            1 => Method::Zip(vec![0; 2 * BLOCK_MOST]),
            3 => {
                use WindowSize::{KB32, KB64, KB128, KB256, KB512, MB1, MB2, MB4, MB8, MB16, MB32};
                let sizes = [KB32, KB64, KB128, KB256, KB512, MB1, MB2, MB4, MB8, MB16, MB32];
                let index = (said >> 8 & 31).checked_sub(15).ok_or(Failed::Damaged)?;
                let size = usize::try_from(index).ok().and_then(|index| sizes.get(index));
                Method::Lzx(Box::new(Lzxd::new(*size.ok_or(Failed::Damaged)?)))
            }
            _ => return Err(Failed::Unknown),
        })
    }

    /// Unpacks a block that holds `size` bytes, no more than
    /// [`BLOCK_MOST`], to `into`.
    fn unpack(&mut self, packed: &[u8], size: usize, into: &mut Vec<u8>) -> Result<(), Failed> {
        into.clear();
        match self {
            Method::Stored => into.extend(packed),
            Method::Zip(window) => {
                let packed = packed.strip_prefix(b"CK").ok_or(Failed::Damaged)?;
                let mut state = DecompressorOxide::new();
                let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
                let (status, _, count) = decompress(&mut state, packed, window, BLOCK_MOST, flags);
                if status != TINFLStatus::Done || count != size {
                    return Err(Failed::Damaged);
                }
                into.extend(window.get(BLOCK_MOST..BLOCK_MOST + count).unwrap_or_default());
                // The last 32 KiB are what the next block refers to.
                window.copy_within(count..BLOCK_MOST + count, 0);
            }
            Method::Lzx(state) => {
                let unpacked = state.decompress_next(packed, size);
                into.extend(unpacked.map_err(|_| Failed::Damaged)?);
            }
        }
        if into.len() == size { Ok(()) } else { Err(Failed::Damaged) }
    }
}

/// The checksum of a block: its bytes as numbers of four, and what is left
/// of them with the first byte highest.
fn sum(bytes: &[u8]) -> u32 {
    let (fours, rest) = bytes.as_chunks::<4>();
    let sum = fours.iter().fold(0, |sum, &four| sum ^ u32::from_le_bytes(four));
    sum ^ rest.iter().fold(0, |sum, &byte| sum << 8 | u32::from(byte))
}

impl Open {
    /// Unpacks the next block of the folder.
    fn go_on(&mut self, file: &File, reserved: u64) -> Result<(), Failed> {
        let done = self.unpack_next(file, reserved);
        self.broken = done.err();
        done
    }

    fn unpack_next(&mut self, file: &File, reserved: u64) -> Result<(), Failed> {
        self.blocks = self.blocks.checked_sub(1).ok_or(Failed::Damaged)?;
        let head = bytes_at(file, self.at, 8)?;
        let (said, length, size) =
            (little::<4>(&head, 0)?, little::<2>(&head, 4)?, little::<2>(&head, 6)?);
        let (length, size) = (length as usize, size as usize);
        // A block without a size goes on in the next cabinet of a set.
        if length > PACKED_MOST || size > BLOCK_MOST || size == 0 {
            return Err(Failed::Damaged);
        }
        let reserved = usize::try_from(reserved).map_err(|_| Failed::Damaged)?;
        let body = bytes_at(file, self.at + 8, reserved + length)?;
        let (_, packed) = body.split_at_checked(reserved).ok_or(Failed::Damaged)?;
        let sizes = head.get(4..).unwrap_or_default();
        // Zero is no checksum.
        if said != 0 && u64::from(sum(&body) ^ sum(sizes)) != said {
            return Err(Failed::Damaged);
        }
        self.at += 8 + body.len() as u64;
        self.from += self.block.len() as u64;
        self.read = 0;
        self.method.unpack(packed, size, &mut self.block)
    }
}

impl Cabinet {
    /// Reads the tables of the cabinet in `file`, which has `length` bytes.
    pub fn open(file: &Rc<Source>, length: u64) -> Result<Cabinet, Failed> {
        let start = bytes_at(file, 0, length.min(HEADER + 4) as usize)?;
        let members_at = little::<4>(&start, 16)?;
        let (folders, members, flags) =
            (little::<2>(&start, 26)?, little::<2>(&start, 28)?, little::<2>(&start, 30)?);
        let mut at = HEADER;
        let (mut of_folder, mut reserved) = (0, 0);
        if flags & 4 != 0 {
            of_folder = little::<1>(&start, 38)?;
            reserved = little::<1>(&start, 39)?;
            at += 4 + little::<2>(&start, 36)?;
        }
        // The names of the cabinets before and after it in a set, each with
        // the name of its disk.
        for _ in 0..(flags & 1) * 2 + (flags >> 1 & 1) * 2 {
            let name =
                bytes_at(file, at, length.saturating_sub(at).min(NAME_MOST as u64) as usize)?;
            let end = name.iter().position(|&byte| byte == 0).ok_or(Failed::Damaged)?;
            at += end as u64 + 1;
        }
        let mut all = Vec::new();
        for _ in 0..folders {
            let entry = bytes_at(file, at, FOLDER)?;
            let (at_block, blocks, method) =
                (little::<4>(&entry, 0)?, little::<2>(&entry, 4)?, little::<2>(&entry, 6)?);
            all.push(Folder { at: at_block, blocks, method });
            at += FOLDER as u64 + of_folder;
        }
        let table = length.checked_sub(members_at).ok_or(Failed::Damaged)?.min(TABLE_MOST);
        let table = bytes_at(file, members_at, table as usize)?;
        let mut rest = table.as_slice();
        let mut listed = Vec::new();
        for _ in 0..members {
            let (member, taken) = member(rest, all.len())?;
            listed.push(member);
            rest = rest.get(taken..).ok_or(Failed::Damaged)?;
        }
        let members = listed.into_iter();
        Ok(Cabinet {
            file: Rc::clone(file),
            folders: all,
            members,
            reserved,
            open: None,
            left: None,
        })
    }

    /// The folder at `index`, unpacked up to the block that holds the byte
    /// `from`.
    fn reach(&mut self, index: usize, from: u64) -> Result<&mut Open, Failed> {
        if self.open.as_ref().is_none_or(|open| open.index != index) {
            let folder = self.folders.get(index).ok_or(Failed::Damaged)?;
            self.open = Some(Open {
                index,
                method: Method::new(folder.method)?,
                at: folder.at,
                blocks: folder.blocks,
                block: Vec::new(),
                read: 0,
                from: 0,
                broken: None,
            });
        }
        let open = self.open.as_mut().ok_or(Failed::Damaged)?;
        if let Some(why) = open.broken {
            return Err(why);
        }
        while open.from + open.block.len() as u64 <= from {
            open.go_on(&self.file, self.reserved)?;
        }
        // Members stand in their folder's order. One that goes back would
        // have it unpacked again and again.
        let read = from.checked_sub(open.from).ok_or(Failed::Damaged)?;
        open.read = usize::try_from(read).map_err(|_| Failed::Damaged)?;
        Ok(open)
    }
}

/// The member whose entry begins `bytes`, and the length of the entry.
fn member(bytes: &[u8], folders: usize) -> Result<(Member, usize), Failed> {
    let size = little::<4>(bytes, 0)?;
    let from = little::<4>(bytes, 4)?;
    let folder = little::<2>(bytes, 8)?;
    let attributes = little::<2>(bytes, 14)?;
    let name = bytes.get(MEMBER..).unwrap_or_default();
    let name = name.get(..name.len().min(NAME_MOST + 1)).unwrap_or_default();
    let end = name.iter().position(|&byte| byte == 0).ok_or(Failed::Damaged)?;
    let name = name.get(..end).unwrap_or_default();
    // The numbers from 0xfffd say that it goes on in another cabinet.
    let folder = usize::try_from(folder).ok().filter(|&folder| folder < folders);
    let thing = Thing {
        path: name.iter().map(|&byte| if byte == b'\\' { b'/' } else { byte }).collect(),
        unicode: attributes & UNICODE != 0,
        size: Some(size),
        changed: dos(little::<2>(bytes, 10)?, little::<2>(bytes, 12)?),
        mode: (attributes & RUNS != 0).then_some(0o755),
        ..Thing::default()
    };
    let member = Member { thing, folder: folder.unwrap_or(usize::MAX), from, size };
    Ok((member, MEMBER + end + 1))
}

impl Stream for Cabinet {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        let Some(member) = self.members.next() else { return Ok(None) };
        self.left = Some((member.folder, member.from, member.size));
        Ok(Some(member.thing))
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let Some((folder, from, size)) = self.left.filter(|&(_, _, size)| size > 0) else {
            return Ok(0);
        };
        if folder == usize::MAX {
            return Err(Failed::Unknown);
        }
        let open = self.reach(folder, from)?;
        let some = open.block.get(open.read..).unwrap_or_default();
        let most = usize::try_from(size).unwrap_or(usize::MAX).min(into.len()).min(some.len());
        if let (Some(some), Some(into)) = (some.get(..most), into.get_mut(..most)) {
            into.copy_from_slice(some);
        }
        self.left = Some((folder, from + most as u64, size - most as u64));
        Ok(most)
    }
}
