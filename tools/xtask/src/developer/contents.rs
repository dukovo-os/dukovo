// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `docs/developer/contents.toml`: the pages of the developer site that a
//! person wrote, in the order they are read. A page says where it is on the
//! site and which file of the tree it is made from, which for a guide is a
//! chapter of the handbook, so that no text is in the tree twice.

use std::path::Path;

use serde::Deserialize;

use super::layout::{Entry, Group, Tree};
use crate::{Context, Ctx, Error, Result};

/// The folder of the site's own files.
pub const FOLDER: &str = "docs/developer";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Contents {
    /// The icon of each card of the front page.
    pub icons: Vec<String>,
    /// Pages that stand in no tree.
    #[serde(default)]
    pub alone: Vec<Written>,
    /// The trees, each with a name that the rest of the maker knows it by.
    pub tree: Vec<WrittenTree>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct WrittenTree {
    pub group: Vec<WrittenGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct WrittenGroup {
    pub title: String,
    /// What search shows its pages as.
    pub kind: String,
    /// The name in the bar that its pages are under.
    pub tab: String,
    pub page: Vec<Written>,
}

/// A page and the file it is written in.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Written {
    pub title: String,
    /// Its address from the top, without `.html`.
    pub at: String,
    /// Its file, from the top of the tree; `docs/developer/<at>.md` when
    /// nothing is said.
    from: Option<String>,
    /// The name in the bar, when it is not its group's.
    pub tab: Option<String>,
    /// The pages that belong under it.
    #[serde(default)]
    pub under: Vec<Written>,
}

impl Written {
    pub fn from(&self) -> String {
        self.from.clone().unwrap_or_else(|| format!("{FOLDER}/{}.md", self.at))
    }

    fn entry(&self) -> Entry {
        Entry {
            title: self.title.clone(),
            path: self.at.clone(),
            under: self.under.iter().map(|page| (page.title.clone(), page.at.clone())).collect(),
        }
    }
}

impl WrittenTree {
    /// The tree as its pages show it.
    pub fn tree(&self) -> Tree {
        let group = |group: &WrittenGroup| Group {
            title: group.title.clone(),
            entries: group.page.iter().map(Written::entry).collect(),
        };
        Tree { groups: self.group.iter().map(group).collect() }
    }
}

/// Reads the list of the pages.
pub fn read(ctx: &Ctx) -> Result<Contents> {
    let path = Path::new(FOLDER).join("contents.toml");
    let text = std::fs::read_to_string(ctx.root.join(&path))
        .context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).map_err(|error| Error::new(format!("{}: {error}", path.display())))
}
