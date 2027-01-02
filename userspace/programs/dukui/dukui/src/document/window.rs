// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`DocumentWindow`], the root component of each window of an app with
//! documents (section 21.4 of the design). It reads the window's document,
//! holds the app's own component as a part once it has, and does what all
//! such apps share: the File menu, what the window says of the document, the
//! question before it closes and the view of earlier versions.
//!
//! What it knows of the document it reads of [`Open`], the model behind the
//! app's [`Doc`], and what the person asks for it sends there. How the
//! window looks is in `messages.rs`.

use std::any::{Any, TypeId};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::chosen::{Chosen, ChosenCmd};
pub(crate) use super::commands::{Cmd, RecentMenu};
use super::commands::{Way, message};
use super::contract::{Document, DocumentError};
use super::desk::{Desk, Number, Stopped, ToOpen, Which};
use super::disk::{self, FileNow, Found, Moved};
use super::doc::{Doc, DocChange};
use super::drafts::{About, Draft, Drafts};
use super::open::{Act, Held, NotAs, Open, Saves, Touched, short_name};
use super::raw::Raw;
use super::recent::{self, Recent, RecentCmd};
use super::saving::Saving;
use super::title::TitleSheet;
use super::versions::Versions;
use crate::clipboard::ClipboardData;
use crate::command::CommandState;
use crate::file::service::Service;
use crate::file::within;
use crate::ids::InstanceId;
use crate::part::Part;
use crate::print::{Paper, PrintOutcome};
use crate::restore::Restore;
use crate::subscription::{Delivery, Subscription, What, changes};
use crate::window::UniqueKey;
use crate::{
    Component, Cx, DateTime, Element, FileChange, FileError, FileErrorKind, FileKind, FileRef,
    FileRequest, FileSaving, FileToken, FolderRequest, Reason, SaveAs, Shared, Stored,
    Subscriptions, Text, context, log, subscriptions, watch,
};

/// How many names are tried for a file beside another.
const MOST_NAMES: usize = 100;

/// Where the window's document comes from.
#[derive(Clone)]
pub(crate) enum Source<T> {
    New,
    /// A new document that holds this, a copy of another, made then.
    Copy(Box<T>, DateTime),
    File(ToOpen),
    /// The draft with this ID, or its file if the draft is gone.
    Draft(String, Option<FileToken>),
}

impl<T> Source<T> {
    /// The file it is known to be of, before anything is read.
    pub(super) fn file(&self) -> Option<FileRef> {
        match self {
            Source::File(file) => Some(file.file()),
            Source::Draft(_, file) => file.as_ref().map(FileToken::as_kept),
            Source::New | Source::Copy(..) => None,
        }
    }
}

/// What reading the window's document gave.
pub(crate) enum Came<T> {
    /// A file, with why the draft that had more could not be read, if it was
    /// read in its place.
    File(FileRef, Box<Found<T>>, Option<DocumentError>),
    Draft(Box<CameDraft<T>>),
    /// The file is not there yet, and the document is to make it.
    ToBe(FileRef),
    /// There is nothing any more, and the window has a new document.
    Nothing,
    /// It could not be read, from this file if it has one.
    Not(Option<FileRef>, DocumentError),
}

pub(crate) struct CameDraft<T> {
    pub(super) id: String,
    pub(super) value: T,
    pub(super) raw: Raw,
    pub(super) about: About,
    pub(super) written: Option<DateTime>,
    /// Its file, with what that is now if it is there.
    pub(super) file: Option<FileNow>,
}

/// What the window shows.
pub(super) enum Shown<T: Document, C: Component> {
    Reading(Source<T>),
    Open(Opened<T, C>),
    /// The file that could not be read, and why.
    Unread(Text, Text),
}

impl<T: Document, C: Component> Shown<T, C> {
    /// The app's component, once there is one.
    pub(super) fn part(&mut self) -> Option<&mut Part<C>> {
        match self {
            Shown::Open(open) => Some(&mut open.part),
            Shown::Reading(_) | Shown::Unread(..) => None,
        }
    }
}

/// A document that was read, with the app's component for it.
pub(super) struct Opened<T: Document, C: Component> {
    pub(super) doc: Doc<T>,
    pub(super) part: Part<C>,
    /// Held while the document has the number.
    _number: Option<Number<T, C>>,
}

/// What happened, until the person has read it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Note {
    /// The file was read again, since another program changed it.
    Reloaded,
    /// The draft came back that had been written then, after this had ended
    /// the app.
    BroughtBack(DateTime, Stopped),
    /// Something the person asked for did not go well.
    NotDone(Text, Text),
    /// They chose this file for the document to go on with, and one of its
    /// kind cannot hold all of it.
    Unfit(FileRef, Text),
}

/// What a window that is to close waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    /// The file to have the document. The person is asked where it will not.
    InFile,
    /// The person, who chooses a file.
    Choice,
    /// What they leave out to be a version. They are asked again if it cannot
    /// be one, unless they are `told`.
    LeftOut { told: bool },
    /// The file or the draft to have it, with which the window comes back.
    Kept,
}

