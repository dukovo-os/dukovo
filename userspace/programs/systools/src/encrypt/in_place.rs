// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `encrypt system`: has the system's own disk encrypted where it is (ADR
//! 0982). Nothing of it is moved here. The root is made a little smaller,
//! and each of its disks gets a LUKS2 header around what the root has in
//! front; from the next start on the disks are opened by it, and the
//! service encrypts them while they are used ([`super::keeper`]). Until
//! that start, `--cancel` takes the headers back.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::FileExt as _;

use luks::{Secret, Volume};
use radix_abi::directory;
use radix_abi::errors::File as FileError;
use root_encryption::machine::{Files, Tpm as Asked};
use root_encryption::members::Member;
use root_encryption::predict::Installed;
use root_encryption::recovery::RecoveryKey;
use root_encryption::tokens::Token;
use root_encryption::{Lock, convert};
use slots::Slot;

use super::{Options, disks, new_kdf, new_passphrase, system};
use crate::secureboot::passphrase::Passphrase;
use crate::sysupdate::place::{self, Root};
use crate::util::{self, Fail, fail, failed};
use crate::{device, prompt, swap, sys};

/// The least a partition has for its root to be worth it: smaller ones are
/// of installs for tests.
const LEAST: u64 = 1 << 30;

/// A disk of the root, before it is encrypted.
struct Plain {
    name: String,
    store: File,
    /// Its number in the Btrfs.
    devid: u64,
    /// The bytes the root may have on it.
    size: u64,
}

/// Why the root cannot be encrypted in place, if it cannot; for `encrypt
/// status system` as well.
pub(super) fn refusal(root: &Root) -> Option<String> {
    if disks::is_encrypted(root) {
        return Some("the system's disk is encrypted already: encrypt status system".into());
    }
    if util::kernel_word("loader=").as_deref() != Some("dukovo") {
        return Some(
            "only a computer that starts with UEFI, by Dukovo's boot manager, can have its \
             system's disk encrypted"
                .into(),
        );
    }
    None
}

/// What `name`'s header says, if `encrypt system` put one there before.
pub(super) fn prepared(name: &str) -> Option<Volume> {
    let store = File::open(format!("/devices/{name}")).ok()?;
    Volume::read_any(&store).ok().filter(Volume::is_converting)
}

/// Whether `volume` says that it holds the root, without which a start
/// takes no notice of it.
pub(super) fn is_told(volume: &Volume) -> bool {
    let tokens = volume.tokens();
    tokens.iter().any(|(_, token)| matches!(Token::read(token), Some(Token::Root(_))))
}

pub(super) fn begin(options: &Options) -> Result<i32, Fail> {
    let root = place::root()?;
    if let Some(why) = refusal(&root) {
        return Err(fail(why));
    }
    if root.partitions.iter().filter_map(|name| prepared(name)).any(|volume| is_told(&volume)) {
        return Err(fail(
            "the system's disk is encrypted from the next start on: restart, or take it back \
             with encrypt system --cancel"
                .into(),
        ));
    }
    let plain = plain_disks(&root)?;
    let previous = previous_that_cannot_start(&root)?;
    let tpm = uses_tpm(&root, options)?;
    if !options.yes {
        explain(&plain, previous.as_deref())?;
    }
    let passphrase = new_passphrase(options.passphrase_file.as_deref(), "the system's disk")?;
    let recovery = RecoveryKey::new().map_err(|err| fail(err.to_string()))?;
    system::hand_out(&recovery, options)?;

    // No update builds a slot, and no other program changes a header, while
    // this does.
    let _stage = place::lock()?;
    if let Some(name) = previous {
        let (_, state) = place::state(&root)?;
        place::write_both(&root, state.forget(root.running.other()))?;
        eprintln!("encrypt: {name} does not start any more");
    }
    wipe_swap()?;
    let alone = Lock::take().map_err(|err| failed(&"the headers' lock", err))?;
    shrink(&root, &plain)?;
    if let Err(err) = prepare(&root, plain, &passphrase, &recovery, tpm) {
        // A header that says no root is taken back here, and any other by
        // the same command that a person has.
        drop(alone);
        let _ = take_back(&root);
        return Err(fail(format!("nothing is encrypted: {err}")));
    }
    if !options.json {
        writeln!(
            io::stdout(),
            "Restart to begin. The start asks for the passphrase, and the disk is encrypted \
             while the computer is used, which encrypt status system follows. Until the restart, \
             encrypt system --cancel takes it back."
        )?;
    }
    Ok(0)
}

