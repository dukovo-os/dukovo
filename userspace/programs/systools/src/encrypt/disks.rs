// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The disks the running system's root is encrypted on, and keeping what
//! opens them in step with the system: the TPM's secrets, sealed to what
//! starts the computer next (ADR 0979), and how the start asks for the
//! passphrase (ADR 0978).

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;

use luks::{Secret, Store};
use root_encryption::machine::Files;
use root_encryption::members::{self, Member, UNLOCKED};
use root_encryption::predict::{self, Installed};
use root_encryption::tokens::{self, Token};
use root_encryption::{Lock, seal};
use slots::Slot;
use sysapi::mounts;
use toml::Value;
use tpm2::Tpm;

use super::key_servers;
use crate::sysupdate::place::{self, Root};
use crate::util::{Fail, fail, failed};
use crate::{blockdev, df};

/// The settings the start asks with: those of the consoles and the screen
/// reader, and the switches of the sign-in's accessibility menu.
const CONSOLES: &str = "/system/settings/console/accessibility.toml";
const READER: &str = "/system/state/reader/reader.toml";
const SIGN_IN: &str = "/system/state/sessiond/access";

/// Whether the root runs from encrypted disks.
pub(super) fn is_encrypted(root: &Root) -> bool {
    root.disk.ends_with(UNLOCKED)
}

/// The partition that `device`, `sda3-unlocked` or `sda3`, is on.
pub(super) fn partition(device: &str) -> &str {
    mounts::under(device).unwrap_or(device)
}

/// The encrypted disks of the root, while no other program changes their
/// headers.
pub(super) struct Disks {
    pub members: Vec<Member>,
    /// What the root keeps of its encryption.
    pub files: Files,
    _alone: Lock,
}

impl Disks {
    /// Those of `root`, each opened if the machine's key opens it.
    ///
    /// # Errors
    ///
    /// If there are none, or they cannot be read.
    pub fn of(root: &Root) -> Result<Disks, String> {
        let alone = Lock::take().map_err(|err| format!("another program has the disks: {err}"))?;
        let found = members::find(Some(&root.uuid), true, &mut |why| eprintln!("encrypt: {why}"));
        let mut members = found.map_err(|err| format!("the disks cannot be listed: {err}"))?;
        // A copy of the system's disk that is plugged in says the same.
        members.retain(|member| root.partitions.iter().any(|on| partition(on) == member.name));
        if members.is_empty() {
            return Err("the system's disk is not encrypted".into());
        }
        let files = Files::of(Path::new("/"));
        match files.key() {
            Ok(Some(key)) => {
                // None it opens is what `is_open` says.
                let _ = members::open_all(&mut members, Secret::Random(&key[..]), 0);
            }
            Ok(None) => {}
            Err(err) => eprintln!("encrypt: the machine's key cannot be read: {err}"),
        }
        Ok(Disks { members, files, _alone: alone })
    }

    /// Whether every one was opened.
    pub fn is_open(&self) -> bool {
        self.members.iter().all(Member::is_open)
    }

    /// Takes the machine's key from the headers of the disks it does not
    /// open, as after the settings and the state of an older day were put
    /// back: the next start then makes a new one.
    fn give_up_key(&mut self) -> Result<(), root_encryption::Error> {
        for member in self.members.iter_mut().filter(|member| !member.is_open()) {
            member.remove(|token| matches!(token, Token::Machine(_)))?;
        }
        Ok(())
    }

    /// Writes how the start asks for the passphrase into the headers.
    fn keep_asking(&mut self) -> Result<(), root_encryption::Error> {
        let found = key_servers::network(&self.members);
        for member in &mut self.members {
            let network = found.clone().unwrap_or_else(|| member.root.network.clone());
            let root = tokens::Root { network, ..asking(&member.root.uuid) };
            member.keep_root(root)?;
        }
        Ok(())
    }
}

/// Gives each of `members` a keyslot that opens with `secret`, and the token
/// that `token` makes of the keyslot's number. On a failure none keeps it:
/// what opens only one disk of a mirror opens nothing.
pub(super) fn add_to_all<S: Store>(
    members: &mut [Member<S>],
    secret: &[u8],
    token: impl Fn(u32) -> Token,
) -> Result<(), Fail> {
    let is_it = |other: &Token| other.keyslot().is_some_and(|slot| *other == token(slot));
    for at in 0..members.len() {
        let Err(err) = members[at].add(secret, &token) else { continue };
        let why = fail(format!("{}: {err}", members[at].name));
        for member in &mut members[..at] {
            if let Err(err) = member.remove(is_it) {
                eprintln!("encrypt: {}: {err}", member.name);
            }
        }
        return Err(why);
    }
    Ok(())
}

