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
    /// The page before the others, which lists them all.
    pub index: Option<WrittenIndex>,
    pub group: Vec<WrittenGroup>,
}

/// A page that is made of the names of its tree and what each is for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct WrittenIndex {
    pub title: String,
    pub at: String,
    /// What stands before the list.
    pub words: String,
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
    /// What it is for, in one sentence, for the page that lists its tree.
    words: Option<String>,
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
        let mut groups: Vec<Group> = self.group.iter().map(group).collect();
        if let (Some(index), Some(first)) = (&self.index, groups.first_mut()) {
            let title = index.title.clone();
            first.entries.insert(0, Entry { title, path: index.at.clone(), under: Vec::new() });
        }
        Tree { groups }
    }

    /// The Markdown of the page that lists the tree, when it has one.
    ///
    /// # Errors
    ///
    /// If a page does not say what it is for.
    pub fn listed(&self) -> Result<Option<(&WrittenIndex, String)>> {
        let Some(index) = &self.index else { return Ok(None) };
        let mut text = format!("{}\n", index.words.trim());
        for group in &self.group {
            text.push_str(&format!("\n## {}\n\n", group.title));
            for page in &group.page {
                let words = page.words.as_ref().ok_or_else(|| {
                    Error::new(format!("contents.toml: say what {} is for, in `words`", page.at))
                })?;
                text.push_str(&format!("- [{}](page:{})\\\n  {words}\n", page.title, page.at));
            }
        }
        Ok(Some((index, text)))
    }
}

/// Reads the list of the pages.
pub fn read(ctx: &Ctx) -> Result<Contents> {
    let path = Path::new(FOLDER).join("contents.toml");
    let text = std::fs::read_to_string(ctx.root.join(&path))
        .context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).map_err(|error| Error::new(format!("{}: {error}", path.display())))
}