/// What comes next for such a window.
enum Next {
    Closes,
    Waits,
    /// What no write has taken is written.
    Writes,
    Asks,
}

impl Closing {
    /// What comes next with the document as `saving` has it, where `unkept`
    /// says whether what is left out would be gone.
    fn next(self, saving: &Saving, unkept: bool) -> Next {
        match self {
            Closing::Choice => Next::Waits,
            _ if !saving.is_edited() => Next::Closes,
            Closing::LeftOut { told } if unkept && !told => Next::Asks,
            Closing::LeftOut { .. } => Next::Waits,
            _ if saving.is_writing() => Next::Waits,
            Closing::InFile if saving.keeps_in_file() => Next::Writes,
            Closing::InFile => Next::Asks,
            Closing::Kept if saving.is_settled() => Next::Closes,
            Closing::Kept if saving.is_nowhere() => Next::Asks,
            Closing::Kept => Next::Writes,
        }
    }
}

pub(crate) struct DocumentWindow<T: Document, C: Component> {
    pub(super) desk: Rc<Desk<T, C>>,
    pub(super) shown: Shown<T, C>,
    pub(super) note: Option<Note>,
    /// Whether the person is asked what becomes of the document.
    pub(super) asks: bool,
    closing: Option<Closing>,
    pub(super) versions: Option<Part<Versions<T, C>>>,
    /// The sheet that is open below the title.
    pub(super) title: Option<Part<TitleSheet<T, C>>>,
    /// The file the window is known by.
    file: Option<FileRef>,
    /// The line to show once the document is read.
    line: Option<u32>,
    /// The document before this one, until it is done with its draft.
    leaves: Option<Doc<T>>,
    /// When the window learned last how the document stands.
    pub(super) looked: Option<DateTime>,
}

impl<T: Document, C: Component> DocumentWindow<T, C> {
    pub(super) fn new(desk: Rc<Desk<T, C>>, source: Source<T>) -> DocumentWindow<T, C> {
        let file = source.file();
        let shown = match source {
            Source::New => Shown::Open(untitled(&desk, T::default(), None)),
            Source::Copy(value, now) => Shown::Open(untitled(&desk, *value, Some(now))),
            source => Shown::Reading(source),
        };
        DocumentWindow {
            desk,
            shown,
            note: None,
            asks: false,
            closing: None,
            versions: None,
            title: None,
            file,
            line: None,
            leaves: None,
            looked: None,
        }
    }

    pub(super) fn doc(&self) -> Option<&Doc<T>> {
        match &self.shown {
            Shown::Open(open) => Some(&open.doc),
            _ => None,
        }
    }

    /// The app's own component, once there is one.
    pub(super) fn app_part(&self) -> Option<InstanceId> {
        match &self.shown {
            Shown::Open(open) => Some(open.part.id()),
            Shown::Reading(_) | Shown::Unread(..) => None,
        }
    }

    /// Whether it has a new document with nothing in it, whose place the
    /// next one can take.
    pub(super) fn is_blank(&self) -> bool {
        self.doc().is_some_and(|doc| doc.0.get().is_blank())
    }

    /// Whether the window belongs to a private person's work and leaves
    /// nothing behind.
    fn is_private(&self) -> bool {
        self.desk.is_private()
    }

    /// Sends `act` to the document.
    fn act(&self, act: Act<T>, cx: &mut Cx<Self>) {
        if let Some(doc) = self.doc() {
            cx.send(&doc.0, act);
        }
    }

    /// What `look` finds of how the document is saved.
    pub(super) fn saves<R>(&self, look: impl FnOnce(&Saves) -> R) -> Option<R> {
        self.doc()?.0.get().saves().map(look)
    }

    /// Reads `source` as the window's document.
    fn read(&mut self, source: Source<T>, cx: &mut Cx<Self>) {
        self.file = source.file();
        cx.rekey_window(self.file.clone().map(UniqueKey::new));
        self.shown = Shown::Reading(source);
        (self.note, self.asks, self.versions, self.title) = (None, false, None, None);
        self.begin(cx);
    }

    /// Begins to read, if there is something to read.
    fn begin(&self, cx: &mut Cx<Self>) {
        match &self.shown {
            Shown::Reading(source) => {
                let (source, means) = (source.clone(), self.desk.means(String::new()));
                cx.spawn_blocking(
                    move || Box::new(came(source, means.drafts.as_ref())) as Box<dyn Any + Send>,
                    Cmd::Came,
                )
                .replacing("read");
            }
            Shown::Open(open) => cx.shows_document(open.doc.0.id()),
            Shown::Unread(..) => {}
        }
    }

