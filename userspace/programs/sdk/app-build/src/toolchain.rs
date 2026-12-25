// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The toolchain an SDK builds with: Rust's own, with Dukovo's target
//! beside those it came with (ADR 1241).
//!
//! rustc finds a target by its name in the toolchain's own folder,
//! `lib/rustlib/<target>`, with its description and its libraries. A
//! toolchain rustup installed is the developer's and stays as it came, so
//! [`make`] makes another of its files, by hard links, which take no room,
//! and puts the target of the SDK's package in it. rustup then knows it as
//! `dukovo-1.1` ([`name`]), in every program that asks rustup: Cargo in a
//! folder whose `rust-toolchain.toml` names it, and an editor there.
//!
//! Two programs in its `bin` are `dukovo` itself, under other names: the
//! compiler of C for Dukovo ([`compiler_name`]), and `cargo`, which gives
//! Rust's own Cargo, beside it as [`rusts_cargo_name`], the SDK's crates
//! ([`crate::as_cargo`]).
//!
//! Files that cannot be linked, as when the two folders are on two drives,
//! are copied. The toolchain is made beside its place and moved there
//! whole, so that one that was stopped half-way is never used, and
//! `dukovo.toml` in it says what it was made of: another Rust, another
//! package or another version of this program makes it again.
//!
//! When a build says that it cannot find `core`, look at that folder first,
//! then at `rustup toolchain list`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{make_folder, output, read, write};
use crate::kit::{HEADERS, Kit, LIBRARIES, TARGET_FILE};
use crate::{Context, Error, Result, TARGET};

/// The file in a toolchain that says what it was made of.
const MADE_OF: &str = "dukovo.toml";

/// The variable, with its value, that keeps rustup from fetching a toolchain
/// nobody asked for: listing what it has, it installs the one that is the
/// person's default, or that the `rust-toolchain.toml` of the folder at hand
/// names, when that is missing.
pub const NO_INSTALL: (&str, &str) = ("RUSTUP_AUTO_INSTALL", "0");

/// The folders of a toolchain that no build reads: Rust's own manual.
const LEFT_OUT: [&str; 1] = ["share/doc"];

/// What a toolchain was made of.
#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
struct MadeOf {
    /// The SDK's number.
    sdk: String,
    /// Rust's own toolchain.
    rust: String,
    /// The folder of the SDK's package.
    package: String,
    /// The archive the package was unpacked from, since a package signed
    /// again has the number and the folder of the one before.
    archive: Option<String>,
    /// The program that stands in for Clang and for Cargo.
    program: String,
    /// Its version: the toolchain has a link to its file, and a newer one
    /// is another file at the same place.
    version: String,
}

/// The name rustup knows the toolchain of the SDK `sdk` by.
#[must_use]
pub fn name(sdk: &str) -> String {
    format!("dukovo-{sdk}")
}

/// The name of the program in a toolchain's `bin` that compiles C for
/// Dukovo.
#[must_use]
pub fn compiler_name() -> String {
    format!("x86_64-radix-cc{}", std::env::consts::EXE_SUFFIX)
}

/// The name of the program that runs Cargo in a toolchain's `bin`: the SDK's.
#[must_use]
pub fn cargo_name() -> String {
    format!("cargo{}", std::env::consts::EXE_SUFFIX)
}

/// The name of Rust's own Cargo in a toolchain's `bin`, where [`cargo_name`]
/// is the SDK's program.
#[must_use]
pub fn rusts_cargo_name() -> String {
    format!("rust-cargo{}", std::env::consts::EXE_SUFFIX)
}

/// The folder of the SDK's package that the toolchain in `folder` was made
/// of.
///
/// # Errors
///
/// If it is no toolchain that [`make`] made.
pub fn package_of(folder: &Path) -> Result<PathBuf> {
    let path = folder.join(MADE_OF);
    let made: MadeOf = toml::from_str(&read(&path)?)
        .map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    Ok(PathBuf::from(made.package))
}

/// Whether `folder` holds the toolchain of `kit`, whole.
#[must_use]
pub fn is_made(kit: &Kit, program: &Path, folder: &Path) -> bool {
    let made = std::fs::read_to_string(folder.join(MADE_OF)).ok();
    made.and_then(|text| toml::from_str::<MadeOf>(&text).ok()) == Some(made_of(kit, program))
}

