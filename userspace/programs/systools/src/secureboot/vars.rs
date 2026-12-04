// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secure Boot's variables (UEFI 2.10, sections 3.3 and 32.3), through the
//! platform capability: the firmware's mode, and the four key variables,
//! `PK` and `KEK` of the global vendor and `db` and `dbx` of the image
//! security database, each a run of signature lists (`EFI_SIGNATURE_LIST`,
//! [`authenticode::esl`]).
//!
//! The kernel writes a key variable only as a signed, time-based write
//! with data (ADR 0968), and the firmware checks the signature against the
//! keys it holds: in setup mode it takes any write but PK's, which must be
//! signed by the new PK itself; in user mode PK signs KEK, and KEK signs db
//! and dbx. A write the firmware refuses for its signature fails with
//! `not_permitted`. [`write_checked`] reads each write back, since a
//! firmware that drops an append without an error is not unknown.
//!
//! When a write fails, `secureboot status` shows the mode and what each
//! variable holds; `efi_variable` of the variable itself shows its bytes.

use authenticode::esl::{self, Guid};
use radix_abi::Status;
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::platform::{self, EfiAttributes};
use radix_abi::startup::SLOT_PLATFORM;

use crate::efiboot;
use crate::sys::SYS;

/// One of Secure Boot's key variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    /// The platform key: one certificate, the machine's owner.
    Pk,
    /// The key exchange keys, which sign changes of db and dbx.
    Kek,
    /// The signatures and certificates the firmware starts programs of.
    Db,
    /// The signatures and certificates it refuses, which win over db.
    Dbx,
}

impl Key {
    /// Every key variable, in the order `secureboot status` shows them.
    pub const ALL: [Key; 4] = [Key::Pk, Key::Kek, Key::Db, Key::Dbx];

    /// The variable's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Key::Pk => "PK",
            Key::Kek => "KEK",
            Key::Db => "db",
            Key::Dbx => "dbx",
        }
    }

    /// The variable's vendor, as a signed write names it.
    #[must_use]
    pub fn vendor(self) -> Guid {
        match self {
            Key::Pk | Key::Kek => authenticode::auth2::GLOBAL_VARIABLE,
            Key::Db | Key::Dbx => authenticode::auth2::IMAGE_SECURITY_DATABASE,
        }
    }

    /// The vendor's GUID as the kernel takes it, in two halves.
    fn halves(self) -> (u64, u64) {
        match self {
            Key::Pk | Key::Kek => (platform::GLOBAL_VARIABLE_LOW, platform::GLOBAL_VARIABLE_HIGH),
            Key::Db | Key::Dbx => {
                (platform::IMAGE_SECURITY_DATABASE_LOW, platform::IMAGE_SECURITY_DATABASE_HIGH)
            }
        }
    }
}

/// What the firmware says of Secure Boot, from the global variables of
/// the same names: each is a byte, 1 for yes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    /// The firmware has Secure Boot at all: it has `SetupMode`.
    pub supported: bool,
    /// `SecureBoot`: the firmware checks what it starts now.
    pub secure_boot: bool,
    /// `SetupMode`: no PK is set, and any key variable may be written.
    pub setup_mode: bool,
    /// `AuditMode` (UEFI 2.5 and later): the firmware records what it
    /// would refuse instead of refusing it.
    pub audit_mode: bool,
    /// `DeployedMode` (UEFI 2.5 and later): the mode a PK can no longer
    /// be cleared from by software.
    pub deployed_mode: bool,
}

/// The firmware's Secure Boot variables: the kernel's, or a test's.
pub trait Store {
    /// What `key` holds: its signature lists, or `None` where it holds
    /// none.
    ///
    /// # Errors
    ///
    /// What the kernel refuses with.
    fn read(&self, key: Key) -> Result<Option<Vec<u8>>, Status>;

    /// Writes `payload` to `key`: an `EFI_VARIABLE_AUTHENTICATION_2`
    /// followed by the signature lists ([`authenticode::auth2`]), added to
    /// what `key` holds when `append`, or in its place.
    ///
    /// # Errors
    ///
    /// `not_permitted` when the firmware refuses the signature, and what
    /// else the kernel or the firmware refuse with.
    fn write(&mut self, key: Key, payload: &[u8], append: bool) -> Result<(), Status>;

    /// What the firmware says of Secure Boot.
    ///
    /// # Errors
    ///
    /// What the kernel refuses with.
    fn mode(&self) -> Result<Mode, Status>;
}

/// The attributes of every write of a key variable, without
/// `append_write`.
const KEY_ATTRIBUTES: EfiAttributes = EfiAttributes(
    EfiAttributes::NON_VOLATILE.bits()
        | EfiAttributes::BOOT_SERVICE_ACCESS.bits()
        | EfiAttributes::RUNTIME_ACCESS.bits()
        | EfiAttributes::TIME_BASED_AUTHENTICATED_WRITE_ACCESS.bits(),
);

/// The firmware's variables, through the kernel.
pub struct Firmware;

