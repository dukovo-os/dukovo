// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The volumes an encrypted root is on: one, or on a mirror one a disk,
//! each with a key of its own. What opens one opens all (ADR 0978).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::time::Duration;

use luks::{KdfChoice, Secret, Store, Volume, VolumeKey};
use radix_abi::block;
use radix_crypt::record::{Phase, Record};
use zeroize::Zeroizing;

use crate::recovery::{RecoveryKey, Wrong};
use crate::tokens::{Root, Token};
use crate::{Error, control, convert};

pub use sysapi::mounts::UNLOCKED;

/// A volume that an encrypted root is on.
#[derive(Debug)]
pub struct Member<S = File> {
    /// The name of its device, `sda3`.
    pub name: String,
    /// The device.
    pub store: S,
    /// Its header.
    pub volume: Volume,
    /// Its `dukovo-root` token.
    pub root: Root,
    key: Option<VolumeKey>,
}

/// The volumes of the root whose Btrfs has the UUID `wanted`, in lowercase,
/// or of any encrypted root, by their devices' names; opened for writing if
/// `write`. A device that cannot be read is passed over, as is one with a
/// header that does not read, which `say` is told.
///
/// # Errors
///
/// If the devices cannot be listed.
pub fn find(
    wanted: Option<&str>,
    write: bool,
    say: &mut dyn FnMut(String),
) -> io::Result<Vec<Member>> {
    let mut names = Vec::new();
    for entry in fs::read_dir("/kernel/block")? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if !name.ends_with(UNLOCKED) {
            names.push(name);
        }
    }
    names.sort();
    let mut members = Vec::new();
    for name in names {
        let path = Path::new("/devices").join(&name);
        let Ok(file) = OpenOptions::new().read(true).write(write).open(path) else { continue };
        match Member::read(name.clone(), file) {
            Ok(member) => members.push(member),
            Err(luks::Error::NotLuks) => {}
            Err(err) => say(format!("/devices/{name}: {err}")),
        }
    }
    Ok(find_among(members, wanted))
}

/// Those of `members` that hold the root `wanted`; without a name, the
/// first root there is: a second one is another system's.
pub(crate) fn find_among<S>(mut members: Vec<Member<S>>, wanted: Option<&str>) -> Vec<Member<S>> {
    let first = members.first().map(|member| member.root.uuid.clone());
    if let Some(uuid) = wanted.map(str::to_owned).or(first) {
        members.retain(|member| member.root.uuid == uuid);
    }
    members
}

impl<S: Store> Member<S> {
    /// Reads the volume on `store`, the device `name`.
    ///
    /// # Errors
    ///
    /// [`luks::Error::NotLuks`] for anything that is no LUKS2 volume with a
    /// `dukovo-root` token, and as [`Volume::read_any`].
    pub fn read(name: String, store: S) -> Result<Member<S>, luks::Error> {
        let volume = Volume::read_any(&store)?;
        let root = volume.tokens().iter().find_map(|(_, token)| match Token::read(token)? {
            Token::Root(root) => Some(root),
            _ => None,
        });
        let root = root.ok_or(luks::Error::NotLuks)?;
        Ok(Member { name, store, volume, root, key: None })
    }

    /// A volume just made on `store`, whose key is `key`, for the root
    /// `root`, which its header is told.
    ///
    /// # Errors
    ///
    /// If the header cannot be written.
    pub fn made(
        name: String,
        store: S,
        volume: Volume,
        key: VolumeKey,
        root: Root,
    ) -> Result<Member<S>, Error> {
        let mut member = Member { name, store, volume, root: Root::default(), key: Some(key) };
        member.keep_root(root)?;
        Ok(member)
    }

    /// Its tokens that are Dukovo's, by their numbers.
    #[must_use]
    pub fn tokens(&self) -> Vec<(u32, Token)> {
        let all = self.volume.tokens();
        all.iter().filter_map(|(id, token)| Some((*id, Token::read(token)?))).collect()
    }

    /// The keyslots that no token names: people's passphrases.
    #[must_use]
    pub fn passphrases(&self) -> Vec<u32> {
        let named: Vec<String> = (self.volume.tokens().iter())
            .filter_map(|(_, token)| token.get("keyslots")?.as_array().cloned())
            .flatten()
            .filter_map(|slot| slot.as_str().map(str::to_owned))
            .collect();
        let slots = self.volume.slots().into_iter().map(|slot| slot.id);
        slots.filter(|id| !named.contains(&id.to_string())).collect()
    }