    /// The window's document was read, or was not.
    fn came(&mut self, came: Came<T>, cx: &mut Cx<Self>) {
        self.leaves = None;
        let (open, number) = match came {
            Came::File(file, found, unread) => {
                if let Some(error) = unread {
                    self.not_done("draft-unread", error.reason());
                }
                let id = self.desk.new_draft();
                (Open::of_file(file, *found, self.desk.means(id)), None)
            }
            Came::Draft(came) => {
                let CameDraft { id, value, about, written, file, .. } = *came;
                let number = file.is_none().then(|| self.desk.number(Some(about.number)));
                let about = About { number: number.as_ref().map_or(1, Number::get), ..about };
                self.note = written
                    .zip(self.desk.stopped())
                    .map(|(written, stopped)| Note::BroughtBack(written, stopped));
                (Open::of_draft(value, &about, file, self.desk.means(id)), number)
            }
            Came::ToBe(file) => (Open::begins(file, self.desk.means(self.desk.new_draft())), None),
            Came::Nothing => {
                self.shown = Shown::Open(untitled(&self.desk, T::default(), None));
                return self.begin(cx);
            }
            Came::Not(file, error) => {
                if let Some(file) = &file
                    && error.file.as_ref().map(FileError::kind) == Some(FileErrorKind::NotFound)
                {
                    cx.send(&Shared::<Recent>::of_app(), RecentCmd::Gone(file.keep()));
                }
                let name = file.map_or_else(|| message("untitled"), |file| file.shown_name());
                self.shown = Shown::Unread(name, error.reason());
                return;
            }
        };
        self.shown = Shown::Open(opened(&self.desk, open, number));
        self.begin(cx);
        self.known_by_its_file(cx);
        if let Some(line) = self.line.take() {
            // After this command, once the app's component listens.
            cx.sender().send(Cmd::ToLine(line));
        }
    }

    /// Takes up which file the document has now.
    fn known_by_its_file(&mut self, cx: &mut Cx<Self>) {
        self.is_known_by(self.doc().and_then(Doc::file), cx);
    }

    /// The window is known by `file` from now on.
    fn is_known_by(&mut self, file: Option<FileRef>, cx: &mut Cx<Self>) {
        cx.rekey_window(file.clone().map(UniqueKey::new));
        if let Some(file) = file.as_ref().filter(|_| !self.is_private()) {
            cx.send(&Shared::<Recent>::of_app(), recent::opened(file));
        }
        self.file = file;
    }

    /// How the document stands to its file has changed.
    fn stood(&mut self, cx: &mut Cx<Self>) {
        if self.doc().and_then(Doc::file) != self.file {
            self.known_by_its_file(cx);
        }
        // From the next change on, its Undo would take back that one.
        let is_edited = self.saves(|saves| saves.saving.is_edited()).unwrap_or(false);
        if is_edited && matches!(self.note, Some(Note::Reloaded)) {
            self.note = None;
        }
        self.closes(cx);
    }

    /// Whether a window shows `file`.
    pub(super) fn is_shown(file: &FileRef) -> bool {
        let key = UniqueKey::new(file.clone());
        context::unique_window(TypeId::of::<Self>(), &key).is_some()
    }

    /// Opens `file` in a window: this one if it has nothing in it and no
    /// other shows the file.
    fn go_to(&mut self, file: ToOpen, cx: &mut Cx<Self>) {
        if self.is_blank() && !Self::is_shown(&file.file()) {
            self.act(Act::LeaveOut, cx);
            self.leaves = self.doc().cloned();
            self.read(Source::File(file), cx);
        } else {
            cx.open_window(self.desk.window(Source::File(file)));
        }
    }

    /// Asks the person where to save the document.
    fn ask_where(&self, cx: &mut Cx<Self>) {
        self.ask_where_as(self.name_to_offer(cx, T::writes().first().copied()), cx);
    }

    /// Asks the person where to save the document, and offers `name`.
    fn ask_where_as(&self, name: String, cx: &mut Cx<Self>) {
        cx.save_file(self.beside(FileRequest::save(name).kinds(T::writes())), Cmd::SaveTo);
    }

    /// `request`, to begin where the document's file is.
    fn beside(&self, request: FileRequest<SaveAs>) -> FileRequest<SaveAs> {
        match &self.file {
            Some(file) => request.beside(file),
            None => request,
        }
    }

    /// The name to offer for a file of `kind`.
    fn name_to_offer(&self, cx: &Cx<Self>, kind: Option<FileKind>) -> String {
        let ending = kind.and_then(|kind| kind.extensions().into_iter().next());
        if let Some(words) = self.doc().and_then(|doc| doc.0.get().first_words()) {
            let ending = ending.map_or_else(String::new, |ending| format!(".{ending}"));
            return format!("{}{ending}", as_name(&words));
        }
        let name = self
            .saves(|saves| saves.file.as_ref().map(FileRef::name))
            .flatten()
            .unwrap_or_else(|| self.doc().map_or_else(String::new, |doc| cx.words(&doc.name())));
        // A name that a file has says its kind already, but for one that the
        // document cannot go on with.
        let (stem, had) = file_work::names::stem_and_ending(&name);
        let is_own = self.saves(|saves| saves.kind.is_some()).unwrap_or(false);
        match ending {
            Some(ending) if !is_own || had.is_empty() => format!("{stem}.{ending}"),
            _ => name,
        }
    }

    fn save(&mut self, cx: &mut Cx<Self>) {
        if self.saves(Saves::asks_where).unwrap_or(false) {
            self.ask_where(cx);
        } else {
            self.act(Act::Save, cx);
        }
    }

