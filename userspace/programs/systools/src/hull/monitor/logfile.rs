// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `k8s-file` log as a file on disk: [`FileLog`] is what
//! [`super::logs::K8sLog`] writes through. The log is opened for append, so
//! that a restarted monitor of the same container adds to what is there,
//! and a new file replaces it by a rename, so that a reader that has the old
//! one open keeps a whole file (conmon's `reopen_log_files` and
//! `write_k8s_log` do the same).
//!
//! When a log is not written, look at the monitor's own standard error for
//! `failed to flush buffer to log` and `Cannot rotate the log file`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::logs::{LogFile, Restart, rotation_plan};

/// The mode a log is made with, before the umask: conmon's `0666`.
const LOG_MODE: u32 = 0o666;

/// A log file opened for append.
pub struct FileLog {
    path: PathBuf,
    file: File,
}

impl FileLog {
    /// Opens `path` for append, making it when it is not there. The second
    /// value is how much the file holds already, which the size limits count.
    ///
    /// # Errors
    ///
    /// What opening or reading the size of the file fails with.
    pub fn open(path: &Path) -> io::Result<(Self, u64)> {
        let file = open_append(path)?;
        let size = file.metadata()?.len();
        Ok((FileLog { path: path.to_owned(), file }, size))
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(suffix);
        PathBuf::from(name)
    }

    /// Makes an empty file under `name` and puts it in the log's place by a
    /// rename, which no reader sees half done.
    fn replace_with_empty(&self, name: &Path) -> io::Result<()> {
        File::create(name)?;
        fs::rename(name, &self.path)
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new().create(true).append(true).mode(LOG_MODE).open(path)
}

/// A rename of a backup that is not there is no failure: a rotation starts
/// with fewer backups than it keeps.
fn rename_if_there(from: &str, to: &str) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

impl LogFile for FileLog {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)
    }

    fn restart(&mut self, how: Restart) -> io::Result<()> {
        match how {
            // Emptying the file in place needs no room on the disk, which
            // making another beside it does.
            Restart::Truncate => {
                if let Err(error) = self.replace_with_empty(&self.sibling(".tmp")) {
                    return self.file.set_len(0).map_err(|_| error);
                }
            }
            Restart::Rotate { max_files } => {
                let path = self.path.to_string_lossy().into_owned();
                let plan = rotation_plan(&path, max_files);
                // The new file is made first: a rotation that cannot make
                // it must leave the log where it is.
                File::create(&plan.install.0)?;
                for (from, to) in &plan.shifts {
                    rename_if_there(from, to)?;
                }
                fs::rename(&plan.retire.0, &plan.retire.1)?;
                fs::rename(&plan.install.0, &plan.install.1)?;
            }
        }
        self.file = open_append(&self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hull-monitor-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the test folder is made");
        path
    }

    #[test]
    fn a_log_is_opened_for_append_and_its_size_is_what_it_holds() {
        let dir = folder("append");
        let path = dir.join("log");
        fs::write(&path, b"old\n").expect("the log is written");
        let (mut log, size) = FileLog::open(&path).expect("the log opens");
        assert_eq!(size, 4);
        log.append(b"new\n").expect("the log is appended to");
        assert_eq!(fs::read(&path).expect("the log is read"), b"old\nnew\n");
        fs::remove_dir_all(dir).expect("the test folder goes");
    }

    #[test]
    fn a_truncation_leaves_an_empty_log_that_the_next_write_starts() {
        let dir = folder("truncate");
        let path = dir.join("log");
        let (mut log, _) = FileLog::open(&path).expect("the log opens");
        log.append(b"before\n").expect("the log is written");
        log.restart(Restart::Truncate).expect("the log restarts");
        log.append(b"after\n").expect("the new file is written");
        assert_eq!(fs::read(&path).expect("the log is read"), b"after\n");
        assert!(!dir.join("log.tmp").exists());
        fs::remove_dir_all(dir).expect("the test folder goes");
    }

    #[test]
    fn a_truncation_that_cannot_make_a_new_file_empties_the_old_one() {
        let dir = folder("in-place");
        let path = dir.join("log");
        fs::create_dir(dir.join("log.tmp")).expect("a folder in the new file's way");
        let (mut log, _) = FileLog::open(&path).expect("the log opens");
        log.append(b"before\n").expect("the log is written");
        log.restart(Restart::Truncate).expect("the log restarts");
        log.append(b"after\n").expect("the log is written");
        assert_eq!(fs::read(&path).expect("the log is read"), b"after\n");
        fs::remove_dir_all(dir).expect("the test folder goes");
    }

    #[test]
    fn a_rotation_keeps_the_old_log_as_dot_one_and_moves_the_backups_up() {
        let dir = folder("rotate");
        let path = dir.join("log");
        let (mut log, _) = FileLog::open(&path).expect("the log opens");
        for round in ["one\n", "two\n", "three\n"] {
            log.append(round.as_bytes()).expect("the log is written");
            log.restart(Restart::Rotate { max_files: 3 }).expect("the log rotates");
        }
        log.append(b"four\n").expect("the log is written");
        let read = |name: &str| fs::read_to_string(dir.join(name)).expect("the file is read");
        assert_eq!(read("log"), "four\n");
        assert_eq!(read("log.1"), "three\n");
        assert_eq!(read("log.2"), "two\n");
        assert_eq!(read("log.3"), "one\n");
        assert!(!dir.join("log.new").exists());
        fs::remove_dir_all(dir).expect("the test folder goes");
    }
}
