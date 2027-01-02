// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! unlock(8): unlocks an encrypted volume, a BitLocker one of Windows' with
//! its password or its recovery key (ADR 0240), or a LUKS one of Linux's
//! or Dukovo's own with its passphrase (ADRs 0975 and 0977), as
//! cryptsetup's `open` does on Linux. The volume's key is unwrapped here
//! and handed to the kernel, which makes the volume unlocked a device of
//! its own, `/devices/<name>-unlocked`, that volumed(8) mounts at
//! `/volumes`: with radix-block(2)'s `UNLOCK` for BitLocker, whose
//! metadata the kernel reads too, and `OPEN_ENCRYPTED` for LUKS. `--lock`
//! takes the device away again (`LOCK`).
//!
//! A volume whose BitLocker is suspended keeps its key in the clear, and
//! unlocks without asking.
//!
//! Without root's rights it has authd(8) unlock the volume, which asks on
//! the trusted prompt, for the person at the screen ([`crate::drives::ask`]).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::FileExt;

use file_work::drives::Ask;
use radix_abi::{Status, block};
use radix_bitlocker::format::{self, METADATA_AREA, Metadata, protection};
use radix_bitlocker::keys::{self, Key, Zeroizing};
use sysapi::mounts::UNLOCKED;

use crate::args::{Arg, Args};
use crate::blockdev::{self, control};
use crate::drives::ask::{asks_for, have_done};
use crate::prompt::{self, Answer};
use crate::sys;
use crate::sysupdate::place;
use crate::util::{self, Fail, usage};
use crate::{probe, proc};

/// How many times a password or recovery key is asked for at a terminal.
const TRIES: usize = 3;

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (mut read_only, mut lock, mut what) = (false, false, None::<String>);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('r') => read_only = true,
            Arg::Long(long) if long == "read-only" => read_only = true,
            Arg::Long(long) if long == "lock" => lock = true,
            Arg::Operand(operand) if what.is_none() => {
                what = Some(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let Some(what) = what else { return Err(usage("no device given".into())) };
    let named = what.strip_prefix("/devices/").unwrap_or(&what);
    if place::holds_the_root(named) {
        return Err(util::fail(format!(
            "{named} holds the system that runs, which opened it as it started: it is neither \
             unlocked nor locked here"
        )));
    }
    if lock {
        return lock_again(&what);
    }
    if let Some(name) = asks_for(&what).filter(|_| !read_only) {
        have_done(&Ask::Unlock { name: name.clone() }, &name)?;
        writeln!(io::stdout(), "unlock: {name} is unlocked")?;
        return Ok(0);
    }
    let name = what.strip_prefix("/devices/").unwrap_or(&what).to_string();
    let locked = Locked::open_for(&name, read_only).map_err(util::fail)?;
    let mut out = io::stdout().lock();
    if let Some(description) = locked.description() {
        writeln!(out, "unlock: {name} is a {} volume: {description}", locked.kind())?;
    }
    drop(out);
    if !locked.unlock_clear().map_err(util::fail)? {
        ask_and_unlock(&locked)?;
    }
    let ro = if locked.read_only { ", read-only" } else { "" };
    writeln!(io::stdout(), "unlock: {name} is unlocked as /devices/{name}-unlocked{ro}")?;
    Ok(0)
}

/// `unlock --lock`: takes away the unlocked device of `what`, which is it
/// or the device it was unlocked from.
fn lock_again(what: &str) -> Result<i32, Fail> {
    let name = what.strip_prefix("/devices/").unwrap_or(what);
    let name = probe::under(name).unwrap_or(name);
    let unlocked = format!("{name}{UNLOCKED}");
    let path = format!("/devices/{unlocked}");
    if probe::block_text(&unlocked, "size").is_none() {
        return Err(util::fail(format!("{name} is not unlocked")));
    }
    let mut read_only = false;
    let device = open(&path, &mut read_only)
        .map_err(|err| format!("{path}: {}", util::strip_os_error(&err)))
        .map_err(util::fail)?;
    control(&device, block::LOCK, &mut []).map_err(|status| {
        let mut uses = [0u8; 4];
        let why = match control(&device, block::GET_IN_USE, &mut uses) {
            Ok(()) if uses != [0; 4] => blockdev::in_use(&unlocked, u32::from_le_bytes(uses)),
            _ => format!("{unlocked}: {}", util::strip_os_error(&sys::io_error(status))),
        };
        util::fail(why)
    })?;
    writeln!(io::stdout(), "unlock: {name} is locked")?;
    Ok(0)
}

/// What opens a volume, beside the PC that encrypted it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Takes {
    /// A password.
    pub password: bool,
    /// A recovery key, of 48 digits.
    pub recovery: bool,
}

