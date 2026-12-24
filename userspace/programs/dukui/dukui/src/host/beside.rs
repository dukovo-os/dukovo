// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What shows the app as it was in a second window, for the inspector's
//! line of time, while the app itself goes on (section 24.4 of the design).
//!
//! An app's `App` cannot be made twice, and one process runs one app, so
//! the copy is another process of the same program: one the app starts by
//! itself (`app/beside.rs`), or one `dukovo preview` starts
//! (`preview/alive.rs`). It plays the recording it is given up to the step
//! and stands still there (`host/past.rs`).

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::recording::Recording;
use crate::stored::store::OWN;
use crate::{Text, log};

/// The recording the copies play, in DukUI's own folder of the app's data.
const PLAYED: &str = "past.jsonl";

/// The largest recording a test is made of, in bytes: it is kept with the
/// app's code.
const LARGEST_TEST: usize = 1024 * 1024;

/// Who shows the app as it was.
pub(crate) trait Beside {
    /// Shows the app of `recording` as it was after the step `step`, in
    /// place of what it shows now, which stays until the new one is there.
    /// Of more than one asked for before the first shows, the last counts.
    fn go(&mut self, recording: &Recording, step: usize);

    /// Shows it no more.
    fn end(&mut self);

    /// What came of it since it was last asked.
    fn news(&mut self) -> Vec<News>;

    /// Whether [`Beside::make_test`] writes the test into the app's project.
    fn can_make_tests(&self) -> bool;

    /// Has a test written that plays `recording`, whose last step is `step`.
    ///
    /// # Errors
    ///
    /// When none is written: what to tell the developer.
    fn make_test(&mut self, recording: &Recording, step: usize) -> Result<(), Text>;
}

/// What came of a second window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum News {
    /// It shows the app as it was, or as near to that as it could be played:
    /// `trouble` says what stood in the way.
    Shown { trouble: Option<Text> },
    /// The person closed it.
    Closed,
    /// It could not be shown, and why.
    Failed(Text),
}

impl News {
    /// It shows, `steps` steps of its recording played: `why` says why no
    /// more were, and `differs` after which step it is known to have gone
    /// another way than the app did.
    pub(crate) fn shown(steps: u64, why: Option<&str>, differs: Option<u64>) -> News {
        let trouble = match (why, differs) {
            (Some(why), _) => Some(message("stopped").arg("step", steps).arg("why", why)),
            (None, Some(step)) => Some(message("differs").arg("step", step)),
            (None, None) => None,
        };
        News::Shown { trouble }
    }

    /// None could be started: `why`.
    pub(crate) fn not_started(why: &str) -> News {
        News::Failed(message("not-started").arg("why", why))
    }
}

/// The message `name` of the second window.
pub(crate) fn message(name: &str) -> Text {
    Text::message(format!("dukui-inspector-beside-{name}"))
}

/// The text of the recording that a test plays: `recording`, if it is not
/// too long to be kept with the app's code.
///
/// # Errors
///
/// When there is none: what to tell the developer.
pub(crate) fn test_text(recording: &Recording) -> Result<String, Text> {
    let text = recording.text().map_err(|error| Text::data(&error.to_string()))?;
    if text.len() > LARGEST_TEST { Err(message("too-long")) } else { Ok(text) }
}

/// The file the copies play, which grows with the app's recording.
pub(crate) struct PlayedFile {
    path: PathBuf,
    /// How many steps the recording has that it holds, if it is there.
    holds: Option<usize>,
}

impl PlayedFile {
    /// One for the app whose data is in `data`.
    pub(crate) fn of_app(data: &Path) -> PlayedFile {
        PlayedFile { path: data.join(OWN).join(PLAYED), holds: None }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Has it hold `recording`. A copy that reads the last one still has the
    /// whole of that.
    pub(crate) fn write(&mut self, recording: &Recording) -> io::Result<()> {
        if self.holds == Some(recording.steps()) {
            return Ok(());
        }
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = self.path.with_extension("new");
        recording.save(&new)?;
        fs::rename(&new, &self.path)?;
        self.holds = Some(recording.steps());
        Ok(())
    }

    /// Takes it away, if it is there.
    pub(crate) fn remove(&mut self) {
        if self.holds.take().is_some()
            && let Err(error) = fs::remove_file(&self.path)
        {
            log::info(format_args!("{} stays: {error}", self.path.display()));
        }
    }
}
