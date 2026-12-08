// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secureboot status`: what the firmware says of Secure Boot, which keys
//! it holds, who signed the boot manager that started this system, and
//! whether the kernel is in lockdown (ADR 0967, design 1.2 step 1b, 5.1).
//! [`gather`] collects the facts from a [`Store`] and the files of
//! [`Places`]; [`Report::text`] says them as people read them and the
//! report's fields are what the web console reads with `--json`.
//!
//! When a line does not match the firmware's own menu, `efi_variable` of
//! the variable shows its bytes.

use serde::Serialize;

use authenticode::esl::{CERT_SHA256, CERT_X509};

use super::payload::{certificate_name, certificate_names, same};
use super::programs;
use super::vars::{self, Key, Mode, Signature, Store};
use super::{Places, carried::Carried};

/// The platform key's certificate that a machine made for itself has its
/// name from, as `enroll dukovo` makes it.
const MACHINE_KEY: &str = "Dukovo machine key ";

/// The common name of the certificate that lets Windows and many option
/// ROMs start under Microsoft's newer authority.
const MICROSOFT_UEFI_CA_2023: &str = "Microsoft UEFI CA 2023";

/// The way this machine starts with Secure Boot on, or cannot.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// db holds Dukovo's certificate.
    Dukovo,
    /// db holds the certificate `secureboot keys create` made.
    Own,
    /// db holds neither: only what the firmware came with.
    FirmwareOnly,
    /// The firmware is in setup mode: it holds no platform key.
    SetupMode,
    /// The firmware has no Secure Boot.
    Unsupported,
}

/// The state of the boot manager's file.
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Manager {
    /// `/system/boot/dukovo/boot.efi` is not there.
    Missing,
    /// The common names of the certificates that signed it.
    Signed {
        /// One for each signature that vouches for the file.
        signers: Vec<String>,
    },
    /// It has no signature that vouches for it.
    Unsigned,
    /// It cannot be read as a program.
    Unreadable {
        /// Why.
        why: String,
    },
}

/// The kernel's lockdown.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Lockdown {
    /// None: the kernel keeps nothing from what runs as root.
    Off,
    /// The integrity level.
    Integrity,
    /// The kernel's file is not there or says another word.
    Unknown,
}

/// What one key variable holds.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Variable {
    /// `PK`, `KEK`, `db` or `dbx`.
    pub name: &'static str,
    /// The common names of its certificates, in order.
    pub certificates: Vec<String>,
    /// How many SHA-256 hashes it holds.
    pub hashes: usize,
    /// How many entries of other types.
    pub other: usize,
    /// Why it could not be read.
    pub unreadable: Option<String>,
}

/// What `status` says.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Report {
    /// The format of this document.
    pub format: u32,
    /// Why the firmware's mode was not read.
    pub mode_unread: Option<String>,
    /// The firmware has Secure Boot at all.
    pub supported: bool,
    /// The firmware checks what it starts now.
    pub secure_boot: bool,
    /// The firmware holds no platform key.
    pub setup_mode: bool,
    /// The firmware records what it would refuse.
    pub audit_mode: bool,
    /// The platform key cannot be cleared by software.
    pub deployed_mode: bool,
    /// `dukovo` or `grub`: the boot loader that started this system.
    pub started_by: &'static str,
    /// The boot manager's file and its signers.
    pub manager: Manager,
    /// The way the machine starts.
    pub keys: Way,
    /// db holds Dukovo's certificate.
    pub dukovo_in_db: bool,
    /// db holds the certificate of the owner's own keys.
    pub own_keys_in_db: bool,
    /// db holds a certificate of Microsoft's.
    pub microsoft_in_db: bool,
    /// db holds Microsoft UEFI CA 2023.
    pub microsoft_uefi_ca_2023: bool,
    /// The four key variables, in the order `status` shows them.
    pub variables: Vec<Variable>,
    /// The date of the newest revocation list Dukovo carries that dbx
    /// holds whole.
    pub dbx_list_date: Option<String>,
    /// When dbx holds none whole, the date of the newest Dukovo carries.
    pub dbx_older_than: Option<String>,
    /// Why the revocation lists Dukovo carries were not read.
    pub carried_unread: Option<String>,
    /// The kernel's lockdown.
    pub lockdown: Lockdown,
}

