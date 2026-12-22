// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! containers(1)'s way to Podman (ADR 1156): whether the Podman bundle is
//! installed and allowed to run with the caller's access, which store a
//! command reaches, and Podman run on it with its answer kept.
//!
//! Podman is a command of a bundle that runs with your access (ADR 0644),
//! whose first run asks the person on the machine's console (bundle(1),
//! ADR 0224). containers(1) runs where nobody can be asked (the web
//! console's worker, SSH, a devbox), so it asks bundled first what the
//! person said, and refuses with CTR-101 or CTR-102 before Podman starts
//! rather than leave Podman to ask. Podman then runs through
//! `/applications/commands/podman` as a person's shell runs it.
//!
//! A store is the caller's own (a person's rootless storage, or root's
//! under elevate) or a container service's, which Spark keeps in the
//! service's state and live folders (`manifest::service::arguments`, ADR
//! 0646). Reads of a service's store need the right to read those
//! folders, which an administrator has under elevate.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use manifest::service::{live_folder, state_folder};

use crate::bundles::protocol::Find;
use crate::bundles::run::{Target, allowed_your_access, locate};
use crate::servicefiles;
use crate::util::{Fail, fail};

/// The Podman bundle's ID.
pub const BUNDLE_ID: &str = "io.podman.podman";

/// The command a person's shell runs for `podman`: bundle(1), which runs
/// the bundle's program with the caller's access once it is allowed.
pub const COMMAND: &str = "/applications/commands/podman";

/// What Podman's `exec` is given for a shell on the caller's terminal: the
/// mark that has Hull end the shell when the terminal goes, as closing a
/// terminal's window or locking the web console does, where conmon would
/// leave it running; and no keys that detach, so that Ctrl+P, the first of
/// Podman's two, is the shell's.
pub const SHELL_OPTIONS: [&str; 3] = ["--env", crate::hull::HANGS_UP, "--detach-keys="];

/// Which Podman store a command reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Store {
    /// The caller's own: a person's rootless storage, or root's.
    Own,
    /// The container service `name`'s: its storage in the service's state
    /// folder, its run root and temporary files in its live folder.
    Service {
        /// The service's name.
        name: String,
        /// The account it runs as, which places its live folder.
        account: Option<String>,
    },
}

impl Store {
    /// The store of the container service `name`, from its service file.
    ///
    /// # Errors
    ///
    /// CTR-103 if no service file of that name reads, or it runs no
    /// container.
    pub fn service(name: &str) -> Result<Store, Fail> {
        let found = servicefiles::read_all().into_iter().find(|(file, _, _)| file == name);
        match found {
            Some((_, _, service)) if service.container.is_some() => {
                Ok(Store::Service { name: name.to_string(), account: service.account })
            }
            _ => Err(fail(format!(
                "there is no container service called {name}; `service list` shows the services \
                 (CTR-103)"
            ))),
        }
    }

    /// Podman's global options for this store, as Spark gives them
    /// (`manifest::service::arguments`): none for the caller's own. Hull
    /// keeps the containers of a service without an account in a folder of
    /// the service's (`manifest::service::hull_state`), which only the
    /// service's own view shows it at root's usual place, so Podman is told
    /// to name that folder to Hull; what asks Hull, as `stats` and `top` do,
    /// finds no container otherwise. The Hull of a service with an account
    /// keeps them where only that service's view reaches.
    pub fn words(&self) -> Vec<String> {
        match self {
            Store::Own => Vec::new(),
            Store::Service { name, account } => {
                let live = live_folder(name, account.as_deref());
                let mut words: Vec<String> = vec![
                    "--root".into(),
                    format!("{}/storage", state_folder(name)),
                    "--runroot".into(),
                    format!("{live}/storage"),
                    "--tmpdir".into(),
                    format!("{live}/libpod"),
                ];
                if account.is_none() {
                    words.extend(["--runtime-flag".into(), format!("root={live}/hull")]);
                }
                words
            }
        }
    }
}

/// What bundled says of Podman for the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Installed, and allowed to run with the caller's access.
    Allowed,
    /// Installed, but its first-run question is not answered yes.
    NotAllowed,
    /// Not installed for the caller or for everyone.
    Missing,
}

/// What bundled says of Podman for the caller, asking nobody.
pub fn standing() -> Standing {
    match locate(&Find::Id(BUNDLE_ID.into())) {
        Ok(Target::Bundle(found, said)) if allowed_your_access(&found, &said) => Standing::Allowed,
        Ok(Target::Bundle(..)) => Standing::NotAllowed,
        Ok(Target::AddOn(_)) | Err(_) => Standing::Missing,
    }
}

