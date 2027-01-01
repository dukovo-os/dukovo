// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the UI thread's runtime shares with the handles an app holds: the
//! app's models for `Shared::of_app`, the reads that `.get()` and a `Part`
//! note, the chain whose `run` is under way, the memo table of the view
//! being described, and the parts and models that were made or dropped
//! since the runtime last looked.
//!
//! The runtime owns its state and passes it through its own calls; only
//! what an app's code reaches without a `cx` (a handle's `get`, a `Part`'s
//! drop, `memo`) goes through here, each borrow brief and never held
//! across a call into the app.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use dukui_actions_protocol::Client;

use crate::FileErrorKind;
use crate::app::Folders;
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::document::AnyDesk;
use crate::element::Memos;
use crate::ids::{Address, InstanceId, ModelId};
use crate::log;
use crate::model::AnyModel;
use crate::stored::{StoredStatus, Turn};
use crate::window::{UniqueKey, WindowId};

#[derive(Default)]
struct Context {
    /// The app's one model of each type, as `Rc<ModelCell<T>>`.
    app_models: HashMap<TypeId, Rc<dyn Any>>,
    /// What was read since the runtime began noting, if it is noting.
    reads: Option<Reads>,
    /// The chain the app's code runs in now, with the command it runs.
    running: Option<Running>,
    /// The documents that the command under way changed, each once, while
    /// one is.
    edits: Option<Vec<DocumentEdit>>,
    /// The window whose component runs that command, if one does.
    edits_from: Option<InstanceId>,
    /// The window of its own that each open document has.
    documents: HashMap<ModelId, InstanceId>,
    /// The memo table of the component whose view runs.
    memos: Option<Memos>,
    born: Vec<Weak<dyn AnyModel>>,
    born_parts: Vec<InstanceId>,
    ended_models: Vec<ModelId>,
    ended_parts: Vec<InstanceId>,
    /// The app's windows, open or asked for in this batch, in the order
    /// they were asked for.
    windows: Vec<Listed>,
    /// Whether a view read whether a window is open since the views were
    /// last built again for a change of the windows.
    windows_read: bool,
    /// The window that has the keyboard, if one of the app's has it.
    active: Option<WindowId>,
    /// The keyboard went from the app's windows to another program's.
    elsewhere: bool,
    /// The count on the app's taskbar button.
    badge: Option<u32>,
    /// Whether the app's taskbar button asks for attention.
    attention: bool,
    folders: Option<Folders>,
    /// What the app has for its documents, if it has any.
    desk: Option<Rc<dyn AnyDesk>>,
    /// Whether the app is asked to close every window, for a sign-out, a
    /// restart or Quit: nothing is asked of the person then that a window
    /// can come back with.
    ending: bool,
    /// Whether the stored models' files are to be looked at.
    look_at_stored: bool,
    /// The failure a test gives every write of a stored file.
    #[cfg(feature = "testing")]
    refused_writes: Option<FileErrorKind>,
    /// The turns that go once all is written.
    turns: Vec<Turn>,
    /// How the last write of each stored model went.
    stored: HashMap<TypeId, StoredStatus>,
    /// Whether a view read one of them since the views were last built
    /// again for a change of them.
    stored_read: bool,
}

/// What the runtime is told of a document that the command under way
/// changed.
pub(crate) struct DocumentEdit {
    pub(crate) model: ModelId,
    /// The model's own command that hears of it.
    pub(crate) tell: Box<dyn AnyCommand>,
    /// The model's command that puts back what was there before, for an edit
    /// by another window than the document's own.
    pub(crate) before: Option<Box<dyn AnyCommand>>,
}

/// A chain at work, with the ID of the command whose work it is.
pub(crate) type Running = (Arc<Chain>, &'static str);

/// What the app's code read: the models it got, and the parts whose
/// component it looked into.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reads {
    pub(crate) models: Vec<ModelId>,
    pub(crate) parts: Vec<InstanceId>,
    /// What was read of those `models` that were read for that alone.
    glances: Vec<Glance>,
}

