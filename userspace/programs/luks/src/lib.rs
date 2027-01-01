// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The headers of LUKS volumes, Linux's disk encryption (ADR 0975), from
//! the published LUKS2 On-Disk Format 1.1.3 and LUKS1 On-Disk Format
//! 1.2.3: a header is read and checked ([`Volume::read`]), a passphrase
//! opens one of its keyslots to the volume key ([`Volume::open`]), and
//! LUKS2 volumes are made and their keyslots and tokens changed. The
//! encrypted data is the kernel's work: [`Volume::segment`] says where it
//! is, and radix-block(2)'s `OPEN_ENCRYPTED` takes that and the key.
//!
//! unlock(8), encrypt(8), blkid(8) and lsblk(8) use it. A header that is
//! refused says why in its [`Error`]; `encrypt status` shows what was read
//! of one, and whether a copy of it is damaged. The tests in `tests/` read
//! and write beside cryptsetup(8), Linux's tool, and the `luks` boot case
//! unlocks a volume it made.
//!
//! Every length, offset and count of a header is checked before it is used,
//! since a header comes with a disk anybody may have written.

#![forbid(unsafe_code)]

mod crypto;
mod luks1;
mod luks2;
mod store;

use std::fmt;
use std::io;

use zeroize::Zeroizing;

pub use crypto::{Hash, Kdf, KdfChoice, Variant};
pub use luks2::{CONVERTING, Options};
pub use store::{Memory, Store};

/// The first six bytes of a LUKS1 header and of a LUKS2 header's first
/// copy.
pub const MAGIC: &[u8; 6] = b"LUKS\xba\xbe";

/// The first six bytes of a LUKS2 header's second copy.
pub const SECOND_MAGIC: &[u8; 6] = b"SKUL\xba\xbe";

/// Why a header was not read, opened or written.
#[derive(Debug)]
pub enum Error {
    /// The device could not be read or written.
    Io(io::Error),
    /// It holds no LUKS header.
    NotLuks,
    /// A header that cannot be right, and why.
    Damaged(String),
    /// A kind of volume that is not read, by its name.
    Unsupported(String),
    /// The passphrase or key opens no keyslot.
    WrongSecret,
    /// Opening a keyslot asks for more memory than it may take.
    Memory {
        /// What the keyslot asks, in KiB.
        needed_kib: u64,
        /// What it may take, in KiB.
        limit_kib: u64,
    },
    /// There is no room for another keyslot or token, in words.
    NoRoom(&'static str),
    /// The keyslot is the only one: without it nothing opens the volume.
    LastSlot,
    /// What the caller asked cannot be done, in words.
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(err) => err.fmt(f),
            Error::NotLuks => f.write_str("it holds no LUKS volume"),
            Error::Damaged(why) => write!(f, "the LUKS header is damaged: {why}"),
            Error::Unsupported(what) => write!(f, "Dukovo does not open {what}"),
            Error::WrongSecret => f.write_str("that passphrase opens no keyslot"),
            Error::Memory { needed_kib, limit_kib } => write!(
                f,
                "opening it takes {} MiB of memory, and {} MiB is free",
                needed_kib.div_ceil(1024),
                limit_kib / 1024
            ),
            Error::NoRoom(what) => write!(f, "the header has no room for another {what}"),
            Error::LastSlot => {
                f.write_str("it is the only passphrase: without it nothing opens the volume")
            }
            Error::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Error {
        Error::Io(err)
    }
}

fn damaged(why: impl Into<String>) -> Error {
    Error::Damaged(why.into())
}

/// What opens a keyslot.
#[derive(Clone, Copy)]
pub enum Secret<'a> {
    /// A passphrase a person types.
    Passphrase(&'a [u8]),
    /// At least 128 random bits, which a program keeps or a recovery key
    /// spells. Guessing them is hopeless, so their keyslot is not made slow
    /// to open: PBKDF2 of [`RANDOM_ITERATIONS`].
    Random(&'a [u8]),
}

impl Secret<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Secret::Passphrase(bytes) | Secret::Random(bytes) => bytes,
        }
    }
}

impl fmt::Debug for Secret<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// PBKDF2's iterations for [`Secret::Random`].
pub const RANDOM_ITERATIONS: u32 = 1000;

/// A volume's key, wiped when dropped.
#[derive(Clone)]
pub struct VolumeKey(Zeroizing<Vec<u8>>);

