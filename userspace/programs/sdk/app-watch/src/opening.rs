// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `dukovo preview` tells the program of its window.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Project;

/// More than an [`Opening`] takes, with every crate of an SDK named in it.
const OPENING_MOST: u64 = 1 << 20;

/// What `dukovo preview` gives the program of its window, as the first line
/// of its input. The input ends when the window is to close.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    /// The app.
    pub project: Project,
    /// The folder with Dukovo's fonts, icons and time zones.
    pub resources: PathBuf,
    /// Where the window keeps what the person chose in it.
    pub data: PathBuf,
    /// The preview to show first, by its name.
    pub preview: Option<String>,
}

impl Opening {
    /// Writes it as a line for the window's program.
    ///
    /// # Errors
    ///
    /// When the path of a file has letters that are no Unicode, or nobody
    /// reads it.
    pub fn write(&self, mut to: impl Write) -> io::Result<()> {
        let mut line = serde_json::to_vec(self)?;
        line.push(b'\n');
        to.write_all(&line)
    }

    /// Reads the line that [`Opening::write`] wrote.
    ///
    /// # Errors
    ///
    /// When it is none, or longer than any is.
    pub fn read(from: impl BufRead) -> io::Result<Opening> {
        let mut line = Vec::new();
        from.take(OPENING_MOST).read_until(b'\n', &mut line)?;
        Ok(serde_json::from_slice(&line)?)
    }
}

#[cfg(test)]
mod tests {
    use app_build::cargo::Package;
    use app_build::kit::{About, Kit};

    use super::*;

    #[test]
    fn the_window_s_program_is_told_all_that_was_written() {
        let about =
            About { sdk: "1.1".into(), rust: "nightly".into(), given: vec![], changed: vec![] };
        let package = Package {
            manifest: "/notes/Cargo.toml".into(),
            name: "notes".into(),
            program: "notes".into(),
            workspace: "/notes".into(),
            target: "/notes/target".into(),
        };
        let project = Project {
            folder: "/notes".into(),
            kit: Kit { folder: "/sdk/rust".into(), about },
            toolchain: "/toolchain".into(),
            wrapper: "/bin/dukovo".into(),
            package,
        };
        let opening = Opening {
            project,
            resources: "/sdk/dev".into(),
            data: "/preview".into(),
            preview: Some("Long titles\nand more".into()),
        };
        let mut line = Vec::new();
        opening.write(&mut line).unwrap();
        assert_eq!(line.iter().filter(|letter| **letter == b'\n').count(), 1);
        line.extend(b"what comes after it");
        assert_eq!(Opening::read(&line[..]).unwrap(), opening);
        assert!(Opening::read(&b"{}\n"[..]).is_err());
    }
}
