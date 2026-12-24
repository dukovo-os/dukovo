// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `dukovo trace` and the program of its window say to each other: a
//! line of JSON each. `dukovo` writes to the window's input, which ends when
//! the window is to close, and reads its output.

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// A line longer than this is none: it holds a few paths.
const LINE_MOST: u64 = 1 << 20;

/// What the window begins with: the first line `dukovo` writes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    /// The file of the trace.
    pub trace: PathBuf,
    /// The folder of the app's project, with the lines that the trace
    /// names. None for a file that came from elsewhere.
    pub project: Option<PathBuf>,
    /// Whether `dukovo` can trace the app again when the window asks.
    pub again: bool,
    /// The folder with Dukovo's fonts, icons and time zones.
    pub resources: PathBuf,
    /// Where the window keeps what the person chose in it.
    pub data: PathBuf,
}

/// What `dukovo` writes later, each after the window asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The app was traced again, into this file.
    Traced(PathBuf),
    /// It could not be, and why.
    Failed(String),
}

/// What the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asked {
    /// To trace the app again.
    Again,
}

/// Writes `said` as a line to `to`.
///
/// # Errors
///
/// When a path has letters that are no Unicode, or nobody reads it.
pub fn write(said: &impl Serialize, mut to: impl Write) -> io::Result<()> {
    let mut line = serde_json::to_vec(said)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// The next line of `from`; none at its end.
///
/// # Errors
///
/// When it is not what it should be.
pub fn next<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    from.take(LINE_MOST).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&line)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_one_says_the_other_reads_and_an_end_is_none() {
        let opening = Opening {
            trace: "/work/notes/target/dukovo/trace.dktrace".into(),
            project: Some("/work/notes".into()),
            again: true,
            ..Opening::default()
        };
        let mut said = Vec::new();
        write(&opening, &mut said).unwrap();
        write(&Told::Failed("no\nmachine".into()), &mut said).unwrap();
        let mut from = &said[..];
        assert_eq!(next(&mut from).unwrap(), Some(opening));
        assert_eq!(next(&mut from).unwrap(), Some(Told::Failed("no\nmachine".into())));
        assert_eq!(next::<Told>(&mut from).unwrap(), None);
        assert!(next::<Asked>(&mut &b"nonsense\n"[..]).is_err());
    }
}
