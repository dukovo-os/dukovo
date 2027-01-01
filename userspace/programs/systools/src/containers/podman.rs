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
//!
//! The store of a service with an account is read by Podman run as that
//! account, which only Spark can start (`spark_api::run`, ADR 0569).
//! Podman makes its folders, locks and database by path wherever it runs:
//! root's would leave folders of root's that the service's own Podman
//! cannot write, and would make files as root wherever a link of the
//! account's leads.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use manifest::service::{PODMAN, live_folder, state_folder};
use spark_api::run::{self as spark_run, Ran, Run};

use crate::bundles::as_service;
use crate::bundles::grants::{YOUR_ACCESS, how_to_allow};
use crate::bundles::protocol::Find;
use crate::bundles::run::{Target, allowed_your_access, locate};
use crate::servicefiles;
use crate::util::{self, Fail, fail};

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
    /// finds its own, as Podman runs in that service's view
    /// ([`Store::elsewhere`]).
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

    /// The service whose store this is and its account, when that account
    /// is not the caller's: Podman then runs as the account, through Spark.
    pub fn elsewhere(&self) -> Option<(&str, &str)> {
        match self {
            Store::Service { name, account: Some(account) }
                if util::user_id(account) != Some(util::own_user()) =>
            {
                Some((name, account))
            }
            _ => None,
        }
    }

    /// Podman's standard output for `args` on this store, the service
    /// `service`'s, run by Spark as the service's account and in its view.
    /// Spark makes the service's folders as the account's if they are not
    /// there, as at a start.
    ///
    /// # Errors
    ///
    /// Spark's refusal, or Podman's failure as [`failure`] words it.
    pub fn read_through_spark<S: AsRef<str>>(
        &self,
        service: &str,
        args: &[S],
    ) -> Result<Vec<u8>, Fail> {
        // What Spark reads is Podman's output and its warnings in one.
        let mut arguments = vec!["--log-level=error".to_string()];
        arguments.extend(self.words());
        arguments.extend(args.iter().map(|arg| arg.as_ref().to_string()));
        let asked = Run { service: service.into(), program: PODMAN.into(), arguments };
        ran(as_service::ask_to_run(&asked).map_err(|why| fail(format!("{why} (CTR-114)")))?)
    }
}

/// What Podman wrote, when Spark ran it, if it succeeded.
fn ran(ran: Ran) -> Result<Vec<u8>, Fail> {
    match ran.code {
        None => {
            Err(fail(format!("Podman did not end within {} seconds (CTR-114)", spark_run::SECONDS)))
        }
        Some(0) if ran.output.len() >= spark_run::OUTPUT_MAX => {
            Err(fail("Podman's answer is longer than Spark passes on (CTR-114)".into()))
        }
        Some(0) => Ok(ran.output),
        Some(_) => Err(failure(&String::from_utf8_lossy(&ran.output))),
    }
}

/// What bundled says of Podman for the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Installed, and allowed to run with the caller's access.
    Allowed,
    /// Installed, but its first-run question is not answered yes.
    NotAllowed,
    /// Not installed for everyone, though perhaps for the caller alone.
    Missing,
}