    /// Whether the document can be printed. While it is read, whether a new
    /// one could.
    fn prints(&self) -> bool {
        match self.doc() {
            Some(doc) => doc.0.get().prints(),
            None => T::default().print_job().is_some(),
        }
    }

    /// The person closes the window, or the app ends.
    fn close(&mut self, cx: &mut Cx<Self>) {
        let Some(doc) = self.doc() else { return cx.close_window() };
        if self.is_blank() {
            self.act(Act::LeaveOut, cx);
            return cx.close_window();
        }
        // What is not in the file comes back with the window, if a draft may
        // have it, and outlast the window.
        let has_draft = self.saves(|saves| saves.saving.rules().drafts).unwrap_or(false);
        let comes_back = has_draft && doc.get().keeps_versions();
        if context::is_ending() && comes_back {
            self.closing = Some(Closing::Kept);
            if self.saves(|saves| saves.saving.is_nowhere()).unwrap_or(false) {
                // The disk may take it now.
                return self.act(Act::Keep, cx);
            }
        } else {
            self.closing = Some(Closing::InFile);
        }
        self.closes(cx);
    }

    /// Goes on with closing the window, if it is to close.
    fn closes(&mut self, cx: &mut Cx<Self>) {
        let Some((closing, doc)) = self.closing.zip(self.doc()) else { return };
        if doc.0.get().told().asks.is_some() {
            // The person has something else to say first, and stays for it.
            self.closing = None;
            return;
        }
        let unkept = doc.0.get().unkept().is_some();
        let next = self.saves(|saves| closing.next(&saves.saving, unkept)).unwrap_or(Next::Closes);
        match next {
            Next::Closes => cx.close_window(),
            Next::Waits => {}
            Next::Writes => self.act(Act::Keep, cx),
            Next::Asks => (self.closing, self.asks) = (None, true),
        }
    }

    /// Makes a copy of the document as `file`.
    fn export(&self, file: FileRef, cx: &mut Cx<Self>) {
        let Some(doc) = self.doc() else { return };
        let copy = doc.get().clone();
        let named = file.name();
        let kinds = T::exports();
        let kind = kinds.into_iter().find(|kind| kind.takes(&named, file.kind()));
        let paper = Paper::default().supplied();
        let to = file.clone();
        let work = move || -> Result<(), DocumentError> {
            let bytes = match (kind, copy.print_job()) {
                (Some(kind), _) => copy.export(&kind.plain())?,
                (None, Some(job)) => {
                    crate::pdf::write(&*job, &paper).map_err(DocumentError::new)?
                }
                (None, None) => return Err(DocumentError::damaged()),
            };
            to.write_blocking(&bytes).map_err(DocumentError::of_file)
        };
        cx.spawn_blocking(work, move |went| Cmd::Exported(file, went)).latest("export");
    }

    /// The person pressed the title, which starts at `start`: one that is in
    /// a file says where that is, and another is asked for.
    fn press_title(&mut self, start: f64, cx: &mut Cx<Self>) {
        let Some(doc) = self.doc().cloned().filter(|_| self.versions.is_none()) else { return };
        match &self.file {
            Some(file) => {
                let (desk, file) = (Rc::clone(&self.desk), file.clone());
                self.title = Some(Part::new(TitleSheet::new(desk, doc, file, start, cx.now())));
            }
            None => self.ask_where(cx),
        }
    }

    /// Puts the sheet of the title away, and gives the file the name that the
    /// person wrote there.
    fn title_done(&mut self, cx: &mut Cx<Self>) {
        if let Some(name) = self.title.take().and_then(|title| title.renamed()) {
            self.moves(Some(name), None, cx);
        }
    }

    /// Gives the document's file the name `name`, or moves it into `folder`.
    fn moves(&self, name: Option<String>, folder: Option<FileRef>, cx: &mut Cx<Self>) {
        let turns = self.saves(|saves| saves.turns.clone());
        let Some((file, turns)) = self.file.clone().zip(turns) else { return };
        cx.spawn_blocking(
            move || turns.moved(&file, || moved(&file, name.as_deref(), folder.as_ref())),
            |moved: Result<Moved, Text>| Cmd::Moved(moved),
        )
        .latest("move");
    }

    /// Has the document go on in a file beside the one it has, which another
    /// program changed too.
    fn keep_both(&self, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else { return };
        let (asks, kind) = self.saves(|saves| (saves.asks_where(), saves.kind)).unwrap_or_default();
        if asks {
            // A file of this kind is no place for it.
            return self.ask_where(cx);
        }
        let is_package = kind.is_some_and(FileKind::is_package);
        let name = move || free_name_beside(&file, is_package);
        cx.spawn_blocking(name, Cmd::KeepAs).replacing("name");
    }

