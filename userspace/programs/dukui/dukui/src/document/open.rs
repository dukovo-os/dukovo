// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Open`], the model behind each open document (section 21.4 of the
//! design): the document, and [`Saves`], where it is saved and how that went.
//! [`Doc`](super::Doc) is the app's handle to it, and the window around the
//! app's component (`shell.rs`) sends it what the person asks for.
//!
//! [`Saving`] decides what is written when, `disk.rs` writes it, and this
//! takes the results. One write runs at a time. A new value takes the old
//! one's place in one function, [`Open::put`], as a step that can be undone.

use std::cell::Cell;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use file_work::versions::Kept;
use serde::Serialize;

use super::asked::{Handed, Ready, Told};
use super::contract::{Autosave, Document, DocumentError, Loaded};
use super::disk::{self, Done, FileNow, Found, Job, Moved, NotInFile, NotWritten, Target, Turns};
use super::doc::{DocChange, DocState};
use super::drafts::{About, Draft, Drafts, Tells, own_kind};
use super::keeper::{self, Keep};
use super::saving::{Hold, Rules, Save, Saving, To};
use super::system_file::SystemFile;
use crate::command::{AnyCommand, Attributes};
use crate::component::Declare;
use crate::cx::ModelCx;
use crate::file::Stamp;
use crate::recording::kept::{Own, Unkept, own_commands, own_record, own_variants};
use crate::subscription::{Subscriptions, at};
use crate::{
    Carried, Commands, DateTime, FileErrorKind, FileKind, FileMistake, FileRef, FileSaving, Model,
    ModelCommands, NotChecked, NotSaved, SavedAsAdministrator, Text, log, system,
};

/// How long a copy of a document may take on the thread that draws the
/// windows, before a debug build says so.
const LONG_COPY: Duration = Duration::from_millis(1);

/// What a command changed, as the model's subscribers hear it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub(super) enum Touched {
    /// The document, by a window that holds it.
    Content,
    /// The document, by DukUI.
    Replaced(#[serde(skip)] DocChange),
    /// Where it is saved, or how that went.
    Status,
    /// It did not go on as the person chose ([`NotAs`]).
    NotSavedAs,
    /// Nothing, and its window is to hear this.
    Told(#[serde(skip)] DocChange),
}

/// A document in a command, which equals its own copies alone.
pub(crate) struct Held<T> {
    value: T,
    number: u64,
    /// What of the file could not be read, for a document that DukUI put
    /// another in the place of. An edit leaves that as it is.
    lossy: Option<Lossy>,
}

/// What of its file a document does not hold, if it does not hold all.
#[derive(Clone)]
struct Lossy(Option<Text>);

impl<T> Held<T> {
    pub(super) fn into_value(self) -> T {
        self.value
    }

    pub(super) fn new(value: T) -> Held<T> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Held { value, number: NEXT.fetch_add(1, Ordering::Relaxed), lossy: None }
    }
}

impl<T: Clone> Clone for Held<T> {
    fn clone(&self) -> Held<T> {
        Held { value: self.value.clone(), number: self.number, lossy: self.lossy.clone() }
    }
}

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Held<T>) -> bool {
        self.number == other.number
    }
}

/// None: a command of the app's own has it, which a recording that is played
/// makes again.
impl<T> Own for Held<T> {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        Err(Unkept::of::<Held<T>>())
    }

    fn back(_: &serde_json::Value) -> Option<Held<T>> {
        None
    }
}

impl<T> fmt::Debug for Held<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Held({})", self.number)
    }
}

/// What happens to an open document.
#[derive(Clone)]
pub(crate) enum Act<T> {
    /// A window changed it.
    Edited,
    /// It is what it was before a step that is undone, or after one that is
    /// done again.
    Put(Held<T>),
    /// The person took this earlier version back, of which this could not be
    /// read.
    Restore(Held<T>, Option<Text>),
    /// The person has read that it was saved.
    ReadSaved,
    /// What waited is written.
    Due,
    /// Its window closes, and what no write has taken is written now.
    Keep,
    /// The person went to another window.
    Left,
    /// The person pressed Save.
    Save,
    /// It goes on with this file, which is written over, and which may lose
    /// what its kind cannot hold if this says so.
    SaveAs(FileRef, bool),
    Went(Carried<Done>),
    /// The document as the bytes of its file, for those who have a say in
    /// the save (`asked.rs`).
    Bytes(Carried<Result<Ready, NotInFile>>),
    /// What the program that reads the file says of them.
    Judged(Result<Vec<FileMistake>, NotChecked>),
    /// The person says that it is saved all the same, or not.
    Answered(bool),
    /// They look at the first mistake instead.
    ToMistake,
    ByAdministrator(Result<SavedAsAdministrator, NotSaved>),
    /// The file is to hold again what it did before an administrator had it
    /// saved.
    Unsave,
    Unsaved(Result<SavedAsAdministrator, NotSaved>),
    TookBack(Carried<Result<Found<T>, DocumentError>>),
    /// The window is to show this line.
    ToLine(u32),
    /// Whether the file is read again as another program writes to it.
    ReadsAgain(bool),
    /// The app read what the file holds in another way, as this.
    Reread(Held<Loaded<T>>),
    /// It is what it was before that.
    Unread(Held<Loaded<T>>),
    /// Something happened to its file.
    Look,
    Looked(Option<Stamp>, Carried<Looked<T>>),
    /// The file has another name or another place now.
    Moved(Moved),
    /// The person keeps their own of two changes.
    KeepMine,
    /// The person takes the file's.
    UseTheirs,
    Took(Carried<Result<Found<T>, NotTaken>>),
    /// The file may lose what its kind cannot hold.
    Flatten,
    /// The person lets go of what is not in the file.
    LeaveOut,
    /// That is a version now, or it is not, for this reason, and the person
    /// was not told.
    LeftOut(Result<(), Text>),
    /// The disk's work is done, and nobody waits for it.
    Done,
    /// The person chose this in Settings.
    Manner(Manner),
}

/// What became of a document's file.
pub(crate) enum Looked<T> {
    Same,
    Changed(Box<Found<T>>),
    /// It is no longer in its folder.
    Gone {
        in_trash: bool,
    },
    Unread(DocumentError),
}

own_variants!(Looked<T: Document> { Same; Changed(found), Gone { in_trash }, Unread(error) });

impl<T: Document> Looked<T> {
    /// Looks at `file`, which was `stamp`. One that changed is as it was
    /// unless it `reads` it again.
    fn at(file: &FileRef, stamp: Option<Stamp>, reads: bool) -> Looked<T> {
        match file.stamp() {
            Ok(now) if Some(now) == stamp || !reads => Looked::Same,
            Ok(_) => match disk::read(file) {
                Ok(found) => Looked::Changed(Box::new(found)),
                Err(error) => Looked::Unread(error),
            },
            Err(error) if error.kind() == FileErrorKind::NotFound => {
                Looked::Gone { in_trash: file.is_in_trash() }
            }
            Err(error) => Looked::Unread(DocumentError::of_file(error)),
        }
    }
}