impl VolumeKey {
    /// The key: 32 or 64 bytes, the two halves of AES-XTS's.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl VolumeKey {
    /// 32 bytes derived from the key for the use `label` names, which say
    /// nothing of the key or of another use's: HKDF-SHA-256 (RFC 5869) with
    /// no salt.
    #[must_use]
    pub fn derive(&self, label: &str) -> Zeroizing<[u8; 32]> {
        let pseudorandom = crypto::hmac_sha256(&[0; 32], &[&self.0]);
        crypto::hmac_sha256(&*pseudorandom, &[label.as_bytes(), &[1]])
    }
}

impl fmt::Debug for VolumeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VolumeKey(..)")
    }
}

/// Where a volume's encrypted data is, and how it is encrypted: AES-XTS
/// with `aes-xts-plain64`'s sector numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// The byte of the device where it starts.
    pub start: u64,
    /// Its length in bytes, or 0 for the rest of the device.
    pub size: u64,
    /// The number its first 512-byte sector has for the cipher.
    pub first_iv: u64,
    /// The bytes encrypted as one: 512 to 4096.
    pub unit: u32,
}

/// A keyslot, as `encrypt status` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Its number in the header.
    pub id: u32,
    /// How its key is derived from the passphrase; `None` for a way that is
    /// not known.
    pub kdf: Option<Kdf>,
    /// LUKS2's priority: 0 is tried only by name, 1 is ordinary, 2 is tried
    /// first.
    pub priority: u8,
}

/// What the start of a header says of its volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// 1 or 2.
    pub version: u8,
    /// The volume's UUID, as its header writes it.
    pub uuid: String,
    /// LUKS2's label, if it has one.
    pub label: Option<String>,
}

/// What the first 512 bytes of a header copy say of the volume, for
/// blkid(8): `None` if they are no LUKS header's. Nothing is checked beyond
/// the magic and the version.
#[must_use]
pub fn identify(first: &[u8]) -> Option<Identity> {
    let magic = first.get(..6)?;
    let version = u16::from_be_bytes(first.get(6..8)?.try_into().ok()?);
    if !(magic == MAGIC && (version == 1 || version == 2) || magic == SECOND_MAGIC && version == 2)
    {
        return None;
    }
    let label = (version == 2).then(|| text(first.get(24..72)?)).flatten();
    Some(Identity { version: version as u8, uuid: text(first.get(168..208)?)?, label })
}

/// Text padded with NULs; `None` if empty.
fn text(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]).into_owned();
    (!text.is_empty()).then_some(text)
}

/// The most of a device that a header backup holds.
const LONGEST_HEADER: u64 = 256 << 20;

/// A LUKS volume's header.
#[derive(Debug)]
pub struct Volume(Form);

#[derive(Debug)]
enum Form {
    One(Box<luks1::Header>),
    Two(Box<luks2::Header>),
}

impl Volume {
    /// Reads the header of the volume on `store`, all of which is
    /// encrypted.
    ///
    /// # Errors
    ///
    /// [`Error::NotLuks`], [`Error::Damaged`] when no copy of it reads,
    /// [`Error::Unsupported`] or [`Error::Io`].
    pub fn read(store: &impl Store) -> Result<Volume, Error> {
        let volume = Volume::read_any(store)?;
        if volume.is_converting() {
            return Err(Error::Unsupported(
                "a system disk that is still being encrypted: it opens when its own computer \
                 starts"
                    .into(),
            ));
        }
        Ok(volume)
    }

    /// As [`Volume::read`], of a volume that may be one that is being
    /// encrypted in place ([`Volume::is_converting`]). [`Volume::segment`]
    /// does not say where the data of such a one is.
    ///
    /// # Errors
    ///
    /// As [`Volume::read`].
    pub fn read_any(store: &impl Store) -> Result<Volume, Error> {
        let mut first = [0u8; 8];
        let len = store.len()?;
        if len >= 8 {
            store.read_at(&mut first, 0)?;
        }
        if first[..6] == MAGIC[..] && first[6..] == [0, 1] {
            return Ok(Volume(Form::One(Box::new(luks1::Header::read(store)?))));
        }
        Ok(Volume(Form::Two(Box::new(luks2::Header::read(store)?))))
    }

    /// Makes a LUKS2 header on `store`, over what it holds, with a new
    /// volume key and no keyslot: [`Volume::add_slot`] adds the first.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for a device too small or options that do not
    /// fit it, or [`Error::Io`].
    pub fn create(store: &impl Store, options: &Options) -> Result<(Volume, VolumeKey), Error> {
        let (header, key) = luks2::Header::create(store, options)?;
        Ok((Volume(Form::Two(Box::new(header))), key))
    }

    /// 1 or 2.
    #[must_use]
    pub fn version(&self) -> u8 {
        match &self.0 {
            Form::One(_) => 1,
            Form::Two(_) => 2,
        }
    }

