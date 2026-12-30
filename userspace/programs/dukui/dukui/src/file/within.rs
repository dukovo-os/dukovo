// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder that this process's file calls stay within.
//!
//! `dukovo replay` starts an app on a developer's computer from a recording
//! that anyone may have made. The recording names files, and once it was
//! played the app goes on by itself: it saves, and it starts the tasks that
//! had not ended. On Dukovo the app's sandbox says which files it reaches.
//! Elsewhere nothing would keep a recording's app from the developer's own
//! files, so that its calls refuse every path outside of the folders that
//! were made for the run. So do those of a preview that runs alive.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use dukui_platform::files::write_private;

use super::{FileError, FileErrorKind, FileRef};
use crate::log;

/// The folder, once there is one.
static WITHIN: OnceLock<PathBuf> = OnceLock::new();

/// From here on, no call of this process's reads, writes or finds a file
/// that is not in `folder`. That holds for good: another folder given later
/// changes nothing.
#[cfg_attr(
    not(any(test, feature = "preview")),
    expect(dead_code, reason = "only a developer's computer runs an app with no sandbox")
)]
pub(crate) fn keep_within(folder: PathBuf) {
    let folder = WITHIN.get_or_init(|| folder);
    log::info(format_args!(
        "the app's file calls reach nothing outside of {}, which was made for the run",
        folder.display()
    ));
}

/// Refuses `path` if it leads out of the folder that calls stay within.
pub(crate) fn reaches(path: &Path) -> Result<(), FileError> {
    match WITHIN.get() {
        Some(folder) if !is_in(path, folder) => Err(FileError::of(FileErrorKind::Denied)),
        _ => Ok(()),
    }
}

/// Writes `bytes` into `file`, which the developer chose in the inspector: no
/// recording runs that, so that they may name any file of theirs.
///
/// # Errors
///
/// Why it was not written, as a sentence with no period.
pub(crate) fn write_for_developer(file: &FileRef, bytes: &[u8]) -> Result<(), String> {
    let path = file.path();
    if reaches(&path).is_ok() {
        return file.write_blocking(bytes).map_err(|error| error.to_string());
    }
    write_private(&path, bytes).map_err(|error| error.to_string())
}

/// Whether `path` is in `folder` by its names alone. No recording makes a
/// link, so that none in the folder leads out of it.
fn is_in(path: &Path, folder: &Path) -> bool {
    path.starts_with(folder) && !path.components().any(|part| part == Component::ParentDir)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;
    use crate::FileToken;
    use crate::file::rename_to_a_free_name;
    use crate::file::tests::Folder;

    #[test]
    fn a_path_is_in_a_folder_only_when_nothing_in_it_leads_back() {
        let folder = Path::new("/tmp/run");
        assert!(is_in(Path::new("/tmp/run/home/a.txt"), folder));
        for out in ["/tmp/running/a.txt", "/tmp/run/../a.txt", "/etc/passwd", "run/a.txt", ""] {
            assert!(!is_in(Path::new(out), folder), "{out}");
        }
    }

    /// Set for the process that [`no_call_reaches_a_file_outside`] starts,
    /// since what it tries holds for a whole process.
    const APART: &str = "DUKUI_TEST_WITHIN";

    #[test]
    fn no_call_reaches_a_file_outside() {
        if let Some(root) = std::env::var_os(APART) {
            return stay_within(Path::new(&root));
        }
        let folder = Folder::new();
        fs::create_dir(folder.0.join("run")).unwrap();
        fs::write(folder.0.join("run/mine.txt"), "mine").unwrap();
        fs::write(folder.0.join("theirs.txt"), "theirs").unwrap();
        let ran = Command::new(std::env::current_exe().unwrap())
            .args(["file::within::tests::no_call_reaches_a_file_outside", "--exact", "--nocapture"])
            .env(APART, &folder.0)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        assert_eq!(fs::read_to_string(folder.0.join("theirs.txt")).unwrap(), "theirs");
        assert!(!folder.0.join("new.txt").exists());
        assert_eq!(fs::read_to_string(folder.0.join("saved.jsonl")).unwrap(), "saved");
    }

    fn stay_within(root: &Path) {
        let theirs = root.join("theirs.txt");
        let kept = FileRef::chosen(theirs.clone()).keep();
        // The person handed this one over before.
        let held = FileRef::chosen(theirs.clone());
        keep_within(root.join("run"));

        let denied = |error: FileError| assert_eq!(error.kind(), FileErrorKind::Denied);
        for file in [held, FileRef::handed(theirs.clone()), FileRef::at(theirs)] {
            denied(file.read_blocking().unwrap_err());
            denied(file.write_blocking(b"other").unwrap_err());
            denied(file.delete_blocking().unwrap_err());
        }
        assert!(FileRef::handed(root.join("theirs.txt")).handle().is_none());
        denied(FileRef::at(root.join("run/../new.txt")).write_blocking(b"new").unwrap_err());
        denied(FileToken::open_blocking(&kept).unwrap_err());
        for (from, to) in [("theirs.txt", "run/theirs.txt"), ("run/mine.txt", "new.txt")] {
            denied(rename_to_a_free_name(&root.join(from), &root.join(to)).unwrap_err());
        }

        let saved = FileRef::chosen(root.join("saved.jsonl"));
        write_for_developer(&saved, b"saved").unwrap();

        let mine = FileRef::chosen(root.join("run/mine.txt"));
        assert_eq!(mine.read_blocking().unwrap(), b"mine");
        mine.write_blocking(b"changed").unwrap();
        FileRef::at(root.join("run/made.txt")).write_blocking(b"made").unwrap();
    }
}
