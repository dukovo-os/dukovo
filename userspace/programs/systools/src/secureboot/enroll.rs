// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secureboot enroll`: puts a way of starting Dukovo with Secure Boot on
//! into a firmware in setup mode (ADR 0967). [`plan`] reads what the
//! firmware holds and gives the writes still to make; [`apply`] makes
//! them in order, each read back, and writes PK last.
//!
//! The order is db, KEK, dbx, then PK: writing PK ends setup mode, after
//! which the others would need the KEK's signature. In setup mode the
//! firmware checks no signature on a write of db, KEK or dbx, so they are
//! written unsigned, as appends, which keep what the firmware holds; PK's
//! write must be signed by the key it names (UEFI 2.10, section 8.2.2).
//! An owner who enrolls their own keys may sign each write with the key
//! that will hold it, as a firmware that checks them in setup mode wants
//! ([`Signers`]).
//!
//! An enrollment that stops part way leaves the firmware in setup mode
//! with what was written: `status` shows it, and enrolling again skips
//! each certificate a variable holds already and completes it.

use authenticode::Signer;
use authenticode::auth2::{self, APPEND_WRITE, KEY_VARIABLE, Time, Write};
use authenticode::cert::Certificate;
use authenticode::esl::{self, CERT_X509, Entry, Guid};
use system_release::secure_boot::OWNER;

use super::vars::{self, Key, Mode, Store, WriteError, write_checked};

/// Microsoft's owner GUID, which its certificates carry in db and KEK.
pub const MICROSOFT_OWNER: Guid = Guid::from_fields(
    0x77fa_9abd,
    0x0359,
    0x4d32,
    [0xbd, 0x60, 0x28, 0xf4, 0xe7, 0x8f, 0x78, 0x4b],
);

/// The common names of Microsoft's db certificates, by what they let
/// start: other systems' loaders and graphics cards' option ROMs, and
/// Windows. A db that lacks every name of either group cannot start it.
pub const MICROSOFT_DB: [(&str, &[&str]); 2] = [
    (
        "other systems' loaders and graphics cards' option ROMs",
        &["Microsoft Corporation UEFI CA 2011", "Microsoft UEFI CA 2023"],
    ),
    ("Windows", &["Microsoft Windows Production PCA 2011", "Windows UEFI CA 2023"]),
];

/// A certificate an enrollment puts in a variable, in DER, with the owner
/// GUID it is written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cert {
    /// Who adds it: [`OWNER`] for Dukovo's and an owner's own,
    /// [`MICROSOFT_OWNER`] for Microsoft's.
    pub owner: Guid,
    /// The certificate.
    pub der: Vec<u8>,
}

impl Cert {
    /// The certificate `der` as Dukovo adds it.
    #[must_use]
    pub fn dukovo(der: Vec<u8>) -> Cert {
        Cert { owner: OWNER, der }
    }

    /// The certificate `der` as Microsoft's.
    #[must_use]
    pub fn microsoft(der: Vec<u8>) -> Cert {
        Cert { owner: MICROSOFT_OWNER, der }
    }
}

/// What an enrollment puts in the firmware, besides PK.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    /// The certificates db holds afterwards: the way's own (Dukovo's CA,
    /// a company's, or an owner's db key), and Microsoft's when asked.
    pub db: Vec<Cert>,
    /// The certificates KEK holds afterwards: Dukovo's CA, so that
    /// Dukovo's signed updates of db and dbx apply, or an owner's KEK; and
    /// Microsoft's when asked.
    pub kek: Vec<Cert>,
    /// The signature lists dbx is given when it holds nothing: the
    /// revocation list Dukovo carries.
    pub dbx: Option<Vec<u8>>,
    /// Whether db and KEK are written whole, holding [`Wanted::db`] and
    /// [`Wanted::kek`] alone, in place of what the firmware holds: for an
    /// owner's own keys that leave out the certificates the firmware came
    /// with. Otherwise they are appended to what it holds.
    pub replace: bool,
}

/// One write of an enrollment before PK's: signature lists appended to a
/// variable, or written in place of what it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The variable.
    pub key: Key,
    /// What it adds, or holds afterwards.
    pub lists: Vec<u8>,
    /// How many entries that is, for what `enroll` says.
    pub entries: usize,
    /// Whether `lists` are appended; otherwise they replace what the
    /// variable holds.
    pub append: bool,
}

