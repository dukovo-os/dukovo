// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The new system's root encrypted (ADRs 0978 and 0979). Each root
//! partition becomes a LUKS2 volume that the passphrase, the recovery key
//! and the machine's own key open, and the Btrfs is made on its unlocked
//! device. A mirror's two get the same of each. The machine's key and
//! whether the TPM is to open the disk are kept on the new root, and with
//! the TPM a secret of it is sealed here, so that the first start asks for
//! nothing.
//!
//! When an encrypted install fails, the log says which step and device; a
//! TPM that could not be set up does not fail it, and its line says that
//! the first start asks for the passphrase. `encrypt status system` on the
//! installed system says what opens its disk.

use std::fs::OpenOptions;
use std::path::Path;
use std::time::{Duration, Instant};

use luks::{KdfChoice, Options, Store, Volume};
use root_encryption::machine::{self as kept, Files, Tpm as Asked};
use root_encryption::members::{self, Member, UNLOCKED};
use root_encryption::predict::{self, Installed};
use root_encryption::seal;
use root_encryption::tokens::{self, Token};
use slots::Slot;

use crate::answers::{Answers, Encryption, TextSize};
use crate::disks;
use crate::log::Log;
use crate::machine;

/// How long a new passphrase's key derivation takes, as encrypt(8) has it.
const UNLOCKING_TAKES: Duration = Duration::from_secs(2);

/// How long locking waits for what the last step still holds.
const RELEASE_WAIT: Duration = Duration::from_secs(5);

/// The bytes a partition gives to the volume's header.
pub(crate) const HEADER: u64 = 16 << 20;

/// Refuses an encrypted disk where it could never be opened: on a computer
/// that did not start by UEFI (`uefi`), and from a release whose startup
/// has nothing to open it with (`unlocks`).
///
/// # Errors
///
/// Which of the two it is.
pub(crate) fn check(uefi: bool, unlocks: bool) -> Result<(), String> {
    if !uefi {
        return Err("encryption: this computer starts with BIOS, and an encrypted disk needs \
                    UEFI"
            .into());
    }
    if !unlocks {
        return Err("encryption: this release cannot start from an encrypted disk".into());
    }
    Ok(())
}

/// What a person or a program opens the new volumes with.
struct Opening<'a> {
    passphrase: &'a str,
    /// The recovery key's text, if a person is there to be shown it.
    recovery: Option<&'a str>,
}

/// Makes a volume of each of `stores`, named, with the same keyslots on
/// all, their keys derived as `kdf` says. No header says yet which root it
/// holds, so no start takes it for one.
fn create<S: Store>(
    stores: Vec<(String, S)>,
    opening: &Opening<'_>,
    kdf: &KdfChoice,
) -> Result<(Vec<Member<S>>, kept::Key), String> {
    let mut made = Vec::new();
    for (name, store) in stores {
        let problem = |err: &dyn std::fmt::Display| format!("encrypting {name}: {err}");
        let options = Options { discards: true, ..Options::default() };
        let (volume, key) = Volume::create(&store, &options).map_err(|err| problem(&err))?;
        let mut member = Member::made(name.clone(), store, volume, key, tokens::Root::default())
            .map_err(|err| problem(&err))?;
        member.add_passphrase(opening.passphrase.as_bytes(), kdf).map_err(|err| problem(&err))?;
        if let Some(recovery) = opening.recovery {
            member.add(recovery.as_bytes(), Token::Recovery).map_err(|err| problem(&err))?;
        }
        made.push(member);
    }
    let key = kept::make_key(&mut made).map_err(|err| format!("the machine's key: {err}"))?;
    let key = key.ok_or("the machine's key was not made")?;
    Ok((made, key))
}

/// What the header of each volume says of the root whose Btrfs has `uuid`:
/// how the start asks for the passphrase, as the answers have the system,
/// with `with_speech` when the installer speaks.
fn root_token(answers: &Answers, uuid: &str, with_speech: bool) -> tokens::Root {
    let size = match answers.accessibility.text_size {
        TextSize::Normal => "",
        larger => larger.id(),
    };
    tokens::Root {
        uuid: uuid.into(),
        layout: answers.keyboard.clone(),
        text_size: size.into(),
        high_contrast: false,
        speech: answers.accessibility.screen_reader(with_speech),
        // No key server opens a disk before its system runs.
        network: None,
    }
}

