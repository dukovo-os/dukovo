// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app has one of for all its documents ([`App::documents`]): the
//! function that makes a window's component of a document, where drafts and
//! versions are kept, and which numbers the untitled documents have.
//!
//! The rest of DukUI knows it as an [`AnyDesk`], without the types of the
//! document and the component: the host, which opens windows for files and
//! for drafts, and `cx.open_document`.
//!
//! [`App::documents`]: crate::App::documents

use std::any::{Any, TypeId, type_name};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value as Json;

use super::chosen::Chosen;
use super::contract::Document;
use super::doc::Doc;
use super::drafts::Drafts;
use super::keeper::{Docd, Keep};
use super::open::{Means, Saves};
use super::raw;
use super::window::{Cmd, DocumentWindow, RecentMenu, SavedDocument, Source};
use crate::command::{AnyCommand, Commands};
use crate::component::Component;
use crate::controls::menu::MenuSource;
use crate::file::service::Service;
use crate::host::MadeWindow;
use crate::ids::InstanceId;
use crate::keep::Place;
use crate::recording::kept::Unkept;
use crate::restore::{SavedWindow, SavedWindows, kind_name};
use crate::rng::Rng;
use crate::stored::decode;
use crate::window::{Window, WindowKind, WindowSpec};
use crate::{DateTime, FileKind, FileRef, FileToken, Shared, context};

/// A [`Desk`] whose types are not known.
pub(crate) trait AnyDesk {
    /// The window of a new document.
    fn window_of_new(self: Rc<Self>) -> MadeWindow;

    /// The window of a new document that holds `value`, one of the app's
    /// documents, made `now`; none for one of another type.
    fn window_with(self: Rc<Self>, value: Box<dyn Any>, now: DateTime) -> Option<MadeWindow>;

    /// The window of the document in `file`.
    fn window_of(self: Rc<Self>, file: ToOpen) -> MadeWindow;

    /// `saved`, the windows to open again, with one for each draft that none
    /// of them has: what the person quit the app over, and what a crash left
    /// that no list of windows names yet. It reads the disk.
    fn with_drafts(self: Rc<Self>, saved: SavedWindows) -> SavedWindows;

    /// The app's last run ended as `stopped` says, or by itself.
    fn last_run(&self, stopped: Option<Stopped>);

    /// The app `app` begins, whose random numbers come from `rng`.
    fn begin(&self, app: &str, rng: Rng);

    /// Has versions kept by `service`.
    fn keep_with(&self, service: Option<&Arc<Service>>);

    /// Who keeps versions, if anyone does.
    fn kept_by(&self) -> Option<Arc<dyn Keep>>;

    /// Has versions kept by `keeper`.
    #[cfg(feature = "testing")]
    fn keep_by(&self, keeper: Option<Arc<dyn Keep>>);

    /// The app's component in `window`, the root component of one, if it
    /// runs the commands of `group`.
    fn runner(&self, window: &dyn Any, group: TypeId) -> Option<InstanceId>;

    /// The submenu File > Open recent.
    fn recent_menu(&self) -> Rc<dyn MenuSource>;

    /// The kinds of file the documents are read from.
    fn reads(&self) -> Vec<FileKind>;

    /// The command that has `window`, the root component of one, show `file`
    /// in its place: it has a new document with nothing in it, and no window
    /// shows the file. None for any other window.
    fn go_to(&self, window: &dyn Any, file: &FileRef) -> Option<Box<dyn AnyCommand>>;

    /// The command that has `window`, the root component of one, show the
    /// line with the number `line`, from 1.
    fn to_line(&self, window: &dyn Any, line: u32) -> Option<Box<dyn AnyCommand>>;

    /// The command that tells `window`, the root component of one, that the
    /// person went to another window.
    fn left(&self, window: &dyn Any) -> Option<Box<dyn AnyCommand>>;

    /// The command that tells `window`, the root component of one, that the
    /// person pressed its title, which starts at `start` across the window.
    fn title_pressed(&self, window: &dyn Any, start: f64) -> Option<Box<dyn AnyCommand>>;

    /// The app goes on from a part of a recording, and the disk may have more
    /// than that: the drafts from here on have none of the recording's IDs.
    fn part_was_played(&self);

    /// What the draft of `window`, the root component of one, holds goes on as
    /// a draft of its own, unless that is what the window shows.
    fn set_draft_aside(&self, window: &dyn Any);

