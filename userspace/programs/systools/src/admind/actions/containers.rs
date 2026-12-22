// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Containers, from the Containers page (ADR 1150): containers(1) and its
//! follow, for the person's own containers and for the machine's.
//!
//! Each command of containers(1) is one [`Verb`] (`containers/verbs.rs`),
//! and two actions: [`Mine`] runs it on the person's own containers, and
//! [`Machine`] on the machine's, as an administrator. They have the same
//! arguments and answers, and differ in who runs the command, which area a
//! token needs, their addresses and their ids.
//!
//! A person's own containers are changed by authd in their session
//! ([`Runs::InSession`]), since a container is their program and belongs in
//! their resource domain, which their worker does not hold. Every change
//! answers whether it changed anything ([`Action::CHANGED_FROM_ANSWER`]),
//! and is for the person who asked and administrators to read
//! ([`Action::PRIVATE`]), as a request to run a container has its
//! environment in it.

pub mod verbs;

use std::marker::PhantomData;

use accounts::console::{Containers, Owner};
use serde::Deserialize;

use super::secret::{self, Secret};
use super::{Action, Ansible, Args, Bad, Examples, Field, Runs, Tests, command_task};
use crate::containers::cli::LINES_MAX;
use crate::containers::console;
use crate::containers::rules::NAME_MAX;

/// The area of what is done to a person's own containers, which their
/// token needs a scope for.
pub const AREA: &str = "containers";

/// The area of what an administrator does to the machine's containers. It
/// is one of its own, as a program in them may be given what is root's.
pub const MACHINE_AREA: &str = "containers-machine";

/// What a name of Podman's matches, as `containers` checks it.
pub const NAME_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9_.-]*$";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::containers::tests",
    route: "admin-containers",
    same_as_command: "admin-containers",
    browser: "web-console/containers",
    ansible: "web-console/ansible",
};

/// What a [`Verb`] does to the containers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Nothing: it reads.
    Read,
    /// A change that answers at once.
    Change,
    /// A change that may take long, and so runs as a task.
    Task,
}

