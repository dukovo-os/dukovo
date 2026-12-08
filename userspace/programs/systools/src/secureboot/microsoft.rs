// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secureboot add-microsoft-2023`: adds Microsoft's 2023 authorities to
//! db with the signed updates Microsoft publishes (ADR 0967, design 1.2
//! step 1b, 5.4). Most firmware holds Microsoft's certificates of 2011,
//! which expire in 2026; firmware does not check that date, but what
//! Microsoft signs from now on is signed under the 2023 authorities:
//! Windows UEFI CA 2023, Microsoft UEFI CA 2023 and Microsoft Option ROM
//! UEFI CA 2023. The updates are signed
//! by Microsoft Corporation KEK CA 2011, so the firmware takes them only
//! where KEK holds it; nothing here signs, and nothing is removed or
//! revoked. It never runs by itself.
//!
//! When the firmware refuses an update, `secureboot status` shows the
//! KEK it holds, and `efi_variable` of `KEK` the bytes.

use authenticode::esl::CERT_X509;

use super::carried::Carried;
use super::payload::{Payload, certificate_name, certificate_names, same};
use super::vars::{self, Key, Store};

/// The certificate that signs Microsoft's updates of db, in the manifest.
const KEK_CERTIFICATE: &str = "kek-ca-2011.der";

/// Its common name.
const KEK_NAME: &str = "Microsoft Corporation KEK CA 2011";

/// One update to write.
#[derive(Debug)]
pub struct Step {
    /// The update.
    pub payload: Payload,
    /// The common names of the certificates it adds to db.
    pub adds: Vec<String>,
}

/// What `add-microsoft-2023` would do.
#[derive(Debug)]
pub struct Plan {
    /// The updates db lacks something of, in the manifest's order.
    pub steps: Vec<Step>,
    /// The repository the updates are from.
    pub source: String,
    /// The commit of it.
    pub commit: String,
}

impl Plan {
    /// What applying the plan changes, in words.
    #[must_use]
    pub fn describe(&self) -> String {
        let mut text = format!(
            "Microsoft's updates of db, from {} at commit {}, add:\n",
            self.source, self.commit
        );
        for step in &self.steps {
            for name in &step.adds {
                text.push_str(&format!("  {name}\n"));
            }
        }
        text.push_str(
            "They are signed by Microsoft Corporation KEK CA 2011, which KEK holds. Nothing is \
             removed or revoked: what the firmware starts now it still starts.",
        );
        text
    }
}

/// Checks that KEK holds Microsoft's KEK CA 2011 and works out which of
/// the carried updates add something to db.
///
/// # Errors
///
/// The reason, in words, when the firmware has no Secure Boot, KEK lacks
/// the certificate, or a carried file is refused.
pub fn plan(store: &dyn Store, carried: &Carried) -> Result<Plan, String> {
    if !store.mode().map_err(vars::describe)?.supported {
        return Err(String::from("this firmware has no Secure Boot, so it has no db to add to"));
    }
    let read = |key: Key| -> Result<Vec<vars::Signature>, String> {
        let held = store.read(key).map_err(vars::describe)?;
        vars::entries(held.as_deref().unwrap_or_default())
            .map_err(|why| format!("{} does not read: {why}", key.name()))
    };
    let signer = carried.certificate(KEK_CERTIFICATE)?;
    let kek = read(Key::Kek)?;
    let holds = kek.iter().any(|entry| {
        entry.kind == CERT_X509 && entry.data == signer && certificate_name(&entry.data) == KEK_NAME
    });
    if !holds {
        return Err(format!(
            "KEK does not hold {KEK_NAME}, which signs Microsoft's updates: the firmware would \
             refuse them. Nothing was changed. A firmware in setup mode takes Microsoft's \
             certificates through `secureboot enroll`."
        ));
    }
    let db = read(Key::Db)?;
    let mut steps = Vec::new();
    for payload in carried.updates_of(Key::Db)? {
        let fresh: Vec<&vars::Signature> =
            payload.entries.iter().filter(|entry| !db.iter().any(|old| same(old, entry))).collect();
        if !fresh.is_empty() {
            let adds = certificate_names(fresh.iter().copied());
            steps.push(Step { payload, adds });
        }
    }
    Ok(Plan {
        steps,
        source: carried.manifest.source.clone(),
        commit: carried.manifest.commit.clone(),
    })
}

/// Appends each update of `plan` to db, in order, and reads db back after
/// each. `said` is told what each one added once it is read back.
///
/// # Errors
///
/// The reason, naming the update, when the firmware refuses one or db
/// does not read back with it; the updates before it stay in db.
pub fn apply(store: &mut dyn Store, plan: &Plan, said: &mut dyn FnMut(&str)) -> Result<(), String> {
    for step in &plan.steps {
        let payload = &step.payload;
        vars::write_checked(store, Key::Db, payload.bytes(), payload.lists(), true)
            .map_err(|err| format!("{}: {err}", payload.name))?;
        said(&format!("Added to db: {}", step.adds.join(", ")));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
