// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden pictures of an app that are not as the app draws them now, for
//! `dukovo test --accept` and the preview window: each is shown beside what
//! was before, and taken or left.
//!
//! The tests compare, and leave what differs in `target/dukovo/`
//! ([`dukui_render::kept`] has the places). Whoever looks reads that, with
//! no word from the tests, so it is the same whether `dukovo test`, an
//! editor or the window itself ([`Pictures::look`]) ran them.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::{fs, io};

use app_build::cargo::Package;
use dukui_host::report::{Listed, stem};
use dukui_render::kept::{FOLDER, KEEP, Kept, Kind, PICTURES, VARIANTS};
use dukui_render::picture::Picture;
pub use dukui_render::picture::{Differs, Place};
use dukui_render::sums::{self, SUMS, Wrong};

use crate::previews::{self, End, Program, SILENT_MOST, Stop};
use dukui_host::folder::Folder;

/// More files of pictures than any app has.
const FILES_MOST: usize = 30_000;

/// The golden pictures of an app's package.
#[derive(Clone, Debug)]
pub struct Pictures {
    /// The folder of its `Cargo.toml`.
    project: PathBuf,
    /// The folder of all that `dukovo` keeps in Cargo's `target`.
    kept: PathBuf,
    /// The package's name.
    package: String,
}

/// A golden picture that is not as the app draws it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    /// Its name: the preview's module and function and the variant, as
    /// `editor-long_titles-light-100-ltr`, or what `TestApp::snapshot` was
    /// given.
    pub name: String,
    /// The picture in the project, which is not there if it is
    /// [`Change::New`], or where [`Difference::is_checksum`] the file with its
    /// checksum.
    pub before: PathBuf,
    /// The project keeps no more than a checksum of it.
    pub is_checksum: bool,
    /// The picture as it is drawn now.
    pub now: PathBuf,
    /// The same with a frame around each place that differs, if there was a
    /// picture before.
    pub differs: Option<PathBuf>,
    /// How it changed.
    pub change: Change,
}

/// How a picture changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// There was none.
    New,
    /// The one there is cannot be read, for this reason.
    Unread(String),
    /// Some of it is another.
    Differs(Differs),
    /// Its checksum is another, so where it differs isn't known. The words say
    /// what is.
    Checksum(String),
}

/// What [`Pictures::look`] saw.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    /// The pictures that differ, by their names.
    pub differing: Vec<Difference>,
    /// Every preview was compared. One that does not open is not, and
    /// [`crate::previews::ask`] says why.
    pub whole: bool,
}

/// Says it in the words of the preview window: "1 place, 0.4 percent".
impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::New => f.write_str("a new picture"),
            Change::Unread(why) => write!(f, "the one before does not read: {why}"),
            Change::Differs(differs) => differs.fmt(f),
            Change::Checksum(what) => f.write_str(what),
        }
    }
}

impl Pictures {
    /// Those of `package`.
    #[must_use]
    pub fn of(package: &Package) -> Pictures {
        Pictures {
            project: package.manifest.parent().unwrap_or(&package.workspace).to_path_buf(),
            kept: package.target.join("dukovo"),
            package: package.name.clone(),
        }
    }

    /// The variable, and its value, with which a test that Cargo runs leaves
    /// what differs where these are looked for.
    #[must_use]
    pub fn variable(&self) -> (&'static str, OsString) {
        (FOLDER, self.kept.clone().into_os_string())
    }

    /// The same and what Cargo says to a test, for one that is run without
    /// it.
    #[must_use]
    pub fn variables(&self) -> Vec<(&'static str, OsString)> {
        vec![
            self.variable(),
            ("CARGO_MANIFEST_DIR", self.project.clone().into_os_string()),
            ("CARGO_PKG_NAME", OsString::from(&self.package)),
        ]
    }

    /// The folder of the package's `Cargo.toml`.
    #[must_use]
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// Forgets what earlier tests left, before others are run: a preview
    /// that is gone from the code takes nothing away that it left.
    ///
    /// # Errors
    ///
    /// When some of it stays.
    pub fn forget(&self) -> io::Result<()> {
        Kind::OF_PICTURES.into_iter().try_for_each(|kind| self.forget_of(kind))
    }

