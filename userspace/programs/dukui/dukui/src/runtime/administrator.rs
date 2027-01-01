// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app has docd(8) ask an administrator and the programs of the
//! system (ADR 1351), as `cx/administrator.rs` records it: each on a thread
//! of its own, since the person takes their time over a question. In a test
//! each waits for the test's answer.

use std::thread;

use file_work::write::Hash;
use tokio::sync::oneshot;

use super::Runtime;
use crate::file::administrator;
use crate::file::service::OpenLink;
use crate::file::{FileCheck, FileMistake, FileRef, NotChecked, NotSaved, SavedAsAdministrator};
use crate::log;

/// Who waits for an answer.
#[derive(Debug)]
pub(crate) struct Waits<V, E> {
    pub(crate) tell: oneshot::Sender<Result<V, E>>,
    pub(crate) link: OpenLink,
}

/// What is asked.
#[derive(Debug)]
pub(crate) enum Asks {
    /// To let the file hold the bytes, if it holds what the app read, which
    /// has the hash `was`.
    Save {
        file: FileRef,
        was: Option<Hash>,
        bytes: Vec<u8>,
        waits: Waits<SavedAsAdministrator, NotSaved>,
    },
    /// To take a save back.
    Undo { saved: SavedAsAdministrator, waits: Waits<SavedAsAdministrator, NotSaved> },
    /// What is wrong with the bytes.
    Check { check: FileCheck, bytes: Vec<u8>, waits: Waits<Vec<FileMistake>, NotChecked> },
}

impl<V, E> Waits<V, E> {
    /// Answers with what `work` gives. A task that was canceled hears it not.
    fn answer(self, work: impl FnOnce(&OpenLink) -> Result<V, E>) {
        let _ = self.tell.send(work(&self.link));
    }
}

impl Asks {
    /// Whether somebody still waits for the answer.
    #[cfg(feature = "testing")]
    pub(crate) fn is_awaited(&self) -> bool {
        match self {
            Asks::Save { waits, .. } | Asks::Undo { waits, .. } => !waits.tell.is_closed(),
            Asks::Check { waits, .. } => !waits.tell.is_closed(),
        }
    }

    /// Has docd do it, and waits for that.
    fn done(self) {
        match self {
            Asks::Save { file, was, bytes, waits } => {
                waits.answer(|link| file.save_as_administrator(was, &bytes, link));
            }
            Asks::Undo { saved, waits } => waits.answer(|link| saved.undo(link)),
            Asks::Check { check, bytes, waits } => {
                waits.answer(|link| administrator::check(check, &bytes, link));
            }
        }
    }
}

impl Runtime {
    /// How many tasks wait for a test's answer.
    #[cfg(feature = "testing")]
    pub(crate) fn asks_awaited(&self) -> usize {
        self.asks_for_test.iter().flatten().filter(|ask| ask.is_awaited()).count()
    }

    /// Puts what a `run` asked to docd, or keeps it for a test. In a
    /// recording that is played the answers are in the recording.
    pub(super) fn take_administrator_asks(&mut self, asks: Vec<Asks>) {
        if self.plays() {
            return;
        }
        #[cfg(feature = "testing")]
        if let Some(waiting) = &mut self.asks_for_test {
            waiting.extend(asks);
            return;
        }
        for ask in asks {
            let asked = thread::Builder::new().name("dukui-asks".to_owned()).spawn(|| ask.done());
            if let Err(error) = asked {
                // What it had goes with it, so the task hears that it failed.
                log::info(format_args!("no thread to ask the file service by: {error}"));
            }
        }
    }
}
