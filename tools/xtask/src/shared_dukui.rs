// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI as one library that the system's programs share (ADR 1360).
//!
//! The crate `dukui-shared` is that library. A program of [`PROGRAMS`]
//! depends on it for Radix, names it in its `main.rs`, and is linked as a
//! program that loads libraries. Every other program, and each app that is
//! made with the SDK, has the parts of DukUI it uses in itself.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::elf::loaded::{self, Loaded};
use crate::ports::Toolchain;
use crate::userspace::{STD_ARCHIVE, STD_TARGET_NAME, STD_TARGET_SPEC};
use crate::{Context, Ctx, Error, Result, process};

/// The library's file, as Cargo names it.
pub const FILE: &str = "libdukui_shared.so";

/// The library's path in the boot archive, where ld.so looks for it.
pub const PATH: &str = "system/libraries/libdukui_shared.so";

/// The package of the library.
const LIBRARY: &str = "dukui-shared";

/// The programs of the system that share it: each one that shows windows.
pub const PROGRAMS: [&str; 8] = [
    "atlas",
    "code-test",
    "desktopd",
    "help",
    "monitor",
    "settings",
    "sign-in-window",
    "text-editor",
];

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
    replace(&path, |new| {
        std::fs::write(new, &target).context(|| format!("writing {}", new.display()))
    })?;
    let cargo = folder.join("cargo");
    replace(&cargo, |new| toolchain.write_cargo_with(ctx, &folder, new))?;
    Ok(cargo)
}

/// Has `write` write the file `path`, which another `ob` in the same checkout
/// may be reading: it finds the old one or the new one whole.
fn replace(path: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let new = path.with_extension(format!("new-{}", std::process::id()));
    write(&new)?;
    std::fs::rename(&new, path).context(|| format!("writing {}", path.display()))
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
    // each of some 12,000 by its name whenever a program starts. It has no
    // build ID: that would be the sum of all that the linker writes, and so
    // of rustc's hash of the crate too, which is another in each folder the
    // tree is built in and is left out of the boot archive.
    link(cargo, LIBRARY, &["-Clink-arg=-Wl,-Bsymbolic,--build-id=none"]);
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

/// Checks that each of `files`, the boot archive's by their paths in it, that
/// loads the library finds every name it needs there or in what the library
/// needs in turn: one from another build has other names, and the program
/// would stop at its start.
///
/// # Errors
///
/// If a file cannot be read, or a program misses a name or has DukUI in
/// itself.
pub fn check(files: &[(String, PathBuf)]) -> Result<()> {
    let in_archive = |path: &str| {
        files
            .iter()
            .find(|(name, _)| name == path)
            .map(|(_, file)| file)
            .ok_or_else(|| Error::new(format!("the boot archive has no {path}")))
    };
    let library = read(in_archive(PATH)?)?;
    let mut has = exports(&library);
    for needed in &library.needed {
        has.extend(exports(&read(in_archive(&format!("system/libraries/{needed}"))?)?));
    }
    for program in PROGRAMS {
        let paths = STD_ARCHIVE.iter().filter(|(_, package)| *package == program);
        for (path, _) in paths {
            let loaded = read(in_archive(path)?)?;
            if !loaded.needed.iter().any(|needed| needed == FILE) {
                return Err(Error::new(format!("{path} has DukUI in itself and does not load it")));
            }
            let missed: Vec<&str> = loaded
                .symbols
                .iter()
                .filter(|symbol| symbol.needed() && !has.contains(&symbol.name))
                .map(|symbol| symbol.name.as_str())
                .collect();
            if let Some(first) = missed.first() {
                return Err(Error::new(format!(
                    "{path} misses names in {PATH}, {} in all: {first}",
                    missed.len()
                ))
                .hint("the two are of different builds: remove target/programs and build again"));
            }
        }
    }
    Ok(())
}

/// What the dynamic linker reads of `file`.
fn read(file: &Path) -> Result<Loaded> {
    let bytes = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
    loaded::read(&bytes).map_err(|why| Error::new(format!("{}: {why}", file.display())))
}

/// The names other files may take from `library`.
fn exports(library: &Loaded) -> BTreeSet<String> {
    let exported = library.symbols.iter().filter(|symbol| symbol.exported());
    exported.map(|symbol| symbol.name.clone()).collect()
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
    use std::collections::BTreeMap;

    use super::*;
    use crate::elf::loaded::tests::Fixture;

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
    fn a_program_of_another_build_than_the_library_is_found() {
        let folder = std::env::temp_dir().join(format!("ob-shared-dukui-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = |path: &str, bytes: Vec<u8>| {
            let file = folder.join(path.replace('/', "-"));
            std::fs::write(&file, bytes).unwrap();
            (path.to_string(), file)
        };
        let program = |name: &str| {
            Fixture::new().needed(FILE.as_bytes()).undefined(name).undefined("strlen").bytes()
        };
        let library = Fixture::new().needed(b"libc.so").defined("draw-1").bytes();
        let mut files = vec![
            file(PATH, library),
            file("system/libraries/libc.so", Fixture::new().defined("strlen").bytes()),
        ];
        let shares = |package: &str| PROGRAMS.contains(&package);
        for (path, _) in STD_ARCHIVE.iter().filter(|(_, package)| shares(package)) {
            files.push(file(path, program("draw-1")));
        }
        check(&files).unwrap();
        let last = files.pop().unwrap().0;
        let error = check(&files).unwrap_err();
        assert!(error.message.contains(&format!("the boot archive has no {last}")), "{error}");
        files.push(file(&last, program("draw-2")));
        let error = check(&files).unwrap_err();
        assert!(error.message.contains("in all: draw-2"), "{error}");
        files.pop();
        files.push(file(&last, Fixture::new().needed(b"libc.so").bytes()));
        let error = check(&files).unwrap_err();
        assert!(error.message.contains("has DukUI in itself"), "{error}");
        std::fs::remove_dir_all(&folder).unwrap();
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
            for (package, own) in [(LIBRARY, "-Bsymbolic,--build-id=none"), ("atlas", "-dynamic")] {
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