/// Why the document did not become what its file holds.
pub(crate) enum NotTaken {
    /// The person's own would be lost, since it is no version, for this
    /// reason.
    NotKept(Text),
    Unread(DocumentError),
}

own_variants!(NotTaken {; NotKept(why), Unread(error) });

/// Why the document did not go on with the file that the person chose, or
/// with what its own held before.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum NotAs {
    /// A file of this kind cannot hold all of it.
    Unfit(FileRef, FileKind),
    Failed(Text),
    /// The file does not hold again what it did before it was saved.
    Stays(Text),
}

/// What the person chose for every document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Manner {
    /// Whether documents save by themselves.
    pub(crate) in_place: bool,
    /// Whether those saved by hand are written as the person goes to another
    /// window.
    pub(crate) on_leaving: bool,
}

own_record!(Manner { in_place, on_leaving });

impl Default for Manner {
    fn default() -> Manner {
        Manner { in_place: true, on_leaving: false }
    }
}

/// What a document's window gives it to be saved with.
#[derive(Clone)]
pub(super) struct Means {
    pub(super) manner: Manner,
    /// None in a private window, which leaves nothing behind.
    pub(super) drafts: Option<Drafts>,
    pub(super) keeper: Option<Arc<dyn Keep>>,
    /// The new draft's ID.
    pub(super) id: String,
}

impl Means {
    /// What tells of the drafts, if anybody hears of them.
    pub(super) fn tells(&self) -> Option<Tells> {
        let (drafts, keeper) = (self.drafts.clone()?, self.keeper.clone()?);
        Some(Tells { drafts, keeper })
    }
}

/// Why a document could not be written where it should be.
pub(super) struct Trouble {
    pub(super) reason: Text,
    /// The app's commands that help.
    pub(super) fixes: Vec<Box<dyn AnyCommand>>,
    /// Whether the draft has the document.
    pub(super) in_draft: bool,
    pub(super) file: Option<FileErrorKind>,
}

/// Why a file is not all in the document, and why it is not to be written.
type Reasons = (Option<Text>, Option<Text>);

/// Where a document is saved, and how that went.
pub(super) struct Saves {
    pub(super) saving: Saving,
    pub(super) file: Option<FileRef>,
    /// What the file is written as; none for one that can be read alone.
    pub(super) kind: Option<FileKind>,
    /// Which untitled document it is, counted from 1.
    pub(super) number: u32,
    /// When the file was written last.
    pub(super) written: Option<DateTime>,
    pub(super) trouble: Option<Trouble>,
    /// What of the file could not be read.
    pub(super) lossy: Option<Text>,
    /// Whether the file is in the Trash, for one that is gone.
    pub(super) in_trash: bool,
    /// When another program wrote the file, for a conflict.
    pub(super) theirs: Option<DateTime>,
    /// Who may save the file.
    pub(super) saving_by: FileSaving,
    /// Why the document is not to be saved over its file, if it is not.
    pub(super) only_read: Option<Text>,
    /// What is known of the file as one that a program reads.
    pub(super) system: Option<SystemFile>,
    /// How the last Save As went, if it went wrong.
    pub(super) not_as: Option<NotAs>,
    /// Why no version was kept of what the person left out.
    unkept: Option<Text>,
    pub(super) means: Means,
    pub(super) turns: Turns,
    pub(super) stamp: Option<Stamp>,
    /// What the file was before its window moved it last, and after that.
    moved: Option<(Stamp, Stamp)>,
    /// Whether it moved since the write under way began.
    moved_meanwhile: bool,
    draft: Option<Draft>,
    /// Whether the document wrote its file since it was opened.
    begun: bool,
    /// The file that Save As writes now.
    writes_as: Option<FileRef>,
    /// The one it writes once the write under way is done, and whether that
    /// may lose what its kind cannot hold.
    then_as: Option<(FileRef, bool)>,
    /// The file changed while it was being written.
    look_again: bool,
    /// The person wants what is on the disk written over.
    pub(super) over: bool,
    /// For a save that waits for the write under way, whether nobody but a
    /// client or a web page asked for it: that write is not theirs.
    pub(super) wished_outside: Option<bool>,
    /// What the file was as they were asked whose changes to keep.
    asked_of: Option<Stamp>,
    /// Whether the document came back from a draft that spells it in another
    /// encoding than its file, which cannot spell all of it.
    pub(super) is_respelled: bool,
    /// Whether the file has what was written last, but the disk did not say
    /// that it is there after a power cut.
    may_not_last: bool,
}

impl Saves {
    fn new(means: Means, rules: Rules, file: Option<FileRef>) -> Saves {
        Saves {
            saving: Saving::new(rules, file.is_some()),
            file,
            kind: None,
            number: 1,
            written: None,
            trouble: None,
            lossy: None,
            in_trash: false,
            theirs: None,
            saving_by: FileSaving::Freely,
            only_read: None,
            system: None,
            not_as: None,
            unkept: None,
            turns: Turns::default(),
            stamp: None,
            moved: None,
            moved_meanwhile: false,
            draft: means.drafts.as_ref().and_then(|drafts| drafts.draft(&means.id)),
            means,
            begun: false,
            writes_as: None,
            then_as: None,
            look_again: false,
            over: false,
            wished_outside: None,
            asked_of: None,
            is_respelled: false,
            may_not_last: false,
        }
    }

    /// Whether Save asks where to: also for a file that is gone and is not to
    /// be made again where it was, since the person threw it away or the
    /// document may not or cannot be written to it.
    pub(super) fn asks_where(&self) -> bool {
        let may_change = self.file.as_ref().is_some_and(FileRef::may_change);
        let may_be_written = may_change && self.why_only_read().is_none();
        let may_be_made = !self.in_trash && may_be_written && self.kind.is_some();
        self.saving.asks_where() || self.saving.is_held_by(Hold::Gone) && !may_be_made
    }

    /// Has the next write go over whatever is there of the file, as the
    /// person asked at `now`.
    fn writes_over(&mut self, now: DateTime) {
        self.over = true;
        // Of a file that is gone they saw nothing.
        self.asked_of = self.asked_of.filter(|_| !self.saving.is_held_by(Hold::Gone));
        self.saving.is_free(now);
        self.check_file();
    }

    /// Its draft, if it may have one.
    pub(super) fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    /// The ID of its draft, for the window that comes back.
    pub(super) fn draft_id(&self) -> Option<&str> {
        self.draft().map(Draft::id)
    }

    fn state(&self) -> DocState {
        if self.saving.hold() == Some(Hold::Conflict) {
            DocState::Conflict
        } else if self.saving.writes_file() {
            DocState::Saving
        } else if self.saving.is_edited() {
            DocState::Edited
        } else {
            DocState::Saved
        }
    }

