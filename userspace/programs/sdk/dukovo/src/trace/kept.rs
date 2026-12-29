// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file that a run's trace is kept in.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use app_build::{Context, Result};
use dkv::trace::{HEAD, Part, Place, Writer};
use trace_model::Trace;

use crate::run::frames;

/// Its name in the folder of what `dukovo` keeps of an app. The next run
/// that is traced writes it anew.
pub const FILE: &str = "latest.dktrace";

/// The longest part of an app's name that is in the name of a file.
pub const NAME_MOST: usize = 60;

/// The largest file of a trace: a day of an app that is never still.
const FILE_MOST: u64 = 4 << 30;

/// Keeps the pieces of a trace as they come.
#[derive(Debug)]
pub struct Kept {
    path: PathBuf,
    file: File,
    /// How many bytes of whole pieces stand behind the head, and how many may.
    length: u64,
    most: u64,
    /// Why the last piece could not be written; what comes later is left
    /// out, as a trace with a hole says things that were not so.
    wrong: Option<io::Error>,
}

impl Kept {
    /// The file `path`, with nothing yet. One that is to hold the `data` of
    /// the app's reads and writes is its owner's alone to read.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn begin(path: &Path, data: bool) -> Result<Kept> {
        let writing = || format!("writing {}", path.display());
        let folder = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
        // The window of an earlier trace goes on reading that one's file.
        if let Err(why) = std::fs::remove_file(path)
            && why.kind() != io::ErrorKind::NotFound
        {
            return Err(why).context(writing);
        }
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, if data { 0o600 } else { 0o666 });
        #[cfg(not(unix))]
        let _ = data;
        let mut file = options.open(path).context(writing)?;
        file.write_all(HEAD).context(writing)?;
        Ok(Kept { path: path.to_path_buf(), file, length: 0, most: FILE_MOST, wrong: None })
    }

    /// Takes in the next `piece`, which holds whole parts.
    pub fn put(&mut self, piece: &[u8]) {
        if self.wrong.is_some() {
            return;
        }
        let length = self.length + piece.len() as u64;
        let written = if length > self.most {
            Err(io::Error::other("it is longer than a trace may be"))
        } else {
            self.file.write_all(piece)
        };
        match written {
            Ok(()) => self.length = length,
            Err(why) => self.wrong = Some(why),
        }
    }

    /// Ends the file with the lines of the app's code that its stacks lead
    /// through, by `program`, and gives it with what it says, and with why
    /// the last pieces are not in it, if they are not.
    ///
    /// # Errors
    ///
    /// If it could not be written, or cannot be read.
    pub fn finish(self, program: Option<&Path>) -> Result<(PathBuf, Trace, Option<io::Error>)> {
        let Kept { path, mut file, length, wrong, .. } = self;
        let writing = || format!("writing the trace {}", path.display());
        if wrong.is_some() {
            // A full disk takes the start of a piece, and what stands behind
            // that would be read as the rest of it.
            let whole = HEAD.len() as u64 + length;
            file.set_len(whole)
                .and_then(|()| file.seek(SeekFrom::Start(whole)))
                .context(writing)?;
        }
        let reading = || format!("reading the trace {}", path.display());
        let mut loader =
            trace_model::begin(File::open(&path).context(reading)?).context(reading)?;
        let lines = lines_of(program, &loader.addresses(), loader.last_text()).take();
        match file.write_all(&lines) {
            // Where a piece found no room the lines may find none either, and
            // the trace is good without them.
            Err(why) if wrong.is_none() => return Err(why).context(writing),
            _ => {}
        }
        loader.push(&lines).context(reading)?;
        Ok((path, loader.finish(), wrong))
    }
}

/// The parts that say where in the app's code `addresses` of `program` are,
/// after `last` texts.
fn lines_of(program: Option<&Path>, addresses: &[u64], mut last: u32) -> Writer {
    let mut writer = Writer::default();
    let found = program.map_or_default(|program| frames::each(program, addresses));
    let mut files: HashMap<&str, u32> = HashMap::new();
    // In the order of the addresses, so that a trace is written one way.
    for &address in addresses {
        for place in found.get(&address).into_iter().flatten() {
            let file = *files.entry(&place.file).or_insert_with(|| {
                writer.put(&Part::Text(&place.file));
                last += 1;
                last
            });
            writer.put(&Part::Place(Place { address, file, line: place.line }));
        }
    }
    writer
}

#[cfg(test)]
mod tests {
    use trace_model::sample;

    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn a_trace_that_is_cut_is_read_up_to_there_and_says_why() {
        let folder = Scratch::new("trace-cut");
        let pieces = &sample::bytes()[HEAD.len()..];
        let mut kept = Kept::begin(&folder.0.join(FILE), false).unwrap();
        kept.most = pieces.len() as u64 + 5;
        kept.put(pieces);
        kept.put(pieces);
        let (_, trace, wrong) = kept.finish(None).unwrap();
        assert_eq!(trace.calls_made(), 8214);
        let why = wrong.expect("it says that it was cut").to_string();
        assert_eq!(why, "it is longer than a trace may be");
    }

    #[cfg(unix)]
    #[test]
    fn a_trace_with_what_the_app_read_is_its_owner_s_alone() {
        use std::os::unix::fs::PermissionsExt;

        let folder = Scratch::new("trace-owned");
        let path = folder.0.join(FILE);
        let others_may = |data| {
            Kept::begin(&path, data).unwrap();
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o077 != 0
        };
        assert!(others_may(false), "as any file of the project");
        assert!(!others_may(true));
    }
}