/// The disks of `root`, opened to change them.
fn plain_disks(root: &Root) -> Result<Vec<Plain>, Fail> {
    let open = |name: &String| {
        let path = format!("/devices/{name}");
        let store = OpenOptions::new().read(true).write(true).open(&path);
        let store = store.map_err(|err| failed(&path, err))?;
        let len = luks::Store::len(&store).map_err(|err| failed(&path, err))?;
        if len < LEAST {
            let least = util::human(LEAST, false);
            return Err(fail(format!("{name} is smaller than {least}: it is not encrypted")));
        }
        let devid = device::devid_of(name)
            .ok_or_else(|| fail(format!("{name} holds no part of the root that can be read")))?;
        Ok(Plain { name: name.clone(), store, devid, size: convert::room(len) })
    };
    root.partitions.iter().map(open).collect()
}

/// The name of the system in the other slot, if that could start and could
/// not open an encrypted disk: a release from before there were any.
fn previous_that_cannot_start(root: &Root) -> Result<Option<String>, Fail> {
    let other = root.running.other();
    let (_, state) = place::state(root)?;
    let unlocks = |slot: Slot| Installed { slot, folder: root.slot(slot) }.unlocks();
    if !unlocks(root.running) {
        return Err(fail("this version of Dukovo cannot start from an encrypted disk".into()));
    }
    if !state.names(other) || unlocks(other) {
        return Ok(None);
    }
    if state.trying == Some(other) {
        return Err(fail(format!(
            "{} is to be tried at the next start and cannot start from an encrypted disk: take \
             it back first, with sysupdate unstage",
            place::named(root, other)
        )));
    }
    Ok(Some(place::named(root, other)))
}

/// Whether the TPM is to open the disk later: as the options say, or as is
/// answered, if it can.
fn uses_tpm(root: &Root, options: &Options) -> Result<bool, Fail> {
    if options.tpm == Some(false) {
        return Ok(false);
    }
    let can = tpm2::Tpm::open()
        .map_err(|err| err.to_string())
        .and_then(|mut tpm| disks::wanted(root, &mut tpm).map(drop));
    match (can, options.tpm) {
        (Ok(()), Some(true)) => Ok(true),
        (Err(why), Some(true)) => {
            Err(fail(format!("the TPM cannot open this computer's disk: {why}")))
        }
        (Ok(()), _) if !options.yes => Ok(prompt::confirm(
            "Should this computer's TPM open the disk at each start, without the passphrase, as \
             long as nobody changes what starts it?",
        )),
        _ => Ok(false),
    }
}

/// Says what is about to happen and has it confirmed.
fn explain(plain: &[Plain], previous: Option<&str>) -> Result<(), Fail> {
    let names: Vec<&str> = plain.iter().map(|disk| disk.name.as_str()).collect();
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "This encrypts the system's disk ({}) where it is: the system, the home folders and the \
         free space. Nothing is lost by it, also if the power fails, but a disk that is about to \
         break may break: have a backup.",
        names.join(" and ")
    )?;
    if let Some(name) = previous {
        writeln!(
            out,
            "{name}, the previous version, cannot start from an encrypted disk, so there is none \
             to go back to until the next update."
        )?;
    }
    drop(out);
    if prompt::confirm("Go on?") { Ok(()) } else { Err(fail("nothing was changed".into())) }
}

/// Turns off each swap area and writes zeros over it, since it holds what
/// was in memory; from the next start on it is encrypted as well.
fn wipe_swap() -> Result<(), Fail> {
    for path in swap::areas()? {
        swap::off(&path)
            .map_err(|why| fail(format!("{path}: swap cannot be turned off: {}", why.message)))?;
        eprintln!("encrypt: writing over the swap area {path}");
        let store = OpenOptions::new().read(true).write(true).open(&path);
        let store = store.map_err(|err| failed(&path, err))?;
        let wipe = || {
            let len = luks::Store::len(&store)?;
            let zeros = vec![0; 4 << 20];
            // The first page is the area's name, which it is found by.
            let mut at = 4096;
            while at < len {
                let some = (len - at).min(zeros.len() as u64);
                store.write_all_at(&zeros[..some as usize], at)?;
                at += some;
            }
            store.sync_all()
        };
        wipe().map_err(|err| failed(&path, err))?;
    }
    Ok(())
}