/// Why what a person typed did not unlock a volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wrong {
    /// It is not its password, and not its recovery key.
    Secret,
    /// Another reason, in words.
    Other(String),
}

/// A locked volume.
pub(crate) struct Locked {
    /// Its name in `/devices`.
    name: String,
    device: File,
    /// It is unlocked to be read alone.
    read_only: bool,
    header: Header,
}

/// What says how a volume is locked.
enum Header {
    /// BitLocker's metadata of it, which reads, and the size of its sectors.
    BitLocker {
        metadata: Vec<u8>,
        sector: u64,
    },
    Luks(Box<luks::Volume>),
}

impl Locked {
    /// The volume on the device `name`.
    ///
    /// # Errors
    ///
    /// Why it cannot be read, in words: also that it is no encrypted volume.
    pub(crate) fn open(name: &str) -> Result<Locked, String> {
        Locked::open_for(name, false)
    }

    /// [`Locked::open`], to be unlocked to be read alone if `read_only`.
    fn open_for(name: &str, mut read_only: bool) -> Result<Locked, String> {
        let path = format!("/devices/{name}");
        let device = open(&path, &mut read_only)
            .map_err(|err| format!("{path}: {}", util::strip_os_error(&err)))?;
        let header = read_header(&device).map_err(|why| format!("{name}: {why}"))?;
        Ok(Locked { name: name.to_owned(), device, read_only, header })
    }

