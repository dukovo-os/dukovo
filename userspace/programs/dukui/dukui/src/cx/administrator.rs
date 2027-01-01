// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The calls that save a file of the system's by an administrator's yes, take
//! that back, and have a text checked by the program that reads it (ADR
//! 1351).

use file_work::write::Hash;
use tokio::sync::oneshot;

use super::{Cx, CxCore};
use crate::Commands;
use crate::component::Component;
use crate::file::service::Open;
use crate::file::{FileCheck, FileMistake, FileRef, NotChecked, NotSaved, SavedAsAdministrator};
use crate::log;
use crate::runtime::administrator::{Asks, Waits};
use crate::task::{Spawning, TaskRecord};

impl<T: Component> Cx<T> {
    /// Has the system ask an administrator to let `bytes` be what `file`
    /// holds, and sends the command `make` builds from what came of it. It is
    /// for a file that the person may read and not change
    /// ([`FileRef::saving`]).
    ///
    /// The question is the system's own: it names the file, the app and how
    /// many lines change, and nothing that the app says. The new file has the
    /// owner, the rights and the access list of the old one. It is written
    /// only if the file still holds what the app read last by this `FileRef`
    /// with [`FileRef::read`]; else the answer is [`NotSaved::Changed`].
    ///
    /// The person alone is asked such a thing: in a chain that a client or a
    /// web page began or set going, nobody is, and the answer is
    /// [`NotSaved::NotAllowed`]. A task that is canceled takes the question
    /// from the screen.
    pub fn save_as_administrator(
        &mut self,
        file: &FileRef,
        bytes: impl Into<Vec<u8>>,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        let was = file.was_read();
        self.core.save_as_administrator(file, was, bytes.into(), make)
    }

    /// Has an administrator asked again, to let the file of `saved` hold what
    /// it did before, if it still holds what was saved. The answer is as that
    /// of [`Cx::save_as_administrator`], and can be taken back in turn. The
    /// app reads the file anew to show what is there.
    pub fn undo_as_administrator(
        &mut self,
        saved: &SavedAsAdministrator,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.undo_as_administrator(saved, make)
    }

    /// Has the program that reads such a file say what is wrong with `bytes`,
    /// before they are saved, and sends the command `make` builds from the
    /// mistakes it found: none when the program can use the text. No file is
    /// touched, and nobody is asked.
    pub fn check_file(
        &mut self,
        check: FileCheck,
        bytes: impl Into<Vec<u8>>,
        make: impl FnOnce(Result<Vec<FileMistake>, NotChecked>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.check_file(check, bytes.into(), make)
    }
}

/// The same, for DukUI's own models as well.
impl CxCore {
    /// [`Cx::save_as_administrator`], for a file that held what has the hash
    /// `was`, if it was read.
    pub(crate) fn save_as_administrator<C: Commands>(
        &mut self,
        file: &FileRef,
        was: Option<Hash>,
        bytes: Vec<u8>,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let file = file.clone();
        self.ask_administrator(move |waits| Asks::Save { file, was, bytes, waits }, make)
    }

    /// [`Cx::undo_as_administrator`].
    pub(crate) fn undo_as_administrator<C: Commands>(
        &mut self,
        saved: &SavedAsAdministrator,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let saved = saved.clone();
        self.ask_administrator(move |waits| Asks::Undo { saved, waits }, make)
    }

    /// [`Cx::check_file`].
    pub(crate) fn check_file<C: Commands>(
        &mut self,
        check: FileCheck,
        bytes: Vec<u8>,
        make: impl FnOnce(Result<Vec<FileMistake>, NotChecked>) -> C + 'static,
    ) -> Spawning<'_, C> {
        self.asks(move |waits| Asks::Check { check, bytes, waits }, NotChecked::Failed, make)
    }

    /// Asks what the person alone is asked, or answers that they are not.
    fn ask_administrator<C: Commands>(
        &mut self,
        ask: impl FnOnce(Waits<SavedAsAdministrator, NotSaved>) -> Asks,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> C + 'static,
    ) -> Spawning<'_, C> {
        if self.chain.leaves_marks() {
            log::info(format_args!(
                "{} asked for an administrator in a chain of {:?}'s; nobody is asked",
                self.what(),
                self.chain.origin()
            ));
            let answer = Err::<SavedAsAdministrator, _>(NotSaved::NotAllowed);
            return self.spawn(TaskRecord::future(move |_| async { answer }, make, false));
        }
        self.asks(ask, NotSaved::Failed, make)
    }

    /// Puts what `ask` makes to docd once the batch is done. `failed` is the
    /// answer if it goes unanswered.
    fn asks<C: Commands, V: Send + 'static, E: Send + 'static>(
        &mut self,
        ask: impl FnOnce(Waits<V, E>) -> Asks,
        failed: E,
        make: impl FnOnce(Result<V, E>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let (tell, told) = oneshot::channel();
        let open = Open::default();
        self.administrator_asks.push(ask(Waits { tell, link: open.link() }));
        let answer = async move {
            // It closes the question if the task is canceled.
            let _open = open;
            told.await.unwrap_or(Err(failed))
        };
        self.spawn(TaskRecord::future(move |_| answer, make, false))
    }
}