    /// The file to write now, with the version to keep of it before that.
    pub(super) fn target(
        &self,
        by_person: bool,
        after_rest: bool,
        versions: bool,
    ) -> Option<Target> {
        let before = if self.over {
            Some(Kept::LeftOut)
        } else if !self.begun {
            Some(Kept::Opened)
        } else {
            after_rest.then_some(Kept::Resumed)
        };
        let file = self.file.clone()?;
        let previous = self.stamp.filter(|_| !self.over);
        Some(Target {
            previous: previous.map(|stamp| (file.clone(), stamp)),
            file,
            kind: self.kind?,
            // What the person saw of the other program's is written over, and
            // nothing that it wrote later, as while the disk was full.
            stamp: if self.over { self.asked_of } else { self.stamp },
            moves: Some(self.turns.moves()),
            keeper: self.means.keeper.clone().filter(|_| versions),
            before,
            must_keep: self.over && self.unkept(versions).is_none(),
            by_person,
            may_not_last: self.may_not_last,
            spares: None,
        })
    }

    /// The file `file` to write instead of the document's own, whatever is
    /// there.
    fn other_target(&self, file: FileRef, kind: FileKind, versions: bool) -> Target {
        let is_same = self.kind.is_some_and(|own| own.is_same(kind));
        Target {
            file,
            kind,
            stamp: None,
            moves: None,
            previous: self.file.clone().zip(self.stamp).filter(|_| is_same),
            keeper: self.means.keeper.clone().filter(|_| versions),
            before: Some(Kept::LeftOut),
            must_keep: false,
            by_person: true,
            may_not_last: false,
            spares: self.file.clone().zip(self.only_read.clone()),
        }
    }

    /// Why what the file loses would be no version, as far as that is known:
    /// of a document that has none, or where one could not be kept.
    fn unkept(&self, versions: bool) -> Option<Text> {
        let has_none = !versions || self.kind.is_none_or(FileKind::is_package);
        match &self.unkept {
            Some(why) => Some(why.clone()),
            None if has_none => Some(keeper::never()),
            None => self.means.keeper.is_none().then(keeper::none),
        }
    }

    /// The file is `stamp`, as the write or the look that found it says,
    /// which may have been before it moved.
    fn takes_stamp(&mut self, stamp: Stamp) {
        let moved = self.moved.filter(|(was, _)| *was == stamp);
        self.stamp = Some(moved.map_or(stamp, |(_, now)| now));
    }

    fn draft_to_write(
        &self,
        words: impl Fn(&Text) -> String,
        name: &Text,
        detail: Option<&Text>,
    ) -> Option<(Draft, About)> {
        let draft = self.draft.clone().filter(|_| self.saving.rules().drafts)?;
        let about = About {
            number: self.number,
            name: words(name),
            file: self.file.as_ref().map(FileRef::keep),
            stamp: self.stamp.map(Stamp::keep),
            detail: detail.map_or_else(String::new, &words),
            lossy: self.lossy.as_ref().filter(|_| self.saving.is_held_by(Hold::Lossy)).map(&words),
            respelled: self.is_respelled,
            may_not_last: self.may_not_last,
            ..About::default()
        };
        Some((draft, about))
    }

    /// Whether nobody has made the file yet.
    fn is_to_be(&self) -> bool {
        self.stamp.is_none() && self.saving.hold().is_none()
    }

    /// The file holds the document: it was read from it just now, as `found`.
    fn is_as_found(&mut self, found: &Found<()>) {
        (self.stamp, self.written) = (Some(found.stamp), found.written);
        // What it holds is another program's, and becomes a version before
        // the document's own is written over it, as after Undo.
        self.begun = false;
        self.saving_by = found.saving.clone();
        self.is_read_as(found.loaded.lossy.clone(), found.loaded.only_read.clone());
    }

    /// The document is what the file holds, but for what is `lossy`, and is
    /// to be left alone for `only_read`. Gives what these were.
    fn is_read_as(&mut self, lossy: Option<Text>, only_read: Option<Text>) -> Reasons {
        self.is_settled();
        self.saving.is_as_in_file();
        let before = (
            std::mem::replace(&mut self.lossy, lossy),
            std::mem::replace(&mut self.only_read, only_read),
        );
        if self.lossy.is_some() {
            self.saving.held(Hold::Lossy);
        }
        self.check_file();
        before
    }

    /// The file holds what the document held, whatever was said of it.
    fn is_settled(&mut self) {
        (self.trouble, self.theirs, self.unkept) = (None, None, None);
        (self.over, self.asked_of) = (false, None);
        (self.is_respelled, self.may_not_last) = (false, false);
    }

    /// Holds a file that may not be written, or that the document has no way
    /// to write.
    fn check_file(&mut self) {
        let Some(file) = &self.file else { return };
        if !file.may_change() || self.why_only_read().is_some() {
            self.saving.held(Hold::ReadOnly);
        } else if self.kind.is_none() {
            self.saving.held(Hold::Unfit);
        }
    }
}

/// An open document.
pub(crate) struct Open<T> {
    pub(super) value: T,
    /// None for one that is saved nowhere.
    pub(super) saves: Option<Saves>,
    /// What others said of it as it was to be saved.
    pub(super) told: Told,
    /// What they are asked about now.
    pub(super) handed: Option<Handed<T>>,
    /// Whether it is read again as another program writes to its file.
    reads_again: bool,
    /// Whether the app asked for the next look at the file, which is no news
    /// to the person then.
    is_asked: bool,
    /// Whether a new document had nothing in it at a revision, since looking
    /// takes a while.
    was_blank: Cell<Option<(u64, bool)>>,
    /// Whether there was something to print at a revision, for the same
    /// reason.
    had_job: Cell<Option<(u64, bool)>>,
}

impl<T: Document> Open<T> {
    /// `value`, which is saved nowhere.
    pub(super) fn apart(value: T) -> Open<T> {
        Open {
            value,
            saves: None,
            told: Told::default(),
            handed: None,
            reads_again: true,
            is_asked: false,
            was_blank: Cell::default(),
            had_job: Cell::default(),
        }
    }

    /// The new document `value`, untitled number `number`. One that has
    /// something in it, such as a copy of a version, is `edited`.
    pub(super) fn untitled(
        value: T,
        number: u32,
        edited: Option<DateTime>,
        means: Means,
    ) -> Open<T> {
        let mut saves = Saves::new(means, rules(&value, Manner::default(), false), None);
        saves.number = number;
        if let Some(now) = edited {
            saves.saving.is_new(now);
        }
        Open::with(value, saves)
    }

    /// A new document that makes `file`, which is not there yet.
    pub(super) fn begins(file: FileRef, means: Means) -> Open<T> {
        let value = T::default();
        let mut saves = Saves::new(means, rules(&value, Manner::default(), false), None);
        saves.kind = disk::kind_written::<T>(&file);
        saves.file = Some(file);
        saves.saving.is_as_in_file();
        Open::with(value, saves)
    }

    /// Whether the file is still to be made.
    pub(super) fn is_to_be(&self) -> bool {
        self.saves().is_some_and(|saves| saves.file.is_some() && saves.is_to_be())
    }

