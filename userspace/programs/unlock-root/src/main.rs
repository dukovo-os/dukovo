// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! unlock-root(8): opens the encrypted disks the system is on while it
//! starts (ADR 0978), from the startup archive, before any disk is mounted.
//!
//! Spark runs it when a disk holds LUKS2, puts what it prints into the log
//! and waits for it. It ends with
//!
//! - 0 once the root's disks are open, each as `<name>-unlocked`, and
//!   also when no encrypted disk holds the root, which is then a plain one;
//! - 1 if nobody could be asked, or the kernel refused;
//! - [`POWER_OFF`] if somebody pressed a keyboard's power key while asked:
//!   the disks stay locked, and the computer is to be turned off, which
//!   Spark alone can do.
//!
//! The order is the TPM, then whoever is at the computer, in every place at
//! once ([`opening`], [`people`], [`screen`], [`serial`]), with a security
//! key if the disks have one ([`security_keys`], ADR 0990), beside the key
//! servers that the disks are bound to ([`network`], ADR 0983). While it
//! waits for them the start takes none of an update's tries ([`tries`]).
//! When a header names no key of the machine's own yet, one is made and left
//! in [`HANDED`] for Spark to put on the root, which is not mounted yet.
//!
//! When a disk does not open: each step says what it did in the log, whose
//! lines begin with `unlock-root:`, and the question says why it is asked.
//! The boot tests `encrypted-root`, `encrypted-key` and `encrypt-in-place`
//! cover it.

#![forbid(unsafe_code)]

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use radix_crypt::record::{Phase, SHIFT};
use root_encryption::members::{self, Member, UNLOCKED};
use root_encryption::{convert, machine};
use tpm2::Tpm;

use crate::network::Servers;
use crate::opening::{By, Opening, Standing};
use crate::people::Everywhere;
use crate::security_keys::SecurityKeys;
use crate::tries::OnDisk;

mod network;
mod opening;
mod people;
mod screen;
mod security_keys;
mod serial;
mod tries;
mod voice;

/// Where the machine's key is left for Spark, in memory, for root alone.
const HANDED: &str = "/tmp/unlock-root";

/// How long an answer waits after the third wrong one, and at most.
const DELAYS: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(30));

