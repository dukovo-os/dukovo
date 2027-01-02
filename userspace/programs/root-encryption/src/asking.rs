// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening an encrypted root to mend it (ADR 0978), for Rescue and for the
//! install medium's Repair startup: the passphrase or the recovery key is
//! asked for on the terminal until it is right or whoever is there gives up,
//! and the kernel unlocks every disk it opens. The TPM is not asked: it
//! gives its secret to the system's own start alone.
//!
//! A root whose encryption in place was set up but not begun is still plain,
//! and is mounted as it is.

use std::fs::File;
use std::path::Path;

use luks::Store;
use sysapi::prompt::{self, Answer};
use zeroize::Zeroizing;

use crate::members::{self, Member, UNLOCKED};

/// Why the root stays locked.
const LOCKED: &str = "its disk is encrypted and was not unlocked";

/// The UUID of the root that the encrypted partition `name` holds; `None` if
/// it is not one.
#[must_use]
pub fn root_on(name: &str) -> Option<String> {
    let device = File::open(Path::new("/devices").join(name)).ok()?;
    Some(Member::read(name.to_owned(), device).ok()?.root.uuid)
}

/// Whether the kernel has the unlocked device of `name`.
#[must_use]
pub fn is_unlocked(name: &str) -> bool {
    Path::new("/kernel/block").join(format!("{name}{UNLOCKED}")).exists()
}

/// Asks for what opens `locked`, the disks of a root, unlocks them, and gives
/// the names of those that are mounted as they are, being plain still. `say`
/// is told what is wrong with an answer or a disk.
///
/// # Errors
///
/// Why the root cannot be used: nobody gave what opens it, or a disk did not
/// open.
pub fn open(
    mut locked: Vec<Member>,
    memory_kib: u64,
    say: &mut dyn FnMut(String),
) -> Result<Vec<String>, String> {
    let names: Vec<&str> = locked.iter().map(|member| member.name.as_str()).collect();
    println!("The Dukovo root is on an encrypted disk: {}.", names.join(", "));
    println!("Type its passphrase or recovery key, or just press Enter to go on without it.");
    let mut typed = || match prompt::ask("Passphrase or recovery key: ", false) {
        Ok(Answer::Line(line)) => {
            let line = Zeroizing::new(line);
            Some(Zeroizing::new(String::from_utf8_lossy(&line).into_owned()))
        }
        _ => None,
    };
    if !ask_until_open(&mut locked, memory_kib, &mut typed, say) {
        return Err(LOCKED.into());
    }
    let mut plain = Vec::new();
    for member in &locked {
        if !member.is_open() {
            say(format!("/devices/{} stays locked: nothing given opens it", member.name));
        } else if is_plain_still(member)? {
            plain.push(member.name.clone());
        } else if let Err(err) = member.unlock()
            && !is_unlocked(&member.name)
        {
            return Err(format!("/devices/{} was not unlocked: {err}", member.name));
        }
    }
    Ok(plain)
}

/// Whether nothing of `member`'s root is encrypted yet.
fn is_plain_still<S: Store>(member: &Member<S>) -> Result<bool, String> {
    if !member.volume.is_converting() {
        return Ok(false);
    }
    let failed = |why: String| format!("/devices/{}: {why}", member.name);
    let plain = member.nothing_encrypted().map_err(|err| failed(err.to_string()))?;
    plain
        .ok_or_else(|| failed("its record of the encryption in place is missing or changed".into()))
}

/// Asks with `typed` until what it gives opens one of `members`, telling
/// `say` what is wrong with each that does not; false once it gives nothing.
fn ask_until_open<S: Store>(
    members: &mut [Member<S>],
    memory_kib: u64,
    typed: &mut dyn FnMut() -> Option<Zeroizing<String>>,
    say: &mut dyn FnMut(String),
) -> bool {
    loop {
        let Some(secret) = typed().filter(|secret| !secret.is_empty()) else { return false };
        match members::open_typed(members, &secret, memory_kib) {
            Ok(()) => return true,
            Err(why) => say(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::RecoveryKey;
    use crate::tokens::Root;
    use luks::{Hash, Kdf, KdfChoice, Memory, Options, Volume};

    fn disk(secrets: &[&str]) -> Vec<Member<Memory>> {
        let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
        let store = Memory::from(vec![0; 32 << 20]);
        let (mut volume, key) = Volume::create(&store, &Options::default()).unwrap();
        for secret in secrets {
            let secret = luks::Secret::Passphrase(secret.as_bytes());
            volume.add_slot(&store, &key, secret, &fast).unwrap();
        }
        let uuid = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d".to_string();
        let root = Root { uuid, ..Root::default() };
        let member = Member::made("sda3".into(), store, volume, key, root).unwrap();
        // As it is found: not opened yet.
        vec![Member::read("sda3".into(), member.store).unwrap()]
    }

    /// Asks a disk that `right` and a recovery key open, answering with
    /// `answers` in turn: whether it opened, and what was said.
    fn asked(answers: &[&str], recovery: &str) -> (bool, Vec<String>) {
        let mut members = disk(&["right", recovery]);
        let mut answers = answers.iter();
        let mut typed = || answers.next().map(|answer| Zeroizing::new((*answer).to_string()));
        let mut said = Vec::new();
        let opened = ask_until_open(&mut members, 1 << 20, &mut typed, &mut |why| said.push(why));
        assert_eq!(members[0].is_open(), opened);
        (opened, said)
    }

    #[test]
    fn a_wrong_passphrase_is_asked_again_and_the_recovery_key_opens_too() {
        let recovery = RecoveryKey::new().unwrap().text();
        assert_eq!(
            asked(&["wrong", "right"], &recovery),
            (true, vec!["That passphrase is not right.".to_string()])
        );
        let spaced = recovery.replace('-', " ");
        assert_eq!(asked(&[&spaced], &recovery), (true, Vec::new()));
    }

    #[test]
    fn nothing_typed_or_no_console_leaves_the_disk_locked() {
        let recovery = RecoveryKey::new().unwrap().text();
        assert_eq!(asked(&["", "right"], &recovery), (false, Vec::new()));
        let (opened, said) = asked(&["wrong"], &recovery);
        assert!(!opened && said.len() == 1);
    }
}