/// Makes the root small enough for each of `plain` to take a header, or
/// leaves it as large as it was.
fn shrink(root: &Root, plain: &[Plain]) -> Result<(), Fail> {
    for (at, disk) in plain.iter().enumerate() {
        let Err(why) = resize(root, disk.devid, disk.size) else { continue };
        for done in &plain[..at] {
            let _ = resize(root, done.devid, ALL);
        }
        return Err(fail(format!(
            "the root on {} cannot be made 32 MiB smaller: {why}",
            disk.name
        )));
    }
    Ok(())
}

/// The size of a part of the root that has all of its partition.
const ALL: u64 = 0;

/// Sizes the part of the root on the disk `devid`.
fn resize(root: &Root, devid: u64, size: u64) -> Result<(), String> {
    let top = sys::open_control(&root.path("")).map_err(|err| util::strip_os_error(&err))?;
    let done = directory::resize_disk(&sys::SYS, sys::slot_of(top.as_raw_fd()), devid, size);
    done.map(drop).map_err(|status| match FileError::from_status(status) {
        Some(FileError::NoSpace) => "it has too little free space".into(),
        _ => util::strip_os_error(&sys::io_error(status)),
    })
}

/// Writes the headers of `plain`. Which root they hold is said last, and by
/// then all else is there: a start takes no notice of one that does not.
fn prepare(
    root: &Root,
    plain: Vec<Plain>,
    passphrase: &Passphrase,
    recovery: &RecoveryKey,
    tpm: bool,
) -> Result<(), root_encryption::Error> {
    let kdf = new_kdf();
    let mut made = Vec::new();
    for Plain { name, store, size, .. } in plain {
        let options = luks::Options { discards: true, in_place: true, ..luks::Options::default() };
        let (mut volume, key) = Volume::create(&store, &options)?;
        volume.add_slot(&store, &key, Secret::Passphrase(passphrase.bytes()), &kdf)?;
        let text = recovery.text();
        let keyslot = volume.add_slot(&store, &key, Secret::Random(text.as_bytes()), &kdf)?;
        volume.set_token(&store, None, Token::Recovery(keyslot).write())?;
        convert::begin(&store, &key, size)?;
        made.push((name, store, volume, key));
    }
    // Not with a PIN, whose proof would lie on the plain disk.
    Files::of("/".as_ref()).keep_tpm(tpm.then(Asked::default).as_ref())?;
    for (name, store, volume, key) in made {
        Member::made(name, store, volume, key, disks::asking(&root.uuid))?;
    }
    Ok(())
}

/// `encrypt system --cancel`.
pub(super) fn cancel() -> Result<i32, Fail> {
    let root = place::root()?;
    if disks::is_encrypted(&root) {
        return Err(fail(
            "the system started from its encrypted disk: that is not taken back".into(),
        ));
    }
    let found = take_back(&root)?;
    writeln!(
        io::stdout(),
        "{}",
        if found {
            "The system's disk stays as it was. Swap is on again after the next start."
        } else {
            "The system's disk was not about to be encrypted."
        }
    )?;
    Ok(0)
}

/// Takes the headers of the disks of `root` away, and gives it back the
/// room they had; whether there were any.
fn take_back(root: &Root) -> Result<bool, Fail> {
    let _alone = Lock::take().map_err(|err| failed(&"the headers' lock", err))?;
    let mut found = false;
    for name in &root.partitions {
        let problem = |err: &dyn std::fmt::Display| fail(format!("{name}: {err}"));
        if let Some(volume) = prepared(name) {
            let store = OpenOptions::new().read(true).write(true).open(format!("/devices/{name}"));
            volume.take_back(&store.map_err(|err| problem(&err))?).map_err(|err| problem(&err))?;
            found = true;
        }
        if let Some(devid) = device::devid_of(name) {
            resize(root, devid, ALL).map_err(|err| problem(&err))?;
        }
    }
    let kept = Files::of("/".as_ref()).keep_tpm(None);
    kept.map_err(|err| fail(err.to_string()))?;
    Ok(found)
}
