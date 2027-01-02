// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The calls that open DukUI's choosers (section 20.6 of the design), and
//! the one by which a chooser hands back what the person chose.

use std::path::PathBuf;
use std::sync::Arc;

use super::{Cx, CxCore, ModelCx, UiCall};
use crate::chain::DialogKind;
use crate::chooser::{FileRequest, FolderRequest, OpenAnswer, SaveAs};
use crate::component::Component;
use crate::file::{FileKind, FileRef};
use crate::runtime::{Ask, By, Mode};
use crate::{Commands, Model, log};

impl<T: Component> Cx<T> {
    /// Opens a chooser of files to open over this component's window, once
    /// the batch is done, and sends the command `make` builds from what the
    /// person picked: `make(Some(file))`, or `make(Some(files))` after
    /// `.multiple()`, and `make(None)` when the person cancels.
    ///
    /// The chooser is the person's own: in a chain begun by a client or a
    /// web page it never opens and `make(None)` runs at once, and so it
    /// does while the window has a chooser open. Its answer begins a new
    /// chain of the person's when their own command asked, and otherwise
    /// goes on in the chain that asked.
    pub fn choose_file<A: OpenAnswer + 'static>(
        &mut self,
        request: FileRequest<A>,
        make: impl FnOnce(Option<A::Answer>) -> T::Command + 'static,
    ) {
        let mode = Mode::Open { many: A::MANY };
        let FileRequest { title, kinds, name, beside, .. } = request;
        let ask = Ask::new(mode, title, kinds, name).beside(beside);
        self.choose(ask, move |files| make(A::answer(files)));
    }

    /// Opens a chooser of a name and a place to save, as
    /// [`Cx::choose_file`] does. The file the answer names is made by the
    /// app's own write, and a file that is there is replaced only after the
    /// person says so.
    pub fn save_file(
        &mut self,
        request: FileRequest<SaveAs>,
        make: impl FnOnce(Option<FileRef>) -> T::Command + 'static,
    ) {
        let FileRequest { title, kinds, name, beside, .. } = request;
        let ask = Ask::new(Mode::Save, title, kinds, name).beside(beside);
        self.choose(ask, move |files| make(files.into_iter().next()));
    }

    /// Opens a chooser of a folder, as [`Cx::choose_file`] does. The answer
    /// is the right to the folder and everything in it, or to read it after
    /// `.read_only()`.
    pub fn choose_folder(
        &mut self,
        request: FolderRequest,
        make: impl FnOnce(Option<FileRef>) -> T::Command + 'static,
    ) {
        let ask = Ask::new(Mode::Folder, request.title, Vec::new(), String::new());
        let ask = if request.reads { ask.only_reads() } else { ask };
        let ask = if request.in_place { ask.in_place() } else { ask };
        self.choose(ask, move |files| make(files.into_iter().next()));
    }

    fn choose(&mut self, ask: Ask, make: impl FnOnce(Vec<FileRef>) -> T::Command + 'static) {
        if let Some(answer) = self.core.choose(ask, make) {
            self.run_next(answer);
        }
    }

    /// Closes the chooser this component is and answers with `files`, an
    /// empty list for a cancel, keeping `folder` for the next chooser.
    pub(crate) fn chooser_done(&mut self, files: Vec<FileRef>, folder: Option<PathBuf>) {
        self.core.ui.push(UiCall::Chosen(files, folder));
    }
}

/// The kind of dialog a chooser of `mode` is, as the actions log names it.
/// For the models that DukUI has itself, whose views send the command that
/// asks: an app's own model asks through its component.
impl<T: Model> ModelCx<T> {
    /// As [`Cx::choose_file`], over the window that the command came from.
    pub(crate) fn choose_files(
        &mut self,
        kinds: Vec<FileKind>,
        many: bool,
        make: impl FnOnce(Vec<FileRef>) -> T::Command + 'static,
    ) {
        self.choose(Ask::new(Mode::Open { many }, None, kinds, String::new()), make);
    }

    /// As [`Cx::save_file`], over the window that the command came from.
    pub(crate) fn save_file(
        &mut self,
        name: String,
        make: impl FnOnce(Option<FileRef>) -> T::Command + 'static,
    ) {
        let ask = Ask::new(Mode::Save, None, Vec::new(), name);
        self.choose(ask, move |files| make(files.into_iter().next()));
    }

    fn choose(&mut self, ask: Ask, make: impl FnOnce(Vec<FileRef>) -> T::Command + 'static) {
        if let Some(answer) = self.core.choose(ask, make) {
            self.run_next(answer);
        }
    }
}

impl CxCore {
    /// Opens the chooser `ask` asks for, or gives the command that answers it
    /// where the person did not begin this.
    fn choose<C: Commands>(
        &mut self,
        ask: Ask,
        make: impl FnOnce(Vec<FileRef>) -> C + 'static,
    ) -> Option<C> {
        let chain = &self.chain;
        if chain.is_outside() {
            let origin = chain.origin().clone();
            log::info(format_args!(
                "{} asked for a chooser in a chain begun by {origin:?}; it does not open and is \
                 answered with None",
                self.what()
            ));
            chain.note_canceled(ask.dialog_kind());
            return Some(make(Vec::new()));
        }
        let by = By::component(self.me, Arc::clone(chain), make);
        self.ui.push(UiCall::Choose(Box::new(ask), by));
        None
    }
}

pub(crate) fn dialog_kind(mode: Mode) -> DialogKind {
    match mode {
        Mode::Folder => DialogKind::FolderChooser,
        Mode::Open { .. } | Mode::Save => DialogKind::FileChooser,
    }
}