    /// What `found` holds of `file`.
    pub(super) fn of_file(file: FileRef, found: Found<T>, means: Means) -> Open<T> {
        let (document, found) = found.apart();
        let mut saves = Saves::new(means, rules(&document, Manner::default(), false), None);
        saves.kind = disk::kind_written::<T>(&file);
        saves.file = Some(file);
        saves.is_as_found(&found);
        Open::with(document, saves)
    }

    /// `value`, which its draft `about` holds, with its file, if it has one
    /// that is there, and what that is now.
    pub(super) fn of_draft(
        value: T,
        about: &About,
        file: Option<FileNow>,
        means: Means,
    ) -> Open<T> {
        let mut saves = Saves::new(means, rules(&value, Manner::default(), false), None);
        saves.number = about.number.max(1);
        if let Some(FileNow { file, stamp: now, saving }) = file {
            saves.kind = disk::kind_written::<T>(&file);
            (saves.file, saves.saving_by) = (Some(file), saving);
            saves.saving.is_as_in_file();
            let as_it_was = now.is_some() && now.map(Stamp::keep) == about.stamp;
            saves.stamp = now.filter(|_| as_it_was);
            match now {
                None => saves.saving.held(Hold::Gone),
                Some(_) if !as_it_was => {
                    saves.saving.held(Hold::Conflict);
                    saves.asked_of = now;
                }
                Some(_) => saves.check_file(),
            }
            saves.may_not_last = about.may_not_last;
            if let Some(what) = &about.lossy {
                saves.lossy = Some(Text::data(what));
                saves.saving.held(Hold::Lossy);
            }
            if !fits(&value, saves.kind) {
                saves.saving.held(Hold::Unfit);
            }
            if about.respelled {
                saves.is_respelled = true;
                saves.saving.held(Hold::Refused);
            }
        }
        saves.saving.is_as_in_draft();
        Open::with(value, saves)
    }

    fn with(value: T, saves: Saves) -> Open<T> {
        let mut open = Open { saves: Some(saves), ..Open::apart(value) };
        open.is_placed();
        open
    }

    pub(super) fn value(&self) -> &T {
        &self.value
    }

    pub(super) fn value_mut(&mut self) -> &mut T {
        &mut self.value
    }

    pub(super) fn saves(&self) -> Option<&Saves> {
        self.saves.as_ref()
    }

    pub(super) fn told(&self) -> &Told {
        &self.told
    }

    pub(super) fn file(&self) -> Option<&FileRef> {
        self.saves.as_ref()?.file.as_ref()
    }

    pub(super) fn state(&self) -> DocState {
        self.saves.as_ref().map_or(DocState::Saved, Saves::state)
    }

    pub(super) fn name(&self) -> Text {
        match &self.saves {
            Some(Saves { file: Some(file), .. }) => Text::from(file.name()),
            Some(Saves { number, .. }) => untitled(*number),
            None => untitled(1),
        }
    }

    /// The words that a document with no name begins with, if it says any.
    pub(super) fn first_words(&self) -> Option<String> {
        self.saves.as_ref().filter(|saves| saves.file.is_none())?;
        first_words(&self.value.begins_with()?)
    }

    /// What the person knows it by in a list of drafts.
    fn known_as(&self) -> Text {
        let quoted = |words| Text::message("dukui-document-quoted").arg("words", words);
        self.first_words().map_or_else(|| self.name(), quoted)
    }

    /// Whether it is a new document with nothing in it, which nobody would
    /// miss: its file would hold what that of one just made does.
    pub(super) fn is_blank(&self) -> bool {
        let Some(saves) = self.saves.as_ref().filter(|saves| saves.file.is_none()) else {
            return false;
        };
        if !saves.saving.is_edited() {
            return true;
        }
        let revision = saves.saving.revision();
        if let Some((_, was)) = self.was_blank.get().filter(|(looked, _)| *looked == revision) {
            return was;
        }
        // Another kind may leave out all there is. A package is not made to
        // see it: one that was changed is taken for something.
        let kind = own_kind::<T>().ok().filter(|kind| !kind.is_package());
        let bytes = |value: &T| disk::bytes(value, kind?).ok();
        let is = bytes(&self.value).is_some_and(|now| Some(now) == bytes(&T::default()));
        self.was_blank.set(Some((revision, is)));
        is
    }

    /// Whether Print has something to print.
    pub(super) fn prints(&self) -> bool {
        let Some(saves) = &self.saves else { return self.value.print_job().is_some() };
        let revision = saves.saving.revision();
        if let Some((_, had)) = self.had_job.get().filter(|(looked, _)| *looked == revision) {
            return had;
        }
        let has = self.value.print_job().is_some();
        self.had_job.set(Some((revision, has)));
        has
    }

    /// Why what the person leaves out of the file would not be a version of
    /// it with all it has, as far as that is known.
    pub(super) fn unkept(&self) -> Option<Text> {
        let saves = self.saves.as_ref()?;
        let unfit = saves.kind.filter(|_| !fits(&self.value, saves.kind)).and_then(short_name);
        let unfit = unfit.map(|kind| Text::message("dukui-document-unfit").arg("kind", kind));
        unfit.or_else(|| saves.unkept(self.value.keeps_versions()))
    }

    /// Takes up what the document and the person say of saving now.
    fn set_rules(&mut self) {
        let Some(saves) = &mut self.saves else { return };
        let mut rules = rules(&self.value, saves.means.manner, saves.draft.is_some());
        if saves.asks_others() {
            (rules.in_place, rules.on_leaving) = (false, false);
        }
        saves.saving.set_rules(rules);
    }

    /// Has the document know where it is, and takes up what that says of
    /// how it is saved.
    fn is_placed(&mut self) {
        if let Some(saves) = &mut self.saves {
            if let Some(file) = &saves.file {
                self.value.placed_in(file);
            }
            saves.system = self.value.system_file().filter(|_| saves.file.is_some());
        }
        self.set_rules();
    }

    /// The document changed at `now`.
    fn changed(&mut self, now: DateTime) {
        let Some(saves) = &mut self.saves else { return };
        saves.saving.changed(now);
        self.told.asks = None;
        self.check_fits(now);
        self.set_rules();
    }

    /// Sees whether the file's kind can hold the document.
    fn check_fits(&mut self, now: DateTime) {
        let Some(saves) = &mut self.saves else { return };
        if saves.kind.is_some() {
            saves.saving.fits(fits(&self.value, saves.kind), now);
        }
    }

    /// Puts `value` in the document's place, as a step that can be undone.
    fn put(&mut self, value: T, change: DocChange, cx: &mut ModelCx<Open<T>>) {
        let before = std::mem::replace(&mut self.value, value);
        // One of before it had this name, or that place, does not know.
        self.is_placed();
        let lossy = self
            .saves
            .as_ref()
            .and_then(|saves| saves.lossy.clone().filter(|_| saves.saving.is_held_by(Hold::Lossy)));
        cx.undo(Act::Put(Held { lossy: Some(Lossy(lossy)), ..Held::new(before) }));
        self.had_job.set(None);
        cx.touched(Touched::Replaced(change));
    }

