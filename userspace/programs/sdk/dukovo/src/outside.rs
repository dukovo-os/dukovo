// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files that hold what somebody else wrote, such as those of an app's
//! folder: each is read up to a size its reader names, so that no file makes
//! `dukovo` take all memory, and each that `dukovo` writes over is replaced
//! whole.

use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result, beside};

/// The text of `path`, of at most `most` bytes.
///
/// # Errors
///
/// If it cannot be read, is not UTF-8, or is larger.
pub fn read(path: &Path, most: u64) -> Result<String> {
    let context = || format!("reading {}", path.display());
    let file = std::fs::File::open(path).context(context)?;
    let mut text = String::new();
    // One byte more than is allowed tells a larger file from one that fits.
    file.take(most + 1).read_to_string(&mut text).context(context)?;
    if text.len() as u64 > most {
        return Err(Error::new(format!("{} is larger than {most} bytes", path.display())));
    }
    Ok(text)
}

/// The bytes of `path`, at most `most` of them.
///
/// # Errors
///
/// If it cannot be read, or is larger.
pub fn read_bytes(path: &Path, most: u64) -> Result<Vec<u8>> {
    let context = || format!("reading {}", path.display());
    let file = std::fs::File::open(path).context(context)?;
    let mut bytes = Vec::new();
    // One byte more than is allowed tells a larger file from one that fits.
    file.take(most + 1).read_to_end(&mut bytes).context(context)?;
    if bytes.len() as u64 > most {
        return Err(Error::new(format!("{} is larger than {most} bytes", path.display())));
    }
    Ok(bytes)
}

/// The text of `path` as [`read`] gives it, or none if there is no such
/// file.
///
/// # Errors
///
/// As [`read`], for a file that is there.
pub fn read_if_there(path: &Path, most: u64) -> Result<Option<String>> {
    match std::fs::metadata(path) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // What else is wrong with it, reading says.
        _ => read(path, most).map(Some),
    }
}

/// Writes `bytes` to the file `path` by writing beside it and moving the
/// new file into its place, so that whoever reads it finds the old text or
/// the new one, and never a part. One that is there keeps its permissions. A
/// link gives way to the file, and what it leads to stays as it is.
///
/// # Errors
///
/// If it cannot be written.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let beside = beside(path);
    let there = std::fs::symlink_metadata(path).ok().filter(std::fs::Metadata::is_file);
    let write = || {
        let mut file = std::fs::File::create(&beside)?;
        if let Some(there) = &there {
            // Before the first byte, which may be nobody else's to read.
            file.set_permissions(there.permissions())?;
        }
        file.write_all(bytes)?;
        drop(file);
        std::fs::rename(&beside, path)
    };
    write().map_err(|why| {
        // What cannot be removed stays, under a name that says what it is.
        let _ = std::fs::remove_file(&beside);
        Error::new(format!("writing {}: {why}", path.display()))
    })
}

/// The folder of the Cargo workspace that `folder` belongs to: the nearest
/// at or above it whose `Cargo.toml` has a `[workspace]` table.
#[must_use]
pub fn workspace_of(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|folder| {
            read(&folder.join("Cargo.toml"), CARGO_TOML_MOST)
                .ok()
                .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
                .is_some_and(|document| document.contains_key("workspace"))
        })
        .map(Path::to_path_buf)
}

/// Far more than a file of code written by a person holds.
pub const SOURCE_MOST: u64 = 1 << 20;

/// Far more than a `Cargo.toml` written by a person holds.
pub const CARGO_TOML_MOST: u64 = 1 << 20;

/// Bytes split into lines, however they come in pieces. A line that reaches
/// `most` bytes is handed on there, so no stream makes this grow.
#[derive(Debug)]
pub struct Lines {
    held: Vec<u8>,
    most: usize,
    /// The start of the lines that may be longer, and how long.
    long: Option<(&'static str, usize)>,
}

impl Lines {
    /// Lines of at most `most` bytes.
    #[must_use]
    pub fn new(most: usize) -> Lines {
        Lines { held: Vec::new(), most, long: None }
    }

    /// Lines that begin with `start`, which is shorter than any may be, are
    /// handed on at `most` bytes.
    #[must_use]
    pub fn longer(self, start: &'static str, most: usize) -> Lines {
        Lines { long: Some((start, most)), ..self }
    }

    /// Whether the line that is held may have `more` bytes.
    fn has_room(&self, more: usize) -> bool {
        let is_long = |start: &str| self.held.starts_with(start.as_bytes());
        let long = self.long.filter(|(start, _)| is_long(start));
        self.held.len() + more <= long.map_or(self.most, |(_, most)| most)
    }

    /// Takes in `bytes` and hands each line they end to `line`, without the
    /// end of line.
    pub fn push(&mut self, bytes: &[u8], mut line: impl FnMut(&str)) {
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            let (mut piece, ends) = match piece.strip_suffix(b"\n") {
                Some(piece) => (piece, true),
                None => (piece, false),
            };
            while !self.has_room(piece.len()) {
                let fits = self.most.saturating_sub(self.held.len());
                let (fits, rest) = piece.split_at(fits);
                self.held.extend_from_slice(fits);
                piece = rest;
                // With its start there, it may be one that is longer.
                if !self.has_room(piece.len()) {
                    self.hand_on(&mut line);
                }
            }
            self.held.extend_from_slice(piece);
            if ends {
                self.hand_on(&mut line);
            }
        }
    }

    /// Hands on a line that has no end.
    pub fn finish(&mut self, mut line: impl FnMut(&str)) {
        if !self.held.is_empty() {
            self.hand_on(&mut line);
        }
    }

    fn hand_on(&mut self, line: &mut impl FnMut(&str)) {
        let text = String::from_utf8_lossy(&self.held);
        line(text.strip_suffix('\r').unwrap_or(&text));
        self.held.clear();
    }
}