/// Why an enrollment does not start.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The machine did not start through UEFI, or the firmware has no
    /// Secure Boot.
    NoSecureBoot,
    /// The firmware is not in setup mode: it holds a PK, which only its
    /// own menu removes.
    NotSetupMode,
    /// The firmware is in audit mode, where writing PK would leave it in
    /// deployed mode, which some firmware never leaves.
    AuditMode,
    /// A variable or the mode could not be read, and why.
    Unreadable(String),
    /// A certificate given to enroll is not one.
    NotACertificate(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoSecureBoot => f.write_str(
                "this machine has no Secure Boot to enroll keys in: it did not start through \
                 UEFI, or its firmware has no Secure Boot",
            ),
            Refusal::NotSetupMode => f.write_str(
                "the firmware is not in setup mode: it holds a platform key, which only its own \
                 menu takes away",
            ),
            Refusal::AuditMode => f.write_str(
                "the firmware is in audit mode: leave it in the firmware's menu first, since \
                 enrolling now would put it in deployed mode",
            ),
            Refusal::Unreadable(why) => f.write_str(why),
            Refusal::NotACertificate(why) => write!(f, "a certificate to enroll: {why}"),
        }
    }
}

/// The writes that put `wanted` into the firmware `store`, before PK's:
/// each variable's certificates it does not hold yet (a certificate it
/// holds under another owner counts as held), or, when `wanted.replace`,
/// every one of them in place of what it holds; and dbx's lists when it
/// holds nothing.
///
/// # Errors
///
/// [`Refusal`] unless the firmware is in setup mode and not in audit
/// mode, and each variable reads as signature lists.
pub fn plan(store: &dyn Store, wanted: &Wanted) -> Result<Vec<Step>, Refusal> {
    let mode = store.mode().map_err(|status| {
        Refusal::Unreadable(format!("the firmware's mode: {}", vars::describe(status)))
    })?;
    refuse_unless_setup(mode)?;
    let mut steps = Vec::new();
    for (key, certificates) in [(Key::Db, &wanted.db), (Key::Kek, &wanted.kek)] {
        let held = held(store, key)?;
        let mut lists = Vec::new();
        let mut planned: Vec<&[u8]> = Vec::new();
        for cert in certificates {
            Certificate::parse(&cert.der)
                .map_err(|err| Refusal::NotACertificate(err.to_string()))?;
            let present = !wanted.replace
                && held.iter().any(|entry| entry.kind == CERT_X509 && entry.data == cert.der);
            if present || planned.contains(&cert.der.as_slice()) {
                continue;
            }
            // An X.509 list holds certificates of one size: one list each.
            let list = esl::write(CERT_X509, &[Entry { owner: cert.owner, data: &cert.der }])
                .map_err(|err| Refusal::NotACertificate(err.to_string()))?;
            lists.extend(list);
            planned.push(&cert.der);
        }
        if !planned.is_empty() {
            steps.push(Step { key, lists, entries: planned.len(), append: !wanted.replace });
        }
    }
    if let Some(dbx) = &wanted.dbx
        && held(store, Key::Dbx)?.is_empty()
    {
        let entries = vars::entries(dbx).map_err(Refusal::Unreadable)?.len();
        if entries > 0 {
            steps.push(Step { key: Key::Dbx, lists: dbx.clone(), entries, append: true });
        }
    }
    Ok(steps)
}

fn refuse_unless_setup(mode: Mode) -> Result<(), Refusal> {
    if !mode.supported {
        Err(Refusal::NoSecureBoot)
    } else if mode.audit_mode {
        Err(Refusal::AuditMode)
    } else if !mode.setup_mode {
        Err(Refusal::NotSetupMode)
    } else {
        Ok(())
    }
}

/// What `key` holds, entry by entry.
fn held(store: &dyn Store, key: Key) -> Result<Vec<vars::Signature>, Refusal> {
    let value = store.read(key).map_err(|status| {
        Refusal::Unreadable(format!("{}: {}", key.name(), vars::describe(status)))
    })?;
    vars::entries(value.as_deref().unwrap_or_default())
        .map_err(|why| Refusal::Unreadable(format!("{}: {why}", key.name())))
}