    /// The file holds `loaded`: the app read it in another way.
    fn reread(&mut self, loaded: Loaded<T>, cx: &mut ModelCx<Open<T>>) {
        let before = self.takes(loaded);
        // A log that grows is nothing the person did.
        if self.reads_again {
            cx.undo(Act::Unread(Held::new(before)));
        }
        cx.touched(Touched::Replaced(DocChange::Reread));
        cx.touched(Touched::Status);
    }

    /// Has the document be `loaded` again, as it was before it was read in
    /// another way. The file may hold something else by now.
    fn unread(&mut self, loaded: Loaded<T>, cx: &mut ModelCx<Open<T>>) {
        let now = self.takes(loaded);
        self.changed(cx.now());
        cx.undo(Act::Unread(Held::new(now)));
        cx.touched(Touched::Replaced(DocChange::Reverted));
        cx.touched(Touched::Status);
    }

    /// Puts `loaded` in the document's place, and gives what was there.
    fn takes(&mut self, loaded: Loaded<T>) -> Loaded<T> {
        let Loaded { document, lossy, only_read } = loaded;
        let document = std::mem::replace(&mut self.value, document);
        let before = match &mut self.saves {
            Some(saves) => saves.is_read_as(lossy, only_read),
            None => (None, None),
        };
        self.told = Told::default();
        self.had_job.set(None);
        self.is_placed();
        Loaded { document, lossy: before.0, only_read: before.1 }
    }

    /// A copy to write while the person goes on.
    pub(super) fn copy(&self) -> T {
        let began = Instant::now();
        let copy = self.value.clone();
        let took = began.elapsed();
        if took > LONG_COPY {
            log::debug(format_args!(
                "a copy of a {} took {took:?}, for which its window stood still: keep what is large \
                 in a `TextDocument`, an `Image` or an `Arc`",
                std::any::type_name::<T>()
            ));
        }
        copy
    }

    /// Begins the write `to`, if there is one.
    fn begin(&mut self, to: Option<To>, cx: &mut ModelCx<Open<T>>) {
        cx.touched(Touched::Status);
        let (Some(to), Some(saves)) = (to, &mut self.saves) else { return };
        saves.moved_meanwhile = false;
        if matches!(to, To::File { .. }) && saves.saving.is_held_by(Hold::Gone) && !saves.over {
            // A client wants it saved, and the person did not say so.
            return self.writes(self.copy(), disk::To::Not(NotWritten::Gone.into()), cx);
        }
        if matches!(to, To::File { by_person: true, .. }) {
            self.told.saved = None;
            if saves.asks_others() {
                return self.ask_others(to, cx);
            }
        }
        let versions = self.value.keeps_versions();
        let to = match to {
            To::File { by_person, after_rest } => {
                saves.target(by_person, after_rest, versions).map(disk::To::File)
            }
            // Undo may have taken it back to what the file holds.
            To::Draft if saves.saving.hold().is_none() => {
                Some(disk::To::Draft(saves.target(false, false, false)))
            }
            To::Draft => Some(disk::To::Draft(None)),
            To::As => saves.writes_as.clone().and_then(|file| {
                let kind = disk::kind_written::<T>(&file)?;
                Some(disk::To::File(saves.other_target(file, kind, versions)))
            }),
        };
        let to = to.unwrap_or_else(|| {
            log::bug(format_args!("a document was to be written that has no file to write"));
            disk::To::Draft(None)
        });
        self.writes(self.copy(), to, cx);
    }

    /// Writes `document`, this one or a copy of before, as `to` says.
    pub(super) fn writes(&self, document: T, to: disk::To, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &self.saves else { return };
        let (tells, turns) = (saves.means.tells(), saves.turns.clone());
        let draft = self.draft_to_write(cx);
        let job = Job { document, to, draft, tells, turns };
        cx.spawn_blocking(move || job.run(), Act::Went).latest("write");
    }

    /// The draft to write it to, if one may be kept, and what to say in it.
    pub(super) fn draft_to_write(&self, cx: &ModelCx<Open<T>>) -> Option<(Draft, About)> {
        let (name, detail) = (self.known_as(), self.value.summary());
        let words = |text: &Text| cx.words(text);
        self.saves()?.draft_to_write(words, &name, detail.as_ref())
    }

    /// The person saves it over its file, or a client or a web page does.
    pub(super) fn save(&mut self, cx: &mut ModelCx<Open<T>>) {
        self.finish(cx);
        if let Some(saves) = &mut self.saves
            && saves.saving.is_held_by(Hold::Gone)
            // What was taken away comes back only as the person says so.
            && !cx.core.chain.leaves_marks()
        {
            saves.writes_over(cx.now());
        }
        self.write_by_person(cx);
    }

    /// Writes the file, now or after the write under way.
    fn write_by_person(&mut self, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        match saves.saving.save() {
            Save::Write(to) => self.begin(Some(to), cx),
            Save::Waits => {
                let others = saves.wished_outside.unwrap_or(true);
                saves.wished_outside = Some(others && cx.core.chain.leaves_marks());
            }
            Save::Asks | Save::Held => {}
        }
    }

    /// Has the document be as the person has it saved.
    fn finish(&mut self, cx: &mut ModelCx<Open<T>>) {
        if let Some(finished) = self.value.finished() {
            self.put(finished, DocChange::Finished, cx);
            self.changed(cx.now());
        }
    }

    /// Goes on with `file`, once the write under way is done. One of a kind
    /// that cannot hold the document is written only if it `flattens`.
    fn save_as(&mut self, file: FileRef, flattens: bool, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        if saves.saving.is_writing() {
            saves.then_as = Some((file, flattens));
            return;
        }
        let kind = disk::kind_written::<T>(&file);
        saves.not_as = match kind {
            None => Some(NotAs::Failed(Text::message("dukui-document-only-read-kind"))),
            Some(kind) if !flattens && !fits(&self.value, Some(kind)) => {
                Some(NotAs::Unfit(file.clone(), kind))
            }
            Some(_) => None,
        };
        if saves.not_as.is_some() {
            return cx.touched(Touched::NotSavedAs);
        }
        saves.saving.save_as(flattens);
        saves.writes_as = Some(file);
        self.begin(Some(To::As), cx);
    }