/// The new root's volumes, unlocked.
pub(crate) struct Volumes {
    members: Vec<Member>,
    key: kept::Key,
}

/// The name of the unlocked device of the partition `name`.
pub(crate) fn unlocked(name: &str) -> String {
    format!("{name}{UNLOCKED}")
}

impl Volumes {
    /// Encrypts the root partitions `partitions` as `wanted` says, with
    /// the recovery key `recovery` if there is one, and unlocks them.
    ///
    /// # Errors
    ///
    /// If one cannot be written or unlocked; none stays unlocked then.
    pub(crate) fn make(
        partitions: &[&str],
        wanted: &Encryption,
        recovery: Option<&str>,
        log: &mut Log,
    ) -> Result<Volumes, String> {
        if recovery.is_none() {
            log.note("no recovery key is made: `encrypt recovery-key` makes one");
        }
        if Encryption::is_weak(&wanted.passphrase) {
            log.note("the disk's passphrase is easy to guess");
        }
        let mut stores = Vec::new();
        for name in partitions {
            let path = disks::device(name);
            let file = OpenOptions::new().read(true).write(true).open(&path);
            let file = file.map_err(|err| format!("{}: {err}", path.display()))?;
            stores.push(((*name).to_string(), file));
        }
        let kdf = KdfChoice::Timed {
            target: UNLOCKING_TAKES,
            memory_kib: machine::available_memory_kib() / 2,
        };
        let opening = Opening { passphrase: &wanted.passphrase, recovery };
        let (members, key) = create(stores, &opening, &kdf)?;
        let volumes = Volumes { members, key };
        for member in &volumes.members {
            let done = member
                .unlock()
                .map_err(|err| format!("unlocking {}: {err}", member.name))
                .and_then(|()| disks::wait_for(&unlocked(&member.name)));
            if let Err(why) = done {
                volumes.lock(log);
                return Err(why);
            }
            log.note(&format!("{} is encrypted", member.name));
        }
        Ok(volumes)
    }

    /// Writes into each header that it holds the root whose Btrfs has
    /// `uuid`: last, once there is a Btrfs to find.
    ///
    /// # Errors
    ///
    /// If a header cannot be written.
    pub(crate) fn holds(
        &mut self,
        answers: &Answers,
        uuid: &str,
        with_speech: bool,
    ) -> Result<(), String> {
        let root = root_token(answers, uuid, with_speech);
        for member in &mut self.members {
            member.keep_root(root.clone()).map_err(|err| format!("{}: {err}", member.name))?;
        }
        Ok(())
    }

    /// Keeps the machine's key in the new system's `state` folder, and with
    /// the TPM asked for, how it is asked and a secret of its own for the
    /// system in `slot`. None is sealed if the next start is the first with
    /// Secure Boot (`is_new_to_secure_boot`): what the firmware measures of
    /// the programs' signatures is in no log yet, and that start seals it.
    ///
    /// # Errors
    ///
    /// If the files cannot be written. A TPM that cannot be set up is only
    /// told to the log.
    pub(crate) fn keep(
        &mut self,
        wanted: &Encryption,
        state: &Path,
        slot: &Path,
        is_new_to_secure_boot: bool,
        log: &mut Log,
    ) -> Result<(), String> {
        let files = Files::in_state(state);
        let problem = |err| format!("the new system's encryption files: {err}");
        files.keep_key(&self.key).map_err(problem)?;
        if !wanted.tpm {
            return Ok(());
        }
        let how = Asked::with_pin(wanted.pin.as_deref().unwrap_or_default()).map_err(problem)?;
        files.keep_tpm(Some(&how)).map_err(problem)?;
        let sealed = if is_new_to_secure_boot {
            Err("it is the first with Secure Boot on".into())
        } else {
            self.seal(slot, &how)
        };
        match sealed {
            Ok(()) => log.note("the TPM opens the disk at each start"),
            Err(why) => log.unsealed(&why),
        }
        Ok(())
    }

    /// Seals a secret of the TPM's to the way the system in the folder
    /// `slot`, slot A, will start.
    fn seal(&mut self, slot: &Path, how: &Asked) -> Result<(), String> {
        let mut tpm = tpm2::Tpm::open().map_err(|err| err.to_string())?;
        let installed = [Installed { slot: Slot::A, folder: slot.to_path_buf() }];
        // The boot manager of this start is the install medium's, which the
        // installed system does not start by.
        let wanted = predict::next_starts(&mut tpm, &installed, false)?;
        seal::add(&mut tpm, &mut self.members, &wanted, how).map_err(|err| err.to_string())
    }