    /// Its key, once it was opened.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`] before that.
    pub fn key(&self) -> Result<&VolumeKey, Error> {
        self.key.as_ref().ok_or_else(|| Error::Locked(self.name.clone()))
    }

    /// Whether it was opened.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.key.is_some()
    }

    /// Opens it with `secret`, and gives the keyslot that did.
    ///
    /// # Errors
    ///
    /// As [`Volume::open`].
    pub fn open(&mut self, secret: Secret<'_>, memory_kib: u64) -> Result<u32, luks::Error> {
        let (key, keyslot) = self.volume.open(&self.store, secret, memory_kib)?;
        if self.volume.is_converting() {
            let record = convert::record(&self.store, &key)?;
            if record.is_some_and(|record| record.phase != Phase::Whole) {
                self.volume.front_has_moved();
            }
        }
        self.key = Some(key);
        Ok(keyslot)
    }

    /// Writes `root` into its header, if it says something else.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn keep_root(&mut self, root: Root) -> Result<(), Error> {
        if root == self.root {
            return Ok(());
        }
        let old = self.tokens().into_iter().find(|(_, token)| matches!(token, Token::Root(_)));
        let token = Token::Root(root.clone()).write();
        self.volume.set_token(&self.store, old.map(|(id, _)| id), token)?;
        self.root = root;
        Ok(())
    }

    /// Adds a keyslot for a person's passphrase, whose key is derived as
    /// `choice` says.
    ///
    /// # Errors
    ///
    /// If the volume was not opened, has no room or cannot be written.
    pub fn add_passphrase(&mut self, passphrase: &[u8], choice: &KdfChoice) -> Result<(), Error> {
        let key = self.key.as_ref().ok_or_else(|| Error::Locked(self.name.clone()))?;
        self.volume.add_slot(&self.store, key, Secret::Passphrase(passphrase), choice)?;
        Ok(())
    }

    /// Adds a keyslot for `secret`, which is random, and the token `token` makes of its
    /// number.
    ///
    /// # Errors
    ///
    /// If the volume was not opened, has no room or cannot be written.
    pub fn add(&mut self, secret: &[u8], token: impl FnOnce(u32) -> Token) -> Result<(), Error> {
        let key = self.key.as_ref().ok_or_else(|| Error::Locked(self.name.clone()))?;
        add_with(&mut self.volume, &self.store, key, secret, token)
    }

    /// Removes each token that `which` picks, and the keyslot it names.
    ///
    /// # Errors
    ///
    /// If the header cannot be written, or the keyslot is the last.
    pub fn remove(&mut self, which: impl Fn(&Token) -> bool) -> Result<(), Error> {
        remove_with(&mut self.volume, &self.store, which)
    }

    /// Makes `store`, the device `name`, a volume with the same header, for
    /// a disk that joins the root: whatever opens this one opens it too,
    /// passphrases among them, which nobody need type for it. So it has the
    /// same key: who sees both disks may tell which blocks of the one and
    /// the other are equal, as they are on a mirror anyway.
    ///
    /// # Errors
    ///
    /// If this volume was not opened, is being encrypted in place, or
    /// either device cannot be read or written.
    pub fn copied<T: Store>(&self, name: String, store: T) -> Result<Member<T>, Error> {
        if self.volume.is_converting() {
            let why = format!("/devices/{} is still being encrypted", self.name);
            return Err(Error::Io(io::Error::new(io::ErrorKind::ResourceBusy, why)));
        }
        let key = self.key()?.clone();
        let volume = Volume::restore(&store, &self.volume.backup(&self.store)?)?;
        Ok(Member { name, store, volume, root: self.root.clone(), key: Some(key) })
    }

    /// What of its root is encrypted where, while it is encrypted in place;
    /// `None` if nothing is, as no record that its key authenticates says
    /// otherwise.
    ///
    /// # Errors
    ///
    /// If the volume was not opened, or the disk cannot be read.
    pub fn record(&self) -> Result<Option<Record>, Error> {
        if !self.volume.is_converting() {
            return Ok(None);
        }
        Ok(convert::record(&self.store, self.key()?)?)
    }

    /// Whether all of it is plain still, its encryption in place set up and
    /// not begun; `None` if there is no record of one to say so.
    ///
    /// # Errors
    ///
    /// As [`Member::record`].
    pub fn nothing_encrypted(&self) -> Result<Option<bool>, Error> {
        Ok(self.record()?.map(|record| record.phase == Phase::Whole))
    }

    /// The request that has the kernel make the unlocked device, and its
    /// argument (radix-block(2)).
    ///
    /// # Errors
    ///
    /// [`Error::Locked`] if it was not opened.
    pub fn request(&self) -> Result<(u32, Zeroizing<Vec<u8>>), Error> {
        Ok(open_request(&self.volume, self.key()?, false))
    }
}