    /// The form in a recording of `read`, which a window of a document's got
    /// of its file.
    fn keep_read(&self, read: &(dyn Any + Send)) -> Result<Json, Unkept>;

    /// What [`AnyDesk::keep_read`] gave `from` for.
    fn read_back(&self, from: &Json) -> Option<Box<dyn Any + Send>>;

    /// The command `id` of the app's component, which puts right why a
    /// document could not be written, with what `kept` says it carries.
    fn fix_back(&self, id: &str, kept: &Json) -> Option<Box<dyn AnyCommand>>;

    /// The document of `window`, the root component of one, if it has one.
    #[cfg(feature = "testing")]
    fn seen(&self, window: &dyn Any) -> Option<Seen>;

    fn as_any(self: Rc<Self>) -> Rc<dyn Any>;
}

/// How a window's document stands to its file, and what that would hold.
#[cfg(feature = "testing")]
pub(crate) type Seen = (super::DocState, Result<Vec<u8>, super::DocumentError>);

/// What ended the app's last run, which did not end by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// The app alone, by a bug or since it was killed.
    App,
    /// The computer went off.
    Computer,
}

/// A file to open as a document: one the app holds, or one it kept.
#[derive(Clone, Debug, PartialEq)]
pub struct ToOpen(pub(super) Which);

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Which {
    Held(FileRef),
    Kept(FileToken),
}

impl ToOpen {
    /// Where the file is, or was as it was kept.
    pub(super) fn file(&self) -> FileRef {
        match &self.0 {
            Which::Held(file) => file.clone(),
            Which::Kept(file) => file.as_kept(),
        }
    }
}

impl From<FileRef> for ToOpen {
    fn from(file: FileRef) -> ToOpen {
        ToOpen(Which::Held(file))
    }
}

impl From<&FileRef> for ToOpen {
    fn from(file: &FileRef) -> ToOpen {
        file.clone().into()
    }
}

impl From<FileToken> for ToOpen {
    fn from(file: FileToken) -> ToOpen {
        ToOpen(Which::Kept(file))
    }
}

pub(crate) struct Desk<T: Document, C: Component> {
    /// Makes the window of a document, as the app describes it.
    make: Box<dyn Fn(Doc<T>) -> Window<C>>,
    /// The options the app gave the last of its windows.
    spec: RefCell<Option<WindowSpec>>,
    keeper: RefCell<Option<Arc<dyn Keep>>>,
    /// The numbers the open untitled documents have.
    numbers: RefCell<BTreeSet<u32>>,
    /// Draws the IDs of new drafts.
    rng: RefCell<Option<Rng>>,
    /// The app, for the versions that docd keeps for it.
    app: RefCell<String>,
    /// What ended the app's last run, if it did not end by itself.
    stopped: Cell<Option<Stopped>>,
}

impl<T: Document, C: Component> Desk<T, C> {
    pub(crate) fn new(make: impl Fn(Doc<T>) -> Window<C> + 'static) -> Rc<Desk<T, C>> {
        Rc::new(Desk {
            make: Box::new(make),
            spec: RefCell::new(None),
            keeper: RefCell::new(None),
            numbers: RefCell::new(BTreeSet::new()),
            rng: RefCell::new(None),
            app: RefCell::default(),
            stopped: Cell::new(None),
        })
    }

    /// The desk of the app that runs, if it has one of these types.
    pub(super) fn of_app() -> Option<Rc<Desk<T, C>>> {
        context::desk()?.as_any().downcast::<Desk<T, C>>().ok()
    }

    /// The app's component for `document`.
    pub(super) fn component(&self, document: Doc<T>) -> C {
        let (component, spec) = (self.make)(document).into_parts();
        *self.spec.borrow_mut() = Some(spec);
        component
    }

    /// The options of the next window. They are those the app gives the
    /// window of a new document: a window opens before its document is read.
    fn next_spec(&self) -> WindowSpec {
        drop(self.component(Doc::new(T::default())));
        self.spec.borrow().clone().unwrap_or_default()
    }

    /// Whether the windows leave nothing behind.
    pub(super) fn is_private(&self) -> bool {
        let known = self.spec.borrow().as_ref().map(|spec| spec.private);
        known.unwrap_or_else(|| self.next_spec().private)
    }

