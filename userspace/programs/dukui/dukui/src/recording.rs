// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What entered an app while it ran, written down so that the same app can
//! be brought to the same state again (section 24.4 of the design).
//!
//! Every change an app makes goes through `run`, and what comes from outside
//! reaches `run` as a command or through `cx`. A [`Recording`] holds what
//! came: what the person did, what tasks and timers brought, the time and
//! what the system said of itself. Played, the app runs the same commands
//! again and ends in the same state, with nothing done outside of it: no
//! task starts, no file is written and nothing is sent.
//!
//! An app keeps one in a debug build, for the inspector's line of time and
//! for its next build ([`crate::app`]), and each
//! [`TestApp`](crate::testing::TestApp) keeps its own.
//!
//! A recording holds what the person typed and opened. It is written
//! nowhere but where the developer says, and a
//! [`Secret`](crate::Secret) is kept as an empty one.

pub(crate) mod around;
pub(crate) mod batch;
#[doc(hidden)]
pub mod kept;
mod names;
pub(crate) mod past;
pub(crate) mod play;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::Arc;

use batch::{Batch, FORMAT, Head};
use dukui_platform::files::write_private;
pub(crate) use names::is_own_window;
pub use play::Played;
use serde::{Deserialize, Serialize};

use crate::DateTime;
use crate::keep::Place;

/// Whether this build of DukUI keeps what enters an app: a debug build does,
/// and one for tests. An app's commands can be written down and read back in
/// its debug builds alone (`dukui-macros`), so in a release build a past would
/// be of no use. Each way to one asks here first, and the compiler leaves out
/// of the program what is then never reached.
pub(crate) const KEPT: bool = cfg!(any(debug_assertions, test, feature = "testing"));

/// The largest file read as a recording: twice what one holds.
const LARGEST: u64 = 128 << 20;

/// The ID of the app that `TestApp::showing` makes around a component, as a
/// test or a preview of one does.
pub(crate) const COMPONENT_ID: &str = "org.dukovo.test";

/// Holds what entered an app while it ran, by which the app is brought to
/// the same state again.
///
/// A test takes the one of its app with `TestApp::recording`, reads one
/// that was saved with [`Recording::read`], and plays it with
/// `TestApp::replay`.
#[derive(Clone)]
pub struct Recording {
    head: Arc<Head>,
    /// The batches, each a line of the file.
    batches: Vec<Arc<str>>,
    steps: usize,
    /// What its windows showed as it was made, the last line of the file.
    left: Left,
}

/// How far each open window was scrolled, its selections and its focus:
/// no command says those, and an app that is played goes on with them.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Left {
    /// Each window by which it was to open.
    #[serde(rename = "left")]
    pub(crate) windows: BTreeMap<usize, Place>,
    /// The app went on after the last batch, which was all there was room
    /// for.
    #[serde(default, skip_serializing_if = "batch::is_false")]
    pub(crate) more: bool,
}

impl Left {
    /// What `line` of a file says, if it says this and not a batch.
    fn read(line: &str) -> Option<Left> {
        line.starts_with("{\"left\":").then(|| serde_json::from_str(line).ok()).flatten()
    }
}