    fn forget_of(&self, kind: Kind) -> io::Result<()> {
        match fs::remove_dir_all(kind.folder(&self.kept, &self.package)) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        }
    }

    /// The pictures that differ, by their names, as the last tests left
    /// them. One that is by now as it should be is none of them.
    ///
    /// # Errors
    ///
    /// When what the tests left cannot be read.
    pub fn differing(&self) -> io::Result<Vec<Difference>> {
        let mut differing = Vec::new();
        for kind in Kind::OF_PICTURES {
            differing.extend(self.differing_of(kind)?);
        }
        differing.sort_by(|one, other| one.name.cmp(&other.name));
        Ok(differing)
    }

    fn differing_of(&self, kind: Kind) -> io::Result<Vec<Difference>> {
        let folder = kind.folder(&self.kept, &self.package);
        let images = self.images(kind);
        let mut differing = Vec::new();
        for name in names(&folder)? {
            let kept = Kept::of(&folder, &name);
            let file = kept.checksum_in()?;
            let is_checksum = file.is_some();
            let (before, change) = match file {
                Some(file) => {
                    let before = sums::at(&images, &file);
                    let change = changed_from_sum(&before, &name, &Picture::read(&kept.now)?);
                    (before, change)
                }
                None => {
                    let before = images.join(format!("{name}.png"));
                    let change = changed_from(&before, &kept.now)?;
                    (before, change)
                }
            };
            let Some(change) = change else { continue };
            let differs = matches!(change, Change::Differs(_)).then_some(kept.differs);
            let now = kept.now;
            differing.push(Difference { name, before, is_checksum, now, differs, change });
        }
        Ok(differing)
    }

    /// The folder of the golden pictures of `kind`.
    fn images(&self, kind: Kind) -> PathBuf {
        self.project.join("tests").join(kind.name())
    }

    /// How many golden pictures the project has, those of which it keeps a
    /// checksum among them.
    ///
    /// # Errors
    ///
    /// When a folder of them cannot be read.
    pub fn count(&self) -> io::Result<usize> {
        let mut count = 0;
        for images in Kind::OF_PICTURES.map(|kind| self.images(kind)) {
            for file in files(&images)? {
                if Kept::name(&file).is_some() {
                    count += 1;
                } else if file.ends_with(SUMS) {
                    count += sums::count(&images.join(file))?;
                }
            }
        }
        Ok(count)
    }

    /// Has `programs`, built with the previews, compare the pictures of those
    /// of their previews that keep any, and gives what differs now. None if
    /// it was stopped.
    ///
    /// # Errors
    ///
    /// When a program does not start, or what it left cannot be read.
    pub fn look(
        &self,
        programs: &[(Program, Vec<Listed>)],
        stop: &Stop,
    ) -> io::Result<Option<Looked>> {
        self.forget_of(Kind::Pictures)?;
        let folder = Folder::new("dukovo-pictures")?;
        let mut variables = self.variables();
        variables.push((PICTURES, KEEP.into()));
        variables.extend(previews::temporary_in(folder.path()));
        let mut whole = true;
        for (program, listed) in programs {
            let golden = listed.iter().filter(|one| one.golden).map(|one| one.test.as_str());
            let words: Vec<&str> = ["--exact"].into_iter().chain(golden).collect();
            // Without a name, every test would run.
            if words.len() == 1 {
                continue;
            }
            // The harness says a line for each preview.
            match program.run(&words, &variables, SILENT_MOST, stop, |_| true)? {
                End::Ended { good, .. } => whole &= good,
                End::Silent => whole = false,
                End::Stopped => return Ok(None),
            }
        }
        Ok(Some(Looked { differing: self.differing_of(Kind::Pictures)?, whole }))
    }
}

impl Difference {
    /// Takes the picture as it is drawn now for the one it should be.
    ///
    /// # Errors
    ///
    /// When it cannot be written. The one before is whole then.
    pub fn take(&self) -> io::Result<()> {
        if self.is_checksum {
            sums::write(&self.before, &self.name, &Picture::read(&self.now)?)?;
            return self.leave();
        }
        let folder = self.before.parent().unwrap_or(Path::new(""));
        fs::create_dir_all(folder)?;
        let part = self.before.with_extension("png.part");
        let taken = fs::copy(&self.now, &part).and_then(|_| fs::rename(&part, &self.before));
        if taken.is_err() {
            // The project is left as it was. The first error says why.
            let _ = fs::remove_file(&part);
        }
        taken?;
        self.leave()
    }

    /// Leaves the picture as it was, and forgets the one drawn now. A test
    /// that draws it so fails again.
    ///
    /// # Errors
    ///
    /// When what was kept of it stays.
    pub fn leave(&self) -> io::Result<()> {
        let folder = self.now.parent().unwrap_or(Path::new(""));
        let name = self.now.file_name().and_then(OsStr::to_str).and_then(Kept::name);
        name.map_or(Ok(()), |name| Kept::of(folder, name).remove())
    }

    /// Which of `previews` it is a picture of, and in which variant:
    /// `light-100-ltr`, or no name for the look an app has at first. None for
    /// a picture of a `TestApp::snapshot`.
    #[must_use]
    pub fn preview<'a>(&self, previews: &'a [Listed]) -> Option<(&'a Listed, &str)> {
        previews.iter().filter(|preview| preview.golden).find_map(|preview| {
            let rest = self.name.strip_prefix(&stem(&preview.test))?;
            // One preview's name may begin another's, as `notes` does that
            // of `light` in the module `notes`.
            let variant = rest.strip_prefix('-').filter(|variant| VARIANTS.contains(variant));
            variant.or(Some(rest).filter(|rest| rest.is_empty())).map(|variant| (preview, variant))
        })
    }
}

/// How the picture in the file `now` differs from the one in the file
/// `before`, if it does.
fn changed_from(before: &Path, now: &Path) -> io::Result<Option<Change>> {
    Ok(match Picture::read(before) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => Some(Change::New),
        Err(why) => Some(Change::Unread(why.to_string())),
        Ok(was) => Differs::between(&was, &Picture::read(now)?).map(Change::Differs),
    })
}

/// How the picture `now`, named `name`, differs from the one whose checksum is
/// in the file `sums`, if it does.
fn changed_from_sum(sums: &Path, name: &str, now: &Picture) -> Option<Change> {
    Some(match sums::compared(sums, name, now)? {
        Wrong::New => Change::New,
        Wrong::Unread(why) => Change::Unread(why),
        Wrong::Other(what) => Change::Checksum(what),
    })
}

/// The names of the pictures in `folder` and below it, as [`files`] gives
/// them.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let files = files(folder)?;
    let mut names: Vec<String> =
        files.iter().filter_map(|file| Kept::name(file)).map(str::to_owned).collect();
    // A folder gives them in no order.
    names.sort();
    Ok(names)
}

/// The files in `folder` and below it, with `/` between a folder's name and
/// the next. None if the folder is not there.
fn files(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut next = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, before)) = next.pop() {
        let files = match fs::read_dir(&folder) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => continue,
            files => files?,
        };
        for file in files {
            let file = file?;
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue };
            if file.file_type()?.is_dir() {
                next.push((file.path(), format!("{before}{name}/")));
            } else if names.len() < FILES_MOST {
                names.push(format!("{before}{name}"));
            }
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests;
