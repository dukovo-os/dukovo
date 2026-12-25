// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The developer pages on this computer, in the package `dev` of an SDK:
//! which SDK's are read, how one is found, and its text. A page is read
//! only when the index of the pages names it.

use std::path::PathBuf;

use app_build::{Context, Error, Result};
use dev_pages::{Found, Index, Page};
use sdk_index::Number;

use crate::packages::{self, Part};
use crate::{Env, outside, permissions, work};

/// The most bytes of the index: many times those of today's pages.
const INDEX_MOST: u64 = 16 << 20;

/// The most bytes of a page: many times those of the longest.
const PAGE_MOST: u64 = 1 << 20;

/// The page that the others are reached from.
pub const FRONT: &str = "index";

/// The developer pages of one SDK.
pub struct Pages {
    /// The SDK's number.
    pub sdk: String,
    /// Their folder.
    folder: PathBuf,
    index: Index,
}

/// What words find among the pages.
#[derive(Debug, PartialEq, Eq)]
pub enum Chosen<'a> {
    /// The page they name, or the only one that has them, and other pages
    /// that are named the same.
    One(&'a Page, Vec<&'a Page>),
    /// The pages that have them, the best first.
    Several(Vec<&'a Page>),
    /// None has them; these are named most like it.
    Nothing(Vec<&'a Page>),
}

impl Pages {
    /// The pages of the SDK that the project at hand is built with, or,
    /// where there is no project, of the newest SDK that has them here.
    ///
    /// # Errors
    ///
    /// If they are not on this computer, or `--package` names no app.
    pub fn at_hand(env: &Env) -> Result<Pages> {
        match sdk_of_the_project(env)? {
            Some(sdk) => Pages::of(env, sdk),
            None => {
                let newest = newest(env).ok_or_else(|| {
                    Error::new("the developer pages are not on this computer")
                        .hint("`dukovo sdk install` fetches them with the SDK.")
                })?;
                Pages::of(env, newest)
            }
        }
    }

    /// The pages of the SDK `sdk`.
    fn of(env: &Env, sdk: Number) -> Result<Pages> {
        let missing = |hint: String| {
            let message = format!("the developer pages of SDK {sdk} are not on this computer");
            Err(Error::new(message).hint(hint))
        };
        let package = env.home.sdk(&sdk.to_string()).join(Part::Dev.name());
        if !packages::is_whole(&package) {
            return missing(format!("`dukovo sdk install {sdk}` fetches them."));
        }
        let folder = package.join(dev_pages::FOLDER);
        if !folder.join(dev_pages::FILE).is_file() {
            return missing(format!(
                "The package here is one from before it had them: `dukovo sdk install {sdk}` \
                 brings it up to date."
            ));
        }
        Pages::open(sdk.to_string(), folder)
    }

    /// The pages in `folder`.
    pub(crate) fn open(sdk: String, folder: PathBuf) -> Result<Pages> {
        let path = folder.join(dev_pages::FILE);
        let text = outside::read(&path, INDEX_MOST)?;
        let index = Index::read(&text).context(|| path.display().to_string())?;
        Ok(Pages { sdk, folder, index })
    }

    /// Every page, in the site's order.
    #[must_use]
    pub fn all(&self) -> &[Page] {
        &self.index.pages
    }

    /// The page at `address`, which may be written with the end of its
    /// file's name, `reference/button.md`, or with a place in the page
    /// after `#`. It is compared with the addresses of the index and
    /// opens nothing.
    #[must_use]
    pub fn page_at(&self, address: &str) -> Option<&Page> {
        let address = address.split('#').next().unwrap_or_default();
        let end = [".md", ".html"].into_iter().find_map(|end| address.strip_suffix(end));
        let address = end.unwrap_or(address);
        self.index.pages.iter().find(|page| page.path == address)
    }

    /// Every page that has `words`, the best first, or those named most like
    /// them.
    #[must_use]
    pub fn search(&self, words: &str) -> Found<'_> {
        self.index.find(words)
    }

    /// The pages that `words` finds for a person, who is shown the one that
    /// they name.
    #[must_use]
    pub fn find(&self, words: &str) -> Chosen<'_> {
        if let Some(page) = self.page_at(words.trim()) {
            return Chosen::One(page, Vec::new());
        }
        match self.search(words) {
            Found::Nothing(near) => Chosen::Nothing(near),
            Found::Pages(pages) => match pages.as_slice() {
                [] => Chosen::Nothing(Vec::new()),
                [first, others @ ..] if others.is_empty() || first.is_named(words) => {
                    let others = others.iter().filter(|page| page.is_named(words));
                    Chosen::One(first, others.copied().collect())
                }
                _ => Chosen::Several(pages),
            },
        }
    }

    /// The Markdown of `page`.
    ///
    /// # Errors
    ///
    /// If its file cannot be read.
    pub fn text(&self, page: &Page) -> Result<String> {
        outside::read(&self.file(page, "md")?, PAGE_MOST)
    }

    /// The file of `page` whose name ends with `end`: `md` for its
    /// Markdown, `html` for a browser. It is below the pages' folder,
    /// whatever the index says and wherever links lead.
    ///
    /// # Errors
    ///
    /// If there is none.
    pub fn file(&self, page: &Page, end: &str) -> Result<PathBuf> {
        let name = format!("{}.{end}", page.path);
        let missing = || {
            let name = crate::say::printable(&name, 200);
            Error::new(format!("the page {name} is not in {}", self.folder.display()))
                .hint(format!("`dukovo sdk install {}` brings the package up to date.", self.sdk))
        };
        // Neither `..` nor what Windows takes for a drive or a device.
        if !sdk_index::is_name(&name) {
            return Err(missing());
        }
        let path = name.split('/').fold(self.folder.clone(), |path, part| path.join(part));
        let is_below = || {
            let folder = self.folder.canonicalize().ok()?;
            Some(path.canonicalize().ok()?.starts_with(folder) && path.is_file())
        };
        if is_below() == Some(true) { Ok(path) } else { Err(missing()) }
    }

    /// The page that `address` leads to in a link of `from`, and none for an
    /// address of another site.
    #[must_use]
    pub fn page_from(&self, address: &str, from: &Page) -> Option<&Page> {
        let file = address.split('#').next().unwrap_or_default();
        if file.is_empty() || file.contains("://") {
            return None;
        }
        let mut parts: Vec<&str> = from.path.split('/').collect();
        parts.pop();
        for part in file.split('/') {
            match part {
                "." => {}
                ".." => drop(parts.pop()?),
                part => parts.push(part),
            }
        }
        self.page_at(&parts.join("/"))
    }
}

/// The SDK of the project that the command was typed in. None where there
/// is no project, or one whose `bundle.toml` does not say.
fn sdk_of_the_project(env: &Env) -> Result<Option<Number>> {
    let folder = match work::app_folder(env) {
        Ok(folder) => folder,
        Err(why) if env.package.is_some() => return Err(why),
        Err(_) => return Ok(None),
    };
    let sdk = permissions::read_bundle(&folder)
        .ok()
        .and_then(|bundle| permissions::text_of(&bundle, "sdk"));
    Ok(sdk.and_then(|sdk| sdk.parse().ok()))
}

/// The newest SDK here that has the pages.
fn newest(env: &Env) -> Option<Number> {
    let has_pages = |sdk: &Number| {
        let package = env.home.sdk(&sdk.to_string()).join(Part::Dev.name());
        packages::is_whole(&package)
            && package.join(dev_pages::FOLDER).join(dev_pages::FILE).is_file()
    };
    let folders = std::fs::read_dir(env.home.sdks()).ok()?;
    folders
        .flatten()
        .filter_map(|folder| folder.file_name().to_str()?.parse().ok())
        .filter(has_pages)
        .max()
}