/// The program `name` of Windows itself, by its whole path, so that one of
/// the same name in the folder at hand is not started.
#[cfg(windows)]
pub fn system_program(name: &str) -> PathBuf {
    let system = std::env::var_os("SystemRoot").filter(|folder| Path::new(folder).is_absolute());
    let system = system.map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    system.join("System32").join(name)
}

/// The most bytes of a line of a program that is run here: longer than any
/// that a person reads.
pub const LINE_MOST: usize = 4096;

/// Hands each line of `out`, which is cut after [`LINE_MOST`] bytes, to
/// `line`.
///
/// # Errors
///
/// If `out` cannot be read.
pub fn each_line(mut out: impl Read, mut line: impl FnMut(&str)) -> std::io::Result<()> {
    let mut lines = Lines::new(LINE_MOST);
    let mut chunk = [0; 4096];
    loop {
        let count = out.read(&mut chunk)?;
        if count == 0 {
            lines.finish(&mut line);
            return Ok(());
        }
        lines.push(&chunk[..count], &mut line);
    }
}

/// What stands for the lines that [`add_line`] leaves out.
pub const LEFT_OUT: &str = "[the middle is left out]\n";

/// Adds `line` to `text`, of which `kept` bytes of the start and as many of
/// the end stay, in whole lines, however much is added. A longer line than
/// half of that is cut.
pub fn add_line(text: &mut String, line: &str, kept: usize) {
    text.push_str(&line[..line.floor_char_boundary(kept / 2)]);
    text.push('\n');
    if text.len() <= 2 * kept {
        return;
    }
    let from = text.find(LEFT_OUT).unwrap_or_else(|| {
        let start = &text[..text.floor_char_boundary(kept)];
        let from = start.rfind('\n').map_or(0, |end| end + 1);
        text.insert_str(from, LEFT_OUT);
        from
    });
    let from = from + LEFT_OUT.len();
    let over = text.floor_char_boundary(text.len() - kept).max(from);
    // Whole lines go.
    let to = text[over..].find('\n').map_or(text.len(), |end| over + end + 1);
    text.drain(from..to);
}

/// A folder of a test's own, gone when the test ends.
#[cfg(test)]
pub struct Scratch(pub PathBuf);

#[cfg(test)]
impl Scratch {
    /// An empty folder; `name` is one test's alone.
    pub fn new(name: &str) -> Scratch {
        let folder =
            std::env::temp_dir().join(format!("dukovo-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Scratch(folder)
    }

    /// Writes `text` to `path` below the folder.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// What is in `path` below the folder.
    pub fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap()
    }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_begin_as_long_ones_do_are_cut_later() {
        let long = format!("go: {}", "a".repeat(16));
        let text = format!("{long}\nno: {}\n{long}bcdefgh\nend\n", "b".repeat(8));
        for size in [1, 3, 7, text.len()] {
            let mut lines = Lines::new(8).longer("go: ", 20);
            let mut found = Vec::new();
            for piece in text.as_bytes().chunks(size) {
                lines.push(piece, |line| found.push(line.to_string()));
            }
            assert_eq!(found[..3], [&long, "no: bbbb", "bbbb"], "in pieces of {size}");
            assert_eq!(found[3..].concat(), format!("{long}bcdefghend"), "in pieces of {size}");
            assert!(found[3..].iter().all(|line| line.len() <= 20), "{found:?}");
        }
    }

    #[test]
    fn lines_come_whole_however_the_bytes_are_cut_and_a_long_one_is_cut() {
        let mut lines = Lines::new(8);
        let mut said = Vec::new();
        for piece in ["ab", "c\r\nde\n\nlonger tha", "n eight\nend"] {
            lines.push(piece.as_bytes(), |line| said.push(line.to_string()));
        }
        lines.finish(|line| said.push(line.to_string()));
        assert_eq!(said, ["abc", "de", "", "longer t", "han eigh", "t", "end"]);
    }

    #[test]
    fn a_file_larger_than_its_reader_takes_is_refused() {
        let folder = Scratch::new("outside");
        folder.write("a", "12345");
        assert_eq!(read(&folder.0.join("a"), 5).unwrap(), "12345");
        let why = read(&folder.0.join("a"), 4).unwrap_err();
        assert!(why.message.ends_with("is larger than 4 bytes"), "{why}");
    }

    #[test]
    fn a_file_is_replaced_whole_and_one_that_is_not_there_is_none() {
        let folder = Scratch::new("outside-replace");
        let path = folder.0.join("a");
        assert_eq!(read_if_there(&path, 5).unwrap(), None);
        replace(&path, b"one").unwrap();
        replace(&path, b"two").unwrap();
        assert_eq!(read_if_there(&path, 5).unwrap().as_deref(), Some("two"));
        assert!(read_if_there(&path, 2).is_err());
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1, "nothing stays beside it");
        assert!(replace(&folder.0.join("none/a"), b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_replaced_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Scratch::new("outside-mode");
        folder.write("bundle.toml", "one");
        let path = folder.0.join("bundle.toml");
        for mode in [0o600, 0o664] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            replace(&path, b"two").unwrap();
            let kept = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!((kept & 0o777, &*folder.text("bundle.toml")), (mode, "two"));
        }
    }

    #[test]
    fn a_workspace_is_the_nearest_folder_that_says_it_is_one() {
        let folder = Scratch::new("workspace");
        folder.write("Cargo.toml", "[workspace]\nmembers = [\"app\"]\n");
        folder.write("app/Cargo.toml", "[package]\nname = \"app\"\n");
        assert_eq!(workspace_of(&folder.0.join("app")), Some(folder.0.clone()));
    }
}