    /// Takes how a write went.
    fn went(&mut self, done: Done, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        let now = cx.now();
        let other = saves.writes_as.take();
        let handed = self.handed.take();
        let is_other = other.is_some();
        let next = match done {
            // The document let go of what this wrote.
            _ if !saves.saving.counts() => saves.saving.wrote(false),
            Done::InFile { stamp, written } => {
                saves.begun |= saves.saving.writes_file();
                if let Some(file) = other {
                    saves.kind = disk::kind_written::<T>(&file);
                    (saves.file, saves.lossy) = (Some(file), None);
                    (saves.saving_by, saves.only_read) = (FileSaving::Freely, None);
                }
                saves.takes_stamp(stamp);
                saves.written = written;
                self.told.saved = handed.map(Handed::done);
                let next = saves.saving.wrote(true);
                if saves.saving.is_held_by(Hold::Conflict) {
                    // Another program wrote it since, and nothing of the
                    // document's own is left to choose from.
                    saves.look_again = true;
                } else {
                    saves.is_settled();
                }
                next
            }
            Done::InDraft => saves.saving.wrote(false),
            Done::NotInFile { why, in_draft } => {
                let hold = if other.is_some() {
                    saves.not_as = Some(NotAs::Failed(why.why.reason()));
                    cx.touched(Touched::NotSavedAs);
                    None
                } else {
                    saves.not_written(why, in_draft)
                };
                saves.saving.failed(hold, in_draft, now);
                if saves.needs_administrator() {
                    // Nobody is asked by itself, and the person's own rights
                    // are not enough.
                    saves.saving.gives_up();
                }
                None
            }
            Done::Nowhere(error) => {
                saves.trouble = Some(Trouble::of(error, false));
                saves.saving.failed(Some(Hold::Failed), false, now);
                None
            }
        };
        if is_other {
            self.is_placed();
        }
        if next.is_some() {
            self.begin(next, cx);
        }
        if let Some(saves) = &mut self.saves {
            saves.wished_outside = None;
        }
        self.catches_up(cx);
        // What the document was written as may be another kind.
        self.check_fits(now);
        self.set_rules();
        cx.touched(Touched::Status);
    }

    /// Does what waited for the write under way, once that is done.
    pub(super) fn catches_up(&mut self, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        let looks = std::mem::take(&mut saves.look_again);
        if !saves.saving.is_writing()
            && let Some((file, flattens)) = saves.then_as.take()
        {
            self.save_as(file, flattens, cx);
        }
        if looks {
            self.look(cx);
        }
    }

    /// Looks at what is there of the file now.
    pub(super) fn look(&mut self, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        if saves.saving.writes_file() {
            saves.look_again = true;
            return;
        }
        // One that is still to be made is not gone.
        let is_there = |file: &FileRef| !saves.is_to_be() || file.path().exists();
        let Some(file) = saves.file.clone().filter(is_there) else { return };
        let (stamp, reads) = (saves.stamp, self.reads_again);
        cx.spawn_blocking(
            move || Looked::at(&file, stamp, reads),
            move |looked| Act::Looked(stamp, looked),
        )
        .replacing("look");
    }

    fn looked(&mut self, stamp: Option<Stamp>, looked: Looked<T>, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        if saves.saving.writes_file() || saves.stamp != stamp {
            // The document wrote it meanwhile.
            return self.look(cx);
        }
        let is_asked = std::mem::take(&mut self.is_asked);
        match looked {
            Looked::Same => {
                // It was away and is there again. One that may not last was
                // there all along, and is written again after a while.
                let has_failed = saves.saving.is_held_by(Hold::Failed) && !saves.may_not_last;
                if has_failed || saves.saving.is_held_by(Hold::Gone) {
                    saves.trouble = None;
                    saves.saving.is_free(cx.now());
                    saves.check_file();
                }
            }
            Looked::Changed(found) if saves.saving.is_edited() => {
                saves.saving.held(Hold::Conflict);
                (saves.trouble, saves.theirs) = (None, found.written);
                saves.asked_of = Some(found.stamp);
            }
            Looked::Changed(found) => {
                let change = if is_asked { DocChange::Reread } else { DocChange::Reloaded };
                self.took(*found, change, cx);
            }
            Looked::Gone { in_trash } => {
                saves.saving.held(Hold::Gone);
                (saves.trouble, saves.in_trash) = (None, in_trash);
            }
            Looked::Unread(error) => {
                let in_draft = saves.saving.is_in_draft();
                let hold = if error.file.is_some() { Hold::Failed } else { Hold::Conflict };
                saves.saving.held(hold);
                saves.asked_of = None;
                saves.trouble = Some(Trouble::of(error, in_draft));
            }
        }
        cx.touched(Touched::Status);
    }

    /// The person chose what the file holds, which was read, or was not.
    fn took_theirs(&mut self, took: Result<Found<T>, NotTaken>, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        if !saves.saving.is_held_by(Hold::Conflict) {
            // They chose their own meanwhile.
            return;
        }
        match took {
            Ok(found) => return self.took(found, DocChange::Reloaded, cx),
            Err(NotTaken::NotKept(why)) => saves.unkept = Some(why),
            Err(NotTaken::Unread(error)) => {
                let in_draft = saves.saving.is_in_draft();
                saves.trouble = Some(Trouble::of(error, in_draft));
            }
        }
        cx.touched(Touched::Status);
    }

    /// The document is what its file holds, as `found`.
    pub(super) fn took(&mut self, found: Found<T>, change: DocChange, cx: &mut ModelCx<Open<T>>) {
        let (document, found) = found.apart();
        self.put(document, change, cx);
        self.told = Told::default();
        if let Some(saves) = &mut self.saves {
            saves.is_as_found(&found);
        }
        self.drop_draft(cx);
        self.set_rules();
        cx.touched(Touched::Status);
    }

    /// Takes the draft away. The next has a folder of its own, so that it
    /// does not matter when this one's is gone.
    fn drop_draft(&mut self, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        let (id, tells) = (Drafts::id(cx.random()), saves.means.tells());
        let next = saves.means.drafts.as_ref().and_then(|drafts| drafts.draft(&id));
        if let Some(draft) = std::mem::replace(&mut saves.draft, next) {
            let end = move || {
                if draft.end() {
                    tells.iter().for_each(Tells::tell);
                }
            };
            cx.spawn_blocking(end, |()| Act::Done).latest(id);
        }
    }

    /// Keeps the document as a version of its file, as something the person
    /// left out of it, or says why it is none.
    fn leaves_out(&self) -> impl FnOnce() -> Result<(), Text> + Send + 'static {
        let kept = self.saves.as_ref().and_then(|saves| {
            let kind = saves.kind.filter(|kind| !kind.is_package())?;
            let keeper = saves.means.keeper.clone().filter(|_| self.value.keeps_versions())?;
            Some((keeper, saves.file.clone()?, kind, self.copy()))
        });
        move || {
            let (keeper, file, kind, copy) = kept.ok_or_else(keeper::never)?;
            let bytes = disk::bytes(&copy, kind).map_err(|error| error.reason())?;
            keeper.keep_left_out(&file, &bytes)
        }
    }

    /// The person lets go of what is not in the file, once that is a
    /// version. If it cannot be one, they are told, and it goes as they say
    /// so again.
    fn leave_out(&mut self, cx: &mut ModelCx<Open<T>>) {
        if self.file().is_none() {
            return self.let_go(cx);
        }
        let (leave_out, is_told) = (self.leaves_out(), self.unkept().is_some());
        cx.spawn_blocking(
            move || leave_out().or_else(|why| if is_told { Ok(()) } else { Err(why) }),
            |kept: Result<(), Text>| Act::LeftOut(kept),
        )
        .latest("left out");
    }

    fn let_go(&mut self, cx: &mut ModelCx<Open<T>>) {
        if let Some(saves) = &mut self.saves {
            saves.saving.is_dropped();
        }
        self.drop_draft(cx);
        cx.touched(Touched::Status);
    }

    /// Reads what the file holds in place of the document, once that is a
    /// version, as [`leave_out`](Open::leave_out) has it.
    fn use_theirs(&self, cx: &mut ModelCx<Open<T>>) {
        let Some(file) = self.file().cloned() else { return };
        let (leave_out, is_told) = (self.leaves_out(), self.unkept().is_some());
        let read = move || match leave_out() {
            Err(why) if !is_told => Err(NotTaken::NotKept(why)),
            _ => disk::read(&file).map_err(NotTaken::Unread),
        };
        cx.spawn_blocking(read, Act::Took).replacing("look");
    }
}

