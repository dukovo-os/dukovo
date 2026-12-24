// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! unlock(8): unlocks a BitLocker volume, Windows' disk encryption, with
//! its password or its recovery key, as cryptsetup's `open --type bitlk`
//! does on Linux (ADR 0240). The key the password or recovery key opens
//! is unwrapped here, and handed to the kernel with radix-block(2)'s
//! `UNLOCK`, which makes the volume unlocked a device of its own,
//! `/devices/<name>-unlocked`, that volumed(8) mounts at `/volumes`.
//!
//! A volume whose BitLocker is suspended keeps its key in the clear, and
//! unlocks without asking.
//!
//! Without root's rights it has authd(8) unlock the volume, which asks on
//! the trusted prompt, for the person at the screen ([`crate::drives::ask`]).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;

use file_work::drives::Ask;
use radix_abi::{Status, block, file};
use radix_bitlocker::format::{self, METADATA_AREA, Metadata, Volume, protection};
use radix_bitlocker::keys::{self, Key, Secret, Zeroizing};

use crate::args::{Arg, Args};
use crate::drives::ask::{asks_for, have_done};
use crate::prompt::{self, Answer};
use crate::sys::{self, SYS};
use crate::util::{self, Fail, usage};

/// How many times a password or recovery key is asked for at a terminal.
const TRIES: usize = 3;

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (mut read_only, mut what) = (false, None::<String>);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Short('r') => read_only = true,
            Arg::Long(long) if long == "read-only" => read_only = true,
            Arg::Operand(operand) if what.is_none() => {
                what = Some(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let Some(what) = what else { return Err(usage("no device given".into())) };
    if let Some(name) = asks_for(&what).filter(|_| !read_only) {
        have_done(&Ask::Unlock { name: name.clone() }, &name)?;
        writeln!(io::stdout(), "unlock: {name} is unlocked")?;
        return Ok(0);
    }
    let name = what.strip_prefix("/devices/").unwrap_or(&what).to_string();
    let locked = Locked::open_for(&name, read_only).map_err(util::fail)?;
    let mut out = io::stdout().lock();
    if let Some(description) = locked.description() {
        writeln!(out, "unlock: {name} is a BitLocker volume: {description}")?;
    }
    drop(out);
    if !locked.unlock_clear().map_err(util::fail)? {
        ask_and_unlock(&locked)?;
    }
    let ro = if locked.read_only { ", read-only" } else { "" };
    writeln!(io::stdout(), "unlock: {name} is unlocked as /devices/{name}-unlocked{ro}")?;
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
    /// BitLocker's metadata of it, which reads, and the size of its sectors.
    metadata: Vec<u8>,
    sector: u64,
}

impl Locked {
    /// The volume on the device `name`.
    ///
    /// # Errors
    ///
    /// Why it cannot be read, in words: also that it is no BitLocker volume.
    pub(crate) fn open(name: &str) -> Result<Locked, String> {
        Locked::open_for(name, false)
    }

    /// [`Locked::open`], to be unlocked to be read alone if `read_only`.
    fn open_for(name: &str, mut read_only: bool) -> Result<Locked, String> {
        let path = format!("/devices/{name}");
        let device = open(&path, &mut read_only)
            .map_err(|err| format!("{path}: {}", util::strip_os_error(&err)))?;
        let (metadata, sector) = metadata_block(&device).map_err(|why| format!("{name}: {why}"))?;
        Ok(Locked { name: name.to_owned(), device, read_only, metadata, sector })
    }

    fn metadata(&self) -> Result<Metadata<'_>, String> {
        Metadata::parse(&self.metadata, self.sector).map_err(|err| format!("{}: {err}", self.name))
    }

    /// What Windows wrote of it when it encrypted it: the computer's name,
    /// the volume's and the day.
    pub(crate) fn description(&self) -> Option<String> {
        let metadata = self.metadata().ok()?;
        let units = char::decode_utf16(metadata.description()?);
        Some(units.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect())
    }

    /// The number that Windows gave it when it encrypted it, which no other
    /// volume has, also one of the same name.
    pub(crate) fn id(&self) -> Result<[u8; 16], String> {
        self.metadata().map(|metadata| metadata.id)
    }

    /// What opens it. Neither is one that only the PC that encrypted it
    /// opens.
    pub(crate) fn takes(&self) -> Takes {
        let has = |wanted| {
            self.metadata().is_ok_and(|metadata| metadata.vmks().any(|v| v.protection == wanted))
        };
        Takes { password: has(protection::PASSWORD), recovery: has(protection::RECOVERY) }
    }

    /// Unlocks it if its key is in the clear, as it is while BitLocker is
    /// suspended: whether it was.
    ///
    /// # Errors
    ///
    /// Why the kernel did not take the key, in words.
    pub(crate) fn unlock_clear(&self) -> Result<bool, String> {
        let metadata = self.metadata()?;
        match keys::unlock_clear(&metadata) {
            Ok(key) => self.unlock_with(&key).map(|()| true),
            Err(_) => Ok(false),
        }
    }

    /// Unlocks it with `typed`, its password or its recovery key.
    ///
    /// # Errors
    ///
    /// [`Wrong`].
    pub(crate) fn unlock(&self, typed: &[u8]) -> Result<(), Wrong> {
        let metadata = self.metadata().map_err(Wrong::Other)?;
        match unwrap_with(&metadata, typed) {
            Ok(key) => self.unlock_with(&key).map_err(Wrong::Other),
            Err(format::Error::WrongKey | format::Error::NoProtector) => Err(Wrong::Secret),
            Err(err) => Err(Wrong::Other(format!("{}: {err}", self.name))),
        }
    }

    /// Hands `key`, the volume's, to the kernel.
    fn unlock_with(&self, key: &Key) -> Result<(), String> {
        let flags = if self.read_only { block::UNLOCK_READ_ONLY } else { 0 };
        hand_to_kernel(&self.device, key, flags).map_err(|status| {
            format!("{}: {}", self.name, util::strip_os_error(&sys::io_error(status)))
        })
    }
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

/// The first copy of the volume's metadata that reads, and the bytes of
/// its sectors.
fn metadata_block(device: &File) -> Result<(Vec<u8>, u64), String> {
    let mut boot = [0u8; 512];
    device.read_exact_at(&mut boot, 0).map_err(|e| util::strip_os_error(&e))?;
    let (blocks, sector) = match format::volume(&boot) {
        Some(Volume::Locked { metadata, sector }) => (metadata, sector),
        Some(Volume::Vista) => return Err(format::Error::NotSupported.to_string()),
        None => return Err(format::Error::NotBitLocker.to_string()),
    };
    let mut block = vec![0u8; METADATA_AREA as usize];
    for at in blocks {
        if device.read_exact_at(&mut block, at).is_ok() && Metadata::parse(&block, sector).is_ok() {
            return Ok((block, sector));
        }
    }
    Err(format::Error::Damaged.to_string())
}

/// Asks for the volume's password or recovery key, whichever it takes, and
/// unlocks it with what is typed: up to [`TRIES`] times at a terminal, once
/// from a pipe.
fn ask_and_unlock(locked: &Locked) -> Result<(), Fail> {
    let name = &locked.name;
    let question = match locked.takes() {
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
        let unlocked = locked.unlock(&line);
        accounts::wipe(&mut line);
        match unlocked {
            Ok(()) => return Ok(()),
            Err(Wrong::Secret) => {
                writeln!(
                    io::stderr(),
                    "unlock: {name}: that password or recovery key does not open it"
                )?;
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
        match keys::unlock(metadata, Secret::Recovery(&recovery)) {
            Err(format::Error::WrongKey | format::Error::NoProtector) => {}
            done => return done,
        }
    }
    keys::unlock(metadata, Secret::Password(typed))
}

/// radix-block(2)'s `UNLOCK` on `device`, with `key` and `flags`.
fn hand_to_kernel(device: &File, key: &Key, flags: u32) -> Result<(), Status> {
    let mut value = Zeroizing::new([0u8; block::UNLOCK_SIZE as usize]);
    value[..4].copy_from_slice(&u32::from(key.method).to_le_bytes());
    value[4..8].copy_from_slice(&flags.to_le_bytes());
    value[8..8 + key.bytes().len()].copy_from_slice(key.bytes());
    let address = value.as_mut_ptr() as u64;
    let slot = sys::slot_of(device.as_raw_fd());
    file::control(&SYS, slot, block::UNLOCK, address, address, value.len() as u64).map(drop)
}
