// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crates of the SDK that a build for the developer's own computer is
//! given: DukUI, `dukui-code`, `web-client`, and those they need changed.
//!
//! An app's `Cargo.toml` asks for DukUI by its version, as for the other two,
//! and the copy it gets is in the SDK's package and in no registry, so Cargo
//! is told of it each time. Cargo resolves a workspace whole, whichever
//! package it is asked for, so what any package of the workspace takes counts.
//! It also warns of each crate it is told of and does not use, so a workspace
//! is given only what its `Cargo.lock` has.
//!
//! A lock may not have it yet: there is none, or a package began to ask for
//! DukUI a moment ago. It is brought up to date first then, with all of the
//! crates given and what Cargo says of them left out.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::error::{output, read, write};
use crate::kit::{self, Kit};
use crate::patches::{self, Patch};
use crate::{Context, Result, lock};

/// A workspace of the developer's, as its `Cargo.toml` files say it is.
#[derive(Debug, Deserialize)]
pub(crate) struct Workspace {
    /// Its folder.
    #[serde(rename = "workspace_root")]
    pub(crate) folder: PathBuf,
    packages: Vec<Member>,
}

/// A package of a workspace.
#[derive(Debug, Deserialize)]
struct Member {
    dependencies: Vec<Dependency>,
}

/// A crate that a package asks for.
#[derive(Debug, Deserialize)]
struct Dependency {
    /// Its name in the registry.
    name: String,
    /// Where it comes from; none for one in a folder.
    source: Option<String>,
}

impl Workspace {
    /// The workspace that `metadata`, Cargo's command of that name, is of.
    ///
    /// # Errors
    ///
    /// If there is none, or Cargo cannot read it.
    pub(crate) fn of(mut metadata: Command) -> Result<Workspace> {
        let said = output(metadata.args(["--no-deps", "--format-version", "1"]))?;
        serde_json::from_slice(&said.stdout)
            .context(|| "reading what `cargo metadata` wrote".to_string())
    }

    /// Whether a package of it asks a registry for the crate `name`.
    fn asks_for(&self, name: &str) -> bool {
        let mut asked = self.packages.iter().flat_map(|package| &package.dependencies);
        asked.any(|dependency| dependency.name == name && dependency.source.is_some())
    }
}

/// The crates of `kit` that the workspace in `folder` may be given: all but
/// those it changes with a `[patch]` of its own, of which Cargo takes no two.
pub(crate) fn offered(kit: &Kit, folder: &Path) -> Vec<Patch> {
    let manifest = read(&folder.join("Cargo.toml")).unwrap_or_default();
    let own = patches::own(&manifest);
    kit.given().into_iter().filter(|patch| !own.contains(&patch.name)).collect()
}

/// Those of [`offered`] that the lock of the workspace in `folder` has, or
/// needs once it is up to date. `cargo` gives Cargo in the workspace for a
/// subcommand. With `settles`, a lock that lacks one is brought up to date.
///
/// What goes wrong on the way is left for the Cargo that is given the crates
/// to say: it meets the same.
pub(crate) fn given(
    kit: &Kit,
    folder: &Path,
    settles: bool,
    cargo: impl Fn(&str) -> Command,
) -> Vec<Patch> {
    let offered = offered(kit, folder);
    let file = folder.join(kit::LOCK);
    let locked = || patches::locked(&offered, &std::fs::read_to_string(&file).ok()?).ok();
    if let Some(locked) = locked() {
        // Which crates are asked for is read from the lock where it can be:
        // Cargo takes a moment to say it.
        let lacks = |workspace: &Workspace| {
            let missing = offered.iter().filter(|patch| !locked.contains(patch));
            missing.into_iter().any(|patch| workspace.asks_for(&patch.name))
        };
        let is_whole = locked.len() == offered.len();
        if is_whole || !Workspace::of(cargo("metadata")).is_ok_and(|workspace| lacks(&workspace)) {
            return locked;
        }
    }
    let settled = settles && {
        if !file.exists() {
            let _ = begin_lock(kit, folder);
        }
        let mut settling = cargo("metadata");
        settling.args(["--format-version", "1"]).args(patches::configs(&offered));
        output(settling.stdin(Stdio::null())).is_ok()
    };
    settled.then(locked).flatten().unwrap_or(offered)
}

/// Writes the lock that the workspace in `folder` begins with, the one the
/// SDK was tried with: Cargo keeps the entries the workspace uses, adds its
/// own and drops the rest. A crate it changes itself is left out, since Cargo
/// takes a `[patch]` of another version than the lock's for one that is not
/// used.
///
/// # Errors
///
/// If a file cannot be read or written.
pub(crate) fn begin_lock(kit: &Kit, folder: &Path) -> Result<()> {
    let own: BTreeSet<String> = patches::own(&read(&folder.join("Cargo.toml"))?);
    let ours = kit.folder.join(kit::LOCK);
    let text = lock::without(&read(&ours)?, &own).context(|| ours.display().to_string())?;
    write(&folder.join(kit::LOCK), &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(dependencies: &str) -> Workspace {
        let said = format!(
            r#"{{"workspace_root":"/w","packages":[{{"dependencies":[]}},
            {{"dependencies":[{dependencies}]}}],"target_directory":"/w/target"}}"#
        );
        serde_json::from_str(&said).unwrap()
    }

    #[test]
    fn a_workspace_asks_for_what_any_package_of_it_takes_from_a_registry() {
        let from_a_registry =
            r#"{"name":"dukui","source":"registry+https://example.org","req":"^1"}"#;
        let from_a_folder = r#"{"name":"dukui","source":null,"req":"*","path":"/w/dukui"}"#;
        assert!(workspace(from_a_registry).asks_for("dukui"));
        assert!(!workspace(from_a_registry).asks_for("resvg"));
        assert!(!workspace(from_a_folder).asks_for("dukui"));
    }
}
