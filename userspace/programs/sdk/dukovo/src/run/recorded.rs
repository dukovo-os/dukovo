// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Make a Test of This" in the inspector of an app that is watched: the app
//! has the recording and `dukovo` the project, so the app asks for the test
//! in a line on its standard error (`dukui`'s `app::beside`).

use std::path::Path;

use app_build::{Error, recorded};
use serde::Deserialize;
use serde_json::json;

use crate::say::{Say, Tone};

/// The start of the line that asks for a test. JSON follows.
pub const ASKS: &str = "dukovo-test: ";
/// The longest such line, in bytes. An app sends a recording of 1 MiB at
/// most, whose quotes and line ends take two bytes each in it.
pub const LONGEST: usize = 4 << 20;

/// A test that an app asks for.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asked {
    /// The step it begins after.
    step: u64,
    /// The text of the recording up to there.
    recording: String,
}

impl Asked {
    /// What `line` asks for, if it does.
    #[must_use]
    pub fn read(line: &str) -> Option<Asked> {
        serde_json::from_str(line.strip_prefix(ASKS)?).ok()
    }

    /// Writes the test into the project in `folder`, and says where it is or
    /// why there is none.
    pub fn write(&self, say: Say, folder: &Path) {
        match recorded::write(folder, self.step, &self.recording) {
            Ok(written) => {
                let recorded::Written { name, file, line } = written;
                let file = file.display().to_string();
                let words = format!("the test {name}, whose last line you write: {file}:{line}");
                let fields = [("test", json!(name)), ("file", json!(file)), ("line", json!(line))];
                say.news(Tone::Good, "made", &words, &fields);
            }
            Err(Error { message, hint }) => {
                say.error(&Error { message: format!("no test was made: {message}"), hint });
            }
        }
    }
}
