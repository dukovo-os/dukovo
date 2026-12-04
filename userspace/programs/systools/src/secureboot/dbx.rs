// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secureboot update-dbx`: applies a signed revocation list to dbx, only
//! when no program the firmware starts here is named by it (ADR 0967,
//! design 1.2 step 1b, 5.5). Microsoft's list names loaders that were
//! signed and later found to be exploitable, and Dukovo's own updates
//! name what the "signing key lost" runbook revokes; a list that names
//! the boot manager, a slot's startup image, Rescue's or the Windows Boot
//! Manager would leave a machine that no longer starts it, so the list is
//! checked against each first, and the command names the file it would
//! stop. It never runs by itself.
//!
//! When the firmware refuses the write, `secureboot status` shows what
//! dbx holds and the mode; a list whose signature the firmware does not
//! take fails with "the firmware refused the write of dbx".

use authenticode::cert::Certificate;
use authenticode::esl::{CERT_SHA256, CERT_X509};
use authenticode::{pe, pkcs7};

use super::payload::{Payload, certificate_name, same};
use super::programs::Program;
use super::vars::{self, Key, Signature, Store};

/// What applying a list would do.
#[derive(Debug)]
pub struct Plan<'a> {
    /// The list.
    pub payload: &'a Payload,
    /// SHA-256 hashes it adds to dbx.
    pub new_hashes: usize,
    /// Certificates it adds to dbx.
    pub new_certificates: usize,
    /// Entries of it that dbx holds already.
    pub held_already: usize,
    /// How many programs were checked against it.
    pub checked: usize,
}

impl Plan<'_> {
    /// Whether dbx holds everything in the list already.
    #[must_use]
    pub fn nothing_to_add(&self) -> bool {
        self.new_hashes + self.new_certificates == 0
    }

    /// What applying the list does, in words.
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "{} adds {} and {} to dbx, which holds {} of its entries already. The firmware will \
             refuse to start anything those name. None of the {} boot programs on this \
             machine's EFI system partitions is named by it.",
            self.payload.name,
            counted(self.new_hashes, "SHA-256 hash", "SHA-256 hashes"),
            counted(self.new_certificates, "certificate", "certificates"),
            self.held_already,
            self.checked,
        )
    }
}

/// `1 certificate`, `2 certificates`.
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What in `entries` names `program`: its Authenticode hash, a
/// certificate its signature carries, or the certificate its signer was
/// issued by, which the firmware finds in dbx as it finds a trusted one in
/// db; as people read it. Empty when none does.
///
/// # Errors
///
/// The reason, when `program` cannot be hashed.
fn names(entries: &[Signature], program: &Program) -> Result<Vec<String>, String> {
    let image = &program.bytes;
    let hash = pe::image_hash(image).map_err(|err| format!("{}: {err}", program.place))?;
    let mut found = Vec::new();
    if entries.iter().any(|entry| entry.kind == CERT_SHA256 && entry.data == hash) {
        found.push(String::from("its hash is in the list"));
    }
    let signatures = pe::signatures(image).map_err(|err| format!("{}: {err}", program.place))?;
    for content in signatures {
        // A signature that does not read is one the firmware passes over.
        let Ok(signature) = pkcs7::Signature::parse(content) else { continue };
        for certificate in signature.certificates() {
            let revoked = entries
                .iter()
                .any(|entry| entry.kind == CERT_X509 && entry.data == certificate.der());
            if revoked {
                found.push(format!(
                    "it is signed under {}, which the list revokes",
                    certificate_name(certificate.der())
                ));
            }
        }
    }
    // A certificate the signature does not carry revokes it too when it
    // issued the signer's: the firmware checks dbx's certificates as it
    // checks db's.
    let revoked: Vec<Certificate<'_>> = entries
        .iter()
        .filter(|entry| entry.kind == CERT_X509)
        .filter_map(|entry| Certificate::parse(&entry.data).ok())
        .collect();
    if found.is_empty()
        && let Ok(verified) = pe::verify(image, &revoked)
    {
        let name = verified.anchor.unwrap_or_else(|| String::from("a certificate with no name"));
        found.push(format!("it is signed under {name}, which the list revokes"));
    }
    Ok(found)
}

/// Why a list holds an entry of a kind the check of [`stopped`] does not
/// cover, such as a SHA-1 hash or the hash of a certificate, so that
/// whether it names a program here is not known; `None` when it holds
/// none.
pub fn unchecked(payload: &Payload) -> Option<String> {
    let other = payload
        .entries
        .iter()
        .filter(|entry| entry.kind != CERT_SHA256 && entry.kind != CERT_X509)
        .count();
    (other > 0).then(|| {
        format!(
            "{} holds {} of a kind secureboot does not check against this machine's programs \
             (it checks SHA-256 hashes and certificates), so whether it would stop one is not \
             known.",
            payload.name,
            counted(other, "entry", "entries")
        )
    })
}

/// The programs of `programs` that `payload` would stop the firmware from
/// starting, one line each with the reason.
///
/// # Errors
///
/// The reason, when a program cannot be checked.
pub fn stopped(payload: &Payload, programs: &[Program]) -> Result<Vec<String>, String> {
    let mut stopped = Vec::new();
    for program in programs {
        let why = names(&payload.entries, program)?;
        if !why.is_empty() {
            stopped.push(format!("  {}: {}", program.place, why.join("; ")));
        }
    }
    Ok(stopped)
}

/// Checks `payload` against each of `programs` and against dbx as `store`
/// holds it.
///
/// # Errors
///
/// The reason, naming each program the list would stop; or that a program
/// cannot be checked, the firmware has no Secure Boot, or dbx cannot be
/// read.
pub fn plan<'a>(
    store: &dyn Store,
    payload: &'a Payload,
    programs: &[Program],
) -> Result<Plan<'a>, String> {
    if !store.mode().map_err(vars::describe)?.supported {
        return Err(String::from("this firmware has no Secure Boot, so it has no dbx to update"));
    }
    if let Some(why) = unchecked(payload) {
        return Err(format!("{why} Nothing was changed."));
    }
    let stops = stopped(payload, programs)?;
    if !stops.is_empty() {
        return Err(format!(
            "{} would stop the firmware from starting:\n{}\nNothing was changed. Replace what it \
             names first.",
            payload.name,
            stops.join("\n")
        ));
    }
    let held = store.read(Key::Dbx).map_err(vars::describe)?;
    let held = vars::entries(held.as_deref().unwrap_or_default())
        .map_err(|why| format!("dbx does not read: {why}"))?;
    let fresh: Vec<&Signature> =
        payload.entries.iter().filter(|entry| !held.iter().any(|old| same(old, entry))).collect();
    let new_hashes = fresh.iter().filter(|entry| entry.kind == CERT_SHA256).count();
    let new_certificates = fresh.iter().filter(|entry| entry.kind == CERT_X509).count();
    Ok(Plan {
        payload,
        new_hashes,
        new_certificates,
        held_already: payload.entries.len() - fresh.len(),
        checked: programs.len(),
    })
}

/// Appends the list to dbx and reads dbx back.
///
/// # Errors
///
/// The reason, in words, when the firmware refuses it or dbx does not
/// read back with the list's entries.
pub fn apply(store: &mut dyn Store, plan: &Plan<'_>) -> Result<(), String> {
    let payload = plan.payload;
    vars::write_checked(store, Key::Dbx, payload.bytes(), payload.lists(), true)
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests;
