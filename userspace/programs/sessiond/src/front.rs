// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who is at the screen, for the services that act for that person: the
//! number of their account and the end of a line in a file of sessiond's
//! live folder, or nothing in it while nobody is there (ADR 1223). It is
//! made whole beside itself and renamed into its place, so that a service
//! that watches the folder, as volumed(8) does to give a stick to the
//! person who plugged it in, reads one or the other.

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::sessions::Number;

/// The file, in sessiond's live folder.
pub const FILE: &str = "/system/live/sessiond/front";

/// The file, and whose session it was last written for.
#[derive(Debug)]
pub struct Front {
    file: PathBuf,
    /// None until it is written the first time, as what an earlier
    /// sessiond wrote may stand there.
    written: Option<Option<Number>>,
}

impl Front {
    /// The file at `file`, not written yet.
    pub fn new(file: &Path) -> Front {
        Front { file: file.to_owned(), written: None }
    }

    /// Whether the file is to be written for the person of `session`, or
    /// for nobody: it was last written for another.
    pub fn is_behind(&self, session: Option<Number>) -> bool {
        self.written != Some(session)
    }

    /// Writes the file for the person of `session`, whose account is
    /// `account`, or for nobody. One that cannot be written is not tried
    /// again until somebody else comes.
    ///
    /// # Errors
    ///
    /// What writing the file and renaming it fail with.
    pub fn write(&mut self, session: Option<Number>, account: Option<u32>) -> io::Result<()> {
        self.written = Some(session);
        let new = self.file.with_extension("new");
        fs::write(&new, account.map_or_default(|account| format!("{account}\n")))?;
        // Every service may read it, whatever mask sessiond runs with.
        fs::set_permissions(&new, Permissions::from_mode(0o644))?;
        fs::rename(&new, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_who_is_there_and_is_written_once_for_each() {
        let folder = std::env::temp_dir().join(format!("sessiond-front-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let file = folder.join("front");
        // What a sessiond that was killed left.
        fs::write(&file, "1001\n").unwrap();
        let mut front = Front::new(&file);
        assert!(front.is_behind(None), "the first is written whoever is there");
        front.write(None, None).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        assert!(!front.is_behind(None));

        assert!(front.is_behind(Some(40)));
        front.write(Some(40), Some(1000)).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "1000\n");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o644);
        assert!(!front.is_behind(Some(40)) && front.is_behind(Some(41)) && front.is_behind(None));
        let names = fs::read_dir(&folder).unwrap().count();
        assert_eq!(names, 1, "the file beside it took its place");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_folder_that_takes_no_file_is_tried_once_for_each_person() {
        let mut front = Front::new(Path::new("/nowhere/at/all/front"));
        assert!(front.write(Some(40), Some(1000)).is_err());
        assert!(!front.is_behind(Some(40)), "the log is not filled");
        assert!(front.is_behind(None));
    }
}