/// What a [`Verb`] is called, in the person's action and in the machine's.
pub struct Names {
    /// The two actions' ids: `containers.stop`, `containers-machine.stop`.
    pub ids: [&'static str; 2],
    /// Their addresses.
    pub paths: [&'static str; 2],
    /// Their titles.
    pub titles: [&'static str; 2],
}

/// Picks an owner's id of [`Names`].
pub type Id = fn(&Names) -> &'static str;

/// The [`Names`] of the verb `$verb` at `$path`, called `$title`.
macro_rules! names {
    ($verb:literal, $path:literal, $title:literal) => {
        Names {
            ids: [concat!("containers.", $verb), concat!("containers-machine.", $verb)],
            paths: [
                concat!("/api/1/containers/mine", $path),
                concat!("/api/1/containers/machine", $path),
            ],
            titles: [$title, concat!($title, " (the machine's)")],
        }
    };
}
use names;

/// A command of containers(1), on whoever's containers.
pub trait Verb: 'static {
    /// What it is called.
    const NAMES: Names;
    /// What it does.
    const KIND: Kind;
    /// Whether its answer says, when it is a change, if it changed
    /// anything.
    const TELLS: bool = true;
    /// As [`Action::ERRORS`].
    const ERRORS: &'static [&'static str];
    /// As [`Action::SECRET_ANSWER`].
    const SECRET_ANSWER: bool = false;
    /// As [`Action::INPUT_WORDS`].
    const INPUT_WORDS: Option<&'static str> = None;
    /// As [`Action::INPUT_MAX`].
    const INPUT_MAX: usize = secret::INPUT_MAX;

    /// What it takes.
    type Args: Args;

    /// The command's words after `containers`, without `--json`.
    fn words(args: &Self::Args) -> Vec<String>;

    /// As [`Action::input`].
    fn input(_args: &Self::Args) -> Option<Secret> {
        None
    }

    /// As [`Action::subject`].
    fn subject(args: &Self::Args) -> Option<String>;

    /// Its Ansible task, from `task`, the one that runs its command.
    fn task(task: Ansible, _args: &Self::Args) -> Ansible {
        task
    }

    /// As [`Action::examples`], for the owner whose ids `id` picks.
    fn examples(id: Id) -> Examples<Self::Args>;
}

/// Declares the action of every [`Verb`] for one owner: the place of its
/// names in [`Names`], its area, and who runs its reads and its changes.
macro_rules! owner {
    ($(#[$doc:meta])* $owner:ident: $at:literal, $area:ident, reads $reads:ident, changes $changes:ident) => {
        $(#[$doc])*
        pub struct $owner<V>(PhantomData<V>);

        impl<V: Verb> Action for $owner<V> {
            const ID: &'static str = V::NAMES.ids[$at];
            const AREA: &'static str = $area;
            const CHANGES: bool = !matches!(V::KIND, Kind::Read);
            const PATH: &'static str = V::NAMES.paths[$at];
            const RUNS: Runs = match V::KIND {
                Kind::Read => Runs::$reads,
                Kind::Change | Kind::Task => Runs::$changes,
            };
            const LONG: bool = matches!(V::KIND, Kind::Task);
            const PRIVATE: bool = true;
            const CHANGED_FROM_ANSWER: bool = Self::CHANGES && V::TELLS;
            const ERRORS: &'static [&'static str] = V::ERRORS;
            const SECRET_ANSWER: bool = V::SECRET_ANSWER;
            const INPUT_WORDS: Option<&'static str> = V::INPUT_WORDS;
            const INPUT_MAX: usize = V::INPUT_MAX;
            const TESTS: Tests = TESTS;
            const TITLE: &'static str = V::NAMES.titles[$at];
            type Args = V::Args;

            fn argv(args: &V::Args) -> Vec<String> {
                let mut argv = vec!["containers".to_string()];
                argv.extend(V::words(args));
                argv.push("--json".into());
                argv
            }

            fn input(args: &V::Args) -> Option<Secret> {
                V::input(args)
            }

            fn subject(args: &V::Args) -> Option<String> {
                V::subject(args)
            }

            fn ansible(args: &V::Args) -> Ansible {
                V::task(command_task::<Self>(args), args)
            }

            fn examples() -> Examples<V::Args> {
                V::examples(|names| names.ids[$at])
            }
        }
    };
}

owner! {
    /// The person's own containers, by the person.
    Mine: 0, AREA, reads AsThePerson, changes InSession
}

owner! {
    /// The machine's containers, by an administrator.
    Machine: 1, MACHINE_AREA, reads AsAdministrator, changes AsAdministrator
}

/// Whose containers: the person's own or the machine's.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Whose {
    Mine,
    Machine,
}

impl Whose {
    /// The same, as authd is told it.
    pub fn owner(self) -> Owner {
        match self {
            Whose::Mine => Owner::Mine,
            Whose::Machine => Owner::Machine,
        }
    }
}

/// What a follow of containers shows (`GET /api/1/containers/follow`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    /// Whose containers.
    pub owner: Whose,
    /// One of them.
    #[serde(default)]
    pub name: Option<String>,
    /// What they use.
    #[serde(default)]
    pub stats: bool,
    /// The one container's log.
    #[serde(default)]
    pub logs: bool,
    /// How many of its last lines come first.
    #[serde(default)]
    pub lines: u32,
}

impl Follow {
    /// The query's fields.
    pub const FIELDS: [Field; 5] = [
        Field::one_of(
            "owner",
            "Whose containers: the person's own, or the machine's, as an administrator.",
            &["mine", "machine"],
        ),
        Field::text("name", "One container.", 1, NAME_MAX, Some(NAME_PATTERN)).optional(),
        Field::flag("stats", "What they use, every 5 seconds.").optional(),
        Field::flag("logs", "The lines of the one container's log.").optional(),
        Field::number("lines", "How many of the log's last lines come first.", 0, LINES_MAX as i64)
            .optional(),
    ];

    /// The follow, as authd is asked for it, and its command's words.
    ///
    /// # Errors
    ///
    /// The first field that cannot work, and why.
    pub fn checked(self) -> Result<(Containers, Vec<String>), Bad> {
        let asked = Containers {
            owner: self.owner.owner(),
            name: self.name,
            stats: self.stats,
            logs: self.logs,
            lines: self.lines,
        };
        if let Some((field, why)) = console::refusal(&asked) {
            return Err(Bad { field, why });
        }
        let words = console::follow(&asked).map_err(|why| Bad { field: "name", why })?;
        Ok((asked, words))
    }
}

#[cfg(test)]
mod tests;
