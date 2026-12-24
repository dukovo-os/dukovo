// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files of the desktop's own, read within a bound and written so that a
//! reader finds the old file or the new one, never a part of either.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub(crate) use settings_file::replace;

/// The bytes of the regular file `path`, which has at most `most`.
pub(crate) fn read(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    // A named pipe there is not waited for.
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    read_file(file, most)
}

/// As [`read`], of a file already open.
pub(crate) fn read_file(file: File, most: u64) -> io::Result<Vec<u8>> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it is not a file"));
    }
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::Error::other(format!("it is longer than {most} bytes")));
    }
    Ok(bytes)
}

/// What `parse` makes of the bytes of `path`, or nothing yet if there is no
/// such file. One that does not read is set aside with `.bad` after its name,
/// and the words say why.
pub(crate) fn load<T: Default>(
    path: &Path,
    most: u64,
    parse: impl FnOnce(&[u8]) -> Result<T, String>,
) -> (T, Option<String>) {
    let read = match read(path, most) {
        Ok(bytes) => parse(&bytes),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(why) => Err(why.to_string()),
    };
    match read {
        Ok(read) => (read, None),
        Err(why) => {
            let mut aside = path.as_os_str().to_owned();
            aside.push(".bad");
            let kept = match fs::rename(path, &aside) {
                Ok(()) => format!("kept as {}", Path::new(&aside).display()),
                Err(err) => format!("it cannot be set aside: {err}"),
            };
            (T::default(), Some(format!("{}: {why}; {kept}", path.display())))
        }
    }
}

/// The writes of one file, which threads do in any order: what was made last
/// stays.
#[derive(Debug)]
pub(crate) struct Saves {
    file: PathBuf,
    made: u64,
    /// The number of the write that is in the file.
    last: Arc<Mutex<u64>>,
}

impl Saves {
    /// Those of `file`.
    pub(crate) fn to(file: PathBuf) -> Saves {
        Saves { file, made: 0, last: Arc::default() }
    }

    /// The write of `bytes`.
    pub(crate) fn of(&mut self, bytes: Vec<u8>) -> Save {
        self.made += 1;
        Save { file: self.file.clone(), bytes, number: self.made, last: Arc::clone(&self.last) }
    }
}

/// What a file is to hold.
#[derive(Debug)]
pub struct Save {
    file: PathBuf,
    bytes: Vec<u8>,
    number: u64,
    last: Arc<Mutex<u64>>,
}

impl Save {
    /// Writes it, unless a later one was. It waits for the disk, and is not
    /// for the thread that draws.
    ///
    /// # Errors
    ///
    /// Why it was not written.
    pub fn write(self) -> io::Result<()> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if self.number > *last {
            replace(&self.file, &self.bytes)?;
            *last = self.number;
        }
        Ok(())
    }
}
