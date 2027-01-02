// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bundles that come with the system (comes-with.toml(5), ADR 1407):
//! those that a release has installed for everyone from its first start,
//! such as the desktop's browser. The install medium carries their files
//! beside the release, and the installer hands them to bundled(8).
//!
//! ```toml
//! comes_with_version = 1
//!
//! [[bundle]]
//! id = "org.example.browser"
//! key = "RWQ..."
//! catalog = "dukovo"
//! with = "desktop"
//! allows = { "files.folder" = ["downloads=read-write"] }
//! pinned = "browser"
//! ```
//!
//! The file is part of the signed system, so what it says of a bundle's
//! key and permissions has the release's signatures behind it.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use serde::Deserialize;

use crate::Error;

/// Where the system keeps the list, below `/system`.
pub const FILE: &str = "resources/bundled/comes-with.toml";

/// The folder of an install medium with the bundles' files, beside its
/// `release`, each by its [`Bundle::file`].
pub const ON_MEDIUM: &str = "bundles";

/// Where the installer puts the files for bundled(8), below the state of the
/// new system.
pub const ARRIVING: &str = "bundled/arriving";

/// The version of the file this reads.
pub const VERSION: u32 = 1;

/// The most bundles a release comes with.
pub const BUNDLES_MAX: usize = 16;

/// The list, as its file says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComesWith {
    /// The version of the file, at most [`VERSION`].
    pub comes_with_version: u32,
    /// The bundles.
    #[serde(default, rename = "bundle")]
    pub bundles: Vec<Bundle>,
}

/// A bundle that comes with the system.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    /// Its ID, with its line if it has one (manifest.json(5)).
    pub id: String,
    /// The key that signs it, as `bundle key` prints it.
    pub key: String,
    /// The catalog that its updates come from, and the bundle itself on a
    /// computer that was updated to this release.
    pub catalog: String,
    /// The computers that get it.
    pub with: With,
    /// Whether it is a part of the system, which other parts need: it is
    /// not removed.
    #[serde(default)]
    pub stays: bool,
    /// The permissions everyone has given it until they say otherwise, by
    /// their names, each with the words `bundle grant` takes.
    #[serde(default)]
    pub allows: BTreeMap<String, Vec<String>>,
    /// The launcher of it that is pinned to the taskbar and the Super menu of
    /// whoever has not changed their pins.
    pub pinned: Option<String>,
}

/// The computers that get a bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum With {
    /// Those with the desktop.
    Desktop,
    /// All.
    Every,
}

impl With {
    /// Whether a computer gets the bundle, one with the desktop if
    /// `desktop`.
    #[must_use]
    pub fn has(self, desktop: bool) -> bool {
        self == With::Every || desktop
    }
}

impl Bundle {
    /// The full ID of the launcher that is pinned, if one is.
    #[must_use]
    pub fn pin(&self) -> Option<String> {
        self.pinned.as_ref().map(|launcher| format!("{}/{launcher}", self.id))
    }

    /// The name of its file on the medium and where it arrives.
    #[must_use]
    pub fn file(&self) -> String {
        format!("{}.dkv", self.id)
    }
}

/// Reads the list's `text`, checking every setting but the keys and the
/// permissions, which bundled(8) reads.
///
/// # Errors
///
/// What is wrong, and on which line where it is on one.
pub fn from_toml(text: &str) -> Result<ComesWith, Error> {
    let list: ComesWith = toml::from_str(text).map_err(|err| {
        let mut error = Error::from_toml(text, &err);
        error.message = error.message.replace("service.toml(5)", "comes-with.toml(5)");
        error
    })?;
    if list.comes_with_version == 0 || list.comes_with_version > VERSION {
        return Err(Error::new(format!(
            "comes_with_version {} is not one this Dukovo reads, 1 to {VERSION}",
            list.comes_with_version
        )));
    }
    if list.bundles.len() > BUNDLES_MAX {
        return Err(Error::new(format!("a release comes with at most {BUNDLES_MAX} bundles")));
    }
    for (i, bundle) in list.bundles.iter().enumerate() {
        let id = &bundle.id;
        crate::feature::check_bundle(id).map_err(Error::new)?;
        if list.bundles[..i].iter().any(|other| other.id == *id) {
            return Err(Error::new(format!("{id} is listed twice")));
        }
        if bundle.catalog.is_empty() || bundle.key.is_empty() {
            return Err(Error::new(format!("{id} has a key and a catalog")));
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;

    const LIST: &str = "comes_with_version = 1\n\
        [[bundle]]\nid = \"org.example.browser\"\nkey = \"RWQabc\"\ncatalog = \"dukovo\"\n\
        with = \"desktop\"\nallows = { \"files.folder\" = [\"downloads=read-write\"] }\n\
        pinned = \"browser\"\n\
        [[bundle]]\nid = \"org.example.engine\"\nkey = \"RWQabc\"\ncatalog = \"dukovo\"\n\
        with = \"every\"\nstays = true\n";

    #[test]
    fn a_list_says_who_gets_each_bundle() {
        let list = from_toml(LIST).unwrap();
        let [browser, engine] = list.bundles.as_slice() else { panic!("{list:?}") };
        assert_eq!(browser.file(), "org.example.browser.dkv");
        assert_eq!(browser.allows["files.folder"], ["downloads=read-write"]);
        assert!(!browser.stays && engine.stays);
        assert_eq!(browser.pin().as_deref(), Some("org.example.browser/browser"));
        assert_eq!(engine.pin(), None);
        assert!(browser.with.has(true) && !browser.with.has(false));
        assert!(engine.with.has(true) && engine.with.has(false));
    }

    #[test]
    fn what_is_wrong_is_said() {
        let wrong =
            |from: &str, to: &str| from_toml(&LIST.replace(from, to)).unwrap_err().to_string();
        assert!(wrong("version = 1", "version = 2").contains("comes_with_version 2"));
        assert!(wrong("org.example.engine", "org.example.browser").contains("listed twice"));
        assert!(wrong("org.example.engine", "../engine").contains("not a bundle's ID"));
        assert!(wrong("\"dukovo\"", "\"\"").contains("a key and a catalog"));
        assert!(!wrong("stays", "remains").is_empty());
        assert!(!wrong("\"every\"", "\"server\"").is_empty());
    }
}