impl Member {
    /// Has the kernel make its unlocked device, `sda3-unlocked`.
    ///
    /// # Errors
    ///
    /// The kernel's status, as an error of a file; [`Error::Locked`] if it
    /// was not opened.
    pub fn unlock(&self) -> Result<(), Error> {
        let (request, mut value) = self.request()?;
        let done = control(&self.store, request, &mut value);
        Ok(done.map_err(sysapi::kernel::io_error)?)
    }
}

/// Adds a keyslot that the random `secret` opens to `key`, and the token
/// that says so: what [`Member::add`] does, for any volume.
///
/// # Errors
///
/// If there is no room, or the header cannot be written.
pub fn add_with<S: Store>(
    volume: &mut Volume,
    store: &S,
    key: &VolumeKey,
    secret: &[u8],
    token: impl FnOnce(u32) -> Token,
) -> Result<(), Error> {
    // Nothing a person types, so this is not looked at.
    let choice = KdfChoice::Timed { target: Duration::ZERO, memory_kib: 0 };
    let keyslot = volume.add_slot(store, key, Secret::Random(secret), &choice)?;
    let written = volume.set_token(store, None, token(keyslot).write());
    if let Err(err) = written {
        // A keyslot that no token names would count as a person's.
        volume.remove_slot(store, keyslot)?;
        return Err(err.into());
    }
    Ok(())
}

/// Removes the tokens `which` picks, each with its keyslot.
///
/// # Errors
///
/// If the header cannot be written.
pub fn remove_with<S: Store>(
    volume: &mut Volume,
    store: &S,
    which: impl Fn(&Token) -> bool,
) -> Result<(), Error> {
    let tokens: Vec<(u32, Token)> = (volume.tokens().iter())
        .filter_map(|(id, token)| Some((*id, Token::read(token)?)))
        .collect();
    for (id, token) in tokens {
        if !which(&token) {
            continue;
        }
        // The keyslot first: a token that names none opens nothing, and goes
        // the next time.
        if let Some(keyslot) = token.keyslot()
            && volume.slots().iter().any(|slot| slot.id == keyslot)
        {
            volume.remove_slot(store, keyslot)?;
        }
        volume.remove_token(store, id)?;
    }
    Ok(())
}

/// Takes away the unlocked device of the partition `name`, which nothing
/// may have in use.
///
/// # Errors
///
/// The kernel's status, as an error of a file, as while it is busy.
pub fn lock(name: &str) -> Result<(), Error> {
    let path = format!("/devices/{name}{UNLOCKED}");
    let device = OpenOptions::new().read(true).write(true).open(path)?;
    let done = control(&device, block::LOCK, &mut []);
    Ok(done.map_err(sysapi::kernel::io_error)?)
}

/// Opens every one of `members` that `secret` opens, and gives how many
/// they are.
///
/// # Errors
///
/// Why none was: [`luks::Error::WrongSecret`], if it was tried on any.
pub fn open_all<S: Store>(
    members: &mut [Member<S>],
    secret: Secret<'_>,
    memory_kib: u64,
) -> Result<usize, luks::Error> {
    let mut why = luks::Error::WrongSecret;
    let mut opened = 0;
    for member in members {
        match member.open(secret, memory_kib) {
            Ok(_) => opened += 1,
            Err(luks::Error::WrongSecret) => {}
            Err(err) => why = err,
        }
    }
    if opened == 0 { Err(why) } else { Ok(opened) }
}