/// Whether a file of `kind` can hold all of `value`.
fn fits<T: Document>(value: &T, kind: Option<FileKind>) -> bool {
    kind.is_none_or(|kind| !kind.is_lossy() || value.fits(&kind))
}

/// The kind as people say it: PNG.
pub(super) fn short_name(kind: FileKind) -> Option<Text> {
    kind.extensions().into_iter().next().map(|ending| ending.to_uppercase().into())
}

/// The first words of `text`, as many as a name has room for: whole ones of
/// its first line that has any.
pub(super) fn first_words(text: &str) -> Option<String> {
    const MOST: usize = 50;
    let line = text.lines().map(str::trim).find(|line| line.chars().any(char::is_alphanumeric))?;
    let Some((end, _)) = line.char_indices().nth(MOST) else { return Some(line.to_owned()) };
    let words = &line[..end];
    // A language that puts no space between words is cut where it is.
    let whole = match words.rsplit_once(char::is_whitespace) {
        Some((whole, _)) if !line[end..].starts_with(char::is_whitespace) => whole,
        _ => words,
    };
    Some(whole.trim_end().to_owned())
}

/// How `value` is saved: `manner` is what the person chose.
fn rules<T: Document>(value: &T, manner: Manner, drafts: bool) -> Rules {
    let in_place = match value.autosave() {
        Autosave::InPlace => true,
        Autosave::Drafts => false,
        Autosave::Setting => manner.in_place,
    };
    Rules { in_place, drafts, on_leaving: manner.on_leaving }
}

impl Saves {
    /// The file was not written, for `why`. It gives what holds it, if it
    /// did not just move.
    fn not_written(&mut self, why: NotInFile, in_draft: bool) -> Option<Hold> {
        let NotInFile { why, stamp } = why;
        self.may_not_last |= stamp.is_some();
        if let Some(stamp) = stamp {
            // What is there is the document's own.
            self.takes_stamp(stamp);
            self.over = false;
        }
        let (hold, error) = match why {
            NotWritten::Changed => {
                (self.over, self.asked_of) = (false, None);
                (Hold::Conflict, None)
            }
            NotWritten::Gone if self.moved_meanwhile => return None,
            NotWritten::Gone => (Hold::Gone, None),
            NotWritten::NotKept(why) => {
                (self.unkept, self.over) = (Some(*why), false);
                (Hold::Conflict, None)
            }
            NotWritten::Failed(error) if error.file.is_some() => (Hold::Failed, Some(*error)),
            NotWritten::Failed(error) => (Hold::Refused, Some(*error)),
        };
        self.trouble = error.map(|error| Trouble::of(error, in_draft));
        self.in_trash = false;
        // When it was that another program wrote it, or where it went.
        self.look_again |= matches!(hold, Hold::Conflict | Hold::Gone);
        Some(hold)
    }
}

impl NotWritten {
    /// Why, as the person reads it.
    fn reason(self) -> Text {
        match self {
            NotWritten::Failed(error) => error.reason(),
            NotWritten::NotKept(why) => *why,
            NotWritten::Changed | NotWritten::Gone => Text::message("dukui-document-not-written"),
        }
    }
}

impl Trouble {
    pub(super) fn of(error: DocumentError, in_draft: bool) -> Trouble {
        let file = error.file.as_ref().map(crate::FileError::kind);
        Trouble { reason: error.reason(), fixes: error.fixes, in_draft, file }
    }
}

/// "Untitled", or "Untitled 3" for the third.
pub(super) fn untitled(number: u32) -> Text {
    if number <= 1 {
        Text::message("dukui-document-untitled")
    } else {
        Text::message("dukui-document-untitled-number").arg("number", i64::from(number))
    }
}

impl<T: Document> Model for Open<T> {
    type Command = Act<T>;

