// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SDK's `rust` package as it is on the disk: what a Rust app is built
//! with besides Rust itself (ADR 1241).
//!
//! | In the package | What it is |
//! |---|---|
//! | `kit.toml` | [`About`]: the SDK, the Rust it belongs to, its crates |
//! | `target.json` | The target as rustc reads it, which names Rust's own linker |
//! | `lib/` | Rust's standard library, the C library and its start files |
//! | `include/` | The C library's headers, for C code inside a Rust app |
//! | `crates/` | The crates Dukovo needs changed |
//! | `dukui/` | DukUI, the client for servers (ADR 1478) and the crates they are made of |
//! | `Cargo.lock` | The version of each crate the SDK was tried with |
//! | `.whole` | The SHA-256 of the archive it was unpacked from |
//!
//! `ob sdk` writes it, from what the tree has built, but for the last, which
//! `dukovo` writes once the rest is there.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::read;
use crate::patches::Patch;
use crate::{Error, Result};

/// The file that says what a package holds.
pub const ABOUT: &str = "kit.toml";
/// The target's description.
pub const TARGET_FILE: &str = "target.json";
/// The folder of libraries and start files.
pub const LIBRARIES: &str = "lib";
/// The folder of the C library's headers.
pub const HEADERS: &str = "include";
/// The lock a new app begins with.
pub const LOCK: &str = "Cargo.lock";
/// The file that says a package is whole, with the hash of the archive it
/// was unpacked from.
pub const WHOLE: &str = ".whole";
/// The folder beside this package's with what a developer's own computer
/// lacks of a Dukovo.
pub const DEV: &str = "dev";
/// The feature of DukUI's that has an app's programs show their previews on
/// the developer's own computer.
pub const PREVIEW: &str = "dukui/preview";
/// The feature of DukUI's that has an app open its windows on a computer
/// that is no Dukovo.
pub const WINDOW: &str = "dukui/window";
/// What an app reads there to find its fonts.
const FONTS: [&str; 2] = ["fonts", "index"];

/// What a package says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    /// The SDK's number, `1.1`: that of the Dukovo it belongs to.
    pub sdk: String,
    /// The toolchain of Rust's that the standard library was built with,
    /// and that alone can use it, `nightly-2026-10-15`.
    pub rust: String,
    /// The crates of the tree that an app may name, DukUI, `dukui-code` and
    /// `web-client`, and those they need changed. Every build of an app is given the ones
    /// that it uses, on a developer's computer as on Dukovo.
    pub given: Vec<Crate>,
    /// The crates Dukovo needs changed, which only a build for it is given.
    pub changed: Vec<Crate>,
}

/// A crate in a package.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Crate {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its folder below the package's, with `/` between its parts.
    pub folder: String,
}

/// A `rust` package on the disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kit {
    /// Its folder.
    pub folder: PathBuf,
    /// What it says of itself.
    pub about: About,
}

impl Kit {
    /// Opens the package in `folder`.
    ///
    /// # Errors
    ///
    /// If it is not there, or its `kit.toml` cannot be read.
    pub fn open(folder: &Path) -> Result<Kit> {
        let path = folder.join(ABOUT);
        let about = toml::from_str(&read(&path)?)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
        Ok(Kit { folder: folder.to_path_buf(), about })
    }

    /// The hash of the archive the package was unpacked from: what tells it
    /// from another package of the same SDK. None for one that was put there
    /// by hand.
    #[must_use]
    pub fn archive(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.folder.join(WHOLE)).ok()?;
        Some(text.trim().to_string()).filter(|hash| !hash.is_empty())
    }

    /// The folder that has on this computer what `/system/resources` has on
    /// a Dukovo: its fonts, icons and time zones, as this SDK's Dukovo has
    /// them. An app that is shown here is given it, a computer that is a
    /// Dukovo included, whose fonts may be of another version.
    ///
    /// # Errors
    ///
    /// If the package that has them is not beside this one.
    pub fn resources(&self) -> Result<PathBuf> {
        let folder = self.folder.with_file_name(DEV);
        let index = FONTS.iter().fold(folder.clone(), |path, part| path.join(part));
        if index.is_file() {
            return Ok(folder);
        }
        Err(Error::new(format!("SDK {} has no fonts here", self.about.sdk))
            .hint(format!("{} is not there.", index.display())))
    }

    /// The crates every build of an app is given.
    #[must_use]
    pub fn given(&self) -> Vec<Patch> {
        self.patches(&self.about.given)
    }

    /// The crates a build for Dukovo is given besides.
    #[must_use]
    pub fn changed(&self) -> Vec<Patch> {
        self.patches(&self.about.changed)
    }

    fn patches(&self, crates: &[Crate]) -> Vec<Patch> {
        let patch = |krate: &Crate| Patch {
            name: krate.name.clone(),
            version: krate.version.clone(),
            // Part by part, so that Windows' separator is between them.
            dir: Some(
                krate.folder.split('/').fold(self.folder.clone(), |dir, part| dir.join(part)),
            ),
        };
        crates.iter().map(patch).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_opened_by_what_it_says_of_itself() {
        let sdk = std::env::temp_dir().join(format!("app-build-kit-{}", std::process::id()));
        let folder = sdk.join("rust");
        std::fs::create_dir_all(&folder).unwrap();
        let krate = |name: &str, folder: &str| Crate {
            name: name.into(),
            version: "1.0.0".into(),
            folder: folder.into(),
        };
        let about = About {
            sdk: "1.1".into(),
            rust: "nightly-2026-10-15".into(),
            given: vec![krate("dukui", "dukui/dukui")],
            changed: vec![krate("mio", "crates/mio-1.0.0")],
        };
        std::fs::write(folder.join(ABOUT), toml::to_string(&about).unwrap()).unwrap();
        let kit = Kit::open(&folder).unwrap();
        std::fs::write(folder.join(ABOUT), "sdk = 1").unwrap();
        let why = Kit::open(&folder).unwrap_err();
        assert!(kit.resources().is_err());
        std::fs::create_dir_all(sdk.join("dev/fonts")).unwrap();
        std::fs::write(sdk.join("dev/fonts/index"), "").unwrap();
        assert_eq!(kit.resources().unwrap(), sdk.join("dev"));
        let _ = std::fs::remove_dir_all(&sdk);
        assert_eq!(kit.about, about);
        assert_eq!(kit.given()[0].dir.as_deref(), Some(&*folder.join("dukui").join("dukui")));
        assert_eq!(kit.changed()[0].name, "mio");
        assert!(why.message.contains(ABOUT), "{why}");
    }
}
