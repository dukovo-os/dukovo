// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command of the person's own on its way from the desktop to authd(8),
//! which starts it: the folder it starts in and its words, as data that no
//! shell reads.
//!
//! desktopd gives it to the window server, and the window server to
//! sessiond(8), in a memory file sealed against every change
//! ([`Command::seal`]): a message of either link is too short for it. Each
//! reader checks the seals and the bounds again ([`Command::unseal`]), so
//! that a file which ends early, grows, or has its reads wait stops nobody.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;

use sysapi::memory::{self, MemoryFile};

/// The most bytes of a command, its folder and all its words together: what
/// Linux gives one line of a shell script, and far more than a person types.
pub const BYTES_MAX: usize = 32 * 1024;

/// The most words of a command. A longer list is a script's to make.
pub const WORDS_MAX: usize = 256;

/// A command and the folder it starts in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    /// The folder, a whole path, or empty for the person's home.
    pub folder: String,
    /// The program, which is a path or a name to find on the person's
    /// `PATH`, and its arguments.
    pub words: Vec<String>,
}

impl Command {
    /// Checks it: that it names a program, that its folder is a whole path
    /// or none, and that it is within the bounds.
    ///
    /// # Errors
    ///
    /// What is wrong, in words for the person.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.words.first().is_none_or(String::is_empty) {
            return Err("The command names no program.");
        }
        if !self.folder.is_empty() && !self.folder.starts_with('/') {
            return Err("The command's folder is not a whole path.");
        }
        if self.words.len() > WORDS_MAX {
            return Err("The command has too many words.");
        }
        // Each text ends with a NUL on its way.
        let texts = self.words.iter().chain([&self.folder]);
        if texts.clone().map(|text| text.len() + 1).sum::<usize>() > BYTES_MAX {
            return Err("The command is too long.");
        }
        if texts.clone().any(|text| text.contains('\0')) {
            return Err("The command holds a character no program takes.");
        }
        Ok(())
    }

    /// The folder and then the words, each ended by a NUL.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let texts = std::iter::once(&self.folder).chain(&self.words);
        texts.flat_map(|text| text.bytes().chain([0])).collect()
    }

    /// What [`Command::to_bytes`] wrote, checked.
    ///
    /// # Errors
    ///
    /// What is wrong, in words for the person.
    pub fn from_bytes(bytes: &[u8]) -> Result<Command, &'static str> {
        if bytes.len() > BYTES_MAX {
            return Err("The command is too long.");
        }
        let texts = bytes.strip_suffix(&[0]).and_then(|texts| str::from_utf8(texts).ok());
        let mut texts = texts.ok_or("The command is not text.")?.split('\0');
        let folder = texts.next().unwrap_or_default().to_owned();
        let command = Command { folder, words: texts.map(str::to_owned).collect() };
        command.check().map(|()| command)
    }

    /// A sealed memory file that holds it.
    ///
    /// # Errors
    ///
    /// When there is no room for the file.
    pub fn seal(&self) -> io::Result<OwnedFd> {
        let bytes = self.to_bytes();
        let mut file = MemoryFile::new()?;
        file.set_len(bytes.len() as u64)?;
        let (mut mapping, file) = file.seal_and_give(bytes.len())?;
        mapping.bytes_mut()[..bytes.len()].copy_from_slice(&bytes);
        Ok(file)
    }

    /// The command that the sealed memory file `file` holds. Only a sealed
    /// one is read: a read of any other could wait without end.
    ///
    /// # Errors
    ///
    /// What is wrong, in words for the person.
    pub fn unseal(file: impl AsFd) -> Result<Command, &'static str> {
        const WRONG: &str = "The command could not be read.";
        if !memory::is_sealed(file.as_fd()) {
            return Err(WRONG);
        }
        let file = File::from(file.as_fd().try_clone_to_owned().map_err(|_| WRONG)?);
        let length = file.metadata().map_err(|_| WRONG)?.len();
        let length = usize::try_from(length).ok().filter(|length| *length <= BYTES_MAX);
        let mut bytes = vec![0; length.ok_or("The command is too long.")?];
        file.read_exact_at(&mut bytes, 0).map_err(|_| WRONG)?;
        Command::from_bytes(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(folder: &str, words: &[&str]) -> Command {
        Command { folder: folder.into(), words: words.iter().map(|&word| word.into()).collect() }
    }

    #[test]
    fn a_command_reads_as_it_was_sealed() {
        for command in [
            command("", &["network", "show"]),
            command("/users/ana/my scripts", &["./back up.sh", "", "a\nb", "é"]),
        ] {
            assert_eq!(Command::from_bytes(&command.to_bytes()).as_ref(), Ok(&command));
            assert_eq!(Command::unseal(command.seal().unwrap()).as_ref(), Ok(&command));
        }
    }

    #[test]
    fn a_command_within_its_bounds_is_taken_and_one_beyond_them_is_not() {
        let words = |count: usize| command("/", &vec!["a"; count]);
        assert!(words(WORDS_MAX).check().is_ok() && words(WORDS_MAX + 1).check().is_err());
        // The word's NUL and the empty folder's take two bytes.
        let long = |length: usize| command("", &["a".repeat(length).as_str()]);
        assert!(long(BYTES_MAX - 2).check().is_ok() && long(BYTES_MAX - 1).check().is_err());
        assert_eq!(long(BYTES_MAX - 2).to_bytes().len(), BYTES_MAX);
        for wrong in [
            command("", &[]),
            command("", &["", "show"]),
            command("scripts", &["./a"]),
            command("", &["a\0b"]),
            command("/\0", &["a"]),
        ] {
            assert!(wrong.check().is_err(), "{wrong:?}");
        }
        for wrong in [&b""[..], b"/", b"\0", b"\0a", b"\0\xff\0", &vec![b'a'; BYTES_MAX + 1]] {
            assert!(Command::from_bytes(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn only_a_sealed_file_is_read() {
        let (reads, _writes) = std::io::pipe().unwrap();
        assert!(Command::unseal(reads).is_err());
        let file = MemoryFile::new().unwrap().into_fd().unwrap();
        File::from(file.try_clone().unwrap()).write_all_at(b"\0a\0", 0).unwrap();
        assert!(Command::unseal(file).is_err());
    }
}
