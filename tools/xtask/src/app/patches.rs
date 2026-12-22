// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crates an app takes patched: from the tree
//! ([`crate::patched::PROGRAMS`]) and from the ports' toolchain.
//!
//! An app is a workspace of its own, so its build names them itself. It
//! names only those its `Cargo.lock` reaches, read as `dukui new` reads it
//! ([`dukui_tool::lock`]), since Cargo warns of every patch it does not
//! use. A lock made outside `ob` may hold a newer version of one than the
//! tree has a patch for, which Cargo would take unpatched: [`settle`] moves
//! it back.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use dukui_tool::lock::{self, Package};

use super::App;
use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, ports, userspace};

/// A patched crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Patch {
    name: String,
    version: String,
    /// The folder of one from the tree; none for one of the ports', which
    /// Cargo for Radix gives Cargo itself.
    dir: Option<PathBuf>,
}

/// Every patched crate there is.
pub(super) fn all(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<Vec<Patch>> {
    let set = &crate::patched::PROGRAMS;
    let tree = crate::patched::crates(ctx, set)?.into_iter().map(|krate| Patch {
        dir: Some(crate::patched::dir(ctx, set, &krate)),
        name: krate.name,
        version: krate.version,
    });
    let ports = userspace::port_patches(toolchain).into_iter().map(|(name, version)| Patch {
        name,
        version,
        dir: None,
    });
    Ok(tree.chain(ports).collect())
}

/// The arguments that give Cargo those of `patches` that are the tree's.
pub(super) fn tree_configs(patches: &[Patch]) -> Vec<String> {
    let mut arguments = Vec::new();
    for patch in patches {
        if let Some(dir) = &patch.dir {
            arguments.push("--config".to_string());
            arguments.push(format!(
                "patch.crates-io.{}.path={:?}",
                patch.name,
                dir.display().to_string()
            ));
        }
    }
    arguments
}

/// Those of `patches` that are the ports', as `<name>-<version>`.
pub(super) fn port_crates(patches: &[Patch]) -> Vec<String> {
    let ports = patches.iter().filter(|patch| patch.dir.is_none());
    ports.map(|patch| format!("{}-{}", patch.name, patch.version)).collect()
}

/// The part of a version that semver-compatible versions share: the major
/// number, or below 1.0 the numbers up to the first that is not 0.
fn line(version: &str) -> &str {
    let mut end = 0;
    for part in version.split('.') {
        end += part.len();
        if part != "0" {
            break;
        }
        end += 1;
    }
    version.get(..end).unwrap_or(version)
}

/// Whether `patch` is of the crate `package` is, or of a version of it that
/// Cargo takes for the same.
fn is_for(patch: &Patch, package: &Package) -> bool {
    patch.name == package.name && line(&patch.version) == line(&package.version)
}

/// Resolves the app's `Cargo.lock`, moves each crate of it that is at
/// another version than its patch to the patch's, and gives the patches the
/// app reaches. `cargo` gives Cargo for Radix on the app's manifest for a
/// subcommand, with the patches it is given.
///
/// # Errors
///
/// If Cargo cannot resolve the app or move a crate, or its lock cannot be
/// read.
pub(super) fn settle(
    ctx: &Ctx,
    app: &App,
    patches: &[Patch],
    cargo: impl Fn(&str, &[Patch]) -> Result<Command>,
) -> Result<Vec<Patch>> {
    let path = app.folder.join("Cargo.lock");
    let reached = || -> Result<BTreeSet<Package>> {
        let text =
            std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
        lock::reached(&text, &app.package)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))
    };
    let used = |reached: &BTreeSet<Package>| -> Vec<Patch> {
        let used = patches.iter().filter(|patch| reached.iter().any(|p| is_for(patch, p)));
        used.cloned().collect()
    };
    step("Resolving the app's crates");
    // What it prints is every dependency's description, and warnings of the
    // patches the app does not reach.
    let mut resolve = cargo("metadata", patches)?;
    process::output(ctx, resolve.args(["--format-version", "1"]))?;
    let mut found = reached()?;
    let mut moved = false;
    for package in &found {
        let same = |patch: &&Patch| is_for(patch, package);
        if !package.from_registry
            || patches.iter().filter(same).any(|patch| patch.version == package.version)
        {
            continue;
        }
        let Some(patch) = patches.iter().find(same) else { continue };
        step(&format!(
            "Taking {} {} in {} in place of {}: the version Dukovo patches",
            package.name,
            patch.version,
            ctx.display(&path),
            package.version
        ));
        let mut update = cargo("update", &used(&found))?;
        update.arg("-p").arg(format!("{}@{}", package.name, package.version));
        process::run(ctx, update.args(["--precise", &patch.version]))?;
        moved = true;
    }
    if moved {
        found = reached()?;
    }
    Ok(used(&found))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(name: &str, version: &str, dir: Option<&str>) -> Patch {
        Patch { name: name.into(), version: version.into(), dir: dir.map(PathBuf::from) }
    }

    #[test]
    fn versions_of_one_line_are_those_cargo_takes_for_each_other() {
        for (version, expected) in
            [("1.2.3", "1"), ("0.3.14", "0.3"), ("0.0.7", "0.0.7"), ("10.0.0", "10")]
        {
            assert_eq!(line(version), expected, "{version}");
        }
    }

    #[test]
    fn each_kind_of_patch_is_named_where_it_is_given() {
        let patches = [patch("vello_cpu", "0.5.0", Some("/t/v")), patch("libc", "0.2.191", None)];
        assert_eq!(tree_configs(&patches), ["--config", "patch.crates-io.vello_cpu.path=\"/t/v\""]);
        assert_eq!(port_crates(&patches), ["libc-0.2.191"]);
    }

    /// A lock of an app whose `libc` is newer than the patch, which also has
    /// one line of `random` and none of the other patched one.
    const LOCK: &str = r#"