/// The status that asks for the computer to be turned off.
const POWER_OFF: u8 = 3;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Ended::PowerOff) => ExitCode::from(POWER_OFF),
        Err(Ended::Locked(why)) => {
            println!("unlock-root: the encrypted disk stays locked: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Why the disks stay locked.
enum Ended {
    PowerOff,
    Locked(String),
}

impl From<String> for Ended {
    fn from(why: String) -> Ended {
        Ended::Locked(why)
    }
}

fn run() -> Result<(), Ended> {
    let line = fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    let mut say = |what: String| println!("unlock-root: {what}");
    let mut members = members::find(named_root(&line).as_deref(), true, &mut say)
        .map_err(|err| format!("the disks cannot be listed: {err}"))?;
    if members.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = members.iter().map(|member| member.name.clone()).collect();
    println!(
        "unlock-root: the root {} is encrypted, on {}",
        members[0].root.uuid,
        names.join(", ")
    );

    let mut tpm = Tpm::open();
    let asking = members[0].root.clone();
    let servers = Servers::of(&members);
    let also = servers.as_ref().map(Servers::said);
    let keys = SecurityKeys::of(&members);
    let security_key = keys.is_some().then_some(Standing::Absent);
    let mut people = Everywhere::when_asked(move |people| {
        screen::add(people, asking);
        serial::add(people, &line);
        if let Some(servers) = servers {
            network::add(people, servers);
        }
        if let Some(keys) = keys {
            security_keys::add(people, keys);
        }
    });
    let by = Opening {
        people: &mut people,
        tries: &mut OnDisk::beside(&names),
        memory_kib: memory_kib(),
        delays: DELAYS,
        also,
        security_key,
        asked: false,
    }
    .open(&mut members, tpm.as_mut().map_err(|err| &*err))
    .map_err(|err| {
        if people::is_power_off(&err) { Ended::PowerOff } else { Ended::Locked(err.to_string()) }
    })?;
    match by {
        By::Tpm => println!("unlock-root: opened by the TPM"),
        By::Person(place) => println!("unlock-root: opened {place}"),
    }
    // Before the disks are: what runs from them may ask the TPM nothing.
    drop(tpm);

    for member in &mut members {
        if !member.is_open() {
            println!("unlock-root: /devices/{} stays locked: nothing given opens it", member.name);
            continue;
        }
        open_device(member).map_err(|why| format!("/devices/{}: {why}", member.name))?;
    }
    match machine::make_key(&mut members) {
        Ok(None) => {}
        Ok(Some(key)) => {
            hand_over(&key).map_err(|err| format!("the machine's key cannot be kept: {err}"))?;
        }
        // The system starts without: an update then cannot seal for itself.
        Err(err) => println!("unlock-root: made no key for the machine itself: {err}"),
    }
    Ok(())
}

/// Has the kernel open `member`. An encryption in place takes its first step
/// here, and what the root had in front goes: from then on nothing takes the
/// disk for a plain root, which Spark and the kernel look for next.
fn open_device(member: &mut Member) -> Result<(), String> {
    let record = member.record().map_err(|err| err.to_string())?;
    if member.volume.is_converting() && record.is_none() {
        return Err("its record of the encryption in place is missing or changed".into());
    }
    member.unlock().map_err(|err| err.to_string())?;
    if !member.volume.is_converting() {
        return Ok(());
    }
    if record.is_some_and(|record| record.phase == Phase::Whole) {
        let path = Path::new("/devices").join(format!("{}{UNLOCKED}", member.name));
        let moved = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|err| err.to_string())
            .and_then(|device| {
                convert::step(&device, SHIFT)
                    .map_err(|status| sysapi::kernel::io_error(status).to_string())
            });
        match moved {
            Ok(_) => member.volume.front_has_moved(),
            // All of it is plain still, and is used as it is.
            Err(why) => {
                println!("unlock-root: {} is not encrypted yet: {why}", member.name);
                return Ok(());
            }
        }
    }
    let front = convert::has_front(&member.store);
    if front.map_err(|err| err.to_string())? {
        convert::wipe_front(&member.store, &member.volume).map_err(|err| err.to_string())?;
        println!("unlock-root: {} holds no plain start of the root any more", member.name);
    }
    Ok(())
}

/// Leaves the machine's key for Spark.
fn hand_over(key: &machine::Key) -> std::io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(HANDED)?;
    let path = Path::new(HANDED).join("machine.key");
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(&key[..])
}

/// The root that the boot menu names, `root=UUID=`, in lowercase.
fn named_root(line: &str) -> Option<String> {
    let words = line.split_ascii_whitespace().take_while(|word| *word != "--");
    let named = words.filter_map(|word| word.strip_prefix("root=UUID=")).last();
    named.map(str::to_ascii_lowercase)
}

/// The most memory a passphrase's derivation may take: what is free, in
/// KiB. Nothing else runs yet.
fn memory_kib() -> u64 {
    let text = fs::read_to_string("/processes/meminfo").unwrap_or_default();
    let free = text.lines().find_map(|line| line.strip_prefix("free:"));
    free.and_then(|free| free.split_whitespace().next()?.parse().ok()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::named_root;

    #[test]
    fn the_last_root_named_for_the_kernel_counts() {
        let line = "quiet root=UUID=AB-1 root=UUID=CD-2 -- root=UUID=ef-3";
        assert_eq!(named_root(line).as_deref(), Some("cd-2"));
        assert_eq!(named_root("quiet -- root=UUID=ef-3"), None);
    }
}
