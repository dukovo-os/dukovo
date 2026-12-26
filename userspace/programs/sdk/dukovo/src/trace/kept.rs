// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file that a run's trace is kept in.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufWriter, Write as _};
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
    file: BufWriter<File>,
    /// How many bytes there are.
    length: u64,
    /// Why the last piece could not be written; what comes later is left
    /// out, as a trace with a hole says things that were not so.
    wrong: Option<io::Error>,
}

impl Kept {
    /// The file `path`, with nothing yet.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn begin(path: &Path) -> Result<Kept> {
        let writing = || format!("writing {}", path.display());
        let folder = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
        // The window of an earlier trace goes on reading that one's file.
        if let Err(why) = std::fs::remove_file(path)
            && why.kind() != io::ErrorKind::NotFound
        {
            return Err(why).context(writing);
        }
        let mut file = BufWriter::new(File::create(path).context(writing)?);
        file.write_all(HEAD).context(writing)?;
        Ok(Kept { path: path.to_path_buf(), file, length: 0, wrong: None })
    }

    /// Takes in the next `piece`, which holds whole parts.
    pub fn put(&mut self, piece: &[u8]) {
        if self.wrong.is_some() {
            return;
        }
        self.length += piece.len() as u64;
        let written = if self.length > FILE_MOST {
            Err(io::Error::other("it is longer than a trace may be"))
        } else {
            self.file.write_all(piece)
        };
        self.wrong = written.err();
    }

    /// Ends the file with the lines of the app's code that its stacks lead
    /// through, by `program`, and gives it with what it says.
    ///
    /// # Errors
    ///
    /// If it could not be written, or cannot be read.
    pub fn finish(self, program: Option<&Path>) -> Result<(PathBuf, Trace)> {
        let Kept { path, mut file, wrong, .. } = self;
        let writing = || format!("writing the trace {}", path.display());
        file.flush().map_err(|err| wrong.unwrap_or(err)).context(writing)?;
        let reading = || format!("reading the trace {}", path.display());
        let mut loader =
            trace_model::begin(File::open(&path).context(reading)?).context(reading)?;
        let lines = lines_of(program, &loader.addresses(), loader.last_text()).take();
        file.write_all(&lines).and_then(|()| file.flush()).context(writing)?;
        loader.push(&lines).context(reading)?;
        Ok((path, loader.finish()))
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