/// The keys that sign an owner's writes of db and KEK in setup mode: the
/// KEK signs db's and dbx's, PK signs KEK's.
pub struct Signers<'a> {
    /// The owner's KEK.
    pub kek: &'a dyn Signer,
    /// The owner's PK.
    pub pk: &'a dyn Signer,
}

/// Where an enrollment stopped: the variables it wrote, and the write
/// that failed. The firmware is still in setup mode unless PK's was the
/// one, which a stop never is once PK took.
#[derive(Debug)]
pub struct Stopped {
    /// The variables written, in order.
    pub written: Vec<Key>,
    /// Why the next did not take.
    pub error: StopError,
}

/// Why a write of an enrollment did not take.
#[derive(Debug)]
pub enum StopError {
    /// The firmware refused it, failed it, or does not hold it.
    Write(WriteError),
    /// It could not be signed.
    Sign(Key, String),
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.error {
            StopError::Write(error) => error.fmt(f)?,
            StopError::Sign(key, why) => {
                write!(f, "the write of {} could not be signed: {why}", key.name())?;
            }
        }
        let written: Vec<&str> = self.written.iter().map(|key| key.name()).collect();
        if written.is_empty() {
            f.write_str("; nothing was written")?;
        } else {
            write!(f, "; {} took", written.join(", "))?;
        }
        f.write_str(
            ". The firmware is still in setup mode: `secureboot status` shows what it holds, and \
             enrolling again completes it",
        )
    }
}

/// Makes the writes of `steps`, then writes PK: the key `pk`, whose
/// certificate it names, signs PK's write. Each write is stamped `now`.
/// `signers`, for an owner's own keys, sign the appends too.
///
/// # Errors
///
/// [`Stopped`] at the first write that does not take.
pub fn apply(
    store: &mut dyn Store,
    steps: &[Step],
    pk: &dyn Signer,
    signers: Option<&Signers<'_>>,
    now: Time,
) -> Result<(), Stopped> {
    let mut written = Vec::new();
    let stop = |written: &Vec<Key>, error| Stopped { written: written.clone(), error };
    for step in steps {
        let attributes = if step.append { KEY_VARIABLE | APPEND_WRITE } else { KEY_VARIABLE };
        let write = Write {
            name: step.key.name(),
            vendor: step.key.vendor(),
            attributes,
            time: now,
            data: &step.lists,
        };
        let payload = match signers {
            None => auth2::unsigned(&write),
            Some(signers) => {
                let signer = if step.key == Key::Kek { signers.pk } else { signers.kek };
                auth2::signed(&write, signer)
                    .map_err(|err| stop(&written, StopError::Sign(step.key, err.to_string())))?
            }
        };
        write_checked(store, step.key, &payload, &step.lists, step.append)
            .map_err(|error| stop(&written, StopError::Write(error)))?;
        written.push(step.key);
    }
    let lists = esl::write(CERT_X509, &[Entry { owner: OWNER, data: pk.certificate() }])
        .map_err(|err| stop(&written, StopError::Sign(Key::Pk, err.to_string())))?;
    let write = Write {
        name: Key::Pk.name(),
        vendor: Key::Pk.vendor(),
        attributes: KEY_VARIABLE,
        time: now,
        data: &lists,
    };
    let payload = auth2::signed(&write, pk)
        .map_err(|err| stop(&written, StopError::Sign(Key::Pk, err.to_string())))?;
    write_checked(store, Key::Pk, &payload, &lists, false)
        .map_err(|error| stop(&written, StopError::Write(error)))?;
    Ok(())
}

/// Which groups of [`MICROSOFT_DB`] db lacks every certificate of, by
/// what they start, for `enroll` to say before it offers Microsoft's.
///
/// # Errors
///
/// If db does not read as signature lists.
pub fn lacks_microsoft(store: &dyn Store) -> Result<Vec<&'static str>, Refusal> {
    let names: Vec<String> = held(store, Key::Db)?
        .iter()
        .filter(|entry| entry.kind == CERT_X509)
        .filter_map(|entry| Certificate::parse(&entry.data).ok()?.common_name())
        .collect();
    Ok(MICROSOFT_DB
        .iter()
        .filter(|(_, group)| !group.iter().any(|name| names.iter().any(|held| held == name)))
        .map(|(starts, _)| *starts)
        .collect())
}

#[cfg(test)]
mod tests;