    /// Takes the unlocked devices away, so that the disks are free for the
    /// restart, or for another try.
    pub(crate) fn lock(&self, log: &mut Log) {
        for member in &self.members {
            if !disks::device(&unlocked(&member.name)).exists() {
                continue;
            }
            let started = Instant::now();
            loop {
                match members::lock(&member.name) {
                    Ok(()) => break,
                    Err(_) if started.elapsed() < RELEASE_WAIT => {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    Err(err) => {
                        log.problem(&format!("{} stays unlocked: {err}", member.name));
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use luks::{Hash, Kdf, Memory, Secret};

    use super::*;
    use crate::answers::Accessibility;

    const UUID: &str = "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a";

    fn fast() -> KdfChoice {
        KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 })
    }

    fn mirror() -> Vec<(String, Memory)> {
        ["vda3", "vdb3"].map(|name| (name.to_string(), Memory::from(vec![0xa5; 24 << 20]))).into()
    }

    #[test]
    fn every_disk_of_a_mirror_opens_with_each_of_the_same_secrets() {
        let recovery = "000011-000022-000033-000044-000055-000066-000077-000088";
        let opening = Opening { passphrase: "correct horse", recovery: Some(recovery) };
        let (members, key) = create(mirror(), &opening, &fast()).unwrap();
        for member in members {
            // Nothing says a root yet, so no start asks about it.
            assert!(Member::read(member.name.clone(), member.store).is_err());
        }
        let (mut members, _) = create(mirror(), &opening, &fast()).unwrap();
        let answers = Answers::parse(crate::answers::tests::EXAMPLE.as_bytes()).unwrap();
        for member in &mut members {
            member.keep_root(root_token(&answers, UUID, false)).unwrap();
        }
        for member in members {
            let mut read = Member::read(member.name, member.store).unwrap();
            assert_eq!(read.root.uuid, UUID);
            assert_eq!(read.passphrases().len(), 1);
            read.open(Secret::Passphrase(b"correct horse"), 1 << 20).unwrap();
            read.open(Secret::Random(recovery.as_bytes()), 1 << 20).unwrap();
            assert!(read.volume.flags().iter().any(|flag| flag == "allow-discards"));
            assert!(read.open(Secret::Passphrase(b"another one"), 1 << 20).is_err());
        }
        assert_ne!(key[..], [0; 32]);
    }

    #[test]
    fn the_machines_key_opens_and_without_a_person_there_is_no_recovery_key() {
        let opening = Opening { passphrase: "correct horse", recovery: None };
        let (mut members, key) = create(mirror(), &opening, &fast()).unwrap();
        for member in &mut members {
            let tokens = member.tokens();
            assert!(tokens.iter().any(|(_, token)| matches!(token, Token::Machine(_))));
            assert!(!tokens.iter().any(|(_, token)| matches!(token, Token::Recovery(_))));
            member.open(Secret::Random(&key[..]), 0).unwrap();
        }
    }

    #[test]
    fn a_partition_too_small_for_a_header_is_said_by_its_name() {
        let opening = Opening { passphrase: "correct horse", recovery: None };
        let small = vec![("vda3".to_string(), Memory::from(vec![0; 1 << 20]))];
        let why = create(small, &opening, &fast()).map(drop).unwrap_err();
        assert!(why.starts_with("encrypting vda3: "), "{why}");
    }

    #[test]
    fn the_start_asks_in_the_layout_and_with_the_aids_of_the_answers() {
        let mut answers = Answers::parse(crate::answers::tests::EXAMPLE.as_bytes()).unwrap();
        answers.keyboard = "de".into();
        let plain = root_token(&answers, UUID, false);
        assert_eq!(
            (plain.layout.as_str(), plain.text_size.as_str(), plain.speech),
            ("de", "", false)
        );
        assert!(root_token(&answers, UUID, true).speech);
        answers.accessibility =
            Accessibility { text_size: TextSize::Largest, ..Accessibility::default() };
        assert_eq!(root_token(&answers, UUID, false).text_size, "largest");
    }

    #[test]
    fn bios_and_a_release_that_cannot_unlock_are_refused() {
        assert!(check(true, true).is_ok());
        assert!(check(false, true).unwrap_err().contains("BIOS"));
        assert!(check(true, false).unwrap_err().contains("release"));
    }
}