fn made_of(kit: &Kit, program: &Path) -> MadeOf {
    MadeOf {
        sdk: kit.about.sdk.clone(),
        rust: kit.about.rust.clone(),
        package: kit.folder.display().to_string(),
        archive: kit.archive(),
        program: program.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// Makes the toolchain of `kit` in `folder` from `rust`, the folder of the
/// Rust it belongs to, and `program`, which compiles C for Dukovo when it is
/// started by the name [`compiler_name`] and runs Rust's Cargo when it is
/// started as `cargo`. One that is there and made of other things goes first.
///
/// # Errors
///
/// If a file cannot be linked, copied or written.
pub fn make(kit: &Kit, rust: &Path, program: &Path, folder: &Path) -> Result<()> {
    let mut partial = folder.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    remove(&partial)?;
    let mut links = Links::default();
    links.tree(rust, &partial, Path::new(""))?;
    let target = partial.join("lib").join("rustlib").join(TARGET);
    make_folder(&target)?;
    links.file(&kit.folder.join(TARGET_FILE), &target.join(TARGET_FILE))?;
    links.tree(&kit.folder.join(LIBRARIES), &target.join("lib"), Path::new(""))?;
    links.tree(&kit.folder.join(HEADERS), &target.join(HEADERS), Path::new(""))?;
    let bin = partial.join("bin");
    links.file(program, &bin.join(compiler_name()))?;
    let cargo = bin.join(cargo_name());
    std::fs::rename(&cargo, bin.join(rusts_cargo_name()))
        .context(|| format!("Cargo of the Rust in {}", rust.display()))?;
    links.file(program, &cargo)?;
    let made = toml::to_string(&made_of(kit, program))
        .context(|| format!("writing {MADE_OF} of {}", folder.display()))?;
    write(&partial.join(MADE_OF), &made)?;
    remove(folder)?;
    std::fs::rename(&partial, folder).context(|| format!("moving {} into place", folder.display()))
}

/// Whether rustup's toolchain `name` is the one in `folder`. One of that
/// name leads nowhere once its folder was removed by hand, and to another
/// folder once `DUKOVO_HOME` names a new one: rustup is told again then.
#[must_use]
pub fn is_told(rustup: &Path, name: &str, folder: &Path) -> bool {
    // rustc does not start in one that leads nowhere. What else is wrong
    // with rustup, telling it says.
    let known = folder_of(rustup, name).ok().flatten();
    known
        .and_then(|known| known.canonicalize().ok())
        .is_some_and(|known| folder.canonicalize().is_ok_and(|folder| folder == known))
}

/// Has rustup know the toolchain in `folder` as `name`. rustup keeps a
/// link to the folder, so making it again in the same place needs no
/// second telling.
///
/// # Errors
///
/// If rustup is not there or refuses.
pub fn tell_rustup(rustup: &Path, name: &str, folder: &Path) -> Result<()> {
    output(Command::new(rustup).args(["toolchain", "link", name]).arg(folder)).map(drop)
}

/// The folder of the toolchain that rustup knows as `name`, if it has it.
///
/// # Errors
///
/// If rustup is not there, or fails in another way.
pub fn folder_of(rustup: &Path, name: &str) -> Result<Option<PathBuf>> {
    let (variable, no) = NO_INSTALL;
    let mut list = Command::new(rustup);
    let listed = output(list.args(["toolchain", "list"]).env(variable, no))?;
    // A toolchain rustup installed is listed with the machine's name behind
    // it, and one that was linked without.
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    let has = listed.lines().filter_map(|line| line.split_whitespace().next()).any(|known| {
        known.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    });
    if !has {
        return Ok(None);
    }
    let mut rustc = Command::new(rustup);
    let said = output(rustc.args(["run", name, "rustc", "--print", "sysroot"]))?;
    Ok(Some(PathBuf::from(String::from_utf8_lossy(&said.stdout).trim_end())))
}

/// Takes away the folder `path`, if it is there.
fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
            Err(Error::new(format!("removing {}: {why}", path.display())))
        }
        _ => Ok(()),
    }
}

/// Makes files again elsewhere, by hard links as long as the machine makes
/// them.
#[derive(Default)]
struct Links {
    /// Whether a link was refused: the rest are copied at once.
    copies: bool,
}

