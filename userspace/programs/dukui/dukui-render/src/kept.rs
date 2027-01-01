// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of an app leave when they fail, for the developer to look
//! at: a golden picture as it is drawn now ([`Kept`]), and the recording of
//! what random commands did.
//!
//! `cargo test` runs the tests and `dukovo` and the preview window read what
//! was left, so the folders and the variables of it are here, in the crate
//! that all of them have. The parts of a workspace share its `target`, so
//! each has a folder of its own in the folder of a kind ([`Kind`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{fs, io, process};

use crate::sums::SUMS;

/// The variable with the folder that all of it is below. Without it that is
/// `dukovo` in Cargo's `target`.
pub const FOLDER: &str = "DUKUI_KEPT";

/// The variable that has every picture that differs kept and no test of an
/// app's fail for it, when it is [`KEEP`]: whoever set it looks at them.
pub const PICTURES: &str = "DUKUI_PICTURES";

/// The value of [`PICTURES`].
pub const KEEP: &str = "keep";

/// The value of [`PICTURES`] that has every picture left that a test draws,
/// one that matches too: to see a picture of which only a checksum is kept.
/// A test fails as it does without it.
pub const ALL: &str = "all";

/// The variable with a folder where each test that uses its app at random
/// says so ([`Explored`]).
pub const EXPLORED: &str = "DUKUI_EXPLORED";

/// What a test leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The pictures of previews.
    Pictures,
    /// The pictures of `TestApp::snapshot`.
    Golden,
    /// The recordings of random commands that failed.
    Recordings,
}

impl Kind {
    /// The kinds that are pictures.
    pub const OF_PICTURES: [Kind; 2] = [Kind::Pictures, Kind::Golden];

    /// The name of its folder. The pictures as they should be are in a
    /// folder of the same name below the app's `tests/`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Pictures => "pictures",
            Kind::Golden => "golden",
            Kind::Recordings => "recordings",
        }
    }

    /// Its folder for the crate `package`, where all of it is below `all`.
    #[must_use]
    pub fn folder(self, all: &Path, package: &str) -> PathBuf {
        all.join(self.name()).join(package)
    }
}

/// What a golden picture's name says of the look it is taken in, after the
/// name of the preview or the test and a `-`. The look an app has at first
/// adds nothing.
pub const VARIANTS: [&str; 18] = [
    "dark-100-rtl",
    "dark-200-ltr",
    "dark-200-rtl",
    "light-100-ltr",
    "light-100-rtl",
    "light-200-ltr",
    "light-200-rtl",
    "high-contrast-100-ltr",
    "high-contrast-100-rtl",
    "high-contrast-200-ltr",
    "high-contrast-200-rtl",
    "compact",
    "regular",
    "expanded",
    "grayscale",
    "red-green",
    "red-green-weak-red",
    "blue-yellow",
];

/// Where the picture of a test that is not as its golden one is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The picture as it is drawn now.
    pub now: PathBuf,
    /// The same with a frame around each place that differs. There is none
    /// where no picture was before.
    pub differs: PathBuf,
    /// Where only the checksum of the golden one is kept, the name of the file
    /// that has it, for whoever takes the picture ([`Kept::checksum_in`]).
    pub sums: PathBuf,
}

/// What the name of [`Kept::now`] ends in.
const NOW: &str = ".png";
/// What the name of [`Kept::differs`] ends in. No preview has a point in its
/// name.
const DIFFERS: &str = ".differs.png";

impl Kept {
    /// Where the picture `name` is kept in `folder`.
    #[must_use]
    pub fn of(folder: &Path, name: &str) -> Kept {
        Kept {
            now: folder.join(format!("{name}{NOW}")),
            differs: folder.join(format!("{name}{DIFFERS}")),
            sums: folder.join(format!("{name}{SUMS}")),
        }
    }

    /// Says that of the golden one no more than a checksum is kept, in the file
    /// `file` of its folder ([`crate::sums::at`]).
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn keep_checksum_in(&self, file: &str) -> io::Result<()> {
        if let Some(folder) = self.sums.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.sums, file)
    }

    /// The file that has the checksum of the golden one, or none if that is a
    /// picture.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    pub fn checksum_in(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.sums) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
            file => file.map(Some),
        }
    }

    /// The name of the picture that the file `file` is as it is drawn now,
    /// if it is one.
    #[must_use]
    pub fn name(file: &str) -> Option<&str> {
        file.strip_suffix(NOW).filter(|_| !file.ends_with(DIFFERS))
    }

    /// Removes what is kept, if anything is.
    ///
    /// # Errors
    ///
    /// When a file is there and stays.
    pub fn remove(&self) -> io::Result<()> {
        for file in [&self.now, &self.differs, &self.sums] {
            match fs::remove_file(file) {
                Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why),
                _ => {}
            }
        }
        Ok(())
    }
}

/// `path` from the folder that the program runs in, if it is below that.
#[must_use]
pub fn shown(path: &Path) -> &Path {
    let here = std::env::current_dir().ok();
    here.and_then(|here| path.strip_prefix(here).ok()).unwrap_or(path)
}

/// A test that uses its app at random.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Explored {
    /// The test program it is in.
    pub program: PathBuf,
    /// Its name there.
    pub test: String,
}

impl Explored {
    /// Says so in a file of its own in `folder`: the program's path is a
    /// line, and the test's name the next.
    ///
    /// # Errors
    ///
    /// When the file cannot be written, or the program's path is no text.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let program = self.program.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
        let text = format!("{program}\n{}\n", self.test);
        fs::write(folder.join(format!("{}-{number}", process::id())), text)
    }

    /// Those that said so in `folder`, each once.
    ///
    /// # Errors
    ///
    /// When the folder or a file in it cannot be read.
    pub fn all(folder: &Path) -> io::Result<Vec<Explored>> {
        let mut all = Vec::new();
        for file in fs::read_dir(folder)? {
            let text = fs::read_to_string(file?.path())?;
            let mut lines = text.lines();
            if let (Some(program), Some(test)) = (lines.next(), lines.next()) {
                all.push(Explored { program: program.into(), test: test.to_owned() });
            }
        }
        all.sort();
        all.dedup();
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_picture_is_known_by_its_file_and_what_differs_is_none() {
        let kept = Kept::of(Path::new("kept"), "tally@1.5x");
        let file = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(Kept::name(&file(&kept.now)), Some("tally@1.5x"));
        assert_eq!(Kept::name(&file(&kept.differs)), None);
        assert_eq!(Kept::name("notes.txt"), None);
    }

    #[test]
    fn the_crates_of_a_workspace_keep_theirs_apart() {
        let all = Path::new("target").join("dukovo");
        let of = |package| Kind::Pictures.folder(&all, package);
        assert_eq!(of("notes"), all.join("pictures").join("notes"));
        assert_ne!(of("notes"), of("mail"));
    }

    #[test]
    fn a_test_that_explores_twice_is_one() {
        let folder = std::env::temp_dir().join(format!("dukui-explored-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let explored = |program: &str, test: &str| Explored {
            program: Path::new("target").join(program),
            test: test.to_owned(),
        };
        let [one, other] = [explored("notes-1f", "tests::a"), explored("notes-1f", "tests::b")];
        for one in [&other, &one, &one] {
            one.write(&folder).unwrap();
        }
        assert_eq!(Explored::all(&folder).unwrap(), [one, other]);
        fs::remove_dir_all(&folder).unwrap();
    }
}
