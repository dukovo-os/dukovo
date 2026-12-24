// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one file that a worker is given.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

use file_work::inside::Nothing;

/// How much of the file is read to tell what it is.
const START: u64 = 4096;

/// The file, with what its kind is told by.
#[derive(Debug)]
pub struct Given {
    file: File,
    /// How many bytes it has.
    pub length: u64,
    /// Its first ones, 4096 at the most.
    pub start: Vec<u8>,
    /// Its name, without its folders.
    pub name: String,
}

impl Given {
    /// Takes `file`, which is called `name`.
    ///
    /// # Errors
    ///
    /// [`Nothing::Unread`] when it cannot be read.
    pub fn new(file: File, name: String) -> Result<Given, Nothing> {
        let read = |mut file: &File| -> io::Result<(u64, Vec<u8>)> {
            // Others may have the same place in it, and have left it
            // anywhere.
            let length = file.seek(SeekFrom::End(0))?;
            file.rewind()?;
            let mut start = Vec::new();
            file.take(START).read_to_end(&mut start)?;
            Ok((length, start))
        };
        let (length, start) = read(&file).map_err(|_| Nothing::Unread)?;
        Ok(Given { file, length, start, name })
    }

    /// The same once more, for what is read twice.
    ///
    /// # Errors
    ///
    /// [`Nothing::Busy`] when no more files can be open.
    pub fn again(&self) -> Result<Given, Nothing> {
        let file = self.file.try_clone().map_err(|_| Nothing::Busy)?;
        let (length, start, name) = (self.length, self.start.clone(), self.name.clone());
        Ok(Given { file, length, start, name })
    }

    /// The file, to be read from its first byte.
    ///
    /// # Errors
    ///
    /// [`Nothing::Unread`] when it cannot be read.
    pub fn from_the_start(&mut self) -> Result<&mut File, Nothing> {
        self.file.rewind().map_err(|_| Nothing::Unread)?;
        Ok(&mut self.file)
    }

    /// All its bytes.
    ///
    /// # Errors
    ///
    /// [`Nothing::TooLarge`] for more than `most`, [`Nothing::Unread`] when
    /// it cannot be read.
    pub fn whole(&mut self, most: u64) -> Result<Vec<u8>, Nothing> {
        let is_more = Nothing::TooLarge;
        if self.length > most {
            return Err(is_more);
        }
        let mut bytes = Vec::new();
        // The room for all is taken at once, and is little by the check.
        // Whoever writes to the file now may make it longer.
        let room = usize::try_from(self.length).map_err(|_| is_more)?;
        bytes.try_reserve_exact(room + 1).map_err(|_| is_more)?;
        let file = self.from_the_start()?;
        file.take(most + 1).read_to_end(&mut bytes).map_err(|_| Nothing::Unread)?;
        if bytes.len() as u64 > most { Err(is_more) } else { Ok(bytes) }
    }

    /// The first `most` bytes, and whether there are more.
    ///
    /// # Errors
    ///
    /// [`Nothing::Unread`] when it cannot be read.
    pub fn first(&mut self, most: u64) -> Result<(Vec<u8>, bool), Nothing> {
        let mut bytes = Vec::new();
        let file = self.from_the_start()?;
        file.take(most).read_to_end(&mut bytes).map_err(|_| Nothing::Unread)?;
        let more = self.length > bytes.len() as u64;
        Ok((bytes, more))
    }

    /// The ending of its name in small letters, without the dot; empty
    /// without one.
    #[must_use]
    pub fn ending(&self) -> String {
        match self.name.rsplit_once('.') {
            Some((before, ending)) if !before.is_empty() => ending.to_ascii_lowercase(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Seek, Write};

    use file_work::inside::Nothing;
    use sysapi::memory::MemoryFile;

    use super::Given;

    /// A file called `name` that has `bytes`.
    pub(crate) fn given(name: &str, bytes: &[u8]) -> Given {
        let mut file = std::fs::File::from(MemoryFile::new().unwrap().into_fd().unwrap());
        file.write_all(bytes).unwrap();
        file.seek(std::io::SeekFrom::Start(3)).unwrap();
        Given::new(file, name.into()).unwrap()
    }

    #[test]
    fn a_file_is_read_from_its_start_and_only_so_far() {
        let mut file = given("a.TXT", &[b'x'; 5000]);
        assert_eq!((file.length, file.start.len()), (5000, 4096));
        assert_eq!(file.whole(5000).unwrap().len(), 5000);
        assert_eq!(file.whole(4999), Err(Nothing::TooLarge));
        assert_eq!(file.first(10), Ok((vec![b'x'; 10], true)));
        assert!(!file.first(5000).unwrap().1);
    }

    #[test]
    fn a_name_that_begins_with_its_only_dot_has_no_ending() {
        for (name, ending) in [("a.TXT", "txt"), (".bashrc", ""), ("a", ""), ("a.tar.gz", "gz")] {
            assert_eq!(given(name, b"").ending(), ending);
        }
    }
}
