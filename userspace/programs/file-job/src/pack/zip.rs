// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ZIP: each file by itself, with a header before it, and a list of all of
//! them at the end. What is larger than four gigabytes is said in ZIP64's
//! fields, and a password hides the files, though not their names, by AES
//! with 256 bits as `WinZip` does it (its AE-2).

use std::io;

use aes::cipher::{KeyIvInit, StreamCipher};
use hmac::{Hmac, KeyInit, Mac};
use sha1::{Digest, Sha1};
use sysapi::{random, time};

use super::press::{Packed, Way};
use super::{Entry, What, Write};

/// Methods: as it is, deflate, and hidden by AES with the true one behind.
const KEPT: u16 = 0;
const DEFLATE: u16 = 8;
const HIDDEN: u16 = 99;
/// A file that is this large has its sizes in ZIP64's fields: a little less
/// than fits, since what does not shrink grows a little.
const LARGE: u64 = 0xFFF0_0000;
/// What stands for a number that is in ZIP64's fields.
const IN_64: u32 = u32::MAX;
/// How long the salt, the check of the password and that of the content are.
const SALT: usize = 16;
const CHECK: usize = 2;
const SEAL: usize = 10;
/// How often a password is mixed into its key.
const ROUNDS: u32 = 1_000;
/// Which version of the format is needed: for folders and deflate, for
/// ZIP64 and for AES.
const FOR_ANY: u16 = 20;
const FOR_64: u16 = 45;
const FOR_AES: u16 = 51;
/// Who wrote the archive: a Unix, whose modes the list has, by the version
/// 6.3 of the format.
const BY: u16 = 3 << 8 | 63;

type Aes = ctr::Ctr128LE<aes::Aes256>;

/// What the key of one file is made of.
pub(super) struct Lock {
    password: Box<str>,
    salt: [u8; SALT],
}

/// What hides a file and seals it.
pub(super) struct Keys {
    salt: [u8; SALT],
    check: [u8; CHECK],
    cipher: Aes,
    seal: Hmac<Sha1>,
}

impl Lock {
    /// Makes the key, which takes a while by intention.
    pub(super) fn keys(&self) -> Keys {
        let mut key = [0; 32 + 32 + CHECK];
        let password = self.password.as_bytes();
        pbkdf2::pbkdf2_hmac::<Sha1>(password, &self.salt, ROUNDS, &mut key);
        let (hides, rest) = key.split_at(32);
        let (seals, check) = rest.split_at(32);
        let mut begin = [0; 16];
        begin[0] = 1;
        let long = "the key has this length";
        Keys {
            salt: self.salt,
            check: [check[0], check[1]],
            cipher: Aes::new_from_slices(hides, &begin).expect(long),
            seal: Hmac::new_from_slice(seals).expect(long),
        }
    }
}

impl Keys {
    fn hide(&mut self, bytes: &mut [u8]) {
        self.cipher.apply_keystream(bytes);
        self.seal.update(bytes);
    }
}

/// The file that goes in.
struct Going {
    entry: Entry,
    size: u64,
    crc: u32,
    /// Whether a piece of it was sent.
    is_sent: bool,
}

/// What there is to say of a piece beside its bytes.
pub(super) struct Note {
    /// The file that begins with it, and its size.
    begins: Option<(Entry, u64)>,
    /// The check of the file that ends with it.
    ends: Option<u32>,
}

/// The file of which some is laid down.
struct Open {
    entry: Entry,
    size: u64,
    /// Where its header is.
    at: u64,
    method: u16,
    /// How long it is in the archive.
    packed: u64,
    is_locked: bool,
    keys: Option<Keys>,
}

impl Open {
    fn is_large(&self) -> bool {
        self.size >= LARGE
    }

    /// The header before the file.
    fn header(&self, crc: u32) -> Vec<u8> {
        let path = self.path();
        let more = self.more(false);
        [b"PK\x03\x04", &*self.facts(crc, &path, &more), path.as_bytes(), &more].concat()
    }

    /// Its line in the list at the end.
    fn listed(&self, crc: u32) -> Vec<u8> {
        let path = self.path();
        let more = self.more(true);
        let is_folder = self.entry.what == What::Folder;
        let mode = self.entry.unix_mode() << 16 | if is_folder { 0x10 } else { 0 };
        let mut out = b"PK\x01\x02".to_vec();
        out.extend(BY.to_le_bytes());
        out.extend(self.facts(crc, &path, &more));
        // No comment, the first disk, and nothing about what it is.
        out.extend([0; 6]);
        out.extend(mode.to_le_bytes());
        out.extend(short(self.at).to_le_bytes());
        out.extend(path.as_bytes());
        out.extend(more);
        out
    }