    fn metadata(&self) -> Option<Result<Metadata<'_>, String>> {
        let Header::BitLocker { metadata, sector } = &self.header else { return None };
        let parsed = Metadata::parse(metadata, *sector);
        Some(parsed.map_err(|err| format!("{}: {err}", self.name)))
    }

    /// `BitLocker` or `LUKS`.
    pub(crate) fn kind(&self) -> &'static str {
        match self.header {
            Header::BitLocker { .. } => "BitLocker",
            Header::Luks(_) => "LUKS",
        }
    }

    /// What was written of it when it was encrypted: by Windows the
    /// computer's name, the volume's and the day, and for LUKS its label.
    pub(crate) fn description(&self) -> Option<String> {
        // Anyone who wrote to the disk chose it, so it must not reach a
        // terminal as commands.
        let shown = |c: char| if c.is_control() { char::REPLACEMENT_CHARACTER } else { c };
        match &self.header {
            Header::BitLocker { .. } => {
                let metadata = self.metadata()?.ok()?;
                let units = char::decode_utf16(metadata.description()?);
                let text = units.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
                Some(text.map(shown).collect())
            }
            Header::Luks(volume) => Some(volume.label()?.chars().map(shown).collect()),
        }
    }

    /// The number it was given when it was encrypted, which no other volume
    /// has, also one of the same name.
    pub(crate) fn id(&self) -> Result<[u8; 16], String> {
        match &self.header {
            Header::BitLocker { .. } => {
                let metadata = self.metadata().ok_or_else(|| self.name.clone())?;
                metadata.map(|metadata| metadata.id)
            }
            Header::Luks(volume) => {
                uuid_bytes(volume.uuid()).ok_or_else(|| format!("{}: its UUID is none", self.name))
            }
        }
    }

    /// What opens it. Neither is a BitLocker volume that only the PC that
    /// encrypted it opens.
    pub(crate) fn takes(&self) -> Takes {
        let has = |wanted| {
            let metadata = self.metadata().and_then(Result::ok);
            metadata.is_some_and(|metadata| metadata.vmks().any(|v| v.protection == wanted))
        };
        match self.header {
            Header::BitLocker { .. } => {
                Takes { password: has(protection::PASSWORD), recovery: has(protection::RECOVERY) }
            }
            Header::Luks(_) => Takes { password: true, recovery: false },
        }
    }

    /// Unlocks it if its key is in the clear, as it is while BitLocker is
    /// suspended: whether it was.
    ///
    /// # Errors
    ///
    /// Why the kernel did not take the key, in words.
    pub(crate) fn unlock_clear(&self) -> Result<bool, String> {
        if let Header::Luks(volume) = &self.header {
            // A key server opens it without asking anyone.
            return match crate::encrypt::open_by_server(volume, &self.device) {
                Some(key) => self.unlock_luks(volume, &key).map(|()| true),
                None => Ok(false),
            };
        }
        let Some(metadata) = self.metadata() else { return Ok(false) };
        match keys::unlock_clear(&metadata?) {
            Ok(key) => self.unlock_bitlocker(&key).map(|()| true),
            Err(_) => Ok(false),
        }
    }

    /// Unlocks it with `typed`, its passphrase, password or recovery key.
    ///
    /// # Errors
    ///
    /// [`Wrong`].
    pub(crate) fn unlock(&self, typed: &[u8]) -> Result<(), Wrong> {
        let failed = |err: &dyn std::fmt::Display| Wrong::Other(format!("{}: {err}", self.name));
        match &self.header {
            Header::BitLocker { metadata, sector } => {
                let metadata = Metadata::parse(metadata, *sector).map_err(|err| failed(&err))?;
                match unwrap_with(&metadata, typed) {
                    Ok(key) => self.unlock_bitlocker(&key).map_err(Wrong::Other),
                    Err(format::Error::WrongKey | format::Error::NoProtector) => Err(Wrong::Secret),
                    Err(err) => Err(failed(&err)),
                }
            }
            Header::Luks(volume) => {
                let secret = luks::Secret::Passphrase(typed);
                match volume.open(&self.device, secret, memory_kib()) {
                    Ok((key, _)) => self.unlock_luks(volume, &key).map_err(Wrong::Other),
                    Err(luks::Error::WrongSecret) => Err(Wrong::Secret),
                    Err(err) => Err(failed(&err)),
                }
            }
        }
    }

    /// Whether a security key opens it.
    fn has_security_key(&self) -> bool {
        matches!(&self.header, Header::Luks(volume) if crate::encrypt::has_key(volume))
    }

    /// Unlocks it with the security key that is plugged in, whose PIN is
    /// asked for at the terminal.
    fn unlock_with_key(&self) -> Result<(), String> {
        let Header::Luks(volume) = &self.header else { return Err("it has none".into()) };
        let key = crate::encrypt::open_by_key(volume, &self.device).map_err(|err| err.message)?;
        self.unlock_luks(volume, &key)
    }

    /// Hands `key`, the BitLocker volume's, to the kernel.
    fn unlock_bitlocker(&self, key: &Key) -> Result<(), String> {
        let flags = if self.read_only { block::UNLOCK_READ_ONLY } else { 0 };
        let mut value = Zeroizing::new([0u8; block::UNLOCK_SIZE as usize]);
        value[..4].copy_from_slice(&u32::from(key.method).to_le_bytes());
        value[4..8].copy_from_slice(&flags.to_le_bytes());
        value[8..8 + key.bytes().len()].copy_from_slice(key.bytes());
        self.hand_to_kernel(block::UNLOCK, value.as_mut_slice())
    }

    /// Hands `key`, the LUKS volume's, to the kernel, with where its data
    /// is.
    fn unlock_luks(&self, volume: &luks::Volume, key: &luks::VolumeKey) -> Result<(), String> {
        let mut flags = if self.read_only { block::UNLOCK_READ_ONLY } else { 0 };
        if volume.flags().iter().any(|flag| flag == "allow-discards") {
            flags |= block::UNLOCK_DISCARDS;
        }
        let mut value = open_request(volume.segment(), flags, key);
        self.hand_to_kernel(block::OPEN_ENCRYPTED, value.as_mut_slice())
    }

    fn hand_to_kernel(&self, request: u32, value: &mut [u8]) -> Result<(), String> {
        control(&self.device, request, value).map_err(|status: Status| {
            format!("{}: {}", self.name, util::strip_os_error(&sys::io_error(status)))
        })
    }
}

