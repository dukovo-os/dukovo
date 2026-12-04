// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secureboot sign`: adds the owner's db signature beside Dukovo's on
//! the boot programs of every EFI system partition, so that a machine
//! whose db holds the owner's certificate starts them (ADR 0967; design
//! 1.2 step 1b, 5.3).
//!
//! The work is made in two steps that the tests reach apart: [`survey`]
//! reads each program of [`programs::paths`] and says whether the owner's
//! signature vouches for it, and [`plan`] gives each program that lacks
//! it the bytes to write: the program as it is, with the owner's signature
//! added to the ones it has. [`write`] replaces each file the way the
//! stage does (a file beside it, read back, the old one removed, the new
//! one renamed), checks that what it reads back verifies against the
//! owner's db certificate, and says what it did to each file. A stop
//! names the files signed before it, and running `sign` again completes
//! the rest, since it skips what is signed. A boot program that no
//! signature can cover (its PE headers or certificate table do not read)
//! is said and passed over, and `sign` then fails once the others are
//! signed: a machine that checks only the owner's db would not start it.
//!
//! Other work that must end up signed (a held boot manager, a held Rescue)
//! is an [`Item`] beside these and goes through [`write`] too.
//!
//! The fallback path `EFI/BOOT/BOOTX64.EFI` is signed only when it is
//! Dukovo's boot manager, the same file as `EFI/Dukovo/boot.efi` without
//! its signatures: a loader of another system there is the owner's to
//! sign, and is named in the output.

use authenticode::cert::Certificate;
use authenticode::{Signer, pe, pkcs7};

use super::programs::{self, WINDOWS};
use crate::sysupdate::esp_slot::Partition;
use crate::sysupdate::keep_boot::{self, FALLBACK, MANAGER};

/// Whether a program carries a signature the owner's db certificate
/// vouches for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// It does.
    Signed,
    /// It does not, and `sign` signs it.
    Unsigned,
    /// It is not the owner's to sign here, and why.
    Left(String),
    /// It is a boot program of the system that no signature covers, and
    /// why: the firmware would refuse it.
    Damaged(String),
}

/// A program found on a partition.
#[derive(Debug)]
pub(crate) struct Found {
    /// Its partition's place in the list given to [`survey`].
    pub partition: usize,
    /// Its path on the partition.
    pub path: String,
    /// Its bytes.
    pub image: Vec<u8>,
    /// Whether it needs the owner's signature.
    pub state: State,
}

/// What [`write`] does to a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Work {
    /// It is signed already.
    Signed,
    /// It is replaced by these bytes.
    Write(Vec<u8>),
    /// It stays as it is, for the reason.
    Left(String),
    /// It cannot be signed, for the reason ([`State::Damaged`]).
    Damaged(String),
}

/// One file of a partition and what is done to it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Item {
    /// Its partition's place in the list given to [`write`].
    pub partition: usize,
    /// Its path on the partition.
    pub path: String,
    /// What is done to it.
    pub work: Work,
}

/// `vda1: EFI/Dukovo/boot.efi`, for messages.
pub(crate) fn place(partitions: &[Box<dyn Partition>], partition: usize, path: &str) -> String {
    format!("{}: {path}", partitions[partition].name())
}

/// Every boot program of `partitions` that the owner signs, and whether
/// the certificate `db` (DER) vouches for it. The Windows Boot Manager is
/// not one.
///
/// # Errors
///
/// The reason, when a partition cannot be read, `db` is not a
/// certificate, or no partition holds a program.
pub(crate) fn survey(partitions: &[Box<dyn Partition>], db: &[u8]) -> Result<Vec<Found>, String> {
    let trusted = [Certificate::parse(db).map_err(|err| format!("the db certificate: {err}"))?];
    let mut found = Vec::new();
    for (index, partition) in partitions.iter().enumerate() {
        let manager = read(partition.as_ref(), MANAGER)?;
        for path in programs::paths().into_iter().filter(|path| path != WINDOWS) {
            let Some(image) = read(partition.as_ref(), &path)? else { continue };
            let state = if path == FALLBACK && !is_dukovo_manager(&image, manager.as_deref()) {
                State::Left(String::from("a loader that is not Dukovo's boot manager"))
            } else {
                match pe::verify(&image, &trusted) {
                    Ok(_) => State::Signed,
                    Err(authenticode::Error::NotVerified(_)) => State::Unsigned,
                    Err(err) => State::Damaged(format!("not a program a signature covers: {err}")),
                }
            };
            found.push(Found { partition: index, path, image, state });
        }
    }
    if found.is_empty() {
        return Err(String::from(
            "no EFI system partition holds a boot program: `boot-setup status` shows what each \
             holds",
        ));
    }
    Ok(found)
}

fn read(partition: &dyn Partition, path: &str) -> Result<Option<Vec<u8>>, String> {
    let name = partition.name();
    let bytes =
        partition.read(path, programs::MOST + 1).map_err(|why| format!("{name}: {path}: {why}"))?;
    match bytes {
        Some(bytes) if bytes.len() > programs::MOST => {
            Err(format!("{name}: {path} is larger than any program of a system"))
        }
        other => Ok(other),
    }
}

/// Whether `loader` is Dukovo's boot manager: the same file as `manager`,
/// the partition's `EFI/Dukovo/boot.efi`, without its signatures.
fn is_dukovo_manager(loader: &[u8], manager: Option<&[u8]>) -> bool {
    let Some(manager) = manager else { return false };
    matches!((pe::strip(loader), pe::strip(manager)), (Ok(a), Ok(b)) if a == b)
}