/// Opens `members` with what a person typed, a passphrase or the recovery
/// key.
///
/// # Errors
///
/// What is wrong with it, in a sentence for that person.
pub fn open_typed<S: Store>(
    members: &mut [Member<S>],
    typed: &str,
    memory_kib: u64,
) -> Result<(), String> {
    let recovery = RecoveryKey::parse(typed);
    let text = recovery.as_ref().ok().map(RecoveryKey::text);
    // As it is typed first: a passphrase may look like a recovery key.
    let tried = [Some(typed), text.as_ref().map(|text| text.as_str())];
    let mut why = luks::Error::WrongSecret;
    for secret in tried.into_iter().flatten() {
        match open_all(members, Secret::Passphrase(secret.as_bytes()), memory_kib) {
            Ok(_) => return Ok(()),
            Err(luks::Error::WrongSecret) => {}
            Err(err) => why = err,
        }
    }
    Err(match (why, recovery) {
        (luks::Error::WrongSecret, Err(Wrong::Group(group))) => {
            format!("Group {group} of the recovery key is not right. Check its six digits.")
        }
        (luks::Error::WrongSecret, Ok(_)) => "That is not this computer's recovery key.".into(),
        (luks::Error::WrongSecret, Err(Wrong::Form)) => "That passphrase is not right.".into(),
        (err, _) => format!("The disk did not open: {err}."),
    })
}

/// The request that has the kernel make the unlocked device of `volume`,
/// whose key is `key`, and its argument: `OPEN_ENCRYPTED`, or
/// `OPEN_CONVERTING` while it is encrypted in place.
#[must_use]
pub fn open_request(
    volume: &Volume,
    key: &VolumeKey,
    read_only: bool,
) -> (u32, Zeroizing<Vec<u8>>) {
    let mut flags = if read_only { block::UNLOCK_READ_ONLY } else { 0 };
    if volume.flags().iter().any(|flag| flag == "allow-discards") {
        flags |= block::UNLOCK_DISCARDS;
    }
    // A volume key has 32 or 64 bytes, and its place has 64.
    let (bytes, mut padded) = (key.bytes(), Zeroizing::new([0u8; 64]));
    padded[..bytes.len()].copy_from_slice(bytes);
    let len = (bytes.len() as u32).to_le_bytes();
    let (cipher, flags) = (block::CIPHER_AES_XTS.to_le_bytes(), flags.to_le_bytes());
    let mut value = Zeroizing::new(Vec::with_capacity(block::OPEN_CONVERTING_SIZE as usize));
    if volume.is_converting() {
        for part in [&cipher[..], &flags, &len, &[0; 4], &padded[..]] {
            value.extend_from_slice(part);
        }
        value.extend_from_slice(&key.derive(convert::LABEL)[..]);
        return (block::OPEN_CONVERTING, value);
    }
    let segment = volume.segment();
    for part in [
        &cipher[..],
        &flags,
        &segment.start.to_le_bytes(),
        &segment.size.to_le_bytes(),
        &segment.first_iv.to_le_bytes(),
        &segment.unit.to_le_bytes(),
        &len,
        &padded[..],
    ] {
        value.extend_from_slice(part);
    }
    (block::OPEN_ENCRYPTED, value)
}

#[cfg(test)]
mod tests {
    use luks::{Hash, Kdf, Memory, Options};

    use super::*;

    const UUID: &str = "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a";

    #[test]
    fn a_disk_that_joins_opens_with_what_opens_the_others() {
        let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
        let old = Memory::from(vec![0; 32 << 20]);
        let (mut volume, key) = Volume::create(&old, &Options::default()).unwrap();
        volume.add_slot(&old, &key, Secret::Passphrase(b"one"), &fast).unwrap();
        let root = Root { uuid: UUID.into(), ..Root::default() };
        let mut first = Member::made("sda3".into(), old, volume, key, root).unwrap();
        first.add(&[7; 32], Token::Machine).unwrap();

        // A larger disk, which held something else.
        let new = Memory::from(vec![0xa5; 40 << 20]);
        let second = first.copied("sdb3".into(), new).unwrap();
        assert_eq!(second.key().unwrap().bytes(), first.key().unwrap().bytes());
        let mut read = Member::read("sdb3".into(), second.store).unwrap();
        assert_eq!((read.root.clone(), read.tokens()), (first.root.clone(), first.tokens()));
        for secret in [Secret::Passphrase(b"one"), Secret::Random(&[7; 32])] {
            read.open(secret, 1 << 20).unwrap();
        }
        let size = read.volume.segment().size;
        assert_eq!(size, 0, "its data ends with the larger disk");
        assert!(read.copied("sdc3".into(), Memory::from(vec![0; 1 << 20])).is_err());
    }
}