impl Store for Firmware {
    fn read(&self, key: Key) -> Result<Option<Vec<u8>>, Status> {
        let (low, high) = key.halves();
        // An empty variable is as good as none: the firmware keeps none
        // of no bytes, but a list of none is the same to every reader.
        Ok(efiboot::get_of(low, high, key.name())?.filter(|value| !value.is_empty()))
    }

    fn write(&mut self, key: Key, payload: &[u8], append: bool) -> Result<(), Status> {
        let (low, high) = key.halves();
        let attributes = if append {
            EfiAttributes(KEY_ATTRIBUTES.bits() | EfiAttributes::APPEND_WRITE.bits())
        } else {
            KEY_ATTRIBUTES
        };
        platform::set_efi_variable(
            &SYS,
            SLOT_PLATFORM,
            low,
            high,
            &efiboot::ucs2(key.name()),
            attributes,
            payload,
        )
    }

    fn mode(&self) -> Result<Mode, Status> {
        let flag = |name: &str| -> Result<Option<bool>, Status> {
            let value = efiboot::get_of(
                platform::GLOBAL_VARIABLE_LOW,
                platform::GLOBAL_VARIABLE_HIGH,
                name,
            )?;
            Ok(value.map(|bytes| bytes.first() == Some(&1)))
        };
        let setup_mode = flag("SetupMode")?;
        Ok(Mode {
            supported: setup_mode.is_some(),
            secure_boot: flag("SecureBoot")?.unwrap_or(false),
            setup_mode: setup_mode.unwrap_or(false),
            audit_mode: flag("AuditMode")?.unwrap_or(false),
            deployed_mode: flag("DeployedMode")?.unwrap_or(false),
        })
    }
}

/// Why a write of a key variable did not take.
#[derive(Debug, PartialEq, Eq)]
pub enum WriteError {
    /// The firmware refused the write's signature: in user mode it is not
    /// signed by a key the variable's signer holds, or its time is not
    /// later than the variable's.
    Refused(Key),
    /// The kernel or the firmware refused it for another reason.
    Failed(Key, Status),
    /// The write was taken, but `key` read back without what it added.
    NotThere(Key),
    /// `key` could not be read back, or what it holds is not signature
    /// lists.
    Unreadable(Key, String),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Refused(key) => write!(
                f,
                "the firmware refused the write of {}: it is not signed by a key the firmware \
                 holds for it (in setup mode, only PK must be signed, by itself)",
                key.name()
            ),
            WriteError::Failed(key, status) => {
                write!(f, "the write of {} failed: {}", key.name(), describe(*status))
            }
            WriteError::NotThere(key) => write!(
                f,
                "the firmware took the write of {}, but it reads back without what was written",
                key.name()
            ),
            WriteError::Unreadable(key, why) => {
                write!(f, "{} cannot be read back: {why}", key.name())
            }
        }
    }
}

/// A status of the kernel's variable calls, in words.
#[must_use]
pub fn describe(status: Status) -> String {
    if let Some(error) = FileError::from_status(status) {
        return match error {
            FileError::NoSpace => "the firmware's variable store is full".into(),
            FileError::ReadOnly => "the firmware keeps the variable read-only".into(),
            other => format!("{other:?}"),
        };
    }
    match Kernel::from_status(status) {
        Some(Kernel::NotPermitted) => "the firmware refused it".into(),
        Some(Kernel::InvalidArgument) => {
            "the kernel takes it only as a signed write with data (ADR 0968)".into()
        }
        Some(Kernel::NotSupported) => "the firmware has no variable services".into(),
        Some(other) => format!("{other:?}"),
        None => format!("status {status:?}"),
    }
}

/// Writes `payload`, whose signature lists are `lists`, to `key`, and
/// reads `key` back: every entry of `lists` must then be in it, and, for
/// a write in place of what was there, nothing else. A firmware may drop
/// an entry it holds already from an append, which is no error.
///
/// # Errors
///
/// [`WriteError`] for a write refused, failed or not there afterwards.
pub fn write_checked(
    store: &mut dyn Store,
    key: Key,
    payload: &[u8],
    lists: &[u8],
    append: bool,
) -> Result<(), WriteError> {
    store.write(key, payload, append).map_err(|status| {
        if Kernel::from_status(status) == Some(Kernel::NotPermitted) {
            WriteError::Refused(key)
        } else {
            WriteError::Failed(key, status)
        }
    })?;
    let unreadable = |why: String| WriteError::Unreadable(key, why);
    let held = store.read(key).map_err(|status| unreadable(describe(status)))?;
    let held = entries(held.as_deref().unwrap_or_default()).map_err(unreadable)?;
    let written = entries(lists).map_err(|why| unreadable(format!("what was written: {why}")))?;
    let all_there = written.iter().all(|entry| held.contains(entry));
    let only_those = append || held.iter().all(|entry| written.contains(entry));
    if all_there && only_those { Ok(()) } else { Err(WriteError::NotThere(key)) }
}