    /// Has the document go on with `file`, and closes the window then if that
    /// is what the person chose it for. The file loses what its kind cannot
    /// hold if it `flattens`.
    fn save_as(&mut self, file: FileRef, flattens: bool, cx: &mut Cx<Self>) {
        if self.closing == Some(Closing::Choice) {
            self.closing = Some(Closing::InFile);
        }
        // What went wrong with another file is no news any more.
        self.note =
            self.note.take().filter(|note| !matches!(note, Note::NotDone(..) | Note::Unfit(..)));
        self.act(Act::SaveAs(file, flattens), cx);
    }

    /// The document does not go on with the file that the person chose.
    fn not_saved_as(&mut self) {
        self.closing = None;
        match self.saves(|saves| saves.not_as.clone()).flatten() {
            Some(NotAs::Unfit(file, kind)) => {
                let kind = short_name(kind).unwrap_or_else(|| file.shown_name());
                self.note = Some(Note::Unfit(file, kind));
            }
            Some(NotAs::Failed(why)) => self.not_done("not-saved-as", why),
            Some(NotAs::Stays(why)) => self.not_done("not-unsaved", why),
            None => {}
        }
    }

    /// Sends the app's component its command, of the place `at`, that helps
    /// where the document could not be written.
    fn fix(&self, at: usize, cx: &mut Cx<Self>) {
        let Shown::Open(open) = &self.shown else { return };
        let fix = self.saves(|saves| Some(saves.trouble.as_ref()?.fixes.get(at)?.clone_command()));
        let Some(fix) = fix.flatten() else { return };
        match fix.as_any().downcast_ref::<C::Command>() {
            Some(command) => {
                cx.send(&open.part, command.clone());
            }
            None => log::bug(format_args!(
                "`DocumentError::fix` has a {}, which the component in the document's window does \
                 not run",
                fix.group_name()
            )),
        }
    }

    /// Something the person asked for did not go well.
    fn not_done(&mut self, what: &str, why: Text) {
        self.note = Some(Note::NotDone(message(what), why));
    }

    fn show_versions(&mut self, cx: &mut Cx<Self>) {
        let Some(doc) = self.doc() else { return };
        let copy = doc.get().clone();
        let Some(file) = self.file.clone() else { return };
        self.versions = Some(Part::new(Versions::new(Rc::clone(&self.desk), file, copy, cx.now())));
    }
}

/// A window's new document that holds `value`.
fn untitled<T: Document, C: Component>(
    desk: &Rc<Desk<T, C>>,
    value: T,
    edited: Option<DateTime>,
) -> Opened<T, C> {
    let number = desk.number(None);
    let means = desk.means(desk.new_draft());
    opened(desk, Open::untitled(value, number.get(), edited, means), Some(number))
}

fn opened<T: Document, C: Component>(
    desk: &Rc<Desk<T, C>>,
    open: Open<T>,
    number: Option<Number<T, C>>,
) -> Opened<T, C> {
    let doc = Doc(Shared::new(open));
    let part = Part::new(desk.component(doc.clone()));
    Opened { doc, part, _number: number }
}

/// Reads `source`, on a thread that may wait.
fn came<T: Document>(source: Source<T>, drafts: Option<&Drafts>) -> Came<T> {
    match source {
        Source::File(ToOpen(Which::Held(file))) => came_of_file(file),
        Source::File(ToOpen(Which::Kept(token))) => match kept(&token) {
            Ok(file) => came_of_file(file),
            Err((file, error)) => Came::Not(Some(file), error),
        },
        Source::Draft(id, file) => {
            let draft = drafts.and_then(|drafts| drafts.draft(&id));
            match (draft.filter(|draft| draft.written().is_some()), file) {
                (Some(draft), file) => came_of_draft(&draft, file),
                (None, Some(token)) => came(Source::File(token.into()), None),
                // It had nothing in it yet, or the person deleted it.
                (None, None) => Came::Nothing,
            }
        }
        Source::New | Source::Copy(..) => Came::Nothing,
    }
}

fn came_of_file<T: Document>(file: FileRef) -> Came<T> {
    let has_folder = || file.path().parent().is_some_and(Path::is_dir);
    // A link that leads nowhere is there.
    if T::begins_files() && file.path().symlink_metadata().is_err() && has_folder() {
        return Came::ToBe(file);
    }
    match disk::read(&file) {
        Ok(found) => Came::File(file, Box::new(found), None),
        Err(error) => Came::Not(Some(file), error),
    }
}

/// What `draft` holds, or `token`'s file if the draft does not say its own.
fn came_of_draft<T: Document>(draft: &Draft, token: Option<FileToken>) -> Came<T> {
    let (about, value) = (draft.about(), draft.read::<T>());
    let (value, raw) = match (value, about.file.clone().or(token)) {
        (Ok(value), _) => value,
        // The person has the file all the same, and the draft stays.
        (Err(error), Some(token)) => {
            return match came(Source::File(token.into()), None) {
                Came::File(file, found, _) => Came::File(file, found, Some(error)),
                other => other,
            };
        }
        (Err(error), None) => return Came::Not(None, error),
    };
    let file = about.file.as_ref().map(|token| match kept(token) {
        Ok(file) => FileNow::of(file),
        Err((file, _)) => FileNow { file, stamp: None, saving: FileSaving::Freely },
    });
    if let Some(FileNow { file, stamp: Some(now), .. }) = &file
        && !about.may_not_last
        && (about.writes.as_ref() == Some(&now.keep())
            || about.stamp.as_ref() != Some(&now.keep())
                && disk::kind_written::<T>(file)
                    .is_some_and(|kind| disk::holds(file, kind, &value)))
    {
        // The app ended after it had written the file and before the draft
        // was gone.
        draft.end();
        return came_of_file(file.clone());
    }
    let (id, written) = (draft.id().to_owned(), draft.written());
    Came::Draft(Box::new(CameDraft { id, value, raw, about, written, file }))
}