/// What the Btrfs mounted over `path` takes of the partition `device` that
/// joins it: the partition itself, but for the root of a system whose disk
/// is encrypted. Its new disk is encrypted as the others are and opened, so
/// that nothing of the root is written to it in plain and the next start
/// opens it with them.
///
/// # Errors
///
/// If the root's own disks cannot be read, are still being encrypted, or
/// the partition is in use or cannot be written.
pub(crate) fn joining(path: &Path, device: &OsStr) -> Result<OsString, Fail> {
    let Ok(root) = place::root() else { return Ok(device.to_owned()) };
    let path = fs::canonicalize(path).map_err(|err| failed(&path.display(), err))?;
    let mounts = mounts::mounts().map_err(|err| failed(&"/processes/mounts", err))?;
    let on_root =
        df::mount_of(&mounts, &path).is_some_and(|on| root.partitions.contains(&on.source));
    if !is_encrypted(&root) || !on_root {
        return Ok(device.to_owned());
    }
    let opened = blockdev::open(device, true, None)?;
    let Some(name) = opened.name.clone().filter(|name| !name.ends_with(UNLOCKED)) else {
        return Ok(device.to_owned());
    };
    super::refuse_in_use(&opened, false)?;
    let disks = Disks::of(&root).map_err(fail)?;
    let like = disks.members.iter().find(|member| member.is_open());
    let like = like.ok_or_else(|| {
        fail("the machine's own key does not open the system's disk: restart first".into())
    })?;
    let joined = like.copied(name.clone(), opened.file);
    joined.and_then(|member| member.unlock()).map_err(|err| fail(format!("{name}: {err}")))?;
    println!("{name} is encrypted as the system's other disks are");
    Ok(format!("/devices/{name}{UNLOCKED}").into())
}

/// How the start asks for the passphrase of the root `uuid`: in the
/// keyboard's layout, and as the consoles and the sign-in help to read.
pub(super) fn asking(uuid: &str) -> tokens::Root {
    let table = |path| -> toml::Table {
        fs::read_to_string(path).ok().and_then(|text| text.parse().ok()).unwrap_or_default()
    };
    let (consoles, reader) = (table(CONSOLES), table(READER));
    let sign_in = fs::read_to_string(SIGN_IN).unwrap_or_default();
    let aid = |word: &str| sign_in.lines().any(|line| line.trim() == word);
    let size = consoles.get("text-size").and_then(Value::as_str).unwrap_or_default();
    let larger = if aid("larger-text") { "larger" } else { "" };
    tokens::Root {
        uuid: uuid.into(),
        layout: keymap::chosen().unwrap_or_default(),
        text_size: if size.is_empty() || size == "normal" { larger } else { size }.into(),
        high_contrast: aid("high-contrast"),
        speech: aid("screen-reader") || reader.get("on").and_then(Value::as_bool) == Some(true),
        network: None,
    }
}

/// Keeps the headers in step with the system that runs: seals what the TPM
/// is to open the disks with to each way the computer may start next, and
/// writes how it asks for the passphrase if it does not.
///
/// # Errors
///
/// Why the TPM will not open them, or the headers cannot be written. What
/// was sealed before stays then.
pub(super) fn follow(root: &Root) -> Result<(), String> {
    let mut disks = Disks::of(root)?;
    disks.keep_asking().map_err(|err| err.to_string())?;
    if !disks.is_open() {
        disks.give_up_key().map_err(|err| err.to_string())?;
        return Err("the machine's own key does not open the disk; the next start makes a new \
                    one"
        .into());
    }
    let how = disks.files.tpm().map_err(|err| format!("how the TPM is asked: {err}"))?;
    let Some(how) = how else {
        return seal::forget(&mut disks.members).map_err(|err| err.to_string());
    };
    let mut tpm = Tpm::open().map_err(|err| err.to_string())?;
    let wanted = wanted(root, &mut tpm)?;
    seal::reseal(&mut tpm, &mut disks.members, &wanted, &how).map_err(|err| err.to_string())
}

/// The ways the computer may start next, as the TPM will see them.
///
/// # Errors
///
/// Why that cannot be told on this computer.
pub(super) fn wanted(root: &Root, tpm: &mut Tpm) -> Result<Vec<seal::Wanted>, String> {
    let installed = [Slot::A, Slot::B].map(|slot| Installed { slot, folder: root.slot(slot) });
    predict::next_starts(tpm, &installed, true)
}