/// What bundled says of Podman for the caller, asking nobody.
pub fn standing() -> Standing {
    // A Podman the caller installed for themselves has no command here.
    if !Path::new(COMMAND).exists() {
        return Standing::Missing;
    }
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
            "Podman is not installed for everyone. Install it with: elevate bundle install \
             --for-everyone io.podman.podman (CTR-101)"
                .into(),
        )),
        Standing::NotAllowed => Some(fail(format!(
            "Podman may not run with your access yet. {} (CTR-102)",
            how_to_allow("Podman", BUNDLE_ID, YOUR_ACCESS)
        ))),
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

    /// Refuses a store that Podman cannot be run on with the caller's
    /// streams, as one that is another account's cannot.
    ///
    /// # Errors
    ///
    /// CTR-114, with the commands that tell the same.
    pub fn streams(&self) -> Result<(), Fail> {
        let Some((service, account)) = self.store.elsewhere() else { return Ok(()) };
        Err(fail(format!(
            "the containers of {service} are the account {account}'s, whose Podman alone works on \
             them, so they are not followed and their log is not read here: `log --service \
             {service}` shows what they wrote, and `containers --service {service} stats` what \
             they use (CTR-114)"
        )))
    }

    /// The command for Podman with `args` after the store's options, its
    /// standard streams the caller's: for a command that talks to the
    /// person, as `exec -it` does.
    ///
    /// # Errors
    ///
    /// As [`Podman::streams`]'.
    pub fn command<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> Result<Command, Fail> {
        self.streams()?;
        let mut command = Command::new(COMMAND);
        command.args(self.store.words()).args(args);
        Ok(command)
    }

    /// Whether the store has a `kind`, `container` or `volume`, that `name`
    /// names.
    ///
    /// # Errors
    ///
    /// CTR-114 if Podman does not say.
    pub fn has(&self, kind: &str, name: &str) -> Result<bool, Fail> {
        let status = self
            .command(&[kind, "exists", name])?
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
    pub fn output_with<S: AsRef<str>>(&self, args: &[S], input: &[u8]) -> Result<Vec<u8>, Fail> {
        if let Some((service, _)) = self.store.elsewhere() {
            // A service's store is only read, and no read has input.
            return self.store.read_through_spark(service, args);
        }
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        let mut child = self
            .command(&args)?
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
    pub fn output<S: AsRef<str>>(&self, args: &[S]) -> Result<Vec<u8>, Fail> {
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
    fn a_store_of_another_account_is_never_worked_on_by_the_callers_podman() {
        let service = |account: Option<&str>| Podman {
            store: Store::Service { name: "web".into(), account: account.map(String::from) },
        };
        // A name no account has is never the caller's.
        let theirs = service(Some("no-such-account"));
        assert_eq!(theirs.store.elsewhere(), Some(("web", "no-such-account")));
        let refused = theirs.command(&["ps"]).unwrap_err().message;
        assert!(refused.contains("log --service web") && refused.ends_with("(CTR-114)"));
        let own = util::user_name(util::own_user());
        for podman in [service(None), service(Some(&own)), Podman { store: Store::Own }] {
            assert_eq!(podman.store.elsewhere(), None);
            assert!(podman.command(&["ps"]).is_ok());
        }
    }

    #[test]
    fn what_spark_ran_is_podmans_answer_or_its_failure() {
        let of = |code, output: Vec<u8>| ran(Ran { code, output });
        assert_eq!(of(Some(0), b"[]".to_vec()).unwrap(), b"[]");
        let failed = of(Some(125), b"a warning\nError: no such container x\n".to_vec());
        assert_eq!(failed.unwrap_err().message, "no such container x (CTR-103)");
        for (code, output) in [(None, Vec::new()), (Some(0), vec![b' '; spark_run::OUTPUT_MAX])] {
            assert!(of(code, output).unwrap_err().message.ends_with("(CTR-114)"));
        }
    }

    #[test]
    fn the_refusals_end_with_their_ids() {
        assert!(refusal(Standing::Allowed).is_none());
        let missing = refusal(Standing::Missing).unwrap().message;
        assert!(missing.starts_with("Podman is not installed for everyone. "), "{missing}");
        assert!(missing.ends_with("--for-everyone io.podman.podman (CTR-101)"), "{missing}");
        let not_allowed = refusal(Standing::NotAllowed).unwrap().message;
        assert!(not_allowed.contains("web console, then Apps, Podman, Allow."), "{not_allowed}");
        let command = "bundle grant io.podman.podman runs-with-your-access (CTR-102)";
        assert!(not_allowed.ends_with(command), "{not_allowed}");
    }
}