/// `OPEN_ENCRYPTED`'s argument (radix-block(2)).
fn open_request(
    segment: luks::Segment,
    flags: u32,
    key: &luks::VolumeKey,
) -> Zeroizing<[u8; block::OPEN_ENCRYPTED_SIZE as usize]> {
    let mut value = Zeroizing::new([0u8; block::OPEN_ENCRYPTED_SIZE as usize]);
    let key = key.bytes();
    value[0..4].copy_from_slice(&block::CIPHER_AES_XTS.to_le_bytes());
    value[4..8].copy_from_slice(&flags.to_le_bytes());
    value[8..16].copy_from_slice(&segment.start.to_le_bytes());
    value[16..24].copy_from_slice(&segment.size.to_le_bytes());
    value[24..32].copy_from_slice(&segment.first_iv.to_le_bytes());
    value[32..36].copy_from_slice(&segment.unit.to_le_bytes());
    // A volume key has 32 or 64 bytes.
    value[36..40].copy_from_slice(&(key.len() as u32).to_le_bytes());
    value[40..40 + key.len()].copy_from_slice(key);
    value
}

/// The 16 bytes of a UUID's text.
fn uuid_bytes(uuid: &str) -> Option<[u8; 16]> {
    let digits: Vec<u8> = uuid
        .chars()
        .filter(|&c| c != '-')
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let bytes: [u8; 32] = digits.try_into().ok()?;
    Some(std::array::from_fn(|i| bytes[2 * i] << 4 | bytes[2 * i + 1]))
}

/// The memory a key derivation may take here, in KiB: what programs can
/// still have.
pub(crate) fn memory_kib() -> u64 {
    proc::memory().map_or(u64::MAX, |memory| memory.available())
}

/// Opens the device at `path` to write, or to read when it refuses writes
/// or `read_only` asks; sets `read_only` if it is only read.
fn open(path: &str, read_only: &mut bool) -> io::Result<File> {
    if !*read_only {
        match OpenOptions::new().read(true).write(true).open(path) {
            Err(err) if err.raw_os_error() == Some(libc::EROFS) => *read_only = true,
            done => return done,
        }
    }
    File::open(path)
}

/// The header of the encrypted volume on `device`.
fn read_header(device: &File) -> Result<Header, String> {
    let mut boot = [0u8; 512];
    device.read_exact_at(&mut boot, 0).map_err(|e| util::strip_os_error(&e))?;
    let (blocks, sector) = match format::volume(&boot) {
        Some(format::Volume::Locked { metadata, sector }) => (metadata, sector),
        Some(format::Volume::Vista) => return Err(format::Error::NotSupported.to_string()),
        None => {
            return match luks::Volume::read(device) {
                Ok(volume) => Ok(Header::Luks(Box::new(volume))),
                Err(luks::Error::NotLuks) => Err("it holds no BitLocker or LUKS volume".to_owned()),
                Err(err) => Err(err.to_string()),
            };
        }
    };
    let mut block = vec![0u8; METADATA_AREA as usize];
    for at in blocks {
        if device.read_exact_at(&mut block, at).is_ok() && Metadata::parse(&block, sector).is_ok() {
            return Ok(Header::BitLocker { metadata: block, sector });
        }
    }
    Err(format::Error::Damaged.to_string())
}

