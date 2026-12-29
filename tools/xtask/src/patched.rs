// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crates from crates.io that the kernel and the programs' workspace
//! build with changes of their own (ADR 0182), as the ports patch theirs
//! (ADR 0080).
//!
//! Each [`Set`] has a list, such as `kernel/patches/crates.toml`, with
//! each crate and the SHA-256 of its `.crate` file, and a folder of
//! patches, where `<name>-<version>.patch` holds the change. [`ensure`]
//! fetches each crate once, as the ports' crates are fetched, checks its
//! hash, applies the patch and puts the result in the set's output
//! folder, such as `kernel/patched/<name>-<version>`, where
//! `[patch.crates-io]` in the workspace's Cargo.toml takes it from in
//! place of crates.io's. Every Cargo command `ob` runs on a workspace
//! calls it first; `ob crates` runs it for every set, for Cargo commands
//! run by hand, such as CI's cargo-deny.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::ports::{self, Crate};
use crate::process::{self, step};
use crate::{Context, Ctx, Result};

/// A workspace's patched crates: where its list and patches are and where
/// the patched copies go, all relative to the repository root.
#[derive(Debug, Clone, Copy)]
pub struct Set {
    /// The workspace, as a message names it.
    pub what: &'static str,
    /// The list of patched crates.
    pub list: &'static str,
    /// The folder of the patches.
    pub patches: &'static str,
    /// The folder the patched crates are put in.
    pub dir: &'static str,
}

/// The kernel's.
pub const KERNEL: Set = Set {
    what: "the kernel",
    list: "kernel/patches/crates.toml",
    patches: "kernel/patches",
    dir: "kernel/patched",
};

/// The programs' workspace's.
pub const PROGRAMS: Set = Set {
    what: "the programs",
    list: "userspace/programs/patches/crates.toml",
    patches: "userspace/programs/patches",
    dir: "userspace/programs/patched",
};

/// Every set.
pub const SETS: [Set; 2] = [KERNEL, PROGRAMS];
/// The file in each patched crate that says what it was made from.
const STAMP: &str = ".patched";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(rename = "crate", default)]
    crates: Vec<Crate>,
}

/// The crates the list of `set` has.
pub fn crates(ctx: &Ctx, set: &Set) -> Result<Vec<Crate>> {
    let path = ctx.root.join(set.list);
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    parse(&text, set.dir).map_err(|err| crate::Error::new(format!("{}: {err}", path.display())))
}

/// The crates of a list, which `dir` is the folder of.
fn parse(text: &str, dir: &str) -> std::result::Result<Vec<Crate>, String> {
    let list: List = toml::from_str(text).map_err(|err| err.to_string())?;
    for krate in &list.crates {
        if krate.path.is_some() {
            return Err(format!("{} has a path; a patched crate goes in {dir}", krate.name));
        }
    }
    Ok(list.crates)
}

/// Where the patched copy of `krate` is.
pub fn dir(ctx: &Ctx, set: &Set, krate: &Crate) -> PathBuf {
    ctx.root.join(set.dir).join(krate.path())
}

/// [`ensure`] for every set.
pub fn ensure_all(ctx: &Ctx) -> Result<()> {
    SETS.iter().try_for_each(|set| ensure(ctx, set))
}

/// Puts every crate `set` lists, patched, in its folder, unless it is
/// there already from the same `.crate` file and patch; and removes the
/// patched crates the list no longer has.
pub fn ensure(ctx: &Ctx, set: &Set) -> Result<()> {
    let crates = crates(ctx, set)?;
    let patches = ctx.root.join(set.patches);
    for krate in &crates {
        let patch = patches.join(format!("{}.patch", krate.path()));
        let text =
            std::fs::read_to_string(&patch).context(|| format!("reading {}", patch.display()))?;
        // The stamp is the crate's hash and the whole patch: a change to
        // either makes the crate again.
        let stamp = format!("{}\n{text}", krate.sha256);
        let dir = dir(ctx, set, krate);
        if std::fs::read_to_string(dir.join(STAMP)).ok().as_deref() == Some(stamp.as_str()) {
            continue;
        }
        let source = ports::fetch_crate(ctx, krate)?;
        step(&format!("Patching crate {} {} for {}", krate.name, krate.version, set.what));
        make(ctx, set, &source, &patch, &dir, &stamp)?;
    }
    remove_unlisted(ctx, set, &crates)
}

