// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where an app is published: a folder that a web server serves, or the
//! pages of its repository on GitHub. The files that are there are all there
//! is to know of what was published.

use std::path::{Path, PathBuf};

use app_build::bundle::{GITHUB, Publish};
use app_build::project::Project;
use app_build::{Context, Error, Result};
use bundle_feed::{Folder, Made, Served};

use super::git::Git;
use super::github::GitHub;
use crate::outside;

/// A place an app is published to.
#[derive(Debug)]
pub enum Place {
    /// A folder of this computer.
    Folder(PathBuf),
    /// The pages of a repository.
    GitHub(GitHub),
}

/// What is put at a place, below a path that is empty or ends with `/`.
pub struct Change<'a> {
    /// The folder there: empty, or [`super::TEST`] for test versions.
    pub below: &'a str,
    /// The feed, signed anew.
    pub made: &'a Made,
    /// The files beside it.
    pub beside: Beside,
    /// What was done, in a line.
    pub why: String,
    /// The tag of a new version, and the commit it is made of.
    pub made_of: Option<(String, String)>,
}

/// What of the files beside a feed changes.
#[derive(Default)]
pub struct Beside {
    /// Those that are put there, each by its path.
    pub files: Vec<(String, Vec<u8>)>,
    /// Those that go.
    pub gone: Vec<String>,
}

impl Place {
    /// The place `publish` of `project` names. `git` is the repository of
    /// the project.
    ///
    /// # Errors
    ///
    /// If GitHub is named and cannot be reached, or the project is not in a
    /// repository there.
    pub fn of(project: &Project, publish: &Publish, git: Option<&Git>) -> Result<Place> {
        if publish.to != GITHUB {
            return Ok(Place::Folder(folder_of(project, publish)));
        }
        let git = git.ok_or_else(|| Error::new("the project is in no Git repository"))?;
        GitHub::open(git, "gh".as_ref(), &publish.address).map(Place::GitHub)
    }

    /// Puts the files of `change` there. In a folder the feed comes last, so
    /// that a version it lists is out with all that belongs to it, however
    /// this ends.
    ///
    /// # Errors
    ///
    /// If they cannot be written.
    pub fn put(&mut self, change: &Change<'_>) -> Result<()> {
        let folder = match self {
            Place::GitHub(pages) => return pages.put(change),
            Place::Folder(folder) => folder.join(change.below),
        };
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
        for (path, bytes) in &change.beside.files {
            outside::replace(&folder.join(path), bytes)?;
        }
        for path in &change.beside.gone {
            let file = folder.join(path);
            if file.exists() {
                std::fs::remove_file(&file).context(|| format!("removing {}", file.display()))?;
            }
        }
        Folder(&folder).take(change.made).map_err(Error::new)
    }

    /// The file at `path` there, of at most `most` bytes.
    ///
    /// # Errors
    ///
    /// If it cannot be read or is longer.
    pub fn read(&self, path: &str, most: u64) -> Result<Option<Vec<u8>>> {
        let read = match self {
            Place::Folder(folder) => Folder(folder).read(path, most),
            Place::GitHub(pages) => pages.read(path, most),
        };
        read.map_err(Error::new)
    }
}

/// The folder of the project's `[publish] to`, which counts from the folder
/// of `bundle.toml`.
#[must_use]
pub fn folder_of(project: &Project, publish: &Publish) -> PathBuf {
    let mut folder = project.folder.clone();
    for part in Path::new(&publish.to).components() {
        match part {
            std::path::Component::ParentDir => drop(folder.pop()),
            std::path::Component::CurDir => {}
            part => folder.push(part),
        }
    }
    folder
}

/// The files of a place below a folder there, as a feed is read.
pub struct Below<'a>(pub &'a Place, pub &'a str);

impl Served for Below<'_> {
    fn read(&self, path: &str, most: u64) -> std::result::Result<Option<Vec<u8>>, String> {
        self.0.read(&format!("{}{path}", self.1), most).map_err(|error| error.message)
    }
}
