// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI as one library that the system's programs share (ADR 1360).
//!
//! The crate `dukui-shared` is that library. A program of [`PROGRAMS`]
//! depends on it for Radix, names it in its `main.rs`, and is linked as a
//! program that loads libraries. Every other program, and each app that is
//! made with the SDK, has the parts of DukUI it uses in itself.

use std::path::PathBuf;
use std::process::Command;

use crate::ports::Toolchain;
use crate::userspace::{STD_TARGET_NAME, STD_TARGET_SPEC};
use crate::{Context, Ctx, Result, process};

/// The library's file, as Cargo names it.
pub const FILE: &str = "libdukui_shared.so";

/// The library's path in the boot archive, where ld.so looks for it.
pub const PATH: &str = "system/libraries/libdukui_shared.so";

/// The package of the library.
const LIBRARY: &str = "dukui-shared";

/// The programs of the system that share it: each one that shows windows.
pub const PROGRAMS: [&str; 5] = ["atlas", "code-test", "desktopd", "settings", "text-editor"];

/// What rustc takes for each program and for the library: that it loads
/// libraries, since every program on Radix is static otherwise.
const LOADS_LIBRARIES: &str = "-Ctarget-feature=-crt-static";

/// What the linker takes for both: every address is found at the start and
/// then no longer written to, and the addresses that only move with the
/// file take a fraction of the room.
const LINKED: &str = "-Clink-arg=-Wl,-z,now,-z,pack-relative-relocs";

/// What a program takes: rustc is to choose the library where it could also
/// put DukUI in the program, and the toolchain's compiler to link a program
/// that loads libraries.
const DYNAMIC: [&str; 2] = ["-Cprefer-dynamic", "-Clink-arg=-dynamic"];

/// What the target's description says beside the rest for these programs:
/// that a library of Rust code can be made although programs are static
/// unless they are told otherwise.
const ALLOWS: &str = "crt-static-allows-dylibs";

/// Cargo for the system's programs: the toolchain's, but for the target's
/// description, to which [`ALLOWS`] is added. The description in the tree
/// is left as it is, because Cargo would then make the standard library, the
/// crates of ports and those of apps into such libraries too, wherever
/// their manifests say that they can be.
///
/// # Errors
///
/// If the description cannot be read, or a file cannot be written.
pub fn cargo(ctx: &Ctx, toolchain: &Toolchain) -> Result<PathBuf> {
    let folder = ctx.target.join("shared-dukui");
    process::create_dir(&folder)?;
    let from = ctx.root.join(STD_TARGET_SPEC);
    let text = std::fs::read_to_string(&from).context(|| format!("reading {}", from.display()))?;
    let target = target(&text).context(|| format!("reading {}", from.display()))?;
    let path = folder.join(STD_TARGET_NAME).with_extension("json");
    std::fs::write(&path, target).context(|| format!("writing {}", path.display()))?;
    let cargo = folder.join("cargo");
    toolchain.write_cargo_with(ctx, &folder, &cargo)?;
    Ok(cargo)
}

/// The description `tree` of the target, with [`ALLOWS`].
fn target(tree: &str) -> std::io::Result<String> {
    let mut target: serde_json::Map<String, serde_json::Value> = serde_json::from_str(tree)?;
    target.insert(ALLOWS.to_string(), true.into());
    Ok(serde_json::to_string_pretty(&target)?)
}

/// Makes `cargo` build the library, and [`PROGRAMS`] to load it.
pub fn configure(cargo: &mut Command) {
    cargo.args(["--config", "unstable.profile-rustflags=true"]);
    // The library calls its own functions directly, instead of looking up
    // each of some 12,000 by its name whenever a program starts.
    link(cargo, LIBRARY, &["-Clink-arg=-Wl,-Bsymbolic"]);
    for program in PROGRAMS {
        link(cargo, program, &DYNAMIC);
    }
}

/// Makes `cargo` build the programs of `package`, which are not part of the
/// system, to load the library from the folder they are in themselves.
pub fn beside(cargo: &mut Command, package: &str) {
    let [prefers, dynamic] = DYNAMIC;
    link(cargo, package, &[prefers, dynamic, "-Clink-arg=-Wl,-rpath,$ORIGIN"]);
}