    /// The volume's UUID.
    #[must_use]
    pub fn uuid(&self) -> &str {
        match &self.0 {
            Form::One(header) => header.uuid(),
            Form::Two(header) => header.uuid(),
        }
    }

    /// LUKS2's label, if it has one.
    #[must_use]
    pub fn label(&self) -> Option<String> {
        match &self.0 {
            Form::One(_) => None,
            Form::Two(header) => header.label(),
        }
    }

    /// Where the encrypted data is.
    #[must_use]
    pub fn segment(&self) -> Segment {
        match &self.0 {
            Form::One(header) => header.segment(),
            Form::Two(header) => header.segment(),
        }
    }

    /// The keyslots, by their numbers.
    #[must_use]
    pub fn slots(&self) -> Vec<Slot> {
        match &self.0 {
            Form::One(header) => header.slots(),
            Form::Two(header) => header.slots(),
        }
    }

    /// The flags of a LUKS2 header, such as `allow-discards`.
    #[must_use]
    pub fn flags(&self) -> Vec<String> {
        match &self.0 {
            Form::One(_) => Vec::new(),
            Form::Two(header) => header.flags(),
        }
    }

    /// Whether a copy of a LUKS2 header is damaged or old. The next write
    /// mends it.
    #[must_use]
    pub fn damaged(&self) -> bool {
        match &self.0 {
            Form::One(_) => false,
            Form::Two(header) => header.damaged(),
        }
    }

    /// The volume key, from the first keyslot that `secret` opens, and that
    /// slot's number: those of priority 2 first, and those of priority 0
    /// not at all. No key derivation takes more than `memory_kib` of
    /// memory, nor 4 GiB.
    ///
    /// # Errors
    ///
    /// [`Error::WrongSecret`]; [`Error::Memory`] or [`Error::Unsupported`]
    /// when no keyslot could be tried; or [`Error::Io`].
    pub fn open(
        &self,
        store: &impl Store,
        secret: Secret<'_>,
        memory_kib: u64,
    ) -> Result<(VolumeKey, u32), Error> {
        match &self.0 {
            Form::One(header) => header.open(store, secret, memory_kib),
            Form::Two(header) => header.open(store, secret, memory_kib),
        }
    }

    /// Adds a keyslot that `secret` opens to `key`, its key derived as
    /// `choice` says, and gives its number. [`Secret::Random`] takes no
    /// notice of `choice`. LUKS1 knows only PBKDF2, with the volume's own
    /// hash.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for a key that is not the volume's,
    /// [`Error::NoRoom`] or [`Error::Io`]. A write that fails leaves the
    /// volume's other keyslots as they were.
    pub fn add_slot(
        &mut self,
        store: &impl Store,
        key: &VolumeKey,
        secret: Secret<'_>,
        choice: &KdfChoice,
    ) -> Result<u32, Error> {
        match &mut self.0 {
            Form::One(header) => header.add_slot(store, key, secret, choice),
            Form::Two(header) => header.add_slot(store, key, secret, choice),
        }
    }

    /// Removes keyslot `id` and overwrites its key material.
    ///
    /// # Errors
    ///
    /// [`Error::LastSlot`], [`Error::Refused`] for a number that is no
    /// keyslot's, or [`Error::Io`].
    pub fn remove_slot(&mut self, store: &impl Store, id: u32) -> Result<(), Error> {
        match &mut self.0 {
            Form::One(header) => header.remove_slot(store, id),
            Form::Two(header) => header.remove_slot(store, id),
        }
    }

    /// A LUKS2 header's tokens, by their numbers, each as its JSON.
    #[must_use]
    pub fn tokens(&self) -> Vec<(u32, serde_json::Value)> {
        match &self.0 {
            Form::One(_) => Vec::new(),
            Form::Two(header) => header.tokens(),
        }
    }

    /// Puts `token` in the header as number `id`, or as the first free
    /// number, and gives its number. A token has a string `type` and an
    /// array `keyslots` of keyslots' numbers as strings.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`], [`Error::NoRoom`] or [`Error::Io`].
    pub fn set_token(
        &mut self,
        store: &impl Store,
        id: Option<u32>,
        token: serde_json::Value,
    ) -> Result<u32, Error> {
        self.two()?.set_token(store, id, token)
    }

    /// Removes token `id`.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for a number that is no token's, or [`Error::Io`].
    pub fn remove_token(&mut self, store: &impl Store, id: u32) -> Result<(), Error> {
        self.two()?.remove_token(store, id)
    }

