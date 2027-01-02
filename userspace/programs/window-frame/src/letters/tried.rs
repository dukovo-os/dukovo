// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a program lived through drawing with the fonts of bundles.
//!
//! A bundle's font was checked as it was installed (ADR 1313), and still the
//! code that shapes and draws with it may end the program, take all its
//! memory or never come back. For the sign-in screen that is a person who
//! cannot sign in, at each start anew, as their name shows each time. So a
//! file notes that such words are begun, and is gone once they are drawn. A
//! program that finds it there, twice for the same bundles, writes with the
//! image's fonts alone, until other bundles are installed.
//!
//! When names or titles show boxes though the bundle is installed, look for
//! this file: a program's man page says where it has it. Removing it has the
//! bundles tried again.

use std::cell::Cell;
use std::fmt::Write as _;
use std::fs::{self, File, Metadata};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use font_index::folders::INDEX;

/// How many times in a row the words may not be finished. The first may have
/// been the computer's power.
const TIMES_MOST: u32 = 2;

/// The file, and what it says.
#[derive(Debug)]
pub struct Tried {
    file: PathBuf,
    /// Tells the bundles that are installed from any others.
    bundles: String,
    /// How many times in a row words with their fonts were not finished.
    failed: u32,
    /// Whether the file is on the disk for sure when words are first begun,
    /// for a computer that hangs and is switched off. A title a second later
    /// does not wait for a disk.
    waits: Cell<bool>,
}

impl Tried {
    /// What `file` says of the bundles whose fonts are in `folders`, of which
    /// the first is the image's.
    pub fn read(file: &Path, folders: &[PathBuf]) -> Tried {
        let mut bundles = String::new();
        for folder in folders.iter().skip(1) {
            let index = fs::metadata(folder.join(INDEX));
            let (number, size) = index.map_or((0, 0), |index| (number_of(&index), index.len()));
            let _ = writeln!(bundles, "{} {number} {size}", folder.display());
        }
        let said = fs::read_to_string(file).unwrap_or_default();
        let failed = said.split_once('\n').filter(|(_, of)| *of == bundles);
        let failed = failed.and_then(|(times, _)| times.parse().ok()).unwrap_or(0);
        if let Some(folder) = file.parent() {
            let _ = fs::create_dir_all(folder);
        }
        Tried { file: file.to_path_buf(), bundles, failed, waits: Cell::new(true) }
    }

    /// Whether the program is to do without the bundles' fonts.
    pub fn is_given_up(&self) -> bool {
        self.failed >= TIMES_MOST
    }

    /// Words with the bundles' fonts are begun. Where the file cannot be
    /// written the program goes on, as it does without one.
    pub fn begins(&self) {
        let written = File::create(&self.file).and_then(|mut file| {
            write!(file, "{}\n{}", self.failed + 1, self.bundles)?;
            if self.waits.replace(false) { file.sync_all() } else { Ok(()) }
        });
        let _ = written;
    }

    /// They are drawn.
    pub fn ends(&mut self) {
        self.failed = 0;
        let _ = fs::remove_file(&self.file);
    }
}

/// The number of a file, which an update makes another: it unpacks each file
/// anew.
#[cfg(unix)]
fn number_of(file: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(file)
}

/// On a host with other files a preview has the image's fonts alone, so there
/// are no bundles to tell apart.
#[cfg(not(unix))]
fn number_of(_: &Metadata) -> u64 {
    0
}
