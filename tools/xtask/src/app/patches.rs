// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crates an app takes patched: from the tree
//! ([`crate::patched::PROGRAMS`]) and from the ports' toolchain.
//!
//! An app is a workspace of its own, so its build names them itself. It
//! names only those its `Cargo.lock` reaches, read as `dukui new` reads it
//! ([`dukui_tool::lock`]), since Cargo warns of every patch it does not
//! use. A lock made outside `ob` may hold another version of one than the
//! tree has a patch for, which Cargo would take unpatched: [`settle`] moves
//! it to the patch's.
//!
//! The app's own lock names the ports' crates as crates.io has them, since
//! the app's tests are built from it with `cargo` alone. Did it name the
//! patched ones, which are in no registry, `cargo test` would lock the
//! newest of each in their place.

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

/// Resolves the app's own `Cargo.lock`, moves each crate of it that is at
/// another version than its patch to the patch's, and gives the patches the
/// app reaches. `cargo` gives Cargo on the app's manifest for a subcommand,
/// with no patch but those the app names itself.
///
/// # Errors
///
/// If Cargo cannot resolve the app or move a crate, or its lock cannot be
/// read.
pub(super) fn settle(
    ctx: &Ctx,
    app: &App,
    patches: &[Patch],
    cargo: impl Fn(&str) -> Command,
) -> Result<Vec<Patch>> {
    let path = app.folder.join("Cargo.lock");
    let reached = || -> Result<BTreeSet<Package>> {
        let text =
            std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
        lock::reached(&text, &app.package)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))
    };
    step("Resolving the app's crates");
    // What it prints is every dependency's description.
    process::output(ctx, cargo("metadata").args(["--format-version", "1"]))?;
    // Cargo moves one crate at a time, and refuses while another needs the
    // version it leaves or lacks the one it takes, so a crate it refuses is
    // tried again once others have moved. A round for each patch is more
    // than any order of them needs.
    let mut refused = None;
    for _ in 0..=patches.len() {
        let found = reached()?;
        let drifted = drifted(&found, patches);
        if drifted.is_empty() {
            let used = patches.iter().filter(|patch| found.iter().any(|p| is_for(patch, p)));
            return Ok(used.cloned().collect());
        }
        let mut moved = false;
        for (package, patch) in &drifted {
            let mut update = cargo("update");
            update.arg("-p").arg(format!("{}@{}", package.name, package.version));
            if let Err(why) = process::output(ctx, update.args(["--precise", &patch.version])) {
                refused = Some(why.hint(format!(
                    "Dukovo patches {0} {1}, and a crate the app needs does not take that \
                     version: give the app a version of that crate that takes {0} {1}",
                    patch.name, patch.version
                )));
                continue;
            }
            moved = true;
            step(&format!(
                "Took {} {} in {} in place of {}: the version Dukovo patches",
                package.name,
                patch.version,
                ctx.display(&path),
                package.version
            ));
        }
        if !moved {
            break;
        }
    }
    Err(refused.unwrap_or_else(|| {
        Error::new(format!("{}: Cargo keeps other versions than Dukovo patches", path.display()))
    }))
}

