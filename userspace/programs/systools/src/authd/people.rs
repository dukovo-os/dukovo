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
        if !holds_people() {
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
        match make_domain(&name) {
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

    /// A new domain for `user`'s screen session's window server (ADR
    /// 1120), [`screen_domain_name`], kept in a slot of its own: beside
    /// their own, so that none of their programs can signal what runs in
    /// it (ADR 0526) and a freeze of theirs leaves it drawing (ADR 0941).
    /// Its out-of-memory class is `app`, as their programs'.
    ///
    /// # Errors
    ///
    /// When authd holds no people domain, or the kernel refuses, in
    /// words: a screen session's keeper runs nowhere else.
    pub(super) fn screen_domain(user: &User) -> Result<Spares, String> {
        if !holds_people() {
            return Err("authd holds no people domain to open screen sessions in: its service \
                        file needs `people = true`"
                .into());
        }
        let name = screen_domain_name(user);
        make_domain(&name).map_err(|why| format!("cannot make the domain people/{name}: {why}"))
    }

    /// Takes the domain of the person `number` out of those kept, to stop
    /// it: the guest's, whose session ended (ADR 1126).
    pub(super) fn take(&mut self, number: u32) -> Option<Spares> {
        self.kept.remove(&number)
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

/// A new domain for the check that a person could sign in (ADR 1363): below
/// `people`, as a person's is, with a name that no account's can be.
///
/// # Errors
///
/// When authd holds no people domain, or the kernel refuses, in words.
pub(super) fn check_domain() -> Result<Spares, String> {
    if !holds_people() {
        return Err("authd holds no people domain: its service file needs `people = true`".into());
    }
    make_domain("=sign-in-check")
        .map_err(|why| format!("cannot make the domain people/=sign-in-check: {why}"))
}

/// Ends all that runs in `domain`.
pub(super) fn stop(domain: &Spares) {
    if let Err(status) = resource_domain::stop(&SYS, domain.slot(0)) {
        eprintln!("authd: cannot stop a domain: {}", sys::status_name(status.0));
    }
}

/// Whether authd holds the domain `people`, in which it makes each
/// person's.
fn holds_people() -> bool {
    capability::info(&SYS, SLOT_DOMAIN).is_ok_and(|info| info.kind == ObjectKind::ResourceDomain)
}

/// Makes the domain `people/NAME`, of the out-of-memory class `app`, as
/// people's programs are, in a slot of its own.
///
/// # Errors
///
/// When there is no slot for it or the kernel refuses, in words.
fn make_domain(name: &str) -> Result<Spares, String> {
    let kept = Spares::new(1).map_err(|err| format!("no slot for it: {err}"))?;
    resource_domain::create(
        &SYS,
        SLOT_DOMAIN,
        name.as_bytes(),
        WEIGHT_DEFAULT,
        NO_LIMIT,
        OomClass::App,
        kept.slot(0),
    )
    .map_err(|status| sys::status_name(status.0))?;
    Ok(kept)
}

/// The name of `user`'s domain below `people`: their name, or their
/// number when their name is longer than a domain's may be.
pub(super) fn domain_name(user: &User) -> String {
    if user.name.len() as u64 <= NAME_MAX { user.name.clone() } else { user.uid.to_string() }
}

/// The name of the domain of `user`'s screen session (ADR 1120):
/// `=screen-` and what names their own, with a character no account's
/// name holds, so that it is never a person's domain. A person has one
/// screen session at a time; a domain left from one that ended, whose
/// last threads are ending, may share the name for a moment, as the
/// kernel allows.
pub(super) fn screen_domain_name(user: &User) -> String {
    let name = format!("=screen-{}", domain_name(user));
    if name.len() as u64 <= NAME_MAX { name } else { format!("=screen-{}", user.uid) }
}

/// Whether the domain at `path` is of a screen session, or in one: the
/// window server and the desktop run there, away from the person's own
/// programs.
pub(super) fn is_of_screen(path: &str) -> bool {
    path.starts_with("people/=screen-")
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
    fn a_screen_domain_is_named_as_no_persons_can_be() {
        assert_eq!(screen_domain_name(&user("alice", 1000)), "=screen-alice");
        assert!(accounts::check_name("=screen-alice").is_err());
        let long = "a".repeat(NAME_MAX as usize - 3);
        assert_eq!(screen_domain_name(&user(&long, 1003)), "=screen-1003");
        for uid in [1000, 1003] {
            let of = user(if uid == 1000 { "alice" } else { &long }, uid);
            assert!(is_of_screen(&format!("people/{}", screen_domain_name(&of))));
            assert!(!is_of_screen(&format!("people/{}", domain_name(&of))));
        }
    }

    #[test]
    fn a_name_too_long_for_a_domain_gives_way_to_the_number() {
        let long = "a".repeat(NAME_MAX as usize + 1);
        assert_eq!(domain_name(&user(&long, 1002)), "1002");
    }
}