/// What a model gave to one who read it for that alone
/// ([`Shared::get_by`](crate::Shared::get_by)).
#[derive(Clone)]
pub(crate) struct Glance {
    model: ModelId,
    /// Whether it gives the same now.
    is_same: Rc<dyn Fn() -> bool>,
}

impl Glance {
    pub(crate) fn new(model: ModelId, is_same: impl Fn() -> bool + 'static) -> Glance {
        Glance { model, is_same: Rc::new(is_same) }
    }
}

impl fmt::Debug for Glance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Glance").field(&self.model).finish()
    }
}

impl PartialEq for Glance {
    fn eq(&self, other: &Glance) -> bool {
        self.model == other.model && Rc::ptr_eq(&self.is_same, &other.is_same)
    }
}

impl Reads {
    pub(crate) fn is_empty(&self) -> bool {
        self.models.is_empty() && self.parts.is_empty()
    }

    /// Adds that all of `model` was read.
    fn add_model(&mut self, model: ModelId) {
        // A search reads the same models once for each of a million names.
        if !self.glances.is_empty() {
            self.glances.retain(|glance| glance.model != model);
        }
        if !self.models.contains(&model) {
            self.models.push(model);
        }
    }

    fn add_glance(&mut self, glance: Glance) {
        if !self.models.contains(&glance.model) {
            self.models.push(glance.model);
        } else if self.glances_at(glance.model).next().is_none() {
            // All of it was read before.
            return;
        }
        self.glances.push(glance);
    }

    fn glances_at(&self, model: ModelId) -> impl Iterator<Item = &Glance> {
        self.glances.iter().filter(move |glance| glance.model == model)
    }

    /// Whether what was read may be another now that `model` changed.
    pub(crate) fn are_old_by(&self, model: ModelId) -> bool {
        let mut glances = self.glances_at(model).peekable();
        self.models.contains(&model)
            && (glances.peek().is_none() || glances.any(|glance| !(glance.is_same)()))
    }

    fn add_part(&mut self, part: InstanceId) {
        if !self.parts.contains(&part) {
            self.parts.push(part);
        }
    }

    /// Adds what `other` holds.
    pub(crate) fn add(&mut self, other: &Reads) {
        let whole = |model: &&ModelId| other.glances_at(**model).next().is_none();
        other.models.iter().filter(whole).for_each(|&model| self.add_model(model));
        other.glances.iter().for_each(|glance| self.add_glance(glance.clone()));
        other.parts.iter().for_each(|&part| self.add_part(part));
    }

    /// Whether `of` was read.
    pub(crate) fn has(&self, of: Address) -> bool {
        match of {
            Address::Model(model) => self.models.contains(&model),
            Address::Instance(part) => self.parts.contains(&part),
        }
    }
}

/// A window of the app as `cx` and `system` know it: its ID, its
/// component's type and its `.unique` key.
struct Listed {
    id: WindowId,
    component: TypeId,
    unique: Option<UniqueKey>,
}

thread_local! {
    /// The running app's context; `None` outside one, as in a unit test
    /// that builds a component by hand.
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };

    /// Whether the parts read are noted. A view reads its parts at every
    /// turn and none of that is noted, so it finds out here at no cost.
    static PARTS_NOTED: Cell<bool> = const { Cell::new(false) };

    /// Whether a command is cloned for the history to name a step by.
    static NAMING: Cell<bool> = const { Cell::new(false) };

    /// The client for whose call the app is asked something now.
    static CALLING: RefCell<Option<Client>> = const { RefCell::new(None) };
}

/// For as long as this lives, the app is asked for the call of a client, or
/// for nobody's: what it answers may go by who that is
/// ([`calling_client`](crate::calling_client)).
pub(crate) struct Calling(Option<Client>);

impl Calling {
    pub(crate) fn by(client: Option<&Client>) -> Calling {
        Calling(CALLING.with_borrow_mut(|now| std::mem::replace(now, client.cloned())))
    }
}

