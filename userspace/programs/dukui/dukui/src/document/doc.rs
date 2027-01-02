// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Doc`], a window's handle to its document (section 21.4 of the design),
//! [`doc_changes`], by which a window hears that something else than its own
//! commands changed it, and [`doc_states`], by which it hears how it is saved.
//!
//! A `Doc` shares a model of DukUI's own, [`Open`], which holds the document
//! with how and where it is saved. The app reads it with [`Doc::get`] and
//! changes it, in `run`, with [`Doc::edit`]. The runtime is told of each edit
//! (`context::document_edited`), so that the document is saved, the views that
//! read it are built again and undo takes the edit back with the step that
//! made it.

use std::cell::RefMut;
use std::fmt;
use std::ops::{Deref, DerefMut};

use super::contract::{Document, Loaded};
use super::open::{Act, Held, Open, Saves, Touched};
use super::saving::Hold;
use crate::command::AnyCommand;
use crate::context::{self, DocumentEdit};
use crate::model::Read;
use crate::subscription::{Delivery, Subscription, What};
use crate::{Commands, Component, Cx, DocumentId, FileMistake, FileRef, Shared, Text};

/// A window's handle to its document. DukUI gives one to the function an app
/// hands to [`App::documents`](crate::App::documents).
///
/// A clone is another handle to the same document, for a window such as an
/// inspector that shows it too: both read it and either may edit it, with one
/// history of undo.
///
/// ```ignore
/// fn view(&self) -> Element<PaintCommand> {
///     list(&self.drawing.get().layers, |layer| layer.name.clone())
/// }
///
/// fn run(&mut self, command: PaintCommand, cx: &mut Cx<Self>) {
///     match command {
///         PaintCommand::AddLayer => {
///             let at = self.drawing.get().layers.len();
///             self.drawing.edit().layers.push(Layer::new());
///             cx.undo(PaintCommand::RemoveLayer(at));
///         }
///         // ...
///     }
/// }
/// ```
pub struct Doc<T: Document>(pub(super) Shared<Open<T>>);

/// How a document stands to its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocState {
    /// The file holds the document as the window does, or a new document has
    /// nothing in it yet.
    Saved,
    /// The window holds changes that the file does not.
    Edited,
    /// They are being written.
    Saving,
    /// Another program changed the file too, and the person is asked whose
    /// changes to keep.
    Conflict,
}

/// What changed a document that its window did not change itself, as
/// [`doc_changes`] tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocChange {
    /// Another window that holds the document edited it.
    Edited,
    /// The file was read again, since another program changed it.
    Reloaded,
    /// The person took an earlier version back.
    Restored,
    /// What the file holds was read in another way, or anew, as the app asked
    /// ([`Doc::reread`], [`Doc::reads_again`]).
    Reread,
    /// The person undid or redid one of the others, or had an administrator
    /// take a save back.
    Reverted,
    /// The person saved it, and it was finished for that
    /// ([`Document::finished`]).
    Finished,
    /// The program that reads the file has looked at it, before a save:
    /// [`Doc::mistakes`] has what it found.
    Checked,
    /// The person is to see the line with this number, from 1: another
    /// program led to it, or a mistake is in it ([`Document::has_lines`]).
    ToLine(u32),
}

impl<T: Document> Doc<T> {
    /// A document that no file holds and that is saved nowhere, for a test
    /// of a component that shows one, or for a preview.
    #[must_use]
    pub fn new(document: T) -> Doc<T> {
        Doc(Shared::new(Open::apart(document)))
    }

