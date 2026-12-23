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
//! Files that cannot be linked, as when the two folders are on two drives,
//! are copied. The toolchain is made beside its place and moved there
//! whole, so that one that was stopped half-way is never used, and
//! `dukovo.toml` in it says what it was made of: another Rust or another
//! package makes it again.
//!
//! When a build says that it cannot find `core`, look at that folder first,
//! then at `rustup toolchain list`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{make_folder, output, write};
use crate::kit::{HEADERS, Kit, LIBRARIES, TARGET_FILE};
use crate::{Context, Error, Result, TARGET};

/// The file in a toolchain that says what it was made of.
const MADE_OF: &str = "dukovo.toml";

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
    /// The program that stands in for Clang.
    compiler: String,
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

/// Whether `folder` holds the toolchain of `kit`, whole.
#[must_use]
pub fn is_made(kit: &Kit, compiler: &Path, folder: &Path) -> bool {
    let made = std::fs::read_to_string(folder.join(MADE_OF)).ok();
    made.and_then(|text| toml::from_str::<MadeOf>(&text).ok()) == Some(made_of(kit, compiler))
}

fn made_of(kit: &Kit, compiler: &Path) -> MadeOf {
    MadeOf {
        sdk: kit.about.sdk.clone(),
        rust: kit.about.rust.clone(),
        package: kit.folder.display().to_string(),
        compiler: compiler.display().to_string(),
    }
}

/// Makes the toolchain of `kit` in `folder` from `rust`, the folder of the
/// Rust it belongs to, and `compiler`, a program that compiles C for
/// Dukovo when it is started by the name [`compiler_name`]. One that is
/// there and made of other things goes first.
///
/// # Errors
///
/// If a file cannot be linked, copied or written.
pub fn make(kit: &Kit, rust: &Path, compiler: &Path, folder: &Path) -> Result<()> {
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
    links.file(compiler, &partial.join("bin").join(compiler_name()))?;
    let made = toml::to_string(&made_of(kit, compiler))
        .context(|| format!("writing {MADE_OF} of {}", folder.display()))?;
    write(&partial.join(MADE_OF), &made)?;
    remove(folder)?;
    std::fs::rename(&partial, folder).context(|| format!("moving {} into place", folder.display()))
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
    let listed = output(Command::new(rustup).args(["toolchain", "list"]))?;
    // A toolchain rustup installed is listed with the machine's name behind
    // it, and one that was linked without.
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    let has = listed.lines().filter_map(|line| line.split_whitespace().next()).any(|known| {
        known.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    });
    if !has {
        return Ok(None);
    }
    let said = output(Command::new("rustc").args([&format!("+{name}"), "--print", "sysroot"]))?;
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
            let (from, to) = (entry.path(), to.join(entry.file_name()));
            let below = below.join(entry.file_name());
            if LEFT_OUT.iter().any(|folder| below == Path::new(folder)) {
                continue;
            }
            // What a link leads to, since a relative one would lead
            // elsewhere from its new place.
            let real =
                std::fs::metadata(&from).context(|| format!("reading {}", from.display()))?;
            if real.is_dir() {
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

    /// A Rust, a package and a compiler in a new folder of `name`'s.
    fn scratch(name: &str) -> (PathBuf, Kit) {
        let folder =
            std::env::temp_dir().join(format!("app-build-toolchain-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for (file, text) in [
            ("rust/bin/rustc", "rustc"),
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
        let (compiler, made) = (folder.join("dukovo"), folder.join("toolchains/dukovo-1.1"));
        // What an earlier start left half-way.
        write(&folder.join("toolchains/dukovo-1.1.partial/bin/old"), "").unwrap();
        assert!(!is_made(&kit, &compiler, &made));
        make(&kit, &folder.join("rust"), &compiler, &made).unwrap();
        let text = |file: &str| std::fs::read_to_string(made.join(file)).ok();
        let target = format!("lib/rustlib/{TARGET}");
        let files = [
            text("bin/rustc"),
            text("lib/rustlib/host/lib/libstd.rlib"),
            text(&format!("{target}/lib/libstd.rlib")),
            text(&format!("{target}/target.json")),
            text(&format!("{target}/include/stdio.h")),
            text(&format!("bin/{}", compiler_name())),
            text("share/man/rustc.1"),
        ];
        let left_out = [text("share/doc/rust/index.html"), text("bin/old")];
        let is_made_now = is_made(&kit, &compiler, &made);
        let mut newer = kit.clone();
        newer.about.rust = "nightly-2026-11-15".into();
        let still = is_made(&newer, &compiler, &made);
        let again = make(&newer, &folder.join("rust"), &compiler, &made);
        let made_again = is_made(&newer, &compiler, &made);
        let untouched = std::fs::read_dir(folder.join("rust/lib/rustlib")).unwrap().count();
        let _ = std::fs::remove_dir_all(&folder);
        let expected = ["rustc", "host", "radix", "{}", "header", "the command", "page"];
        assert_eq!(files.map(Option::unwrap), expected);
        assert_eq!(left_out, [None, None]);
        assert!(is_made_now && !still && made_again, "{again:?}");
        assert_eq!(untouched, 1, "the developer's own Rust gained a target");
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