/// The entries of a variable's signature lists and what is in them.
fn read_variable(store: &dyn Store, key: Key) -> (Variable, Vec<Signature>) {
    let mut variable = Variable {
        name: key.name(),
        certificates: Vec::new(),
        hashes: 0,
        other: 0,
        unreadable: None,
    };
    let held = match store.read(key) {
        Ok(held) => held.unwrap_or_default(),
        Err(status) => {
            variable.unreadable = Some(vars::describe(status));
            return (variable, Vec::new());
        }
    };
    let entries = match vars::entries(&held) {
        Ok(entries) => entries,
        Err(why) => {
            variable.unreadable = Some(why);
            return (variable, Vec::new());
        }
    };
    variable.certificates = certificate_names(&entries);
    variable.hashes = entries.iter().filter(|entry| entry.kind == CERT_SHA256).count();
    variable.other = entries.len() - variable.certificates.len() - variable.hashes;
    (variable, entries)
}

/// The first certificate of a PEM file, in DER.
fn pem_certificate(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let body = text.split("-----BEGIN CERTIFICATE-----").nth(1)?;
    let body = body.split("-----END CERTIFICATE-----").next()?;
    let body: String = body.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD.decode(body).ok()
}

/// Whether db holds Dukovo's certificate: the bytes of the one the release
/// carries, or, where it carries none, a certificate named for Dukovo's
/// Secure Boot authority.
fn holds_dukovo(db: &[Signature], places: &Places) -> bool {
    let carried = std::fs::read(&places.dukovo_ca).ok();
    db.iter().filter(|entry| entry.kind == CERT_X509).any(|entry| match &carried {
        Some(der) => &entry.data == der,
        None => certificate_name(&entry.data).starts_with("Dukovo Secure Boot "),
    })
}

/// Whether db holds the certificate of the owner's own keys, which
/// `keys create` keeps as PEM.
fn holds_own(db: &[Signature], places: &Places) -> bool {
    let own = std::fs::read_to_string(&places.own_db).ok().and_then(|text| pem_certificate(&text));
    own.is_some_and(|der| db.iter().any(|entry| entry.kind == CERT_X509 && entry.data == der))
}

/// The revocation list dates: the newest list of those Dukovo carries that
/// dbx holds whole, and the newest Dukovo carries.
fn revocation_dates(
    carried: &Carried,
    dbx: &[Signature],
) -> Result<(Option<String>, Option<String>), String> {
    let lists = carried.revocation_lists()?;
    let whole = lists
        .iter()
        .filter(|list| list.entries.iter().all(|entry| dbx.iter().any(|held| same(held, entry))))
        .map(|list| list.date.clone())
        .max();
    let newest = lists.iter().map(|list| list.date.clone()).max();
    Ok((whole, newest))
}