    /// The window of the draft `id`, as one that was open is saved.
    fn saved_draft(self: &Rc<Self>, id: &str) -> SavedWindow {
        let source = Source::Draft(id.to_owned(), None);
        let (_, options) = self.window(source).into_parts();
        let draft = toml::Table::from_iter([("draft".to_owned(), toml::Value::from(id))]);
        SavedWindow {
            component: kind_name(type_name::<DocumentWindow<T, C>>()),
            name: id.to_owned(),
            options,
            owner: None,
            place: Place::default(),
            marks: Vec::new(),
            saved: toml::Value::Table(draft),
        }
    }

    /// The window that shows `source`.
    pub(crate) fn window(self: &Rc<Self>, source: Source<T>) -> Window<DocumentWindow<T, C>> {
        let spec = WindowSpec { unique: None, ..self.next_spec() };
        let file = source.file();
        let shown = DocumentWindow::new(Rc::clone(self), source);
        let window = Window::with_spec(shown, spec).kind(WindowKind::Document);
        match file {
            Some(file) => window.unique(file),
            None => window,
        }
    }

    /// Where a document of draft `id` is kept.
    pub(super) fn means(&self, id: String) -> Means {
        let private = self.is_private();
        let drafts = context::folders().filter(|_| !private).map(|at| Drafts::of(&at.data));
        let keeper = self.keeper().filter(|_| !private);
        let manner = Shared::<Chosen>::of_app().get().manner();
        Means { manner, drafts, keeper, id }
    }

    /// Who keeps versions, if anyone does.
    pub(super) fn keeper(&self) -> Option<Arc<dyn Keep>> {
        self.keeper.borrow().clone()
    }

    /// The lowest number no open untitled document has, or `wanted` if that
    /// is free.
    pub(super) fn number(self: &Rc<Self>, wanted: Option<u32>) -> Number<T, C> {
        let mut taken = self.numbers.borrow_mut();
        let number = wanted
            .filter(|number| *number > 0 && !taken.contains(number))
            .or_else(|| (1..).find(|number| !taken.contains(number)))
            .unwrap_or(1);
        taken.insert(number);
        Number { number, desk: Rc::clone(self) }
    }

    /// The ID of a draft that a window begins.
    pub(super) fn new_draft(&self) -> String {
        let mut rng = self.rng.borrow_mut();
        Drafts::id(rng.get_or_insert_with(Rng::from_system).next_u64())
    }

    /// What ended the app's last run, if it did not end by itself, so that
    /// what comes back needs a word.
    pub(super) fn stopped(&self) -> Option<Stopped> {
        self.stopped.get()
    }
}

impl<T: Document, C: Component> AnyDesk for Desk<T, C> {
    fn window_of_new(self: Rc<Self>) -> MadeWindow {
        MadeWindow::of(self.window(Source::New))
    }

    fn window_with(self: Rc<Self>, value: Box<dyn Any>, now: DateTime) -> Option<MadeWindow> {
        let value = value.downcast::<T>().ok()?;
        Some(MadeWindow::of(self.window(Source::Copy(value, now))))
    }

    fn window_of(self: Rc<Self>, file: ToOpen) -> MadeWindow {
        MadeWindow::of(self.window(Source::File(file)))
    }

    fn with_drafts(self: Rc<Self>, mut saved: SavedWindows) -> SavedWindows {
        let Some(folders) = context::folders() else { return saved };
        let had: BTreeSet<String> = saved
            .windows
            .iter()
            .filter_map(|window| decode::read::<SavedDocument>(window.saved.clone()).ok()?.draft)
            .collect();
        let drafts = Drafts::of(&folders.data).all();
        let left = drafts.iter().filter(|draft| !had.contains(draft.id()));
        let left: Vec<SavedWindow> = left.map(|draft| self.saved_draft(draft.id())).collect();
        // They stand behind the windows the person used last, whose owners
        // are named by their places among all.
        let more = u32::try_from(left.len()).unwrap_or(0);
        for owner in saved.windows.iter_mut().filter_map(|window| window.owner.as_mut()) {
            *owner = owner.saturating_add(more);
        }
        saved.windows.splice(0..0, left);
        saved
    }

    fn last_run(&self, stopped: Option<Stopped>) {
        self.stopped.set(stopped);
    }

    fn begin(&self, app: &str, rng: Rng) {
        *self.rng.borrow_mut() = Some(rng);
        app.clone_into(&mut self.app.borrow_mut());
    }