[[package]]
name = "counter"
version = "0.2.0"
dependencies = ["libc", "random"]

[[package]]
name = "libc"
version = "0.2.192"
source = "registry+https://example.org/index"

[[package]]
name = "random"
version = "0.4.3"
source = "registry+https://example.org/index"
"#;

    #[test]
    fn a_crate_that_drifted_is_moved_back_and_only_what_the_app_reaches_is_named() {
        let dir = std::env::temp_dir().join(format!("ob-patches-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = Ctx {
            root: dir.clone(),
            out: dir.join("out"),
            target: dir.join("target"),
            config: crate::config::Config::default(),
            verbose: false,
        };
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"counter\"\nversion = \"0.2.0\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("bundle.toml"), "id = \"a.b\"\nname = \"B\"\nicon = \"c\"\n")
            .unwrap();
        std::fs::write(dir.join("Cargo.lock"), LOCK).unwrap();
        let app = App::read(&dir).unwrap();
        let patches = [
            patch("libc", "0.2.191", None),
            patch("random", "0.3.4", None),
            patch("random", "0.4.3", None),
            patch("vello_cpu", "0.5.0", Some("/t/v")),
        ];
        // A Cargo that records what it is asked and, asked to update, writes
        // the version into the lock.
        let asked = dir.join("asked");
        let cargo = |subcommand: &str, used: &[Patch]| {
            let mut cmd = Command::new("sh");
            cmd.current_dir(&dir).args([
                "-c",
                "echo \"$@\" >>asked; [ $1 != update ] || sed -i s/0.2.192/0.2.191/ Cargo.lock",
                "sh",
                subcommand,
            ]);
            cmd.arg(used.len().to_string());
            Ok(cmd)
        };
        let used = settle(&ctx, &app, &patches, cargo).unwrap();
        assert_eq!(port_crates(&used), ["libc-0.2.191", "random-0.4.3"]);
        assert_eq!(tree_configs(&used), [] as [&str; 0]);
        assert_eq!(
            std::fs::read_to_string(&asked).unwrap(),
            "metadata 4 --format-version 1\nupdate 2 -p libc@0.2.192 --precise 0.2.191\n"
        );
        // A lock at the patched versions is left as it is.
        std::fs::remove_file(&asked).unwrap();
        settle(&ctx, &app, &patches, cargo).unwrap();
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), "metadata 4 --format-version 1\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