/// The file `token` names, or where it was and why it cannot be opened.
fn kept(token: &FileToken) -> Result<FileRef, (FileRef, DocumentError)> {
    token.open_blocking().map_err(|error| (token.as_kept(), DocumentError::of_file(error)))
}

/// Gives `file` the name `name`, moves it into `folder`, or does both, and
/// gives it back where it is then. docd does it where it can, since the
/// earlier versions go along.
pub(super) fn moved(
    file: &FileRef,
    name: Option<&str>,
    folder: Option<&FileRef>,
) -> Result<FileRef, Text> {
    let at = file.path();
    if let Some(service) = Service::of_the_person() {
        let folder = folder.map(FileRef::path);
        return service
            .move_file(&at, name.map(str::to_owned), folder.as_deref())
            .map_err(|error| error.reason());
    }
    let into = folder.map(FileRef::path).or_else(|| at.parent().map(PathBuf::from));
    let to = into.unwrap_or_default().join(name.map_or_else(|| file.name(), str::to_owned));
    crate::file::rename_to_a_free_name(&at, &to).map_err(|error| error.reason())?;
    Ok(FileRef::at(to))
}

/// `words` as a file can be called: with no slash, on one line, and with no
/// dot at its ends, which would hide it or stand before the ending's.
pub(super) fn as_name(words: &str) -> String {
    let is_out = |c: char| c == '/' || c.is_control();
    let words: Vec<&str> = words.split(is_out).map(str::trim).filter(|w| !w.is_empty()).collect();
    words.join(" ").trim_matches(['.', ' ']).to_owned()
}

