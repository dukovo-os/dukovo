// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The previewed app as it was, for the inspector's line of time: the window
//! of `dukovo preview` shows the copy and starts it, as only it can, and it
//! has the project that a test is written into.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::{fs, io};

use dukui_host::serve::Voice;
use dukui_host::wire::Say;
use dukui_platform::files::write_private;

use crate::Text;
use crate::host::beside::{Beside, News, PlayedFile, test_text};
use crate::recording::Recording;

/// The copies of the app, which the window shows.
pub(super) struct Copies {
    voice: Voice,
    played: PlayedFile,
    /// What the window told of them.
    heard: mpsc::Receiver<News>,
    /// Why the last was not asked for, which is still to be told.
    failed: Option<News>,
}

impl Copies {
    /// Copies of the app whose data is in `data`, of which the window is
    /// asked with `voice` and tells what is `heard`.
    pub(super) fn new(data: &Path, voice: Voice, heard: mpsc::Receiver<News>) -> Copies {
        Copies { voice, played: PlayedFile::of_app(data), heard, failed: None }
    }

    /// The file of the recording a test plays, beside the one the copies do.
    fn test_file(&self) -> PathBuf {
        self.played.path().with_file_name("test.jsonl")
    }

    fn write_test(&self, text: &str) -> io::Result<PathBuf> {
        let file = self.test_file();
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        write_private(&file, text.as_bytes())?;
        Ok(file)
    }
}

impl Beside for Copies {
    fn go(&mut self, recording: &Recording, step: usize) {
        match self.played.write(recording) {
            Ok(()) => {
                let file = self.played.path().to_owned();
                self.voice.say(Say::Past { file, step: step as u64 });
            }
            Err(error) => {
                self.voice.say(Say::PastEnd);
                self.failed = Some(News::not_started(&error.to_string()));
            }
        }
    }

    fn end(&mut self) {
        self.voice.say(Say::PastEnd);
        self.played.remove();
    }

    fn news(&mut self) -> Vec<News> {
        self.failed.take().into_iter().chain(self.heard.try_iter()).collect()
    }

    fn can_make_tests(&self) -> bool {
        true
    }

    fn make_test(&mut self, recording: &Recording, step: usize) -> Result<(), Text> {
        let text = test_text(recording)?;
        let file = self.write_test(&text).map_err(|error| Text::data(&error.to_string()))?;
        self.voice.say(Say::Test { file, step: step as u64 });
        Ok(())
    }
}