/// Has Cargo give rustc the flags for what loads libraries, and `also`, for
/// the crates of `package`.
fn link(cargo: &mut Command, package: &str, also: &[&str]) {
    let flags = [&[LOADS_LIBRARIES, LINKED], also].concat();
    for profile in ["dev", "release"] {
        // A list of plain words is the same in TOML as Rust shows it.
        cargo.arg("--config");
        cargo.arg(format!("profile.{profile}.package.{package}.rustflags={flags:?}"));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::userspace::STD_ARCHIVE;

    /// The folder and `Cargo.toml` of each crate of the workspace of
    /// programs, by its package's name.
    fn crates() -> BTreeMap<String, (PathBuf, toml::Table)> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs");
        let read = |folder: &Path| -> toml::Table {
            std::fs::read_to_string(folder.join("Cargo.toml")).unwrap().parse().unwrap()
        };
        let workspace = read(&folder);
        let members = workspace["workspace"]["members"].as_array().unwrap();
        members
            .iter()
            .map(|member| {
                let folder = folder.join(member.as_str().unwrap());
                let manifest = read(&folder);
                let name = manifest["package"]["name"].as_str().unwrap().to_string();
                (name, (folder, manifest))
            })
            .collect()
    }

    /// The crates of ours that a program of `manifest` has in it, but for
    /// those a feature turns on.
    fn needs(manifest: &toml::Table) -> Vec<String> {
        let for_a_target = manifest.get("target").and_then(toml::Value::as_table);
        let tables = for_a_target.into_iter().flat_map(|targets| targets.values());
        std::iter::once(manifest.get("dependencies"))
            .chain(tables.map(|table| table.get("dependencies")))
            .flatten()
            .flat_map(|table| table.as_table().unwrap())
            .filter(|(_, need)| need.get("path").is_some() && need.get("optional").is_none())
            .map(|(name, _)| name.clone())
            .collect()
    }

    #[test]
    fn every_program_of_the_system_that_has_dukui_shares_it() {
        let crates = crates();
        let has_dukui = |program: &str| {
            let (mut seen, mut left) = (BTreeSet::new(), vec![program.to_string()]);
            while let Some(name) = left.pop() {
                if let Some((_, manifest)) = crates.get(&name)
                    && seen.insert(name)
                {
                    left.extend(needs(manifest));
                }
            }
            seen.contains("dukui")
        };
        let with: BTreeSet<&str> = STD_ARCHIVE
            .iter()
            .map(|(_, package)| *package)
            .filter(|package| has_dukui(package))
            .collect();
        assert_eq!(
            with,
            BTreeSet::from(PROGRAMS),
            "the programs with DukUI, and those that share it"
        );
        for program in PROGRAMS {
            let (folder, manifest) = &crates[program];
            assert!(
                needs(manifest).iter().any(|need| need == LIBRARY),
                "{program} does not depend on {LIBRARY}, for Radix alone"
            );
            let main = std::fs::read_to_string(folder.join("src/main.rs")).unwrap();
            assert!(
                main.contains("#[cfg(target_os = \"radix\")]\nuse dukui_shared as _;\n"),
                "{program}'s main.rs does not name dukui_shared, so DukUI would be in it whole"
            );
        }
    }

    #[test]
    fn the_programs_target_is_the_trees_but_for_one_line() {
        let tree = include_str!("../../../userspace/targets/x86_64-unknown-radix.json");
        let mut ours: serde_json::Value = serde_json::from_str(&target(tree).unwrap()).unwrap();
        assert_eq!(ours.as_object_mut().unwrap().remove(ALLOWS), Some(true.into()));
        assert_eq!(ours, serde_json::from_str::<serde_json::Value>(tree).unwrap());
    }

    #[test]
    fn cargo_takes_the_flags_for_either_profile() {
        let mut cargo = Command::new("cargo");
        configure(&mut cargo);
        let words: Vec<&str> = cargo.get_args().map(|word| word.to_str().unwrap()).collect();
        let settings: Vec<toml::Table> = words
            .chunks(2)
            .map(|pair| {
                assert_eq!(pair[0], "--config");
                pair[1].parse().unwrap()
            })
            .collect();
        assert_eq!(settings.len(), 1 + 2 * (1 + PROGRAMS.len()));
        for profile in ["dev", "release"] {
            for (package, own) in [(LIBRARY, "-Bsymbolic"), ("atlas", "-dynamic")] {
                let flags = settings
                    .iter()
                    .find_map(|all| all.get("profile")?.get(profile)?.get("package")?.get(package))
                    .unwrap_or_else(|| panic!("nothing for {package} in {profile}"));
                let flags = flags["rustflags"].as_array().unwrap();
                assert_eq!(flags[0].as_str(), Some(LOADS_LIBRARIES));
                assert!(flags.last().unwrap().as_str().unwrap().ends_with(own), "{flags:?}");
            }
        }
    }
}