    /// Reads the document, noting the read so that a view which reads it is
    /// built again after the next change.
    ///
    /// # Panics
    ///
    /// While the guard of an [`edit`](Doc::edit) of it is held.
    #[must_use]
    pub fn get(&self) -> DocRead<'_, T> {
        DocRead(self.0.get())
    }

    /// Changes the document, which is then saved as the person chose. It is
    /// called in `run` alone, like every change of an app's state; give
    /// `cx.undo` what takes the change back.
    ///
    /// Let go of what it gives before the document is read again: it lasts
    /// to the end of its statement unless it is given a name.
    ///
    /// # Panics
    ///
    /// While a guard of [`get`](Doc::get) or of another `edit` is held.
    pub fn edit(&mut self) -> DocEdit<'_, T> {
        let model = self.0.id();
        let open = self.0.change();
        context::document_edited(model, |own| DocumentEdit {
            model,
            tell: Box::new(Act::<T>::Edited),
            // The window whose commands take the edit back may close before
            // the document does.
            before: (!own).then(|| {
                Box::new(Act::Put(Held::new(open.value().clone()))) as Box<dyn AnyCommand>
            }),
        });
        DocEdit(open)
    }

    /// The document's name, as the title of its window has it: its file's,
    /// or "Untitled" while it has none.
    #[must_use]
    pub fn name(&self) -> Text {
        self.0.get().name()
    }

    /// The file it is saved to, once it has one.
    #[must_use]
    pub fn file(&self) -> Option<FileRef> {
        self.0.get().file().cloned()
    }

    /// Whether it has no file yet.
    #[must_use]
    pub fn is_untitled(&self) -> bool {
        self.0.get().file().is_none()
    }

    /// Whether its file is still to be made, by its first save
    /// ([`Document::begins_files`]).
    #[must_use]
    pub fn begins_file(&self) -> bool {
        self.0.get().is_to_be()
    }

    /// How it stands to its file.
    #[must_use]
    pub fn state(&self) -> DocState {
        self.0.get().state()
    }

    /// Whether what the person changes is saved by itself, and not only as
    /// they press Save.
    #[must_use]
    pub fn saves_itself(&self) -> bool {
        self.0.get().saves().is_some_and(|saves| saves.saving.rules().in_place)
    }

    /// Whether its file can only be read: what the person changes is saved
    /// as another one. The window says why.
    #[must_use]
    pub fn is_only_read(&self) -> bool {
        self.0.get().saves().is_some_and(|saves| saves.saving.is_held_by(Hold::ReadOnly))
    }

    /// Whether an administrator is asked each time it is saved, since the
    /// file belongs to the system.
    #[must_use]
    pub fn needs_administrator(&self) -> bool {
        self.0.get().saves().is_some_and(Saves::needs_administrator)
    }

    /// What the program that reads the file found wrong with it the last
    /// time the person saved it ([`SystemFile::checked_by`]).
    ///
    /// [`SystemFile::checked_by`]: crate::SystemFile::checked_by
    #[must_use]
    pub fn mistakes(&self) -> Vec<FileMistake> {
        self.0.get().told().mistakes.clone()
    }

    /// Why it was not saved the last time it was to be, unless that was for
    /// its [`mistakes`](Doc::mistakes) or for a
    /// [`Conflict`](DocState::Conflict). The window says it too.
    #[must_use]
    pub fn trouble(&self) -> Option<Text> {
        self.0.get().trouble()
    }

    /// Saves it over its file, as File > Save does: for a command that a
    /// client has the app run. It does nothing for a document with no file,
    /// and a file that is gone is made again only if the person saves it.
    /// How it goes, [`doc_states`] tells.
    pub fn save<C: Component>(&self, cx: &mut Cx<C>) {
        cx.send(&self.0, Act::Save);
    }

    /// Has the document be `loaded`, which is what its file holds, read in
    /// another way: in the encoding that the person said, or all of a file
    /// of which there was a part. It is no change that is to be saved, and
    /// the person can undo it, but not while the file is
    /// [not read again](Doc::reads_again).
    pub fn reread<C: Component>(&self, loaded: Loaded<T>, cx: &mut Cx<C>) {
        cx.send(&self.0, Act::Reread(Held::new(loaded)));
    }

    /// Has the file not be read again when another program writes to it, for
    /// a window that follows a log and gives what is added itself
    /// ([`Doc::reread`]). Once it `reads` again, the document becomes what the file holds by then.
    pub fn reads_again<C: Component>(&self, reads: bool, cx: &mut Cx<C>) {
        cx.send(&self.0, Act::ReadsAgain(reads));
    }

    /// What a query names it by while it is open.
    #[must_use]
    pub fn id(&self) -> DocumentId {
        DocumentId::of_model(self.0.id())
    }
}

impl<T: Document> Clone for Doc<T> {
    fn clone(&self) -> Doc<T> {
        Doc(self.0.clone())
    }
}

impl<T: Document> fmt::Debug for Doc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Doc<{}>", std::any::type_name::<T>())
    }
}

/// A document read with [`Doc::get`]: it derefs to the document.
pub struct DocRead<'a, T: Document>(Read<'a, Open<T>>);

impl<T: Document> Deref for DocRead<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.value()
    }
}

impl<T: Document + fmt::Debug> fmt::Debug for DocRead<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// A document to change, from [`Doc::edit`]: it derefs to the document.
pub struct DocEdit<'a, T: Document>(RefMut<'a, Open<T>>);

impl<T: Document> Deref for DocEdit<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.value()
    }
}

impl<T: Document> DerefMut for DocEdit<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.value_mut()
    }
}

impl<T: Document + fmt::Debug> fmt::Debug for DocEdit<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// Sends `make(change)` when something else than the component's own window
/// changed `document`: its file was read again, the person took a version
/// back or undid that, or another window edited it. It comes before the next
/// view, so that what the component made of the document, such as which layer
/// is selected, is put right before anything goes by it.
///
/// ```ignore
/// fn subscriptions(&self) -> Subscriptions<PaintCommand> {
///     subscriptions![doc_changes(&self.drawing, PaintCommand::DrawingReplaced)]
/// }
/// ```
pub fn doc_changes<T: Document, C: Commands>(
    document: &Doc<T>,
    make: impl Fn(DocChange) -> C + 'static,
) -> Subscription<C> {
    Subscription::new(What::ChangedKeys(document.0.id()), move |delivery| {
        let Delivery::Change(change) = delivery else { return None };
        let touched = |of: fn(&Touched) -> Option<DocChange>| {
            change.keys.iter().filter_map(|key| key.downcast::<Touched>()).find_map(of)
        };
        let replaced = touched(|key| match key {
            Touched::Replaced(change) => Some(*change),
            _ => None,
        });
        let edited = touched(|key| (*key == Touched::Content).then_some(DocChange::Edited));
        let told = touched(|key| match key {
            Touched::Told(change) => Some(*change),
            _ => None,
        });
        replaced.or(edited.filter(|_| !change.own)).or(told).map(&make)
    })
}

/// Sends `command` when it is another way with how `document` is saved: it
/// was changed, is being written, or was or was not ([`Doc::state`]). It may
/// come when the state is what it was, so its command looks at the document
/// and counts nothing.
pub fn doc_states<T: Document, C: Commands>(document: &Doc<T>, command: C) -> Subscription<C> {
    // An app may ask for `doc_changes` too.
    Subscription::new(What::ChangedKeys(document.0.id()), move |delivery| {
        let Delivery::Change(change) = delivery else { return None };
        let mut keys = change.keys.iter().filter_map(|key| key.downcast::<Touched>());
        keys.any(|key| matches!(key, Touched::Status | Touched::Content)).then(|| command.clone())
    })
    .key("state")
}
