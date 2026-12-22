// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Containers, from the Containers page (ADR 1150): containers(1) and its
//! follow, for the person's own containers and for the machine's.

use accounts::console::{Containers, Owner};
use serde::Deserialize;

use super::{Bad, Field};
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