impl Drop for Calling {
    fn drop(&mut self) {
        let around = self.0.take();
        CALLING.with_borrow_mut(|now| *now = around);
    }
}

/// The client for whose call the app is asked now.
pub(crate) fn calling() -> Option<Client> {
    CALLING.with_borrow(Clone::clone)
}

/// Calls `f` with the context, when an app runs on this thread and the
/// context is not borrowed: a handle dropped while the runtime is being
/// torn down finds it gone, and needs to tell no one.
fn with<R>(f: impl FnOnce(&mut Context) -> R) -> Option<R> {
    CONTEXT.try_with(|context| context.try_borrow_mut().ok()?.as_mut().map(f)).ok().flatten()
}

/// Begins the app's context on this thread.
///
/// # Panics
///
/// If an app runs on this thread already.
pub(crate) fn begin() {
    CONTEXT.with_borrow_mut(|context| {
        assert!(context.is_none(), "one DukUI app runs on a thread at a time");
        *context = Some(Context::default());
    });
}

/// Ends the app's context, and drops its models after the context is gone,
/// so their drops find nothing to tell.
pub(crate) fn end() {
    let context = CONTEXT.with_borrow_mut(Option::take);
    drop(context);
}

pub(crate) fn is_running() -> bool {
    with(|_| ()).is_some()
}

pub(crate) fn add_app_model(model: TypeId, cell: Rc<dyn Any>) {
    with(|context| context.app_models.insert(model, cell));
}

pub(crate) fn app_model(model: TypeId) -> Option<Rc<dyn Any>> {
    with(|context| context.app_models.get(&model).cloned()).flatten()
}

/// Notes the models and the parts read from now until [`stop_reads`]: what
/// the app's code reads in a chain, which meets their marks.
pub(crate) fn start_reads() {
    with(|context| context.reads = Some(Reads::default()));
    PARTS_NOTED.set(true);
}

/// Notes the models read from now until [`stop_reads`], for a view: it is
/// built again as they change, and after its parts whatever it reads of
/// them.
pub(crate) fn start_view_reads() {
    with(|context| context.reads = Some(Reads::default()));
    PARTS_NOTED.set(false);
}

pub(crate) fn note_read(model: ModelId) {
    with(|context| context.reads.as_mut().map(|reads| reads.add_model(model)));
}

/// Whether what is read is noted.
pub(crate) fn notes_reads() -> bool {
    with(|context| context.reads.is_some()).unwrap_or_default()
}

/// A model was read for what `glance` holds alone.
pub(crate) fn note_glance(glance: Glance) {
    with(|context| context.reads.as_mut().map(|reads| reads.add_glance(glance)));
}

/// A holder looked into its part `part`.
pub(crate) fn note_part(part: InstanceId) {
    if PARTS_NOTED.get() {
        with(|context| context.reads.as_mut().map(|reads| reads.add_part(part)));
    }
}

pub(crate) fn stop_reads() -> Reads {
    PARTS_NOTED.set(false);
    with(|context| context.reads.take()).flatten().unwrap_or_default()
}

/// Calls `work`, and gives what it read apart from what a caller notes
/// around it.
pub(crate) fn reads_of<T>(work: impl FnOnce() -> T) -> (T, Reads) {
    let around = with(|context| context.reads.replace(Reads::default())).flatten();
    let parts = PARTS_NOTED.replace(true);
    let made = work();
    PARTS_NOTED.set(parts);
    let reads = with(|context| std::mem::replace(&mut context.reads, around)).flatten();
    (made, reads.unwrap_or_default())
}

/// `command` for the history to name a step by, which keeps it for as long as
/// a task of that step runs. What it carries that ends with its last clone,
/// as a [`CaptureStream`](crate::CaptureStream) does, is not kept so: else a
/// task that waits for that end would wait for itself.
pub(crate) fn name_of(command: &dyn AnyCommand) -> Box<dyn AnyCommand> {
    let around = NAMING.replace(true);
    let name = command.clone_command();
    NAMING.set(around);
    name
}