    fn path(&self) -> String {
        let end = if self.entry.what == What::Folder { "/" } else { "" };
        format!("{}{end}", self.entry.path)
    }

    /// What the header and the list both say.
    fn facts(&self, crc: u32, path: &str, more: &[u8]) -> Vec<u8> {
        let needs = match (self.is_locked, self.is_large() || self.at >= IN_64.into()) {
            (true, _) => FOR_AES,
            (_, true) => FOR_64,
            _ => FOR_ANY,
        };
        // Hidden, and with a name in UTF-8.
        let flags = u16::from(self.is_locked) | u16::from(!path.is_ascii()) << 11;
        let method = if self.is_locked { HIDDEN } else { self.method };
        // What is hidden has a seal, and its check would tell something.
        let crc = if self.is_locked { 0 } else { crc };
        let (packed, size) =
            if self.is_large() { (IN_64, IN_64) } else { (self.packed as u32, self.size as u32) };
        let mut out = Vec::with_capacity(26);
        for value in [needs, flags, method] {
            out.extend(value.to_le_bytes());
        }
        out.extend(on_the_wall(self.entry.changed));
        for value in [crc, packed, size] {
            out.extend(value.to_le_bytes());
        }
        for length in [path.len(), more.len()] {
            out.extend((length as u16).to_le_bytes());
        }
        out
    }

    /// What there is no field for.
    fn more(&self, in_list: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut field = |id: u16, value: &[u8]| {
            out.extend(id.to_le_bytes());
            out.extend((value.len() as u16).to_le_bytes());
            out.extend(value);
        };
        let sizes = [self.size, self.packed].into_iter().filter(|_| self.is_large());
        let at = Some(self.at).filter(|at| in_list && *at >= IN_64.into());
        let in_64: Vec<u8> = sizes.chain(at).flat_map(u64::to_le_bytes).collect();
        if !in_64.is_empty() {
            field(1, &in_64);
        }
        if self.is_locked {
            // The second version of it, by 256 bits, and the true method.
            let [low, high] = self.method.to_le_bytes();
            field(0x9901, &[2, 0, b'A', b'E', 3, low, high]);
        }
        // When it was changed whatever the clock on the wall said.
        if let Ok(changed) = i32::try_from(self.entry.changed) {
            let [a, b, c, d] = changed.to_le_bytes();
            field(0x5455, &[1, a, b, c, d]);
        }
        out
    }
}

fn short(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(IN_64)
}

/// The time and the date of `changed` on the wall here, by two seconds, as
/// the first PCs wrote them.
fn on_the_wall(changed: i64) -> [u8; 4] {
    let first = [0, 0, 0x21, 0];
    let Ok(civil) = time::local(changed) else { return first };
    let Ok(year) = u16::try_from(civil.year - 1980) else { return first };
    if year > 127 {
        return first;
    }
    let part = |value: u32, at: u32| (value as u16) << at;
    let clock = part(civil.hour, 11) | part(civil.minute, 5) | part(civil.second / 2, 0);
    let date = year << 9 | part(civil.month, 5) | part(civil.day, 0);
    let ([a, b], [c, d]) = (clock.to_le_bytes(), date.to_le_bytes());
    [a, b, c, d]
}

/// How far the list went.
#[derive(Clone, Copy)]
pub(super) struct Laid {
    list: usize,
    count: u64,
}

/// The writer of a ZIP archive.
pub(super) struct Zip {
    password: Option<Box<str>>,
    /// What each salt is made of, with its number.
    seed: [u8; 32],
    salts: u64,
    going: Option<Going>,
    open: Option<Open>,
    /// The list at the end, and how many are in it.
    list: Vec<u8>,
    count: u64,
}

impl Zip {
    pub(super) fn new(password: Option<&str>) -> io::Result<Zip> {
        Ok(Zip {
            password: password.map(Box::from),
            seed: if password.is_some() { random::bytes()? } else { [0; 32] },
            salts: 0,
            going: None,
            open: None,
            list: Vec::new(),
            count: 0,
        })
    }

    pub(super) fn begin(&mut self, entry: Entry, size: u64) {
        self.going = Some(Going { entry, size, crc: 0, is_sent: false });
    }

