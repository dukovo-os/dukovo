// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's files (section 23.2): a folder of the test's own, what it
//! holds, and changes made to it as another program makes them. Every
//! file's modified time is the test clock's.

use std::cell::Cell;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::TestApp;
use crate::{DateTime, FileRef};

/// Makes a file handed to the app as the person hands one over, by choosing
/// or opening it.
#[must_use]
pub fn file_ref(path: impl Into<PathBuf>) -> FileRef {
    FileRef::chosen(path.into())
}

/// The folder on the disk, removed with the last of what names it.
#[derive(Debug)]
struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        // Leftovers in the temporary folder harm nothing.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Holds a folder of the test's own ([`TestApp::test_folder`]), removed when
/// the test ends.
#[derive(Debug)]
pub struct TestFolder {
    root: Rc<Root>,
    clock: Rc<Cell<DateTime>>,
}

impl TestFolder {
    pub(super) fn new(clock: Rc<Cell<DateTime>>) -> TestFolder {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let path = loop {
            let number = MADE.fetch_add(1, Ordering::Relaxed);
            let name = format!("dukui-test-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            // A name left by an earlier process of this number is passed by.
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("no folder for the test's files: {error}"),
            }
        };
        TestFolder { root: Rc::new(Root(path)), clock }
    }

    /// Where the folder is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.root.0
    }

    /// Makes the file `path` in the folder, holding `bytes`, and any folder
    /// on the way to it that is not there.
    ///
    /// # Panics
    ///
    /// When the file cannot be made.
    pub fn file(&self, path: &str, bytes: impl AsRef<[u8]>) -> TestFile {
        let file = self.entry(path);
        if let Some(folder) = file.path.parent() {
            fs::create_dir_all(folder).expect("the folders on the way to a test's file");
        }
        file.write(bytes);
        file
    }

    /// Makes the empty folder `name`.
    ///
    /// # Panics
    ///
    /// When the folder cannot be made.
    pub fn folder(&self, name: &str) -> TestFile {
        let folder = self.entry(name);
        fs::create_dir_all(&folder.path).expect("a test's folder");
        folder.stamp();
        folder
    }

    fn entry(&self, path: &str) -> TestFile {
        TestFile {
            path: self.path().join(path),
            root: Rc::clone(&self.root),
            clock: Rc::clone(&self.clock),
        }
    }
}

/// Names a file or folder of a [`TestFolder`], which a test changes as
/// another program would.
#[derive(Debug)]
pub struct TestFile {
    path: PathBuf,
    root: Rc<Root>,
    clock: Rc<Cell<DateTime>>,
}

impl TestFile {
    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What the file holds.
    ///
    /// # Panics
    ///
    /// When the file cannot be read.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        fs::read(&self.path).expect("a test's file is read")
    }

    /// Writes `bytes` over what the file holds, in place.
    ///
    /// # Panics
    ///
    /// When the file cannot be written.
    pub fn write(&self, bytes: impl AsRef<[u8]>) {
        fs::write(&self.path, bytes).expect("a test's file is written");
        self.stamp();
    }

    /// Gives it the name `name` in its folder.
    ///
    /// # Panics
    ///
    /// When it cannot be renamed.
    pub fn rename(&mut self, name: &str) {
        let renamed = self.path.with_file_name(name);
        fs::rename(&self.path, &renamed).expect("a test's file is renamed");
        self.path = renamed;
        self.stamp_folders();
    }

    /// Removes it, with whatever a folder holds.
    ///
    /// # Panics
    ///
    /// When it cannot be removed.
    pub fn remove(&self) {
        let removed = if self.path.is_dir() {
            fs::remove_dir_all(&self.path)
        } else {
            fs::remove_file(&self.path)
        };
        removed.expect("a test's file is removed");
        self.stamp_folders();
    }

    /// Gives it the test clock's time, and the folders around it.
    fn stamp(&self) {
        self.stamp_at(&self.path);
        self.stamp_folders();
    }

    /// Gives the folders around it the test clock's time, as a change in
    /// them gives them the system's.
    fn stamp_folders(&self) {
        let root = &self.root.0;
        for folder in self.path.ancestors().skip(1).take_while(|at| at.starts_with(root)) {
            self.stamp_at(folder);
        }
    }

    fn stamp_at(&self, path: &Path) {
        let opened = open_to_stamp(path).expect("a test's file opens");
        opened.set_modified(self.clock.get().to_system()).expect("a test's file takes a time");
    }
}

/// Opens the file or folder at `path` to give it a time, for which Windows
/// wants the right to be named, and a flag before it opens a folder.
fn open_to_stamp(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options.access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(path)
}

impl TestApp {
    /// A folder of the test's own, whose files take their times from the
    /// test's clock.
    #[must_use]
    pub fn test_folder(&self) -> TestFolder {
        TestFolder::new(Rc::clone(&self.clock))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{App, FileErrorKind};

    #[test]
    fn a_tests_files_take_the_test_clocks_time_and_go_with_the_test() {
        let mut app = TestApp::new(App::new("org.example.files"));
        let folder = app.test_folder();
        let first = folder.file("Trip/a.jpg", b"a");
        let empty = folder.folder("Empty");
        app.advance(Duration::from_secs(90));
        let mut second = folder.file("b.jpg", b"bb");
        assert!(empty.path().is_dir());
        let modified = |path: &Path| file_ref(path).metadata_blocking().unwrap().modified();
        assert_eq!(modified(empty.path()), modified(first.path()), "folders take it too");
        assert_eq!(modified(folder.path()), modified(&folder.path().join("b.jpg")));
        let (early, late) = (modified(first.path()).unwrap(), modified(second.path()).unwrap());
        assert_eq!(late.since(early), Duration::from_secs(90));
        first.write(b"again");
        assert_eq!(first.bytes(), b"again");
        assert_eq!(modified(first.path()), Some(late));

        let file = file_ref(second.path());
        second.rename("c.jpg");
        assert_eq!(file.read_blocking().unwrap(), b"bb");
        assert_eq!(file.name(), "c.jpg");
        second.remove();
        assert_eq!(
            file_ref(second.path()).read_blocking().unwrap_err().kind(),
            FileErrorKind::Denied
        );

        let root = folder.path().to_path_buf();
        drop((folder, first, second, empty));
        assert!(!root.exists());
    }
}