/// The boot manager's file and who signed it.
fn read_manager(places: &Places) -> Manager {
    match std::fs::read(&places.manager) {
        Ok(bytes) => manager_of(&bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Manager::Missing,
        Err(err) => Manager::Unreadable { why: err.to_string() },
    }
}

/// Who signed the boot manager `bytes`: the release's copy, or the one on
/// an EFI system partition, which carries the owner's signature too once
/// `secureboot sign` added it.
#[must_use]
pub fn manager_of(bytes: &[u8]) -> Manager {
    match programs::signers(bytes) {
        Ok(signers) if signers.is_empty() => Manager::Unsigned,
        Ok(signers) => Manager::Signed { signers },
        Err(why) => Manager::Unreadable { why },
    }
}

/// The word the kernel's lockdown file brackets: `[none] integrity` is
/// off and `none [integrity]` is on.
fn read_lockdown(places: &Places) -> Lockdown {
    let text = std::fs::read_to_string(&places.lockdown).unwrap_or_default();
    let chosen = text.split_whitespace().find_map(|word| word.strip_prefix('[')?.strip_suffix(']'));
    match chosen {
        Some("none") => Lockdown::Off,
        Some("integrity") => Lockdown::Integrity,
        _ => Lockdown::Unknown,
    }
}

/// Collects the facts of `status` from the firmware `store`, the files of
/// `places`, and whether Dukovo's boot manager started this system.
#[must_use]
pub fn gather(store: &dyn Store, places: &Places, started_by_dukovo: bool) -> Report {
    let (mode, mode_unread) = match store.mode() {
        Ok(mode) => (mode, None),
        Err(status) => (Mode::default(), Some(vars::describe(status))),
    };
    let (mut db, mut dbx, mut variables) = (Vec::new(), Vec::new(), Vec::new());
    for key in Key::ALL {
        let (variable, entries) = read_variable(store, key);
        match key {
            Key::Db => db = entries,
            Key::Dbx => dbx = entries,
            Key::Pk | Key::Kek => {}
        }
        variables.push(variable);
    }
    let dukovo_in_db = holds_dukovo(&db, places);
    let own_keys_in_db = holds_own(&db, places);
    let db_names = certificate_names(&db);
    let keys = if !mode.supported {
        Way::Unsupported
    } else if mode.setup_mode {
        Way::SetupMode
    } else if own_keys_in_db {
        Way::Own
    } else if dukovo_in_db {
        Way::Dukovo
    } else {
        Way::FirmwareOnly
    };
    let (dbx_list_date, dbx_older_than, carried_unread) = match Carried::read(&places.carried) {
        Ok(Some(carried)) => match revocation_dates(&carried, &dbx) {
            Ok((whole, _)) if whole.is_some() => (whole, None, None),
            Ok((_, newest)) => (None, newest, None),
            Err(why) => (None, None, Some(why)),
        },
        Ok(None) => (None, None, None),
        Err(why) => (None, None, Some(why)),
    };
    Report {
        format: 1,
        mode_unread,
        supported: mode.supported,
        secure_boot: mode.secure_boot,
        setup_mode: mode.setup_mode,
        audit_mode: mode.audit_mode,
        deployed_mode: mode.deployed_mode,
        started_by: if started_by_dukovo { "dukovo" } else { "grub" },
        manager: read_manager(places),
        keys,
        dukovo_in_db,
        own_keys_in_db,
        microsoft_in_db: db_names.iter().any(|name| name.starts_with("Microsoft")),
        microsoft_uefi_ca_2023: db_names.iter().any(|name| name == MICROSOFT_UEFI_CA_2023),
        variables,
        dbx_list_date,
        dbx_older_than,
        carried_unread,
        lockdown: read_lockdown(places),
    }
}

/// `1 hash`, `3 hashes`.
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl Variable {
    /// What the variable's line says it holds.
    fn holds(&self) -> String {
        if let Some(why) = &self.unreadable {
            return format!("not read ({why})");
        }
        let certificates = self.certificates.len();
        if self.name == "dbx" {
            let parts = [
                (self.hashes, "hash", "hashes"),
                (certificates, "certificate", "certificates"),
                (self.other, "entry of another type", "entries of other types"),
            ];
            let parts: Vec<String> = parts
                .into_iter()
                .filter(|(count, ..)| *count > 0)
                .map(|(count, one, many)| counted(count, one, many))
                .collect();
            return if parts.is_empty() { String::from("empty") } else { parts.join(", ") };
        }
        let mut parts = Vec::new();
        if self.name == "PK" && certificates > 0 {
            let made = if self.certificates.iter().any(|name| name.starts_with(MACHINE_KEY)) {
                ", made on this machine"
            } else {
                ""
            };
            parts.push(format!(
                "{} ({}{made})",
                counted(certificates, "certificate", "certificates"),
                self.certificates.join(", ")
            ));
        } else if certificates > 0 {
            parts.push(self.certificates.join(", "));
        }
        if self.hashes > 0 {
            parts.push(counted(self.hashes, "hash", "hashes"));
        }
        if self.other > 0 {
            parts.push(counted(self.other, "entry of another type", "entries of other types"));
        }
        if parts.is_empty() { String::from("empty") } else { parts.join(", ") }
    }
}

impl Report {
    /// The first line's account of the firmware's state.
    fn state(&self) -> String {
        if let Some(why) = &self.mode_unread {
            return format!("not read ({why})");
        }
        if !self.supported {
            return String::from(
                "not available (the firmware has no Secure Boot, or this system did not start \
                 from UEFI)",
            );
        }
        let mode = if self.setup_mode {
            "setup mode"
        } else if self.audit_mode {
            "audit mode"
        } else if self.deployed_mode {
            "deployed mode"
        } else {
            "user mode"
        };
        let meaning = if self.secure_boot {
            "the firmware checks what it starts"
        } else if self.setup_mode {
            "no platform key is set, so the firmware checks nothing; `secureboot enroll` sets one"
        } else {
            "the firmware does not check what it starts; turn Secure Boot on in its menu"
        };
        format!("{}, {mode} ({meaning})", if self.secure_boot { "on" } else { "off" })
    }

    /// The second line: what started this system.
    fn started(&self) -> String {
        if self.started_by != "dukovo" {
            return String::from("GRUB");
        }
        let says = match &self.manager {
            Manager::Signed { signers } => format!(", signed by {}", signers.join(" and ")),
            Manager::Unsigned => String::from(", not signed"),
            Manager::Missing => String::from(
                " (/system/boot/dukovo/boot.efi is not there, so its signer is not read)",
            ),
            Manager::Unreadable { why } => format!(" (its file does not read as a program: {why})"),
        };
        format!("Dukovo's boot manager{says}")
    }

    /// The way the machine starts, as the `Keys` line says it.
    fn way(&self) -> String {
        let microsoft = if self.microsoft_in_db {
            "; Microsoft's keys kept"
        } else {
            "; no Microsoft key in db, so Windows and many graphics cards' option ROMs will not \
             start"
        };
        match self.keys {
            Way::Dukovo => format!("Dukovo's certificate in db{microsoft}"),
            Way::Own if self.dukovo_in_db => {
                format!("the owner's own keys; Dukovo's certificate kept{microsoft}")
            }
            Way::Own => format!("the owner's own keys{microsoft}"),
            Way::FirmwareOnly => String::from(
                "firmware's keys only (db does not hold Dukovo's certificate, so Dukovo cannot \
                 start with Secure Boot on)",
            ),
            Way::SetupMode => String::from(
                "setup mode (the firmware holds no platform key; any key can be written)",
            ),
            Way::Unsupported => String::from("none (the firmware has no Secure Boot)"),
        }
    }

    /// The status as people read it.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = format!("Secure Boot: {}\n", self.state());
        text.push_str(&format!("Started by: {}\n", self.started()));
        text.push_str(&format!("Keys: {}\n", self.way()));
        for variable in &self.variables {
            let mut line = variable.holds();
            if variable.name == "dbx" && variable.unreadable.is_none() {
                if let Some(date) = &self.dbx_list_date {
                    line.push_str(&format!(" (the revocation list of {date})"));
                } else if let Some(date) = &self.dbx_older_than {
                    line.push_str(&format!(" (older than Dukovo's of {date})"));
                }
            }
            text.push_str(&format!("  {:<5}{line}\n", format!("{}:", variable.name)));
        }
        if let Some(why) = &self.carried_unread {
            text.push_str(&format!("Revocation lists Dukovo carries: not read ({why})\n"));
        }
        let ca = if self.microsoft_uefi_ca_2023 { "in db" } else { "not in db" };
        text.push_str(&format!("{MICROSOFT_UEFI_CA_2023}: {ca}\n"));
        text.push_str(&match self.lockdown {
            Lockdown::Integrity => String::from("Lockdown: on (integrity)\n"),
            Lockdown::Off => String::from("Lockdown: off\n"),
            Lockdown::Unknown => String::from("Lockdown: not known (the kernel does not say)\n"),
        });
        text
    }
}

#[cfg(test)]
mod tests;