    fn two(&mut self) -> Result<&mut luks2::Header, Error> {
        match &mut self.0 {
            Form::One(_) => Err(Error::Refused("a LUKS1 header holds no tokens".into())),
            Form::Two(header) => Ok(header),
        }
    }

    /// Whether its data is a Btrfs that is being encrypted in place.
    #[must_use]
    pub fn is_converting(&self) -> bool {
        match &self.0 {
            Form::One(_) => false,
            Form::Two(header) => header.is_converting(),
        }
    }

    /// Notes of a volume being encrypted in place that the Btrfs in front
    /// has moved, as its record says: from then on there is room for more
    /// than three keyslots.
    pub fn front_has_moved(&mut self) {
        if let Form::Two(header) = &mut self.0 {
            header.front_has_moved();
        }
    }

    /// The bytes of the device that hold each of a LUKS2 volume's keyslots'
    /// material, in order.
    #[must_use]
    pub fn areas(&self) -> Vec<std::ops::Range<u64>> {
        match &self.0 {
            Form::One(_) => Vec::new(),
            Form::Two(header) => header.areas(),
        }
    }

    /// Says in the header that the data is encrypted to the end: from here
    /// on it is a volume like any other, which Linux opens too.
    ///
    /// # Errors
    ///
    /// [`Error::Io`].
    pub fn converted(&mut self, store: &impl Store) -> Result<(), Error> {
        self.two()?.converted(store)
    }

    /// Takes the header away again from a Btrfs that it was written around
    /// ([`Options::in_place`]) and of which nothing was encrypted yet.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for another volume, or [`Error::Io`].
    pub fn take_back(self, store: &impl Store) -> Result<(), Error> {
        match self.0 {
            Form::Two(header) if header.is_converting() => header.take_back(store),
            _ => Err(Error::Refused("this volume is not one being encrypted in place".into())),
        }
    }

    /// The bytes at the start of the device that the header and the
    /// keyslots take.
    #[must_use]
    pub fn header_len(&self) -> u64 {
        match &self.0 {
            Form::One(header) => header.len(),
            Form::Two(header) => header.len(),
        }
    }

    /// The header and the keyslots, [`Volume::header_len`] bytes: what
    /// [`Volume::restore`] writes back.
    ///
    /// # Errors
    ///
    /// [`Error::Io`], or [`Error::Refused`] for a header too large to hold.
    pub fn backup(&self, store: &impl Store) -> Result<Zeroizing<Vec<u8>>, Error> {
        let len = self.header_len();
        let mut bytes = Vec::new();
        if len > LONGEST_HEADER || bytes.try_reserve_exact(len as usize).is_err() {
            return Err(Error::Refused(format!("a header of {len} bytes is too large to copy")));
        }
        bytes.resize(len as usize, 0);
        store.read_at(&mut bytes, 0)?;
        Ok(Zeroizing::new(bytes))
    }

    /// Writes `backup`, as [`Volume::backup`] gave it, over the start of
    /// `store`: the keyslots first and the first header last, so that a
    /// device that had no header has none until all of it is there.
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] for bytes that are no header backup or do not fit
    /// the device, [`Error::Damaged`] or [`Error::Io`].
    pub fn restore(store: &impl Store, backup: &[u8]) -> Result<Volume, Error> {
        let copy = Memory::from(backup.to_vec());
        let read = Volume::read(&copy)?;
        let (len, room) = (backup.len() as u64, store.len()?);
        if read.header_len() != len || room < len {
            return Err(Error::Refused(
                "it is not a header backup, or the device is too small for it".into(),
            ));
        }
        // Where the part after the last header copy starts.
        let after_headers = match &read.0 {
            Form::One(_) => 1024,
            Form::Two(header) => 2 * header.copy_size(),
        } as usize;
        let after_first = after_headers / 2;
        for range in [after_headers..backup.len(), after_first..after_headers, 0..after_first] {
            store.write_at(&backup[range.clone()], range.start as u64)?;
            store.flush()?;
        }
        Volume::read(store)
    }
}

/// `N` random bytes.
fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0u8; N];
    fill_random(&mut bytes)?;
    Ok(bytes)
}

fn fill_random(bytes: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(bytes).map_err(|err| Error::Io(io::Error::other(err.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 5869's test case 3, HKDF-SHA-256 with no salt and no label.
    #[test]
    fn keys_are_derived_as_rfc_5869_has_it() {
        let derived = VolumeKey(Zeroizing::new(vec![0x0b; 22])).derive("");
        let hex = derived.iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"));
        assert_eq!(hex, "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d");
    }
}