impl Links {
    /// Puts every file below `from` at the same place below `to`. `below`
    /// is where `from` is in the tree that is being made again.
    fn tree(&mut self, from: &Path, to: &Path, below: &Path) -> Result<()> {
        make_folder(to)?;
        let entries = std::fs::read_dir(from).context(|| format!("reading {}", from.display()))?;
        for entry in entries {
            let entry = entry.context(|| format!("reading {}", from.display()))?;
            let (found, to) = (entry.path(), to.join(entry.file_name()));
            let below = below.join(entry.file_name());
            if LEFT_OUT.iter().any(|folder| below == Path::new(folder)) {
                continue;
            }
            let reading = || format!("reading {}", found.display());
            // What a link leads to, since a relative one would lead
            // elsewhere from its new place, and a hard link made of one is
            // the same link again.
            let from = if entry.file_type().context(reading)?.is_symlink() {
                found.canonicalize().context(reading)?
            } else {
                found.clone()
            };
            if from.is_dir() {
                self.tree(&from, &to, &below)?;
            } else {
                self.file(&from, &to)?;
            }
        }
        Ok(())
    }

    /// Puts the file `from` at `to`, which is not there.
    fn file(&mut self, from: &Path, to: &Path) -> Result<()> {
        if !self.copies {
            match std::fs::hard_link(from, to) {
                Ok(()) => return Ok(()),
                Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
                    return Err(Error::new(format!("linking {}: {why}", from.display())));
                }
                Err(_) => self.copies = true,
            }
        }
        std::fs::copy(from, to)
            .map(drop)
            .context(|| format!("copying {} to {}", from.display(), to.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::About;

    /// A Rust, a package and a program in a new folder of `name`'s.
    fn scratch(name: &str) -> (PathBuf, Kit) {
        let folder =
            std::env::temp_dir().join(format!("app-build-toolchain-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cargo = format!("rust/bin/{}", cargo_name());
        for (file, text) in [
            ("rust/bin/rustc", "rustc"),
            (&cargo, "cargo"),
            ("rust/lib/rustlib/host/lib/libstd.rlib", "host"),
            ("rust/share/doc/rust/index.html", "manual"),
            ("rust/share/man/rustc.1", "page"),
            ("kit/target.json", "{}"),
            ("kit/lib/libstd.rlib", "radix"),
            ("kit/include/stdio.h", "header"),
            ("dukovo", "the command"),
        ] {
            write(&folder.join(file), text).unwrap();
        }
        let about = About {
            sdk: "1.1".into(),
            rust: "nightly-2026-10-15".into(),
            given: Vec::new(),
            changed: Vec::new(),
        };
        let kit = Kit { folder: folder.join("kit"), about };
        (folder, kit)
    }

    #[test]
    fn a_toolchain_is_rusts_with_the_target_beside_the_hosts() {
        let (folder, kit) = scratch("made");
        let (program, made) = (folder.join("dukovo"), folder.join("toolchains/dukovo-1.1"));
        // What an earlier start left half-way.
        write(&folder.join("toolchains/dukovo-1.1.partial/bin/old"), "").unwrap();
        assert!(!is_made(&kit, &program, &made));
        make(&kit, &folder.join("rust"), &program, &made).unwrap();
        let text = |file: &str| std::fs::read_to_string(made.join(file)).ok();
        let target = format!("lib/rustlib/{TARGET}");
        let files = [
            text("bin/rustc"),
            text("lib/rustlib/host/lib/libstd.rlib"),
            text(&format!("{target}/lib/libstd.rlib")),
            text(&format!("{target}/target.json")),
            text(&format!("{target}/include/stdio.h")),
            text(&format!("bin/{}", compiler_name())),
            text(&format!("bin/{}", cargo_name())),
            text(&format!("bin/{}", rusts_cargo_name())),
            text("share/man/rustc.1"),
        ];
        let left_out = [text("share/doc/rust/index.html"), text("bin/old")];
        let is_made_now = is_made(&kit, &program, &made);
        let package = package_of(&made).unwrap();
        let mut newer = kit.clone();
        newer.about.rust = "nightly-2026-11-15".into();
        let still = is_made(&newer, &program, &made);
        let again = make(&newer, &folder.join("rust"), &program, &made);
        let made_again = is_made(&newer, &program, &made);
        let untouched = std::fs::read_dir(folder.join("rust/lib/rustlib")).unwrap().count();
        let _ = std::fs::remove_dir_all(&folder);
        let ours = "the command";
        let expected = ["rustc", "host", "radix", "{}", "header", ours, ours, "cargo", "page"];
        assert_eq!(files.map(Option::unwrap), expected);
        assert_eq!(package, folder.join("kit"));
        assert_eq!(left_out, [None, None]);
        assert!(is_made_now && !still && made_again, "{again:?}");
        assert_eq!(untouched, 1, "the developer's own Rust gained a target");
    }

    #[test]
    fn a_package_or_a_program_that_was_replaced_in_its_place_makes_the_toolchain_again() {
        let (folder, kit) = scratch("replaced");
        let (program, made) = (folder.join("dukovo"), folder.join("toolchains/dukovo-1.1"));
        write(&folder.join("kit").join(crate::kit::WHOLE), &"a".repeat(64)).unwrap();
        make(&kit, &folder.join("rust"), &program, &made).unwrap();
        let first = is_made(&kit, &program, &made);
        write(&folder.join("kit").join(crate::kit::WHOLE), &"b".repeat(64)).unwrap();
        let another = is_made(&kit, &program, &made);
        make(&kit, &folder.join("rust"), &program, &made).unwrap();
        let again = is_made(&kit, &program, &made);
        let text = read(&made.join(MADE_OF)).unwrap();
        let older = text.replace(env!("CARGO_PKG_VERSION"), "0.0.1");
        write(&made.join(MADE_OF), &older).unwrap();
        let by_older = is_made(&kit, &program, &made);
        let _ = std::fs::remove_dir_all(&folder);
        assert!(first && again);
        assert!(!another, "a package signed again has another standard library");
        assert!(!by_older, "the compiler in it is the older program's file");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_rusts_folder_is_made_into_what_it_leads_to() {
        let (folder, kit) = scratch("links");
        std::os::unix::fs::symlink("rustc", folder.join("rust/bin/rustc-link")).unwrap();
        std::os::unix::fs::symlink("man", folder.join("rust/share/pages")).unwrap();
        let made = folder.join("toolchains/dukovo-1.1");
        make(&kit, &folder.join("rust"), &folder.join("dukovo"), &made).unwrap();
        let links = [made.join("bin/rustc-link"), made.join("share/pages")];
        let any = links.iter().any(|path| path.is_symlink());
        let page = std::fs::read_to_string(made.join("share/pages/rustc.1")).unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(!any);
        assert_eq!(page, "page");
    }

    /// A rustup that knows one toolchain, whose compiler is in the folder
    /// `sysroot` or does not start.
    #[cfg(unix)]
    fn rustup(folder: &Path, known: &str, sysroot: Option<&Path>) -> PathBuf {
        let run = match sysroot {
            Some(sysroot) => format!("echo '{}'", sysroot.display()),
            None => "exit 1".to_string(),
        };
        let script = format!(
            "#!/bin/sh\n[ \"$RUSTUP_AUTO_INSTALL\" = 0 ] || [ \"$1\" = run ] || exit 1\n\
             case $1 in toolchain) echo {known} ;; run) {run} ;; esac\n"
        );
        let path = folder.join("rustup");
        // Written by a process of its own: a test beside this one that
        // starts a program must not inherit it open for writing.
        let mut sh = Command::new("sh");
        sh.args(["-c", "printf %s \"$1\" > \"$0\" && chmod +x \"$0\""]).arg(&path).arg(script);
        assert!(sh.status().unwrap().success());
        path
    }

    #[cfg(unix)]
    #[test]
    fn rustup_is_told_again_of_a_toolchain_whose_folder_went_or_moved() {
        let (folder, _) = scratch("told");
        let (ours, other) = (folder.join("rust"), folder.join("kit"));
        let told = |known: &str, sysroot: Option<&Path>| {
            is_told(&rustup(&folder, known, sysroot), "dukovo-1.2", &ours)
        };
        let right = told("dukovo-1.2", Some(&ours));
        let elsewhere = told("dukovo-1.2", Some(&other));
        let nowhere = told("dukovo-1.2", None);
        let beta = told("dukovo-1.2-beta.1", None);
        let none = told("stable-x86_64-unknown-linux-gnu", None);
        let _ = std::fs::remove_dir_all(&folder);
        assert!(right);
        assert!(!elsewhere && !nowhere && !beta && !none);
    }

    #[test]
    fn a_rust_that_is_not_there_makes_nothing() {
        let (folder, kit) = scratch("missing");
        let made = folder.join("toolchains/dukovo-1.1");
        let why = make(&kit, &folder.join("none"), &folder.join("dukovo"), &made).unwrap_err();
        let there = made.exists();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(why.message.contains("none"), "{why}");
        assert!(!there);
    }
}