/// The refusal for a Podman that is not [`Standing::Allowed`].
pub fn refusal(standing: Standing) -> Option<Fail> {
    match standing {
        Standing::Allowed => None,
        Standing::Missing => Some(fail(
            "Podman is not installed. Install it for everyone with: bundle install \
             io.podman.podman --for-everyone (CTR-101)"
                .into(),
        )),
        Standing::NotAllowed => Some(fail(
            "Podman has not been allowed to run with your access. Allow it at the machine's own \
             console with: bundle grant io.podman.podman runs-with-your-access (CTR-102)"
                .into(),
        )),
    }
}

/// Podman on one store, ready to run.
#[derive(Clone, Debug)]
pub struct Podman {
    store: Store,
}

impl Podman {
    /// Podman on `store`, once bundled says it is installed and allowed.
    ///
    /// # Errors
    ///
    /// CTR-101 or CTR-102 ([`refusal`]).
    pub fn ready(store: Store) -> Result<Podman, Fail> {
        match refusal(standing()) {
            Some(refused) => Err(refused),
            None => Ok(Podman { store }),
        }
    }

    /// The store it runs on.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The command for Podman with `args` after the store's options, its
    /// standard streams the caller's: for a command that talks to the
    /// person, as `exec -it` does.
    pub fn command<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> Command {
        let mut command = Command::new(COMMAND);
        command.args(self.store.words()).args(args);
        command
    }

    /// Whether the store has a `kind`, `container` or `volume`, that `name`
    /// names.
    ///
    /// # Errors
    ///
    /// CTR-114 if Podman does not say.
    pub fn has(&self, kind: &str, name: &str) -> Result<bool, Fail> {
        let status = self
            .command(&[kind, "exists", name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
        match status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(fail(format!("Podman does not say if there is a {kind} {name} (CTR-114)"))),
        }
    }

    /// Runs Podman with `args`, `input` on its standard input, and gives
    /// its standard output.
    ///
    /// # Errors
    ///
    /// Podman's failure as [`failure`] words it.
    pub fn output_with<S: AsRef<std::ffi::OsStr>>(
        &self,
        args: &[S],
        input: &[u8],
    ) -> Result<Vec<u8>, Fail> {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
        if let Some(mut stdin) = child.stdin.take() {
            // Podman may end before it reads all of its input, as when it
            // refuses the arguments; its answer says why.
            let _ = stdin.write_all(input);
        }
        let output = child
            .wait_with_output()
            .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
        answer(output)
    }

    /// Runs Podman with `args` and nothing on its standard input, and
    /// gives its standard output.
    ///
    /// # Errors
    ///
    /// As [`Podman::output_with`].
    pub fn output<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> Result<Vec<u8>, Fail> {
        self.output_with(args, &[])
    }
}

/// Podman's standard output if it succeeded, else its failure.
fn answer(output: Output) -> Result<Vec<u8>, Fail> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(failure(&String::from_utf8_lossy(&output.stderr)))
}

/// The failure for Podman's error output `said`: the last line that says
/// something, with Podman's own `Error: ` taken off, ended by the CTR ID
/// [`super::errors::id_of`] finds for it.
pub fn failure(said: &str) -> Fail {
    let line = said
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Podman failed and said nothing");
    let line = line.strip_prefix("Error: ").unwrap_or(line);
    fail(format!("{line} ({})", super::errors::id_of(line)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_services_store_is_its_state_and_live_folders() {
        let store = Store::Service { name: "web".into(), account: None };
        assert_eq!(
            store.words(),
            [
                "--root",
                "/system/state/services/web/storage",
                "--runroot",
                "/system/live/containers/services/web/storage",
                "--tmpdir",
                "/system/live/containers/services/web/libpod",
                "--runtime-flag",
                "root=/system/live/containers/services/web/hull",
            ]
        );
        let theirs = Store::Service { name: "web".into(), account: Some("web".into()) };
        assert!(!theirs.words().contains(&"--runtime-flag".to_string()));
        assert!(Store::Own.words().is_empty());
    }

    #[test]
    fn the_refusals_end_with_their_ids() {
        assert!(refusal(Standing::Allowed).is_none());
        let missing = refusal(Standing::Missing).unwrap().message;
        assert!(missing.ends_with("--for-everyone (CTR-101)"), "{missing}");
        let not_allowed = refusal(Standing::NotAllowed).unwrap().message;
        assert!(not_allowed.contains("at the machine's own console"), "{not_allowed}");
        assert!(not_allowed.ends_with("runs-with-your-access (CTR-102)"), "{not_allowed}");
    }
}
