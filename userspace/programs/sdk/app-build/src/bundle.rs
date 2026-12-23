// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle.toml`: what a developer writes about their app by hand
//! (bundle.toml(5), ADR 1242).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::read;
use crate::{Error, Result};

/// The file's name, beside the app's `Cargo.toml`.
pub const FILE: &str = "bundle.toml";

/// What `bundle.toml` says.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    /// The bundle's ID, such as `org.example.notes`.
    pub id: String,
    /// What people call the app.
    pub name: String,
    /// The name of an icon of the system's set, or the app's own file.
    pub icon: String,
    /// The number of the SDK it is built with, such as `1.1`.
    pub sdk: String,
    /// What it asks people for: each permission's name, with the reason
    /// they read.
    #[serde(default)]
    pub permissions: BTreeMap<String, String>,
}

impl Bundle {
    /// Reads the `bundle.toml` in `folder`.
    ///
    /// # Errors
    ///
    /// If there is none, or it breaks a rule.
    pub fn read(folder: &Path) -> Result<Bundle> {
        let path: PathBuf = folder.join(FILE);
        toml::from_str(&read(&path)?)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())))
    }
}