/// Whether what is cloned now is of a [`name_of`] a command.
pub(crate) fn is_naming() -> bool {
    NAMING.get()
}

/// Calls `work`, the runtime's own way to a part, which reads none of the
/// parts it passes through.
pub(crate) fn unnoted<T>(work: impl FnOnce() -> T) -> T {
    let parts = PARTS_NOTED.replace(false);
    let found = work();
    PARTS_NOTED.set(parts);
    found
}

/// Calls `work`, the app's code that the command `by` of `chain` runs on
/// this thread: what a `Sender` sends there is the chain's.
pub(crate) fn running_in<T>(chain: &Arc<Chain>, by: &'static str, work: impl FnOnce() -> T) -> T {
    let running = Some((Arc::clone(chain), by));
    let around = with(|context| std::mem::replace(&mut context.running, running)).flatten();
    let done = work();
    with(|context| context.running = around);
    done
}

/// The chain the app's code runs in on this thread, if it is at work.
pub(crate) fn running() -> Option<Running> {
    with(|context| context.running.clone()).flatten()
}

/// Notes the documents that are changed from now until [`stop_edits`], by a
/// command of the window `from` or of a model.
pub(crate) fn start_edits(from: Option<InstanceId>) {
    with(|context| (context.edits, context.edits_from) = (Some(Vec::new()), from));
}

pub(crate) fn stop_edits() -> Vec<DocumentEdit> {
    with(|context| context.edits.take()).flatten().unwrap_or_default()
}

/// The document `model` is about to change. The first time in a command
/// `make` says what the runtime is told, by whether the window that changes
/// it is its own.
pub(crate) fn document_edited(model: ModelId, make: impl FnOnce(bool) -> DocumentEdit) {
    let own = with(|context| {
        let edits = context.edits.as_ref().ok_or(())?;
        let first = !edits.iter().any(|edit| edit.model == model);
        let own = context.documents.get(&model).copied();
        Ok(first.then_some(own.is_some() && own == context.edits_from))
    });
    match own {
        Some(Ok(Some(own))) => {
            let edit = make(own);
            with(|context| context.edits.as_mut().map(|edits| edits.push(edit)));
        }
        Some(Err(())) => log::bug(format_args!(
            "a document is edited outside a component's or a model's `run`: it is not saved, and \
             no view shows the change"
        )),
        // It was told of already, or no app runs, as in a unit test.
        Some(Ok(None)) | None => {}
    }
}

/// The document `model` is shown in the window whose root is `window`.
pub(crate) fn document_opened(model: ModelId, window: InstanceId) {
    with(|context| context.documents.insert(model, window));
}

/// The window of its own that the document `model` has, if it is one.
pub(crate) fn document_window(model: ModelId) -> Option<InstanceId> {
    with(|context| context.documents.get(&model).copied()).flatten()
}

pub(crate) fn set_memos(memos: Option<Memos>) -> Option<Memos> {
    with(|context| std::mem::replace(&mut context.memos, memos)).flatten()
}

/// Calls `f` with the memo table of the view being described, if one is.
/// `f` must not call into the app: the table is out of the context while
/// it runs.
pub(crate) fn with_memos<R>(f: impl FnOnce(&mut Memos) -> R) -> Option<R> {
    let mut memos = with(|context| context.memos.take()).flatten()?;
    let result = f(&mut memos);
    with(|context| context.memos = Some(memos));
    Some(result)
}

pub(crate) fn model_born(model: Weak<dyn AnyModel>) {
    with(|context| context.born.push(model));
}

pub(crate) fn model_ended(model: ModelId) {
    with(|context| {
        context.documents.remove(&model);
        context.ended_models.push(model);
    });
}

pub(crate) fn part_born(part: InstanceId) {
    with(|context| context.born_parts.push(part));
}