/// The places of the programs that `db` (DER) does not vouch for yet,
/// damaged ones among them.
///
/// # Errors
///
/// As [`survey`].
pub(crate) fn unsigned(
    partitions: &[Box<dyn Partition>],
    db: &[u8],
) -> Result<Vec<String>, String> {
    Ok(survey(partitions, db)?
        .into_iter()
        .filter(|program| matches!(program.state, State::Unsigned | State::Damaged(_)))
        .map(|program| place(partitions, program.partition, &program.path))
        .collect())
}

/// The work of `sign`: for each program of [`survey`], that it is signed,
/// that it is left alone, or the program with `key`'s signature added to
/// the ones it has.
///
/// # Errors
///
/// As [`survey`], and the reason when a program cannot be signed.
pub(crate) fn plan(
    partitions: &[Box<dyn Partition>],
    key: &dyn Signer,
) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    for program in survey(partitions, key.certificate())? {
        let work = match program.state {
            State::Signed => Work::Signed,
            State::Left(why) => Work::Left(why),
            State::Damaged(why) => Work::Damaged(why),
            State::Unsigned => Work::Write(signed(&program.image, key).map_err(|why| {
                format!("{}: {why}", place(partitions, program.partition, &program.path))
            })?),
        };
        items.push(Item { partition: program.partition, path: program.path, work });
    }
    Ok(items)
}

/// `image` with `key`'s signature added at the end of the certificate
/// table, which keeps the signatures it has: for [`run`], and for a held
/// boot manager, which is signed before it is written
/// ([`keep_boot::put_signed`]).
pub(crate) fn signed(image: &[u8], key: &dyn Signer) -> Result<Vec<u8>, String> {
    let hash = pe::image_hash(image).map_err(|err| err.to_string())?;
    let signature = pkcs7::authenticode(&hash, key, &[]).map_err(|err| err.to_string())?;
    pe::add_signature(image, &signature).map_err(|err| err.to_string())
}

/// The name a file is written under beside `path`: its last extension
/// replaced by `.NEW`, as the boot manager's is, in the same folder.
fn temp_name(path: &str) -> String {
    let (folder, name) = path.rsplit_once('/').map_or(("", path), |(folder, name)| (folder, name));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    if folder.is_empty() { format!("{stem}.NEW") } else { format!("{folder}/{stem}.NEW") }
}

/// Makes each item's change on its partition, in order, and says one line
/// of `say` for each file: signed, already signed, left alone and why, or
/// that it cannot be signed and why. A file written is read back and
/// checked against `db`, the owner's db certificate in DER.
///
/// # Errors
///
/// The reason, naming the files signed before the one that failed and
/// that running `sign` again completes it; or, once every other file is
/// done, the files that cannot be signed.
pub(crate) fn write(
    partitions: &mut [Box<dyn Partition>],
    items: &[Item],
    db: &[u8],
    say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let mut done: Vec<String> = Vec::new();
    let mut damaged: Vec<String> = Vec::new();
    for item in items {
        let at = place(partitions, item.partition, &item.path);
        match &item.work {
            Work::Signed => say(&format!("{at}: already signed")),
            Work::Left(why) => say(&format!("{at}: left alone: {why}")),
            Work::Damaged(why) => {
                say(&format!("{at}: cannot be signed: {why}"));
                damaged.push(at);
            }
            Work::Write(bytes) => {
                if let Err(why) = write_one(partitions[item.partition].as_mut(), item, bytes, db) {
                    return Err(stopped(&why, &done));
                }
                say(&format!("{at}: signed"));
                done.push(at);
            }
        }
    }
    if damaged.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} cannot be signed: the file is damaged, and a machine whose db holds only your \
         certificate would not start it. Repair startup, on the install stick's menu, writes \
         the boot manager and the slots' startup files again, and the next update writes \
         Rescue's; then run `secureboot sign` again",
        damaged.join(", ")
    ))
}

fn write_one(
    partition: &mut dyn Partition,
    item: &Item,
    bytes: &[u8],
    db: &[u8],
) -> Result<(), String> {
    let trusted = [Certificate::parse(db).map_err(|err| format!("the db certificate: {err}"))?];
    keep_boot::replace(partition, &item.path, &temp_name(&item.path), bytes)?;
    let name = partition.name().to_string();
    let back = partition
        .read(&item.path, bytes.len() + 1)
        .map_err(|why| format!("{name}: {}: {why}", item.path))?
        .ok_or_else(|| format!("{name}: {} is not there after it was written", item.path))?;
    pe::verify(&back, &trusted)
        .map(|_| ())
        .map_err(|err| format!("{name}: {} does not verify against your db key: {err}", item.path))
}

fn stopped(why: &str, done: &[String]) -> String {
    let before = if done.is_empty() {
        String::from("Nothing was signed before it.")
    } else {
        format!("Signed before it: {}.", done.join(", "))
    };
    format!("{why}. {before} Running `secureboot sign` again completes the rest.")
}

/// `secureboot sign`: signs every program of `partitions` that `key`'s
/// certificate does not vouch for yet, and says a line for each file.
///
/// # Errors
///
/// As [`plan`] and [`write`].
pub(crate) fn run(
    partitions: &mut [Box<dyn Partition>],
    key: &dyn Signer,
    say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let items = plan(partitions, key)?;
    write(partitions, &items, key.certificate(), say)
}

#[cfg(test)]
mod tests;