impl Recording {
    /// Reads the recording at `path`.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or is no recording that this version
    /// knows.
    pub fn read(path: impl AsRef<Path>) -> io::Result<Recording> {
        let mut text = String::new();
        fs::File::open(path)?.take(LARGEST + 1).read_to_string(&mut text)?;
        if text.len() as u64 > LARGEST {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Recording::parse(&text).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))
    }

    /// The recording at `path`, if it can be read and the app `id` plays it,
    /// or else why not, as a sentence for the developer with no period.
    pub(crate) fn of_app(id: &str, path: &Path) -> Result<Recording, String> {
        let recording = Recording::read(path).map_err(|error| error.to_string())?;
        if !recording.is_for(id) {
            return Err(format!("it is a recording of {}", recording.app()));
        }
        Ok(recording)
    }

    /// Whether the app `id` plays it: the recording is its own, or either of
    /// them is a component by itself ([`COMPONENT_ID`]), which has no app to
    /// name. Whether its steps fit is seen as they are played.
    pub(crate) fn is_for(&self, id: &str) -> bool {
        self.app() == id || self.is_of_component() || id == COMPONENT_ID
    }

    /// Whether it is of a component that a test or a preview showed by
    /// itself.
    pub(crate) fn is_of_component(&self) -> bool {
        self.app() == COMPONENT_ID
    }

    pub(crate) fn parse(text: &str) -> Result<Recording, String> {
        let mut lines = text.lines();
        let head: Head = serde_json::from_str(lines.next().unwrap_or_default())
            .map_err(|_| "the file is no recording".to_owned())?;
        if head.format != FORMAT {
            return Err(format!(
                "the recording is of version {}, and this DukUI reads version {FORMAT}",
                head.format
            ));
        }
        let mut batches: Vec<Arc<str>> = Vec::new();
        let (mut steps, mut left) = (0, Left::default());
        for (index, line) in lines.enumerate() {
            if let Some(windows) = Left::read(line) {
                left = windows;
                continue;
            }
            let batch: Batch = serde_json::from_str(line)
                .map_err(|why| format!("line {} of the recording is damaged: {why}", index + 2))?;
            steps += batch.steps as usize;
            batches.push(line.into());
        }
        Ok(Recording { head: Arc::new(head), batches, steps, left })
    }

    /// Writes the recording to `path`, as text: a JSON object to a line. Its
    /// owner alone may read the file, which is never seen half written.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        write_private(path.as_ref(), self.text()?.as_bytes())
    }

    /// The text of the recording's file.
    pub(crate) fn text(&self) -> io::Result<String> {
        let mut text = serde_json::to_string(&*self.head)?;
        for line in &self.batches {
            text.push('\n');
            text.push_str(line);
        }
        if self.left.more || !self.left.windows.is_empty() {
            text.push('\n');
            text.push_str(&serde_json::to_string(&self.left)?);
        }
        text.push('\n');
        Ok(text)
    }

    /// The recording up to the step `step`, and what came at one moment with
    /// it. What the windows showed is left out: that was at the end.
    pub(crate) fn up_to(&self, step: usize) -> Recording {
        let (mut steps, mut batches) = (0, Vec::new());
        for (batch, line) in self.batches() {
            // What runs nothing after the step is of the step after it.
            if steps >= step {
                break;
            }
            steps += batch.steps as usize;
            batches.push(Arc::clone(line));
        }
        Recording { head: Arc::clone(&self.head), batches, steps, left: Left::default() }
    }

    /// How many commands the app ran.
    #[must_use]
    pub fn steps(&self) -> usize {
        self.steps
    }

    /// The ID of the app it is of.
    #[must_use]
    pub fn app(&self) -> &str {
        &self.head.app
    }

    /// The time it ends.
    pub(crate) fn last_at(&self) -> DateTime {
        let last = self.batches.last().and_then(|line| serde_json::from_str::<Batch>(line).ok());
        last.map_or(self.head.at, |batch| batch.at)
    }

    /// What the window that was the `nth` to open showed as the recording
    /// was made.
    pub(crate) fn left(&self, nth: usize) -> Option<&Place> {
        self.left.windows.get(&nth)
    }

    /// Whether the app did more than the recording has.
    pub(crate) fn has_more(&self) -> bool {
        self.left.more
    }

    pub(crate) fn head(&self) -> &Arc<Head> {
        &self.head
    }

    /// Its batches, in order, each with its line of the file. One of a
    /// recording made in this process or read by [`Recording::read`] is
    /// always a whole one.
    pub(crate) fn batches(&self) -> impl Iterator<Item = (Batch, &Arc<str>)> {
        self.batches.iter().filter_map(|line| Some((serde_json::from_str(line).ok()?, line)))
    }
}

impl std::fmt::Debug for Recording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recording")
            .field("app", &self.head.app)
            .field("steps", &self.steps)
            .finish_non_exhaustive()
    }
}
