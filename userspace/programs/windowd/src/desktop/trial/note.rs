// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's file is to hold of the screens again if the window
//! server ends while a trial runs: a file in a folder of windowd's own
//! ([`places::TRIAL`]), which is there for as long as the trial's outcome is
//! open.
//!
//! The person's file has the change that is tried from before the trial
//! begins, and the next window server lays what it finds in it. Without the
//! note a change that ends the window server, or that a person ends by
//! holding the power button since the screens are black, would be what
//! their desktop starts with from then on.
//!
//! Each step leaves something a start can go on from:
//!
//! - The note is written, on the disk, before a screen changes. A window
//!   server that ends after that is followed by one that finds it, puts
//!   the person's file back and only then lays it.
//! - The note goes once the person's file has the screens it says, and on
//!   the disk: after [`Files::put_screens_back`], at a start as at the end
//!   of a trial. One that ends in between is followed by one that writes
//!   the same again. Where the file cannot be written the note stays.
//! - It goes at once when the person keeps the change, or goes back to
//!   what was before it by hand.
//! - A note that cannot be read says nothing of the screens. It is said,
//!   and goes.
//!
//! [`Files::put_screens_back`]: crate::settings::Files::put_screens_back
//! [`places::TRIAL`]: crate::places::TRIAL

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use settings_file::{read, replace};

use crate::settings::OwnScreens;

/// The note of a trial that runs.
#[derive(Debug)]
pub struct Note {
    file: PathBuf,
}

impl Note {
    /// The note in `file`.
    pub fn at(file: PathBuf) -> Note {
        Note { file }
    }

    /// Has the note say `own`, on the disk when this returns.
    pub fn write(&self, own: &OwnScreens) -> io::Result<()> {
        // A person's first trial makes the folder, whose name is on the disk
        // only once the folder above it is.
        let missing = self.folders().take_while(|folder| !folder.exists()).count();
        replace(&self.file, own.text().as_bytes())?;
        self.folders().take(missing + 1).try_for_each(sync)
    }

    /// What the note says, if there is one; or why it cannot be read, for
    /// the person to read.
    pub fn read(&self) -> Result<Option<OwnScreens>, String> {
        let name = self.file.display().to_string();
        let text = read(&self.file).map_err(|why| format!("{name}: {why}"))?;
        text.map(|text| OwnScreens::from_text(&name, &text)).transpose()
    }

    /// Takes the note away, if there is one.
    pub fn remove(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed.and_then(|()| self.file.parent().map_or(Ok(()), sync)),
        }
    }

    /// The folder the note is in, and each one above it.
    fn folders(&self) -> impl Iterator<Item = &Path> {
        self.file.ancestors().skip(1)
    }
}

/// Has the names in `folder` on the disk, since a file or a folder that is
/// made or removed is one of them.
fn sync(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}
