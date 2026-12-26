// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The passwords for other computers: those of the person's keyring, which
//! authd(8) has, and those they typed and did not keep, which are known here
//! until they sign out.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use file_work::network::{Address, Secret};

use crate::keys::Keys;

/// What authd does for this program.
pub trait Authd: Send + Sync {
    /// The secret kept under `name` in the person's keyring. None too when
    /// the keyring is closed.
    fn secret(&self, name: &str) -> Option<Secret>;

    /// Keeps `secret` there.
    ///
    /// # Errors
    ///
    /// Why it is not kept, in words for a log.
    fn keep(&self, name: &str, secret: &Secret) -> Result<(), String>;

    /// Removes what is kept under `name`, if anything is.
    fn forget(&self, name: &str);

    /// Starts the reader of the person's SSH keys, for what is asked of it by
    /// `until`.
    ///
    /// # Errors
    ///
    /// Why it was not started, in words for a log.
    fn keys(&self, until: Instant) -> Result<Box<dyn Keys + Send>, String>;
}

/// The passwords. A clone has the same ones.
#[derive(Clone)]
pub struct Secrets {
    authd: Arc<dyn Authd>,
    typed: Arc<Mutex<BTreeMap<String, Secret>>>,
}

/// The name in the keyring of the password for the computer of `address`.
#[must_use]
pub fn password_of(address: &Address) -> String {
    let computer = Address { folder: Vec::new(), from_top: false, ..address.clone() };
    format!("network {computer}")
}

/// The name in the keyring of the passphrase of the SSH key in `file`, which
/// ssh(1) finds it by as well (ADR 0395).
#[must_use]
pub fn passphrase_of(file: &str) -> String {
    format!("ssh {file}")
}

impl Secrets {
    /// Those that `authd` has, and none that was typed.
    #[must_use]
    pub fn new(authd: Arc<dyn Authd>) -> Secrets {
        Secrets { authd, typed: Arc::default() }
    }

    fn typed(&self) -> MutexGuard<'_, BTreeMap<String, Secret>> {
        self.typed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// authd itself.
    #[must_use]
    pub fn authd(&self) -> &dyn Authd {
        &*self.authd
    }

    /// The secret under `name`: what was typed goes before what is kept.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Secret> {
        let typed = self.typed().get(name).cloned();
        typed.or_else(|| self.authd.secret(name))
    }

    /// Whether the secret under `name` is in the keyring; none if none is
    /// known by that name.
    #[must_use]
    pub fn is_kept(&self, name: &str) -> Option<bool> {
        let is_kept = self.authd.secret(name).is_some();
        (is_kept || self.typed().contains_key(name)).then_some(is_kept)
    }

    /// Takes a secret that was typed and is right, and keeps it if `keep`.
    pub fn take(&self, name: &str, secret: &Secret, keep: bool) {
        self.typed().insert(name.to_owned(), secret.clone());
        if keep && let Err(why) = self.authd.keep(name, secret) {
            // It is known until the person signs out all the same.
            crate::report(&format!("a password is not kept: {why}"));
        }
    }

    /// Forgets the secret under `name`, here and in the keyring.
    pub fn forget(&self, name: &str) {
        self.typed().remove(name);
        self.authd.forget(name);
    }

    /// Whether some secret is known only here, and goes with this program.
    #[must_use]
    pub fn has_typed(&self) -> bool {
        !self.typed().is_empty()
    }
}