/// Those of `found` that are at another version than their patch, each with
/// it.
fn drifted(found: &BTreeSet<Package>, patches: &[Patch]) -> Vec<(Package, Patch)> {
    let mut drifted = Vec::new();
    for package in found.iter().filter(|package| package.from_registry) {
        let mut of_it = patches.iter().filter(|patch| is_for(patch, package)).peekable();
        let Some(first) = of_it.peek().copied() else { continue };
        if of_it.all(|patch| patch.version != package.version) {
            drifted.push((package.clone(), first.clone()));
        }
    }
    drifted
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

    /// A lock of an app whose `libc` and `rustix`, which needs that `libc`,
    /// are newer than the patches, and which has one line of `random` and
    /// none of the other patched one.
    const LOCK: &str = r#"
[[package]]
name = "counter"
version = "0.2.0"
dependencies = ["libc", "random", "rustix"]

[[package]]
name = "libc"
version = "0.2.192"
source = "registry+https://example.org/index"

[[package]]
name = "rustix"
version = "1.1.7"
source = "registry+https://example.org/index"
dependencies = ["libc"]

[[package]]
name = "random"
version = "0.4.3"
source = "registry+https://example.org/index"
"#;

    /// A folder with an app, [`LOCK`] as its lock, and a stand-in for Cargo.
    struct Scratch {
        ctx: Ctx,
        app: App,
    }

    impl Scratch {
        fn new(name: &str) -> Self {
            let name = format!("ob-patches-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in [
                ("Cargo.toml", "[package]\nname = \"counter\"\nversion = \"0.2.0\"\n"),
                ("bundle.toml", "id = \"a.b\"\nname = \"B\"\nicon = \"c\"\n"),
                ("Cargo.lock", LOCK),
            ] {
                std::fs::write(dir.join(file), text).unwrap();
            }
            let ctx = Ctx {
                root: dir.clone(),
                out: dir.join("out"),
                target: dir.join("target"),
                config: crate::config::Config::default(),
                verbose: false,
            };
            Self { app: App::read(&dir).unwrap(), ctx }
        }

        /// What settling with a Cargo gives that records what it is asked.
        /// Asked to update, it writes the version into the lock, unless
        /// `refuses`, a shell's test, holds.
        fn settle(&self, refuses: &str) -> Result<Vec<Patch>> {
            let patches = [
                patch("libc", "0.2.191", None),
                patch("random", "0.3.4", None),
                patch("random", "0.4.3", None),
                patch("rustix", "1.1.5", None),
                patch("vello_cpu", "0.5.0", Some("/t/v")),
            ];
            let script = format!(
                "echo \"$@\" >>asked; [ $1 = update ] || exit 0\n\
                 if {refuses}; then echo 'libc is needed' >&2; exit 101; fi\n\
                 sed -i \"s/\\\"${{3#*@}}\\\"/\\\"$5\\\"/\" Cargo.lock"
            );
            settle(&self.ctx, &self.app, &patches, |subcommand| {
                let mut cmd = Command::new("sh");
                cmd.current_dir(&self.ctx.root).args(["-c", &script, "sh", subcommand]);
                cmd
            })
        }

        /// What Cargo was asked since the last time.
        fn asked(&self) -> String {
            let path = self.ctx.root.join("asked");
            let asked = std::fs::read_to_string(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            asked
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.ctx.root);
        }
    }

    #[test]
    fn crates_that_drifted_are_moved_once_none_needs_the_version_they_leave() {
        let scratch = Scratch::new("moved");
        let used = scratch.settle("[ ${3%@*} = libc ] && grep -q '\"1.1.7\"' Cargo.lock").unwrap();
        assert_eq!(port_crates(&used), ["libc-0.2.191", "random-0.4.3", "rustix-1.1.5"]);
        assert_eq!(tree_configs(&used), [] as [&str; 0]);
        assert_eq!(
            scratch.asked(),
            "metadata --format-version 1\n\
             update -p libc@0.2.192 --precise 0.2.191\n\
             update -p rustix@1.1.7 --precise 1.1.5\n\
             update -p libc@0.2.192 --precise 0.2.191\n"
        );
        // A lock at the patched versions is left as it is.
        scratch.settle("true").unwrap();
        assert_eq!(scratch.asked(), "metadata --format-version 1\n");
    }

    #[test]
    fn a_crate_that_must_stay_newer_than_its_patch_is_refused_with_what_needs_it() {
        let scratch = Scratch::new("refused");
        let why = scratch.settle("[ ${3%@*} = libc ]").unwrap_err();
        assert!(why.to_string().contains("libc is needed"), "{why}");
        assert!(why.hint.unwrap().starts_with("Dukovo patches libc 0.2.191,"));
        let updates = scratch.asked().matches("update").count();
        assert_eq!(updates, 3, "it ends once a round has moved nothing");
    }
}