pub(crate) fn part_ended(part: InstanceId) {
    with(|context| context.ended_parts.push(part));
}

/// The models and parts made, and the models and parts dropped, since the
/// last call.
#[derive(Default)]
pub(crate) struct Lives {
    pub(crate) born: Vec<Weak<dyn AnyModel>>,
    pub(crate) born_parts: Vec<InstanceId>,
    pub(crate) ended_models: Vec<ModelId>,
    pub(crate) ended_parts: Vec<InstanceId>,
}

impl Lives {
    pub(crate) fn is_empty(&self) -> bool {
        self.born.is_empty()
            && self.born_parts.is_empty()
            && self.ended_models.is_empty()
            && self.ended_parts.is_empty()
    }
}

/// Takes what [`Lives`] holds.
pub(crate) fn take_lives() -> Lives {
    with(|context| Lives {
        born: std::mem::take(&mut context.born),
        born_parts: std::mem::take(&mut context.born_parts),
        ended_models: std::mem::take(&mut context.ended_models),
        ended_parts: std::mem::take(&mut context.ended_parts),
    })
    .unwrap_or_default()
}

/// Sets the folders of the app that runs on this thread.
pub(crate) fn set_folders(folders: Folders) {
    with(|context| context.folders = Some(folders));
}

/// The folders of the app that runs on this thread, if one does.
pub(crate) fn folders() -> Option<Folders> {
    with(|context| context.folders.clone()).flatten()
}

/// Sets what the app that runs on this thread has for its documents.
pub(crate) fn set_desk(desk: Rc<dyn AnyDesk>) {
    with(|context| context.desk = Some(desk));
}

/// What the app that runs on this thread has for its documents, if it has
/// any.
pub(crate) fn desk() -> Option<Rc<dyn AnyDesk>> {
    with(|context| context.desk.clone()).flatten()
}

/// Says whether every window of the app is asked to close now.
pub(crate) fn set_ending(ending: bool) {
    with(|context| context.ending = ending);
}

/// Whether every window of the app is asked to close now.
pub(crate) fn is_ending() -> bool {
    with(|context| context.ending).unwrap_or(false)
}

/// Has the stored models' files be looked at.
pub(crate) fn look_at_stored() {
    with(|context| context.look_at_stored = true);
}

/// Whether they are to be looked at, once.
pub(crate) fn take_look_at_stored() -> bool {
    with(|context| std::mem::take(&mut context.look_at_stored)).unwrap_or(false)
}

/// Has every write of a stored file that the app asks for fail as `kind`,
/// or none.
#[cfg(feature = "testing")]
pub(crate) fn refuse_writes(kind: Option<FileErrorKind>) {
    with(|context| context.refused_writes = kind);
}

/// The failure a test gives such a write.
pub(crate) fn refused_writes() -> Option<FileErrorKind> {
    #[cfg(feature = "testing")]
    return with(|context| context.refused_writes).flatten();
    #[cfg(not(feature = "testing"))]
    None
}

/// Lets go of `turn` once all is written.
pub(crate) fn let_go(turn: Turn) {
    with(|context| context.turns.push(turn));
}

/// Whether a turn waits for the writes.
pub(crate) fn lets_go() -> bool {
    with(|context| !context.turns.is_empty()).unwrap_or(false)
}

/// The turns that go.
pub(crate) fn take_turns() -> Vec<Turn> {
    with(|context| std::mem::take(&mut context.turns)).unwrap_or_default()
}

/// Sets how the last write of the stored model of type `model` went.
/// Returns whether a view that read it is to be built again.
pub(crate) fn set_stored_status(model: TypeId, status: StoredStatus) -> bool {
    with(|context| {
        let changed = context.stored.get(&model).is_some_and(|before| *before != status);
        context.stored.insert(model, status);
        changed && std::mem::take(&mut context.stored_read)
    })
    .unwrap_or(false)
}