/// A name beside `file` that no file has, for one the app makes there, or a
/// folder for a package: none where it may make none, and asks the person
/// instead.
pub(super) fn free_name_beside(file: &FileRef, is_package: bool) -> Option<FileRef> {
    if !file.has_neighbors() {
        return None;
    }
    let path = file.path();
    within::reaches(&path).ok()?;
    let mut name = file.name();
    for _ in 0..MOST_NAMES {
        name = file_work::names::next(&name, false);
        let beside = path.with_file_name(&name);
        let made = if is_package {
            std::fs::create_dir(&beside)
        } else {
            std::fs::File::options().write(true).create_new(true).open(&beside).map(drop)
        };
        match made {
            // What is empty holds the name until the document is written.
            Ok(()) => return Some(FileRef::at(beside)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

impl<T: Document, C: Component> Component for DocumentWindow<T, C> {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        self.shows()
    }

    fn start(&self, cx: &mut Cx<Self>) {
        self.begin(cx);
        cx.send(&Shared::<Chosen>::of_app(), ChosenCmd::Ask);
        if let Some(file) = self.doc().and_then(Doc::file).filter(|_| !self.is_private()) {
            cx.send(&Shared::<Recent>::of_app(), recent::opened(&file));
        }
    }

    fn command_state(&self, command: &Cmd) -> CommandState {
        let when = |ready: bool, why: &str| {
            if ready { CommandState::available() } else { CommandState::unavailable(message(why)) }
        };
        let is_open = self.doc().is_some() && self.versions.is_none();
        match command {
            Cmd::Export if T::exports().is_empty() && !self.prints() => {
                CommandState::gone(message("no-export"))
            }
            Cmd::Print if !self.prints() => CommandState::gone(message("no-print")),
            Cmd::Save | Cmd::SaveAs | Cmd::Export | Cmd::Print => when(is_open, "not-open"),
            Cmd::MoveTo | Cmd::Revert => when(is_open && self.file.is_some(), "no-file"),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Self>) {
        match command {
            Cmd::Came(came) => {
                self.looked = Some(cx.now());
                if let Ok(came) = came.into_inner().downcast() {
                    self.came(*came, cx);
                }
            }
            Cmd::Chose => {
                let manner = Shared::<Chosen>::of_app().get().manner();
                self.act(Act::Manner(manner), cx);
            }
            Cmd::Stood => {
                self.looked = Some(cx.now());
                self.stood(cx);
            }
            Cmd::NotSavedAs => {
                self.not_saved_as();
                self.stood(cx);
            }
            Cmd::File(FileChange::Renamed(file)) => {
                // It is the same file, which the window is known by, also in a
                // recording, where a file is no more than its path.
                self.file = Some(file.clone());
                self.act(Act::Moved(Moved { file, stamps: None }), cx);
            }
            Cmd::File(FileChange::Changed | FileChange::Removed) => self.act(Act::Look, cx),
            Cmd::Left => self.act(Act::Left, cx),
            Cmd::Title(start) => self.press_title(start, cx),
            Cmd::Titled => self.title_done(cx),
            Cmd::TitleLeft => self.title = None,
            Cmd::New => {
                cx.open_window(self.desk.window(Source::New));
            }
            Cmd::Open => {
                cx.choose_file(FileRequest::open().multiple().kinds(T::reads()), Cmd::Chosen);
            }
            Cmd::Chosen(files) => {
                for file in files.into_iter().flatten() {
                    self.go_to(file.into(), cx);
                }
            }
            Cmd::GoTo(file) => self.go_to(file.into(), cx),
            // The menu shows the list in its place.
            Cmd::OpenRecent => {}
            Cmd::Recent(file) => self.go_to(file.into(), cx),
            Cmd::ClearRecent => {
                cx.send(&Shared::<Recent>::of_app(), RecentCmd::Clear);
            }
            Cmd::Save => self.save(cx),
            Cmd::SaveAs => self.ask_where(cx),
            Cmd::SaveTo(Some(file)) => self.save_as(file, false, cx),
            // What was to be saved before the window closes is not.
            Cmd::SaveTo(None) => self.closing = None,
            Cmd::Export => {
                let kinds = T::exports();
                let pdf = self.prints().then_some(FileKind::Pdf);
                let kinds: Vec<_> = kinds.into_iter().chain(pdf).collect();
                let Some(name) = self.doc().map(|doc| cx.words(&doc.name())) else { return };
                let (stem, _) = file_work::names::stem_and_ending(&name);
                let ending = kinds.first().and_then(|kind| kind.extensions().into_iter().next());
                let request = FileRequest::save(format!("{stem}.{}", ending.unwrap_or_default()));
                let request = request.title(message("export-title")).kinds(kinds);
                cx.save_file(self.beside(request), Cmd::ExportTo);
            }
            Cmd::ExportTo(file) => {
                if let Some(file) = file {
                    self.export(file, cx);
                }
            }
            Cmd::Exported(file, went) => match went.into_inner() {
                Ok(()) => {
                    cx.show_note(message("exported").arg("name", file.shown_name()));
                }
                Err(error) => self.not_done("not-exported", error.reason()),
            },
            Cmd::MoveTo => {
                self.title_done(cx);
                let request = FolderRequest::new().title(message("move-title"));
                cx.choose_folder(request, Cmd::MoveInto);
            }
            Cmd::MoveInto(folder) => {
                if let Some(folder) = folder {
                    self.moves(None, Some(folder), cx);
                }
            }
            Cmd::Moved(Ok(moved)) => {
                // Whether the watch told of the new name before or tells of
                // it later: which of the two it was, a recording, where a
                // file is no more than its path, could not tell.
                self.is_known_by(Some(moved.file.clone()), cx);
                self.act(Act::Moved(moved), cx);
            }
            Cmd::Moved(Err(why)) => self.not_done("not-moved", why),
            Cmd::Revert => {
                self.title_done(cx);
                self.show_versions(cx);
            }
            Cmd::Print => {
                if let Some(job) = self.doc().and_then(|doc| doc.get().print_job()) {
                    cx.print(job, Cmd::Printed);
                }
            }
            Cmd::Printed(PrintOutcome::Failed(why)) => self.not_done("not-printed", why),
            Cmd::Printed(_) => {}
            Cmd::Close => self.close(cx),
            Cmd::KeepBoth => self.keep_both(cx),
            Cmd::KeepAs(Some(file)) => {
                // What the person said of the file goes for one like it.
                let flattens = self.saves(|saves| saves.saving.flattens_file()).unwrap_or(false);
                self.save_as(file, flattens, cx);
            }
            Cmd::KeepAs(None) => {
                // The name it has is the other one's.
                let name = self.name_to_offer(cx, T::writes().first().copied());
                self.ask_where_as(file_work::names::next(&name, false), cx);
            }
            Cmd::UseTheirs => self.act(Act::UseTheirs, cx),
            Cmd::KeepMine | Cmd::SaveAgain => self.act(Act::KeepMine, cx),
            Cmd::Flatten(_) => match &self.note {
                Some(Note::Unfit(file, _)) => self.save_as(file.clone(), true, cx),
                _ => self.act(Act::Flatten, cx),
            },
            Cmd::Fix(at, _) => self.fix(at, cx),
            Cmd::Undo => {
                self.note = None;
                cx.undo_in_window();
            }
            Cmd::SaveOwn => self.ask_where(cx),
            Cmd::PutBack => {
                let Some(file) = self.file.clone() else { return };
                cx.spawn_blocking(move || put_back(&file), Cmd::WasPutBack).latest("put back");
            }
            Cmd::WasPutBack(Ok(())) => self.act(Act::Look, cx),
            Cmd::WasPutBack(Err(why)) => self.not_done("not-put-back", why),
            Cmd::Reloaded => {
                self.stood(cx);
                self.note = Some(Note::Reloaded);
            }
            Cmd::Dismiss => self.note = None,
            Cmd::Back if self.asks => self.asks = false,
            Cmd::Back => self.act(Act::Answered(false), cx),
            Cmd::SaveAnyway => self.act(Act::Answered(true), cx),
            Cmd::GoToMistake => self.act(Act::ToMistake, cx),
            Cmd::CopyCommand => {
                let command = |saves: &Saves| saves.system.as_ref()?.command.clone();
                if let Some(command) = self.saves(command).flatten() {
                    cx.copy(ClipboardData::text(command));
                }
            }
            Cmd::Unsave => self.act(Act::Unsave, cx),
            Cmd::DismissSaved => self.act(Act::ReadSaved, cx),
            Cmd::ToLine(line) => {
                if self.doc().is_some() {
                    self.act(Act::ToLine(line), cx);
                } else {
                    self.line = Some(line);
                }
            }
            Cmd::SaveAndClose(way) => {
                self.asks = false;
                let asks = self.saves(Saves::asks_where).unwrap_or(false);
                let is_choice = asks || way == Way::KeepBoth;
                self.closing = Some(if is_choice { Closing::Choice } else { Closing::InFile });
                match way {
                    Way::KeepBoth => self.keep_both(cx),
                    Way::Save | Way::SaveAs => self.save(cx),
                }
            }
            Cmd::LeaveOut { .. } => {
                let told = self.doc().is_some_and(|doc| doc.0.get().unkept().is_some());
                (self.asks, self.closing) = (false, Some(Closing::LeftOut { told }));
                self.act(Act::LeaveOut, cx);
            }
            Cmd::Restore => {
                if let Some(chosen) = self.versions.take().and_then(|versions| versions.chosen()) {
                    self.act(Act::Restore(Held::new(chosen.document), chosen.lossy), cx);
                }
            }
            Cmd::CopyAsNew => {
                self.title_done(cx);
                let value = match &self.versions {
                    Some(versions) => versions.chosen().map(|chosen| chosen.document),
                    None => self.doc().map(|doc| doc.get().clone()),
                };
                if let Some(value) = value {
                    cx.open_window(self.desk.window(Source::Copy(Box::new(value), cx.now())));
                }
            }
            Cmd::Versioned => self.versions = None,
        }
    }

    fn subscriptions(&self) -> Subscriptions<Cmd> {
        let stands = self.doc().map(|doc| {
            Subscription::new(What::ChangedKeys(doc.0.id()), |delivery| {
                let Delivery::Change(change) = delivery else { return None };
                let keys = change.keys.iter().filter_map(|key| key.downcast::<Touched>());
                // Each of the first two tells how the document stands as well.
                keys.fold(None, |heard, key| match key {
                    Touched::Replaced(DocChange::Reloaded) => Some(Cmd::Reloaded),
                    Touched::NotSavedAs => Some(Cmd::NotSavedAs),
                    Touched::Status | Touched::Content => heard.or(Some(Cmd::Stood)),
                    _ => heard,
                })
            })
        });
        subscriptions![
            stands,
            self.file.as_ref().map(|file| watch(file, Cmd::File)),
            changes(&Shared::<Chosen>::of_app(), Cmd::Chose),
        ]
    }
}

/// Takes `file` out of the Trash.
fn put_back(file: &FileRef) -> Result<(), Text> {
    let service = Service::of_the_person().ok_or_else(|| message("no-trash"))?;
    service.put_back(&file.path()).map_err(|error| error.reason())
}

/// What a document's window is opened again with: its file, and the draft
/// that holds what was not in it.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub(crate) struct SavedDocument {
    file: Option<FileToken>,
    pub(super) draft: Option<String>,
}

impl<T: Document, C: Component> Restore for DocumentWindow<T, C> {
    type Saved = SavedDocument;

    fn name(&self) -> String {
        match &self.file {
            Some(file) => file.keep().window_name(),
            None => self.draft_id().unwrap_or_default(),
        }
    }

    fn save(&self) -> SavedDocument {
        let keep = !self.is_private();
        SavedDocument {
            file: self.file.as_ref().filter(|_| keep).map(FileRef::keep),
            draft: self.draft_id().filter(|_| keep),
        }
    }

    fn restore(saved: SavedDocument) -> DocumentWindow<T, C> {
        let desk = Desk::of_app().expect("the windows of documents are opened by the app's desk");
        let source = match (saved.draft, saved.file) {
            (Some(draft), file) => Source::Draft(draft, file),
            (None, Some(file)) => Source::File(file.into()),
            (None, None) => Source::New,
        };
        DocumentWindow::new(desk, source)
    }
}

impl<T: Document, C: Component> DocumentWindow<T, C> {
    /// The draft of the document, or the one it is read from.
    fn draft_id(&self) -> Option<String> {
        match &self.shown {
            Shown::Reading(Source::Draft(id, _)) => Some(id.clone()),
            Shown::Open(_) => self.saves(|saves| saves.draft_id().map(str::to_owned)).flatten(),
            Shown::Reading(_) | Shown::Unread(..) => None,
        }
    }
}