    fn keep_with(&self, service: Option<&Arc<Service>>) {
        let keeper = service.zip(context::folders()).map(|(service, folders)| {
            let (service, app) = (Arc::clone(service), self.app.borrow().clone());
            Arc::new(Docd { service, app, data: folders.data }) as Arc<dyn Keep>
        });
        *self.keeper.borrow_mut() = keeper;
    }

    fn kept_by(&self) -> Option<Arc<dyn Keep>> {
        self.keeper()
    }

    #[cfg(feature = "testing")]
    fn keep_by(&self, keeper: Option<Arc<dyn Keep>>) {
        *self.keeper.borrow_mut() = keeper;
    }

    fn go_to(&self, window: &dyn Any, file: &FileRef) -> Option<Box<dyn AnyCommand>> {
        let window = window.downcast_ref::<DocumentWindow<T, C>>()?;
        let goes = window.is_blank() && !DocumentWindow::<T, C>::is_shown(file);
        goes.then(|| Box::new(Cmd::GoTo(file.clone())) as Box<dyn AnyCommand>)
    }

    fn to_line(&self, window: &dyn Any, line: u32) -> Option<Box<dyn AnyCommand>> {
        window.downcast_ref::<DocumentWindow<T, C>>()?;
        Some(Box::new(Cmd::ToLine(line)))
    }

    fn left(&self, window: &dyn Any) -> Option<Box<dyn AnyCommand>> {
        window.downcast_ref::<DocumentWindow<T, C>>()?;
        Some(Box::new(Cmd::Left))
    }

    fn title_pressed(&self, window: &dyn Any, start: f64) -> Option<Box<dyn AnyCommand>> {
        window.downcast_ref::<DocumentWindow<T, C>>()?;
        Some(Box::new(Cmd::Title(start)))
    }

    fn runner(&self, window: &dyn Any, group: TypeId) -> Option<InstanceId> {
        let window = window.downcast_ref::<DocumentWindow<T, C>>()?;
        window.app_part().filter(|_| TypeId::of::<C::Command>() == group)
    }

    fn recent_menu(&self) -> Rc<dyn MenuSource> {
        Rc::new(RecentMenu)
    }

    fn reads(&self) -> Vec<FileKind> {
        T::reads()
    }

    fn part_was_played(&self) {
        *self.rng.borrow_mut() = Some(Rng::from_system());
    }

    fn set_draft_aside(&self, window: &dyn Any) {
        let window = window.downcast_ref::<DocumentWindow<T, C>>();
        let Some((doc, folders)) = window.and_then(DocumentWindow::doc).zip(context::folders())
        else {
            return;
        };
        let open = doc.0.get();
        let other = Drafts::of(&folders.data).draft(&self.new_draft());
        if let Some((draft, other)) = open.saves().and_then(Saves::draft).zip(other) {
            draft.set_aside(open.value(), &other);
        }
    }

    fn keep_read(&self, read: &(dyn Any + Send)) -> Result<Json, Unkept> {
        raw::keep::<T>(read)
    }

    fn read_back(&self, from: &Json) -> Option<Box<dyn Any + Send>> {
        raw::back::<T>(from)
    }

    fn fix_back(&self, id: &str, kept: &Json) -> Option<Box<dyn AnyCommand>> {
        let command = <C::Command as Commands>::read_down(id, kept).ok()?;
        Some(Box::new(command))
    }

    #[cfg(feature = "testing")]
    fn seen(&self, window: &dyn Any) -> Option<Seen> {
        let doc = window.downcast_ref::<DocumentWindow<T, C>>()?.doc()?;
        let kind = super::drafts::own_kind::<T>();
        Some((doc.state(), kind.and_then(|kind| super::disk::bytes(&*doc.get(), kind))))
    }

    fn as_any(self: Rc<Self>) -> Rc<dyn Any> {
        self
    }
}

/// The number of an untitled document, which is free again once this is
/// dropped.
pub(super) struct Number<T: Document, C: Component> {
    number: u32,
    desk: Rc<Desk<T, C>>,
}

impl<T: Document, C: Component> Number<T, C> {
    pub(super) fn get(&self) -> u32 {
        self.number
    }
}

impl<T: Document, C: Component> Drop for Number<T, C> {
    fn drop(&mut self) {
        self.desk.numbers.borrow_mut().remove(&self.number);
    }
}