    fn run(&mut self, act: Act<T>, cx: &mut ModelCx<Open<T>>) {
        let now = cx.now();
        match act {
            Act::Edited => {
                self.changed(now);
                cx.touched(Touched::Content);
            }
            Act::Put(held) => {
                self.put(held.value, DocChange::Reverted, cx);
                if let Some((saves, Lossy(lossy))) = self.saves.as_mut().zip(held.lossy) {
                    saves.saving.is_whole(lossy.is_none());
                    saves.lossy = lossy;
                }
                self.changed(now);
            }
            Act::Restore(value, lossy) => {
                // Undo has what this replaces, and so has a version if it can.
                let leave_out = self.leaves_out();
                cx.spawn_blocking(move || drop(leave_out()), |()| Act::Done).latest("restored");
                self.put(value.value, DocChange::Restored, cx);
                if let Some(saves) = self.saves.as_mut().filter(|_| lossy.is_some()) {
                    saves.lossy = lossy;
                    saves.saving.held(Hold::Lossy);
                }
                self.changed(now);
            }
            Act::Due => {
                let due = self.saves.as_mut().and_then(|saves| saves.saving.due(now));
                self.begin(due, cx);
            }
            Act::Keep => {
                let kept = self.saves.as_mut().and_then(|saves| saves.saving.keep());
                self.begin(kept, cx);
            }
            Act::Left => {
                let left = self.saves.as_mut().and_then(|saves| saves.saving.left());
                if left.is_some() {
                    self.begin(left, cx);
                }
            }
            Act::Save => self.save(cx),
            Act::SaveAs(file, flattens) => {
                self.finish(cx);
                self.save_as(file, flattens, cx);
            }
            Act::Went(done) => self.went(done.into_inner(), cx),
            Act::Bytes(bytes) => self.has_bytes(bytes.into_inner(), cx),
            Act::Judged(said) => self.judged(said, cx),
            Act::Answered(saves_it) => self.answered(saves_it, cx),
            Act::ToMistake => self.goes_to_mistake(cx),
            Act::ByAdministrator(saved) => self.by_administrator(saved, cx),
            Act::ReadSaved => {
                self.told.saved = None;
                cx.touched(Touched::Status);
            }
            Act::Unsave => self.unsave(cx),
            Act::Unsaved(saved) => self.unsaved(saved, cx),
            Act::TookBack(found) => self.took_back(found.into_inner(), cx),
            Act::ToLine(line) => cx.touched(Touched::Told(DocChange::ToLine(line))),
            Act::ReadsAgain(reads) => {
                self.reads_again = reads;
                self.is_asked = reads;
                self.look(cx);
            }
            Act::Reread(value) => self.reread(value.value, cx),
            Act::Unread(value) => self.unread(value.value, cx),
            Act::Look => self.look(cx),
            Act::Looked(stamp, looked) => self.looked(stamp, looked.into_inner(), cx),
            Act::Moved(Moved { file, stamps }) => {
                if let Some(saves) = &mut self.saves {
                    // One in the Trash is the document's no more, which is
                    // written where it was if the person says so.
                    if file_work::trash::holds(&file.place().to_string_lossy()) {
                        saves.saving.held(Hold::Gone);
                        (saves.trouble, saves.in_trash) = (None, true);
                    } else {
                        saves.file = Some(file);
                        saves.moved_meanwhile = true;
                        saves.moved = stamps.or(saves.moved);
                        saves.stamp.into_iter().for_each(|stamp| saves.takes_stamp(stamp));
                        if saves.saving.is_held_by(Hold::Gone) {
                            saves.saving.is_free(now);
                            saves.check_file();
                        }
                    }
                }
                self.is_placed();
                cx.touched(Touched::Status);
            }
            Act::KeepMine => {
                if let Some(saves) = &mut self.saves {
                    saves.writes_over(now);
                }
                self.write_by_person(cx);
                cx.touched(Touched::Status);
            }
            Act::UseTheirs => self.use_theirs(cx),
            Act::Took(took) => self.took_theirs(took.into_inner(), cx),
            Act::Flatten => {
                if let Some(saves) = &mut self.saves {
                    saves.saving.flattens();
                }
                self.write_by_person(cx);
                cx.touched(Touched::Status);
            }
            Act::LeaveOut => self.leave_out(cx),
            Act::LeftOut(Ok(())) => self.let_go(cx),
            Act::LeftOut(Err(why)) => {
                if let Some(saves) = &mut self.saves {
                    saves.unkept = Some(why);
                }
                cx.touched(Touched::Status);
            }
            Act::Done => {}
            Act::Manner(manner) => {
                if let Some(saves) = &mut self.saves {
                    saves.means.manner = manner;
                }
                self.set_rules();
                cx.touched(Touched::Status);
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<Act<T>> {
        let next = self.saves.as_ref().and_then(|saves| saves.saving.next());
        // With the clock set back, `next` may be a long time off, which a
        // look at what is due makes good.
        Subscriptions::none()
            .add(next.map(|next| at(next, |_| Act::Due).in_background()))
            .add(next.map(|_| system::events(|_| Act::Due)))
    }

    fn declare(d: &mut Declare<Open<T>>) {
        d.reports_touched();
    }
}

impl<T: Document> ModelCommands for Act<T> {
    type Model = Open<T>;
}

impl<T: Document> Commands for Act<T> {
    own_commands! {
        "dukui-document.edited" => Edited,
        "dukui-document.put" => Put(value),
        "dukui-document.restore" => Restore(value, lossy),
        "dukui-document.due" => Due,
        "dukui-document.keep" => Keep,
        "dukui-document.left" => Left,
        "dukui-document.save" => Save,
        "dukui-document.save-as" => SaveAs(file, flattens),
        "dukui-document.went" => Went(done),
        "dukui-document.bytes" => Bytes(ready),
        "dukui-document.judged" => Judged(found),
        "dukui-document.answered" => Answered(is_yes),
        "dukui-document.to-mistake" => ToMistake,
        "dukui-document.by-administrator" => ByAdministrator(went),
        "dukui-document.read-saved" => ReadSaved,
        "dukui-document.unsave" => Unsave,
        "dukui-document.unsaved" => Unsaved(went),
        "dukui-document.took-back" => TookBack(took),
        "dukui-document.to-line" => ToLine(line),
        "dukui-document.reads-again" => ReadsAgain(does),
        "dukui-document.reread" => Reread(loaded),
        "dukui-document.unread" => Unread(loaded),
        "dukui-document.look" => Look,
        "dukui-document.looked" => Looked(stamp, looked),
        "dukui-document.moved" => Moved(moved),
        "dukui-document.keep-mine" => KeepMine,
        "dukui-document.use-theirs" => UseTheirs,
        "dukui-document.took" => Took(took),
        "dukui-document.flatten" => Flatten,
        "dukui-document.leave-out" => LeaveOut,
        "dukui-document.left-out" => LeftOut(kept),
        "dukui-document.done" => Done,
        "dukui-document.manner" => Manner(manner),
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    /// What names the step in which each replaces the document.
    fn message(&self) -> Option<Text> {
        let name = match self {
            Act::Look | Act::Looked(..) | Act::UseTheirs | Act::Took(_) => "reload",
            Act::Restore(..) => "restore",
            Act::Unsaved(_) | Act::TookBack(_) => "unsave",
            _ => return None,
        };
        Some(Text::message(format!("dukui-document-{name}")))
    }
}

impl<T: Document> PartialEq for Act<T> {
    fn eq(&self, other: &Act<T>) -> bool {
        match (self, other) {
            (Act::Reread(one), Act::Reread(other)) | (Act::Unread(one), Act::Unread(other)) => {
                one == other
            }
            (Act::Put(one), Act::Put(other)) | (Act::Restore(one, _), Act::Restore(other, _)) => {
                one == other
            }
            (Act::SaveAs(one, flattens), Act::SaveAs(other, others)) => {
                one == other && flattens == others
            }
            (Act::Moved(one), Act::Moved(other)) => one == other,
            (Act::LeftOut(one), Act::LeftOut(other)) => one == other,
            (Act::Went(one), Act::Went(other)) => one == other,
            (Act::Looked(_, one), Act::Looked(_, other)) => one == other,
            (Act::Took(one), Act::Took(other)) => one == other,
            (Act::Manner(one), Act::Manner(other)) => one == other,
            (Act::Bytes(one), Act::Bytes(other)) => one == other,
            (Act::Judged(one), Act::Judged(other)) => one == other,
            (Act::Answered(one), Act::Answered(other))
            | (Act::ReadsAgain(one), Act::ReadsAgain(other)) => one == other,
            (Act::ByAdministrator(one), Act::ByAdministrator(other))
            | (Act::Unsaved(one), Act::Unsaved(other)) => one == other,
            (Act::TookBack(one), Act::TookBack(other)) => one == other,
            (Act::ToLine(one), Act::ToLine(other)) => one == other,
            _ => Commands::id(self) == Commands::id(other),
        }
    }
}

impl<T: Document> fmt::Debug for Act<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Commands::id(self))
    }
}