/// One entry of a signature list: its list's type, its owner and its
/// data, which is what makes two entries the same.
#[derive(Debug, PartialEq, Eq)]
pub struct Signature {
    /// The list's type: an X.509 certificate, a SHA-256 hash, ...
    pub kind: Guid,
    /// Who added it.
    pub owner: Guid,
    /// The certificate or the hash.
    pub data: Vec<u8>,
}

/// Every entry of the signature lists `value` holds, in order.
///
/// # Errors
///
/// The reason, when `value` is not signature lists.
pub fn entries(value: &[u8]) -> Result<Vec<Signature>, String> {
    let lists = esl::parse(value).map_err(|err| err.to_string())?;
    Ok(lists
        .iter()
        .flat_map(|list| {
            list.entries.iter().map(|entry| Signature {
                kind: list.kind,
                owner: entry.owner,
                data: entry.data.to_vec(),
            })
        })
        .collect())
}

/// Firmware in memory, for tests: setup mode until PK is written, then
/// user mode; in user mode a write must carry the payload's signature,
/// which this firmware takes on trust when `signed` says so.
#[cfg(test)]
pub mod fake {
    use std::collections::BTreeMap;

    use super::{Key, Mode, Status, Store, entries};
    use radix_abi::errors::{File as FileError, Kernel};

    /// What [`Fake`] did, in order, for tests to compare.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Wrote {
        /// The variable.
        pub key: Key,
        /// Whether it was an append.
        pub append: bool,
    }

    /// A firmware's Secure Boot variables in memory.
    #[derive(Debug, Default)]
    pub struct Fake {
        /// Each variable's signature lists.
        pub values: BTreeMap<Key, Vec<u8>>,
        /// The firmware's mode; writing PK in setup mode ends it.
        pub mode: Mode,
        /// The writes taken, in order.
        pub wrote: Vec<Wrote>,
        /// The variable whose next write fails with `no_space`.
        pub full: Option<Key>,
        /// Whether user mode takes the next writes as signed by the right
        /// key: a test of refusals sets it false.
        pub trusts_signatures: bool,
    }

    impl Fake {
        /// A firmware in setup mode with nothing in its key variables.
        #[must_use]
        pub fn setup_mode() -> Fake {
            Fake {
                mode: Mode { supported: true, setup_mode: true, ..Mode::default() },
                trusts_signatures: true,
                ..Fake::default()
            }
        }

        /// A firmware in user mode with Secure Boot on, holding `values`.
        #[must_use]
        pub fn user_mode(values: &[(Key, Vec<u8>)]) -> Fake {
            Fake {
                values: values.iter().cloned().collect(),
                mode: Mode { supported: true, secure_boot: true, ..Mode::default() },
                trusts_signatures: true,
                ..Fake::default()
            }
        }
    }

    /// The signature lists of a write: what follows its
    /// `EFI_VARIABLE_AUTHENTICATION_2`, whose certificate's length is at
    /// bytes 16 to 19.
    fn lists_of(payload: &[u8]) -> Option<&[u8]> {
        let length = u32::from_le_bytes(payload.get(16..20)?.try_into().ok()?) as usize;
        payload.get(16 + length..)
    }

    impl Store for Fake {
        fn read(&self, key: Key) -> Result<Option<Vec<u8>>, Status> {
            Ok(self.values.get(&key).filter(|value| !value.is_empty()).cloned())
        }

        fn write(&mut self, key: Key, payload: &[u8], append: bool) -> Result<(), Status> {
            if self.full == Some(key) {
                self.full = None;
                return Err(FileError::NoSpace.status(0));
            }
            let refused = Kernel::NotPermitted.status(0);
            if !self.mode.setup_mode && !self.trusts_signatures {
                return Err(refused);
            }
            let lists = lists_of(payload).ok_or(refused)?;
            let added = entries(lists).map_err(|_| refused)?;
            if key == Key::Pk && (append || added.len() != 1) {
                return Err(refused);
            }
            let value = self.values.entry(key).or_default();
            if append {
                // The firmware drops what it holds already (UEFI 2.10,
                // section 8.2.1).
                let held = entries(value).map_err(|_| refused)?;
                let mut rest = Vec::new();
                for list in authenticode::esl::parse(lists).map_err(|_| refused)? {
                    let fresh: Vec<_> = list
                        .entries
                        .iter()
                        .filter(|entry| {
                            !held.iter().any(|old| {
                                old.kind == list.kind
                                    && old.owner == entry.owner
                                    && old.data == entry.data
                            })
                        })
                        .copied()
                        .collect();
                    if !fresh.is_empty() {
                        rest.extend(authenticode::esl::write(list.kind, &fresh).unwrap());
                    }
                }
                value.extend(rest);
            } else {
                *value = lists.to_vec();
            }
            if key == Key::Pk {
                self.mode.setup_mode = false;
                self.mode.secure_boot = true;
            }
            self.wrote.push(Wrote { key, append });
            Ok(())
        }

        fn mode(&self) -> Result<Mode, Status> {
            Ok(self.mode)
        }
    }
}

#[cfg(test)]
mod tests;
