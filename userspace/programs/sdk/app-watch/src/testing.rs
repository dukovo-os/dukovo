// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of this crate share.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use app_build::Result;
use app_build::cargo::Package;

use crate::steps::Commands;

/// A folder of a test's own, gone when the test ends.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Scratch {
        let name = format!("app-watch-{name}-{}", std::process::id());
        let folder = plain(std::env::temp_dir().canonicalize().unwrap()).join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Scratch(folder)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The path of `name`, whose parts have `/` between them.
    pub(crate) fn at(&self, name: &str) -> PathBuf {
        name.split('/').fold(self.0.clone(), |path, part| path.join(part))
    }

    /// Writes `text` to the file `name`, and makes its folders.
    pub(crate) fn write(&self, name: &str, text: &str) {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Writes `text` to the file `name`, whose time is long before any build.
    pub(crate) fn write_long_ago(&self, name: &str, text: &str) {
        self.write(name, text);
        let file = fs::File::options().write(true).open(self.at(name)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_mins(1)).unwrap();
    }
}

/// The real path `real` in the form that Cargo gives its paths in. macOS
/// reaches its folder for passing files through a link, and Windows by a
/// shortened name, so tests ask for the real one, which Windows gives with
/// `\\?\` before it.
fn plain(real: PathBuf) -> PathBuf {
    match real.to_str().and_then(|real| real.strip_prefix(r"\\?\")) {
        Some(rest) if cfg!(windows) => rest.into(),
        _ => real,
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The package `notes`, which is all of the project in `folder`.
pub(crate) fn package_of(folder: &Scratch) -> Package {
    Package {
        manifest: folder.at("Cargo.toml"),
        name: "notes".into(),
        program: "notes".into(),
        workspace: folder.path().into(),
        target: folder.at("target"),
    }
}

/// Cargo as it is, on a package that needs nothing.
pub(crate) struct Plain(pub(crate) Package);

impl Plain {
    fn cargo(&self, words: &[&str]) -> Result<Command> {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
        let mut cmd = Command::new(cargo);
        cmd.args(words).arg("--manifest-path").arg(&self.0.manifest);
        cmd.env("CARGO_TARGET_DIR", &self.0.target);
        Ok(cmd)
    }
}

impl Commands for Plain {
    fn package(&self) -> &Package {
        &self.0
    }

    fn kit(&self) -> &Path {
        Path::new("/no-kit")
    }

    fn settle(&self, _: &dyn Fn(&str)) -> Result<Command> {
        self.cargo(&["metadata", "--offline", "--format-version", "1"])
    }

    fn build(&self, library: bool) -> Result<Command> {
        assert!(library, "Cargo says that there is one");
        self.cargo(&["build", "--message-format", "json"])
    }

    fn builds_tests(&self) -> bool {
        false
    }
}