    pub(super) fn more(&mut self, bytes: &[u8]) {
        if let Some(going) = &mut self.going {
            going.crc = zlib_rs::crc32::crc32(going.crc, bytes);
        }
    }

    pub(super) fn forget(&mut self) {
        self.going = None;
    }

    /// How the next piece is packed, and what there is to say of it.
    pub(super) fn way(&mut self, is_last: bool) -> (Way, Option<Note>) {
        let Some(going) = &mut self.going else {
            return (Way::Deflate { is_last, lock: None }, None);
        };
        let is_first = !std::mem::replace(&mut going.is_sent, true);
        // Without content there is nothing to hide.
        let lock = self.password.as_ref().filter(|_| is_first && going.size > 0).map(|password| {
            self.salts += 1;
            let salt = Sha1::new().chain_update(self.seed).chain_update(self.salts.to_le_bytes());
            let salt: [u8; 20] = salt.finalize().into();
            Lock { password: password.clone(), salt: *salt.first_chunk().expect("20 are more") }
        });
        let begins = is_first.then(|| (going.entry.clone(), going.size));
        let ends = is_last.then_some(going.crc);
        if is_last {
            self.going = None;
        }
        (Way::Deflate { is_last, lock }, Some(Note { begins, ends }))
    }

    pub(super) fn laid(&self) -> Laid {
        Laid { list: self.list.len(), count: self.count }
    }

    pub(super) fn back_to(&mut self, laid: Laid) {
        self.list.truncate(laid.list);
        self.count = laid.count;
        self.open = None;
    }

    /// Lays a piece down at `at`: gives what is written there, and the header
    /// once more when a file ends that was not whole in its first piece.
    pub(super) fn lay(&mut self, at: &mut u64, piece: Packed, note: Note) -> Vec<Write> {
        let is_whole = note.begins.is_some() && note.ends.is_some();
        let here = *at;
        let mut bytes = piece.bytes;
        if let Some((entry, size)) = note.begins {
            let mut method = DEFLATE;
            if let Some(raw) = piece.raw.filter(|_| is_whole) {
                (bytes, method) = (raw, KEPT);
            }
            let (keys, is_locked) = (piece.keys, self.password.is_some() && size > 0);
            let packed = 0;
            self.open = Some(Open { entry, size, at: here, method, packed, is_locked, keys });
        }
        let Some(open) = &mut self.open else { return Vec::new() };
        let begins = here == open.at;
        let mut out = Vec::new();
        if begins && !is_whole {
            out = open.header(0);
        }
        let head = out.len();
        if let Some(keys) = &mut open.keys {
            if begins {
                out.extend(keys.salt);
                out.extend(keys.check);
            }
            keys.hide(&mut bytes);
        }
        out.append(&mut bytes);
        if note.ends.is_some()
            && let Some(keys) = open.keys.take()
        {
            out.extend(&keys.seal.finalize().into_bytes()[..SEAL]);
        }
        open.packed += (out.len() - head) as u64;
        *at += out.len() as u64;
        let Some(crc) = note.ends else { return vec![(here, out)] };
        let header = open.header(crc);
        self.list.extend(open.listed(crc));
        self.count += 1;
        let first = open.at;
        self.open = None;
        if is_whole {
            *at += header.len() as u64;
            return vec![(here, [header, out].concat())];
        }
        vec![(here, out), (first, header)]
    }

    /// The list, and what says where it is, for an archive that is `at` long
    /// without it.
    pub(super) fn close(&mut self, at: u64) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.list);
        let length = out.len() as u64;
        let few = u16::try_from(self.count).unwrap_or(u16::MAX);
        if few == u16::MAX || short(length) == IN_64 || short(at) == IN_64 {
            let there = at + length;
            out.extend(b"PK\x06\x06");
            out.extend(44_u64.to_le_bytes());
            out.extend(BY.to_le_bytes());
            out.extend(FOR_64.to_le_bytes());
            out.extend([0; 8]);
            for value in [self.count, self.count, length, at] {
                out.extend(value.to_le_bytes());
            }
            out.extend(b"PK\x06\x07");
            out.extend([0; 4]);
            out.extend(there.to_le_bytes());
            out.extend(1_u32.to_le_bytes());
        }
        out.extend(b"PK\x05\x06");
        out.extend([0; 4]);
        out.extend(few.to_le_bytes());
        out.extend(few.to_le_bytes());
        out.extend(short(length).to_le_bytes());
        out.extend(short(at).to_le_bytes());
        out.extend([0; 2]);
        out
    }
}