/// Makes `dir` a copy of `source` with `patch` applied: in a directory
/// beside it first, so that `dir` is only ever a whole crate.
fn make(ctx: &Ctx, set: &Set, source: &Path, patch: &Path, dir: &Path, stamp: &str) -> Result<()> {
    let partial = dir.with_extension("partial");
    for old in [dir, partial.as_path()] {
        if old.exists() {
            std::fs::remove_dir_all(old).context(|| format!("removing {}", old.display()))?;
        }
    }
    ports::copy_tree(ctx, source, &partial)?;
    // Cargo checks a vendored crate's files against this; a path crate
    // has none.
    let checksum = partial.join(".cargo-checksum.json");
    if checksum.exists() {
        std::fs::remove_file(&checksum).context(|| format!("removing {}", checksum.display()))?;
    }
    if process::find_program("patch").is_none() {
        return Err(crate::Error::new("patch is not installed").hint(format!(
            "patching crates for {} needs it; run ./ob doctor for the command",
            set.what
        )));
    }
    let mut cmd = std::process::Command::new("patch");
    cmd.args(["-p1", "--batch", "--forward", "--quiet", "-d"]).arg(&partial).arg("-i").arg(patch);
    process::run(ctx, &mut cmd)?;
    ports::write_file(&partial.join(STAMP), stamp)?;
    std::fs::rename(&partial, dir).context(|| format!("moving it to {}", dir.display()))
}

/// Removes the crates in the folder of `set` that its list has no more, as
/// after a version changes: only those `ensure` made, which have a stamp.
fn remove_unlisted(ctx: &Ctx, set: &Set, crates: &[Crate]) -> Result<()> {
    let root = ctx.root.join(set.dir);
    let Ok(entries) = std::fs::read_dir(&root) else { return Ok(()) };
    for entry in entries.flatten() {
        let path = entry.path();
        let listed = crates.iter().any(|krate| dir(ctx, set, krate) == path);
        if !listed && path.join(STAMP).is_file() {
            step(&format!("Removing {}, which {} no longer lists", ctx.display(&path), set.list));
            std::fs::remove_dir_all(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_parses() {
        let text = include_str!("../../../kernel/patches/crates.toml");
        let crates = parse(text, KERNEL.dir).unwrap();
        assert!(crates.iter().any(|krate| krate.name == "smoltcp"));
        for krate in &crates {
            assert_eq!(krate.sha256.len(), 64, "{}", krate.name);
            assert!(krate.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", krate.name);
        }
    }

    #[test]
    fn the_programs_list_parses() {
        let text = include_str!("../../../userspace/programs/patches/crates.toml");
        let crates = parse(text, PROGRAMS.dir).unwrap();
        for name in [
            "krilla",
            "smithay",
            "vello_common",
            "vello_cpu",
            "usvg",
            "resvg",
            "simplecss",
            "tiny-skia",
            "fluent-bundle",
            "fluent-syntax",
            "parley",
            "reedline",
            "image-webp",
            "smb2",
        ] {
            assert!(crates.iter().any(|krate| krate.name == name), "{name}");
        }
        for krate in &crates {
            assert_eq!(krate.sha256.len(), 64, "{}", krate.name);
            assert!(krate.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", krate.name);
            // Each is under a license the workspace's own allows.
            // The text is the crate's own, which `ob image` compares.
            let allowed = ["Apache-2.0 OR MIT", "MIT OR Apache-2.0", "MIT", "BSD-3-Clause"];
            assert!(allowed.contains(&krate.license.as_str()), "{}", krate.name);
        }
    }

    #[test]
    fn a_path_is_refused() {
        let text = "[[crate]]\nname = \"a\"\nversion = \"1.0.0\"\nsha256 = \"00\"\n\
                    license = \"MIT\"\npath = \"elsewhere\"\n";
        let err = parse(text, PROGRAMS.dir).unwrap_err();
        assert!(err.contains("has a path") && err.contains(PROGRAMS.dir), "{err}");
        assert!(parse("[[crate]]\nname = \"a\"\n", KERNEL.dir).is_err());
    }

    /// The sets' folders and lists are apart, and each list is in its
    /// folder of patches.
    #[test]
    fn the_sets_are_apart() {
        assert_ne!(KERNEL.dir, PROGRAMS.dir);
        for set in SETS {
            assert_eq!(Path::new(set.list).parent(), Some(Path::new(set.patches)));
        }
    }

    /// Each listed crate has its patch, and kernel/Cargo.toml takes each
    /// from where `ensure` puts it, and no other crate from there.
    #[test]
    fn every_crate_has_its_patch_and_its_entry() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for set in SETS {
            let read = |path: &Path| std::fs::read_to_string(root.join(path)).unwrap();
            let crates = parse(&read(Path::new(set.list)), set.dir).unwrap();
            let workspace = Path::new(set.dir).parent().unwrap();
            let manifest = read(&workspace.join("Cargo.toml"));
            for krate in &crates {
                let patch = root.join(set.patches).join(format!("{}.patch", krate.path()));
                assert!(patch.is_file(), "{} has no patch", krate.name);
                let entry = format!(
                    "{} = {{ path = \"patched/{}-{}\" }}",
                    krate.name, krate.name, krate.version
                );
                assert!(manifest.contains(&entry), "{} lacks `{entry}`", set.what);
            }
            let entries = manifest.matches("path = \"patched/").count();
            assert_eq!(entries, crates.len(), "{} patch crates their list lacks", set.what);
        }
    }
}