/// How the last write of the stored model of type `model` went, which the
/// view that asks is noted for; `None` when the app stores no such model.
pub(crate) fn stored_status(model: TypeId) -> Option<StoredStatus> {
    with(|context| {
        context.stored_read = true;
        context.stored.get(&model).cloned()
    })
    .flatten()
}

/// Lists the window `id` of a component of type `component`, asked for in
/// this batch, so a second `.unique` open of `unique` finds it.
pub(crate) fn window_asked(id: WindowId, component: TypeId, unique: Option<UniqueKey>) {
    with(|context| context.windows.push(Listed { id, component, unique }));
}

/// The open window of a component of type `component` with the `.unique`
/// key `key`, if there is one.
pub(crate) fn unique_window(component: TypeId, key: &UniqueKey) -> Option<WindowId> {
    with(|context| {
        let mut listed = context.windows.iter();
        listed
            .find(|listed| listed.component == component && listed.unique.as_ref() == Some(key))
            .map(|listed| listed.id)
    })
    .flatten()
}

/// Has the open window `id` found by the `.unique` key `unique` from now on.
pub(crate) fn rekey_window(id: WindowId, unique: Option<UniqueKey>) {
    with(|context| {
        if let Some(listed) = context.windows.iter_mut().find(|listed| listed.id == id) {
            listed.unique = unique;
        }
    });
}

/// Takes the window `id` off the list once it closed, or did not open.
pub(crate) fn window_gone(id: WindowId) {
    with(|context| {
        context.windows.retain(|listed| listed.id != id);
        context.active.take_if(|active| *active == id);
    });
}

/// Whether the window `id` is open or opens once the batch is done, which
/// the view that asks is noted for.
pub(crate) fn window_is_open(id: WindowId) -> bool {
    with(|context| {
        context.windows_read = true;
        context.windows.iter().any(|listed| listed.id == id)
    })
    .unwrap_or(false)
}

/// Whether a view read whether a window is open since this was last
/// asked: every view is built again once the windows change, and those
/// that still read it say so again.
pub(crate) fn take_windows_read() -> bool {
    with(|context| std::mem::take(&mut context.windows_read)).unwrap_or(false)
}

/// The keyboard came to the window `id`, or left it. A window that has it
/// is where the person is: the app's taskbar button stops asking for
/// attention.
pub(crate) fn window_active(id: WindowId, active: bool) {
    with(|context| {
        if active {
            context.active = Some(id);
            context.attention = false;
            context.elsewhere = false;
        } else if context.active.take_if(|had| *had == id).is_some() {
            context.elsewhere = true;
        }
    });
}

/// Whether the window `id` has the keyboard.
pub(crate) fn is_active(id: WindowId) -> bool {
    with(|context| context.active == Some(id)).unwrap_or(false)
}

/// The connection to the window server ended with the window `id` open.
/// Returns whether it had the keyboard, which it has no more; the person
/// went nowhere with that.
pub(crate) fn window_let_go(id: WindowId) -> bool {
    with(|context| context.active.take_if(|had| *had == id).is_some()).unwrap_or(false)
}

/// Whether the person went from the app's windows to another program's.
/// It is not said of an app none of whose windows had the keyboard yet.
pub(crate) fn person_is_elsewhere() -> bool {
    with(|context| context.elsewhere).unwrap_or(false)
}

/// Whether one of the app's windows has the keyboard.
pub(crate) fn has_keyboard() -> bool {
    with(|context| context.active.is_some()).unwrap_or(false)
}

/// Sets the count on the app's taskbar button.
pub(crate) fn set_badge(count: Option<u32>) {
    with(|context| context.badge = count);
}

/// Has the app's taskbar button ask for attention, unless the person is in
/// one of the app's windows.
pub(crate) fn request_attention() {
    with(|context| context.attention = context.active.is_none());
}

/// The count on the app's taskbar button and whether it asks for
/// attention.
pub(crate) fn taskbar() -> (Option<u32>, bool) {
    with(|context| (context.badge, context.attention)).unwrap_or((None, false))
}