/// Asks for the volume's password or recovery key, whichever it takes, and
/// unlocks it with what is typed, or with its security key: up to [`TRIES`]
/// times at a terminal, once from a pipe.
fn ask_and_unlock(locked: &Locked) -> Result<(), Fail> {
    let name = &locked.name;
    let luks = matches!(locked.header, Header::Luks(_));
    let has_key = locked.has_security_key();
    let wrong = if luks { "passphrase" } else { "password or recovery key" };
    let question = match locked.takes() {
        _ if has_key => format!("Passphrase for {name}, or Enter for its security key: "),
        _ if luks => format!("Passphrase for {name}: "),
        Takes { password: true, recovery: true } => {
            format!("Password or recovery key for {name}: ")
        }
        Takes { password: true, recovery: false } => format!("Password for {name}: "),
        Takes { password: false, recovery: true } => {
            format!("Recovery key for {name} (48 digits): ")
        }
        Takes { password: false, recovery: false } => {
            return Err(util::fail(format!(
                "{name} unlocks only with the TPM or a startup key of the PC that \
                 encrypted it; Windows' recovery key unlocks it here once it has one"
            )));
        }
    };
    let tries = if prompt::interactive() { TRIES } else { 1 };
    for _ in 0..tries {
        let mut line = match prompt::ask(&question, false)? {
            Answer::Line(line) => line,
            Answer::Stopped => return Err(util::fail(format!("{name} is left locked"))),
        };
        let unlocked = if has_key && line.is_empty() {
            match locked.unlock_with_key() {
                Ok(()) => return Ok(()),
                // The passphrase still opens it.
                Err(why) => {
                    writeln!(io::stderr(), "unlock: {name}: {why}")?;
                    continue;
                }
            }
        } else {
            locked.unlock(&line)
        };
        accounts::wipe(&mut line);
        match unlocked {
            Ok(()) => return Ok(()),
            Err(Wrong::Secret) => {
                writeln!(io::stderr(), "unlock: {name}: that {wrong} does not open it")?;
            }
            Err(Wrong::Other(why)) => return Err(util::fail(why)),
        }
    }
    Err(util::fail(format!("{name} is left locked")))
}

/// The volume's key, unwrapped with `typed`: a recovery key if it reads
/// as one, else a password.
fn unwrap_with(metadata: &Metadata<'_>, typed: &[u8]) -> Result<Key, format::Error> {
    let typed = std::str::from_utf8(typed).map_err(|_| format::Error::WrongKey)?;
    if let Some(recovery) = keys::recovery_key(typed) {
        match keys::unlock(metadata, keys::Secret::Recovery(&recovery)) {
            Err(format::Error::WrongKey | format::Error::NoProtector) => {}
            done => return done,
        }
    }
    keys::unlock(metadata, keys::Secret::Password(typed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_to_open_is_laid_out_as_the_kernel_reads_it() {
        let store = luks::Memory::from(vec![0u8; (16 << 20) + 8192]);
        let (_, key) = luks::Volume::create(&store, &luks::Options::default()).unwrap();
        let segment = luks::Segment { start: 1 << 24, size: 0, first_iv: 7, unit: 4096 };
        let request = open_request(segment, block::UNLOCK_DISCARDS, &key);
        assert_eq!(request[..8], [1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(request[8..16], (1u64 << 24).to_le_bytes());
        assert_eq!(request[24..32], 7u64.to_le_bytes());
        assert_eq!(request[32..40], [0, 16, 0, 0, 64, 0, 0, 0]);
        assert_eq!(&request[40..], key.bytes());
    }

    #[test]
    fn a_uuid_is_its_sixteen_bytes() {
        let bytes = uuid_bytes("00112233-4455-6677-8899-aabbccddeeff").unwrap();
        assert_eq!((bytes[0], bytes[1], bytes[15]), (0, 0x11, 0xff));
        assert_eq!(uuid_bytes("0011"), None);
    }
}
