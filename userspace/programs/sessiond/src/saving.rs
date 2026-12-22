// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the machine saves power at the cost of speed (ADR 1185): the
//! `power-saver` profile is in use, as an administrator chose it or the
//! battery is low. The services of tune(8) say so in a file that they
//! rename into its folder, which sessiond watches, and the window servers
//! tell the programs of their sessions, which then do less.

use std::fs;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};

use sysapi::watch::Watch;

/// Where the profile in use is said.
pub const STATE: &str = "/system/live/tune/state/now.toml";

/// Whether the machine saves power, as sessiond keeps up with it.
#[derive(Debug)]
pub struct Saving {
    file: PathBuf,
    /// The watch of the file's folder; none without one.
    watch: Option<Watch>,
    saving: bool,
}

impl Saving {
    /// Reads the file `file` and watches its folder. Without the folder,
    /// as where the tune service is disabled, the machine does not save.
    pub fn open(file: &Path) -> Saving {
        let folder = file.parent().unwrap_or(Path::new("/"));
        let watch = Watch::new()
            .and_then(|watch| watch.folder(folder).map(|_| watch))
            .inspect_err(|err| {
                eprintln!(
                    "sessiond: {}: {err}; programs are not told when the machine saves power",
                    folder.display()
                );
            })
            .ok();
        let mut saving = Saving { file: file.to_owned(), watch, saving: false };
        saving.read();
        saving
    }

    /// The watch, to wait on.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.watch.as_ref().map(AsFd::as_fd)
    }

    /// Reads the file again, after the watch told of a change. The changes
    /// are taken first, so that one made meanwhile ends the next wait.
    pub fn read(&mut self) {
        if let Some(Err(err)) = self.watch.as_ref().map(Watch::changes) {
            eprintln!("sessiond: {}: {err}; it is watched no more", self.file.display());
            self.watch = None;
        }
        let now = fs::read_to_string(&self.file).ok();
        let now = now.and_then(|text| text.parse::<toml::Table>().ok());
        self.saving = now.and_then(|now| now.get("saving")?.as_bool()).unwrap_or(false);
    }

    /// Whether the machine saves power.
    pub fn is_on(&self) -> bool {
        self.saving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_read_again_when_it_changes() {
        let folder = std::env::temp_dir().join(format!("sessiond-saving-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("now.toml");
        assert!(!Saving::open(&file).is_on());
        fs::create_dir(&folder).unwrap();
        let put = |text: &str| {
            fs::write(folder.join("part"), text).unwrap();
            fs::rename(folder.join("part"), &file).unwrap();
        };
        let mut saving = Saving::open(&file);
        assert!(saving.waited_on().is_some() && !saving.is_on());
        put("chosen = \"balanced\"\nin_use = \"power-saver\"\nsaving = true\n");
        saving.read();
        assert!(saving.is_on());
        put("chosen = \"balanced\"\nsaving = false\n");
        saving.read();
        assert!(!saving.is_on());
        put("no profile\n");
        saving.read();
        assert!(!saving.is_on());
        fs::remove_dir_all(&folder).unwrap();
    }
}
