// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each person's resource domain (ADR 0630): `people/NAME`, below the
//! `people` domain Spark hands authd in SLOT_DOMAIN for its file's
//! `people = true`. authd makes it at the person's first session, runs
//! every session of theirs in it (at a console, in the desktop, over SSH,
//! in the web console, their jobs and share sessions), the commands they
//! elevate (ADR 0946) and each help session below it, and lets go of it
//! once no thread is left in it or below it. A session with a shell holds it with the read and write
//! rights (`signin::DIVIDE`): it makes domains below it, as `linux run`
//! does, but cannot raise its limits.
//!
//! A person's processes show `domain: people/NAME` in their
//! `/processes/N/status`, and `ps -o domain` lists it. Without the people
//! domain, from a service file that does not ask for it, their sessions
//! run in authd's own domain and authd says so once in its log.

use std::collections::HashMap;

use accounts::User;
use radix_abi::capability::{self, ObjectKind};
use radix_abi::resource_domain::{self, NAME_MAX, NO_LIMIT, OomClass, WEIGHT_DEFAULT};
use radix_abi::startup::SLOT_DOMAIN;

use crate::signin::Spares;
use crate::sys::{self, SYS};

/// The domains of the people with a session, by their numbers.
#[derive(Default)]
pub(super) struct People {
    /// Each person's domain, kept in a slot of its own: closing the
    /// slot's descriptor lets go of the capability.
    kept: HashMap<u32, Spares>,
    /// Whether authd said that it holds no people domain.
    told: bool,
}

impl People {
    /// The slot of `user`'s domain, made if they have none. `None` when
    /// authd holds no people domain or cannot make one, so that their
    /// session runs in authd's own domain rather than not at all.
    pub(super) fn of(&mut self, user: &User) -> Option<u32> {
        if let Some(kept) = self.kept.get(&user.uid) {
            return Some(kept.slot(0));
        }
        let held = capability::info(&SYS, SLOT_DOMAIN);
        if !held.is_ok_and(|info| info.kind == ObjectKind::ResourceDomain) {
            if !self.told {
                eprintln!(
                    "authd: it holds no people domain, so sessions run in its own: its service \
                     file needs `people = true`"
                );
                self.told = true;
            }
            return None;
        }
        let name = domain_name(user);
        let made = Spares::new(1).map_err(|err| err.to_string()).and_then(|kept| {
            resource_domain::create(
                &SYS,
                SLOT_DOMAIN,
                name.as_bytes(),
                WEIGHT_DEFAULT,
                NO_LIMIT,
                OomClass::App,
                kept.slot(0),
            )
            .map(|()| kept)
            .map_err(|status| sys::status_name(status.0))
        });
        match made {
            Ok(kept) => {
                let slot = kept.slot(0);
                self.kept.insert(user.uid, kept);
                Some(slot)
            }
            Err(why) => {
                eprintln!(
                    "authd: cannot make the domain people/{name} for {}: {why}; the session runs \
                     in authd's",
                    user.name
                );
                None
            }
        }
    }

    /// Lets go of the domains with no thread left in them or below them:
    /// their people's sessions have all ended. A domain that cannot be
    /// asked is let go of too, as nothing can run in it then.
    pub(super) fn let_go(&mut self) {
        self.kept.retain(|_, kept| {
            resource_domain::usage(&SYS, kept.slot(0)).is_ok_and(|usage| usage.threads > 0)
        });
    }

    /// The numbers of the people with a domain, in order.
    pub(super) fn numbers(&self) -> Vec<u32> {
        let mut numbers: Vec<u32> = self.kept.keys().copied().collect();
        numbers.sort_unstable();
        numbers
    }

    /// Freezes the domain of the person `number`, or thaws it (ADR 0941):
    /// a freeze waits up to `wait_ns` for their threads to stop, and those
    /// still in a call then stop as it returns.
    ///
    /// # Errors
    ///
    /// When they have no domain, or the kernel refuses, in words.
    pub(super) fn freeze(&self, number: u32, frozen: bool, wait_ns: u64) -> Result<(), String> {
        let kept = self.kept.get(&number).ok_or("they have no domain")?;
        let wait_ns = if frozen { wait_ns } else { 0 };
        resource_domain::set_frozen(&SYS, kept.slot(0), frozen, wait_ns)
            .map(drop)
            .map_err(|status| sys::status_name(status.0))
    }
}

/// The name of `user`'s domain below `people`: their name, or their
/// number when their name is longer than a domain's may be.
pub(super) fn domain_name(user: &User) -> String {
    if user.name.len() as u64 <= NAME_MAX { user.name.clone() } else { user.uid.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(name: &str, uid: u32) -> User {
        User {
            name: name.into(),
            uid,
            gid: uid,
            full_name: String::new(),
            home: format!("/users/{name}"),
            shell: String::new(),
        }
    }

    #[test]
    fn a_persons_domain_is_named_for_them() {
        assert_eq!(domain_name(&user("alice", 1000)), "alice");
        let longest = "a".repeat(NAME_MAX as usize);
        assert_eq!(domain_name(&user(&longest, 1001)), longest);
    }

    #[test]
    fn a_name_too_long_for_a_domain_gives_way_to_the_number() {
        let long = "a".repeat(NAME_MAX as usize + 1);
        assert_eq!(domain_name(&user(&long, 1002)), "1002");
    }
}
