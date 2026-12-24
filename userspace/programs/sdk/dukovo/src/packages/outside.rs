// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the packages take from the computer around them: the variables
//! that name a mirror, rustup and this program's own file. A test gives
//! others.

use std::path::PathBuf;

/// The project's first root, which every index is checked against. It is
/// None until the root is signed: put the file `root.json` beside this one
/// and set the constant to `Some(include_str!("root.json"))`.
const FIRST_ROOT: Option<&str> = None;

/// What the packages take from around them.
#[derive(Debug)]
pub(crate) struct Outside {
    /// `DUKOVO_SDK_MIRROR`: another place for the index and the packages.
    pub mirror: Option<String>,
    /// `DUKOVO_SDK_ROOT`: the root of that place's index, a file.
    pub root_file: Option<PathBuf>,
    /// The root `dukovo` holds.
    pub first_root: Option<&'static str>,
    /// rustup's program.
    pub rustup: PathBuf,
    /// The folder rustup keeps toolchains in.
    pub rustup_home: PathBuf,
    /// Cargo's folder, whose `bin` holds what `cargo install` put there.
    pub cargo_home: Option<PathBuf>,
    /// This program's file.
    pub program: PathBuf,
    /// This program's version.
    pub version: &'static str,
    /// The bytes a person may still write below a folder, if the system
    /// says.
    pub room: fn(&std::path::Path) -> Option<u64>,
}

/// This program's own file. macOS names the link that a program was started
/// by, as Homebrew has one: a link to such a link would lead nowhere, and it
/// does not say what installed the program.
///
/// # Errors
///
/// If the system does not say it.
pub fn program() -> std::io::Result<PathBuf> {
    real(std::env::current_exe()?)
}

/// `path` with no link in it. On Windows it stays as it is: the system would
/// give it another form, `\\?\C:\`, which not every program takes.
fn real(path: PathBuf) -> std::io::Result<PathBuf> {
    if cfg!(windows) { Ok(path) } else { path.canonicalize() }
}

impl Outside {
    /// The computer `dukovo` runs on.
    pub(crate) fn here() -> Outside {
        let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let of_home = |name: &str, usual: &str| {
            variable(name).map(PathBuf::from).or_else(|| Some(std::env::home_dir()?.join(usual)))
        };
        Outside {
            mirror: variable("DUKOVO_SDK_MIRROR").map(|v| v.to_string_lossy().into_owned()),
            root_file: variable("DUKOVO_SDK_ROOT").map(PathBuf::from),
            first_root: FIRST_ROOT,
            rustup: PathBuf::from("rustup"),
            rustup_home: of_home("RUSTUP_HOME", ".rustup").unwrap_or_default(),
            // As the program's own file, which is looked for in it.
            cargo_home: of_home("CARGO_HOME", ".cargo").and_then(|home| real(home).ok()),
            // Without it `update` cannot say how this program came, and
            // says so.
            program: program().unwrap_or_default(),
            version: env!("CARGO_PKG_VERSION"),
            room: super::store::room,
        }
    }
}
