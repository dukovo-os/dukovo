// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A document's way from its file and to it (section 21.4 of the design).
//! Every function here waits for the disk, and is called in a task.
//!
//! [`read`] gives the document with what its file was then, and [`Job`]
//! writes it unless the file is something else now. A job does all that one
//! save takes, in an order that loses nothing whenever it is cut short: the
//! new file whole beside the old one, a version of what the file held, the
//! new one in the old one's place, and only then the draft's end. Where the
//! file cannot be written the same job writes the draft.
//!
//! A document's writes and the moves that its window makes of its file take
//! turns ([`Turns`]), so that no write puts a file where one was.

use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dukui_platform::files::{sync_folder, write_whole_unless};
use file_work::versions::Kept;

use super::contract::{Document, DocumentError, Loaded};
use super::drafts::{About, Draft, Tells};
use super::file::for_draft;
use super::keeper::{self, Keep};
use super::package::{Package, PackageWriter};
use super::raw::{self, Raw};
use super::streams::{DocumentReader, DocumentWriter};
use crate::file::{FileInfo, NotReplaced, Stamp};
use crate::{DateTime, FileError, FileErrorKind, FileKind, FileRef, FileSaving, Text};

/// How many times a file that changes as it is read is read again.
const READS: usize = 3;

/// The largest file that a draft is compared with, to see that undo took the
/// document back to what the file holds.
const COMPARED: u64 = 16 << 20;

/// What a file held.
pub(super) struct Found<T> {
    pub(super) loaded: Loaded<T>,
    pub(super) raw: Raw,
    pub(super) stamp: Stamp,
    /// When the file was written.
    pub(super) written: Option<DateTime>,
    /// Who may save it.
    pub(super) saving: FileSaving,
}

impl<T> Found<T> {
    /// The document, and what else was found with it.
    pub(super) fn apart(self) -> (T, Found<()>) {
        let Found { loaded, raw, stamp, written, saving } = self;
        let Loaded { document, lossy, only_read } = loaded;
        let loaded = Loaded { document: (), lossy, only_read };
        (document, Found { loaded, raw, stamp, written, saving })
    }
}

/// The file of a draft as it is now.
pub(crate) struct FileNow {
    pub(super) file: FileRef,
    /// None for one that is not there.
    pub(super) stamp: Option<Stamp>,
    pub(super) saving: FileSaving,
}

impl FileNow {
    /// A look at `file`.
    pub(super) fn of(file: FileRef) -> FileNow {
        let stamp = file.stamp().ok();
        let known = stamp.filter(|_| !file.path().is_dir());
        let saving = known.and_then(|_| saving(&file).ok()).unwrap_or(FileSaving::Freely);
        FileNow { file, stamp, saving }
    }
}

/// The kind a `T` is read as from `file`: one that it says it reads, or for
/// another file that the person opened all the same, its first.
pub(super) fn kind_read<T: Document>(file: &FileRef) -> FileKind {
    let (name, of_name) = (file.name(), file.kind());
    let reads = T::reads();
    let taken = reads.iter().find(|kind| kind.takes(&name, of_name));
    taken.or(reads.first()).copied().unwrap_or(of_name)
}

/// The kind a `T` is written as to `file`; none if it can be read alone.
pub(super) fn kind_written<T: Document>(file: &FileRef) -> Option<FileKind> {
    let (name, of_name) = (file.name(), file.kind());
    let writes = T::writes();
    let own = writes.iter().find(|kind| kind.takes(&name, of_name)).copied();
    // A file of no kind the document knows is written as what it was read
    // as.
    own.or_else(|| writes.into_iter().find(|kind| kind.is_same(kind_read::<T>(file))))
}

/// The document in `file`.
pub(super) fn read<T: Document>(file: &FileRef) -> Result<Found<T>, DocumentError> {
    let kind = kind_read::<T>(file);
    let mut tries = 0;
    loop {
        tries += 1;
        let ((loaded, raw), before, saving) = if kind.is_package() {
            let before = file.stamp().map_err(DocumentError::of_file)?;
            let loaded = T::read_package(&Package::at(file.path()), &kind)?;
            ((loaded, Raw::of_package()), before, FileSaving::Freely)
        } else {
            let (opened, before) = file.open_stamped().map_err(DocumentError::of_file)?;
            let read = read_open(&opened, kind)?;
            (read, before, saving(file).map_err(DocumentError::of_file)?)
        };
        let stamp = file.stamp().map_err(DocumentError::of_file)?;
        if stamp == before || tries == READS {
            // The last try's own stamp, so that the change is found later.
            return Ok(Found { loaded, raw, stamp: before, written: written(file), saving });
        }
    }
}

/// How `file`, which is no package, can be saved. One that an administrator
/// saves is read for that: what they say yes to goes for what it held then.
pub(super) fn saving(file: &FileRef) -> Result<FileSaving, FileError> {
    let saving = file.saving_blocking()?;
    if saving == FileSaving::AsAdministrator {
        file.read_blocking()?;
    }
    Ok(saving)
}

/// The document in `file`, which is open and of `kind`, and its bytes.
fn read_open<T: Document>(
    file: &Arc<File>,
    kind: FileKind,
) -> Result<(Loaded<T>, Raw), DocumentError> {
    let loaded = T::read_from(&mut DocumentReader::new(Arc::clone(file)), &kind)?;
    Ok((loaded, Raw::of_file(file, kind)))
}

/// The document in a version of `file`, which `version` reads.
pub(super) fn read_version<T: Document>(file: &FileRef, version: File) -> raw::Version<T> {
    read_open(&version.into(), kind_read::<T>(file))
}

/// When `file` was written.
pub(super) fn written(file: &FileRef) -> Option<DateTime> {
    file.metadata_blocking().ok().as_ref().and_then(FileInfo::modified)
}

/// The document as the bytes of a file of `kind`, as an export or a version
/// has it.
pub(super) fn bytes<T: Document>(document: &T, kind: FileKind) -> Result<Vec<u8>, DocumentError> {
    let mut writer = DocumentWriter::to_memory();
    document.write_to(&mut writer, &kind, None)?;
    Ok(writer.into_bytes())
}

/// Writes `document` to `path` as a draft's content. Before that is in its
/// place, `says` is told whether a text in it is in another encoding than the
/// document's.
pub(super) fn write_draft<T: Document>(
    document: &T,
    path: &Path,
    kind: FileKind,
    says: impl FnOnce(bool) -> io::Result<()>,
) -> Result<(), DocumentError> {
    if kind.is_package() {
        let mut writer = PackageWriter::to(path.to_path_buf()).map_err(DocumentError::of_file)?;
        let (written, respelled) = for_draft(|| document.write_package(&mut writer, &kind));
        written?;
        says(respelled)?;
        return writer.finish().map_err(DocumentError::of_file);
    }
    let mut refused = None;
    let filled = |file: &mut File| {
        let mut writer = DocumentWriter::to(file);
        let (written, respelled) = for_draft(|| document.write_draft(&mut writer, &kind));
        written.map_err(|error| set_aside(error, &mut refused))?;
        writer.finish()?;
        says(respelled)
    };
    let written = write_whole_unless(path, filled, |_| true, |made, path| fs::rename(made, path));
    written.map(drop).map_err(|error| refused.unwrap_or_else(|| error.into()))
}

/// The document of a draft's content at `path`, and its bytes.
pub(super) fn read_draft<T: Document>(
    path: &Path,
    kind: FileKind,
) -> Result<(T, Raw), DocumentError> {
    if kind.is_package() {
        let loaded = T::read_package(&Package::at(path.to_path_buf()), &kind)?;
        return Ok((loaded.document, Raw::of_package()));
    }
    let file = File::open(path)?.into();
    let document = T::read_draft(&mut DocumentReader::new(Arc::clone(&file)), &kind)?;
    Ok((document, Raw::of_file(&file, kind)))
}

/// Writes all of `document` to `file`, for which `before` reads what is
/// there now.
fn fill<T: Document>(
    document: &T,
    file: &mut File,
    kind: FileKind,
    before: Option<&mut DocumentReader>,
) -> Result<(), DocumentError> {
    let mut writer = DocumentWriter::to(file);
    document.write_to(&mut writer, &kind, before)?;
    Ok(writer.finish()?)
}

/// Keeps `error` in `refused` while an error of the system's stands for it
/// in the functions that write files.
fn set_aside(error: DocumentError, refused: &mut Option<DocumentError>) -> io::Error {
    *refused = Some(error);
    io::Error::other("the document did not write itself")
}

/// Whose turn it is with a document's file.
#[derive(Clone, Debug, Default)]
pub(super) struct Turns(Arc<Turn>);

#[derive(Debug, Default)]
struct Turn {
    file: Mutex<()>,
    /// Counts the times its window moved the file.
    moves: AtomicU64,
}

impl Turns {
    /// Waits for the others, and holds the file until it is dropped.
    fn take(&self) -> MutexGuard<'_, ()> {
        self.0.file.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How often the file was moved. It waits for nobody.
    pub(super) fn moves(&self) -> u64 {
        self.0.moves.load(Ordering::Acquire)
    }

    /// Has `moves` move `file`, and gives where it is then.
    pub(super) fn moved<E>(
        &self,
        file: &FileRef,
        moves: impl FnOnce() -> Result<FileRef, E>,
    ) -> Result<Moved, E> {
        let _turn = self.take();
        let was = file.stamp().ok();
        let file = moves()?;
        self.0.moves.fetch_add(1, Ordering::Release);
        let now = file.stamp().ok();
        Ok(Moved { file, stamps: was.zip(now) })
    }
}

/// Where a document's file is after its window moved it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moved {
    pub(super) file: FileRef,
    /// What the file was before that and after it: on another drive it is a
    /// copy.
    pub(super) stamps: Option<(Stamp, Stamp)>,
}

/// The file a document is written to.
pub(super) struct Target {
    pub(super) file: FileRef,
    pub(super) kind: FileKind,
    /// What it was as the document was read from it or written to it last;
    /// none to write over whatever is there.
    pub(super) stamp: Option<Stamp>,
    /// How often the file had been moved as the write was begun; none for one
    /// that is not the document's yet.
    pub(super) moves: Option<u64>,
    /// The file that holds the document as it was read or written last, and
    /// what that was then, for a format that takes over what did not change.
    pub(super) previous: Option<(FileRef, Stamp)>,
    /// Who keeps its versions, if any are kept.
    pub(super) keeper: Option<Arc<dyn Keep>>,
    /// The version to keep of it before it is written.
    pub(super) before: Option<Kept>,
    /// Whether it is written only once that version is kept.
    pub(super) must_keep: bool,
    /// Whether the person saved, which keeps a version of what they saved.
    pub(super) by_person: bool,
    /// Whether the disk did not say that the last write is there after a
    /// power cut. The file is written again then, whatever it holds.
    pub(super) may_not_last: bool,
    /// The file that this must not be, by whatever name, and why: the
    /// document has only a part of it.
    pub(super) spares: Option<(FileRef, Text)>,
}

/// One write of a document.
pub(super) struct Job<T> {
    pub(super) document: T,
    pub(super) to: To,
    /// Where the draft is, if one may be kept, and what to say in it.
    pub(super) draft: Option<(Draft, About)>,
    /// What tells of it once it is written, or gone.
    pub(super) tells: Option<Tells>,
    pub(super) turns: Turns,
}

pub(super) enum To {
    File(Target),
    /// The draft alone. With a target, its file is looked at first: it may
    /// hold the document as it is, once undo took it back.
    Draft(Option<Target>),
    /// Nowhere any more: an administrator had this file hold these bytes.
    Taken(FileRef, Vec<u8>),
    /// The draft, since the file could not be written for this reason.
    Not(NotInFile),
}

/// How a write went.
pub(super) enum Done {
    /// The file holds the document, and there is no draft.
    InFile { stamp: Stamp, written: Option<DateTime> },
    /// The draft holds it.
    InDraft,
    /// The file does not, and whether the draft does.
    NotInFile { why: NotInFile, in_draft: bool },
    /// Nothing does.
    Nowhere(DocumentError),
}

/// How a file was not written.
pub(super) struct NotInFile {
    pub(super) why: NotWritten,
    /// What the file is now, if the write changed it all the same: some
    /// members of a package are in place, or the disk did not say that the
    /// file will last.
    pub(super) stamp: Option<Stamp>,
}

/// Why a file was not written.
pub(super) enum NotWritten {
    /// Another program changed it.
    Changed,
    /// It is not there any more, or has another name.
    Gone,
    /// What it holds would be lost, since there is no version of it, for
    /// this reason.
    NotKept(Box<Text>),
    Failed(Box<DocumentError>),
}

impl From<NotWritten> for NotInFile {
    fn from(why: NotWritten) -> NotInFile {
        NotInFile { why, stamp: None }
    }
}

impl From<DocumentError> for NotInFile {
    fn from(error: DocumentError) -> NotInFile {
        NotWritten::Failed(Box::new(error)).into()
    }
}

impl From<FileError> for NotInFile {
    fn from(error: FileError) -> NotInFile {
        DocumentError::of_file(error).into()
    }
}

impl<T: Document> Job<T> {
    pub(super) fn run(self) -> Done {
        let Job { document, to, draft, tells, turns } = self;
        let _turn = turns.take();
        let (file, why) = match to {
            // The file is not where the document knew it to be.
            To::File(target) if target.moves.is_some_and(|before| turns.moves() != before) => {
                (None, Some(NotWritten::Gone.into()))
            }
            To::File(target) => {
                let draft = draft.as_ref().map(|(draft, _)| draft);
                match target.write(&document, draft) {
                    Ok(stamp) => (Some((target.file.clone(), stamp, Some(target))), None),
                    Err(why) => (None, Some(why)),
                }
            }
            To::Draft(Some(target)) => {
                let holds = target.holds(&document);
                (holds.map(|stamp| (target.file.clone(), stamp, Some(target))), None)
            }
            To::Draft(None) => (None, None),
            To::Taken(file, bytes) => match taken(&file, &bytes) {
                Ok(stamp) => (Some((file, stamp, None)), None),
                Err(why) => (None, Some(why)),
            },
            To::Not(why) => (None, Some(why)),
        };
        if let Some((file, stamp, target)) = file {
            if let Some((draft, _)) = draft
                && draft.remove()
            {
                tells.iter().for_each(Tells::tell);
            }
            // The draft went first: one that is found with a file that is not
            // as it says is taken for a change of another program's.
            if let Some(target) = target.filter(|target| target.by_person) {
                // The versions' view says why there is none.
                let _ = target.keep(Kept::Saved);
            }
            return Done::InFile { stamp, written: written(&file) };
        }
        let kept = draft.map(|(draft, mut about)| {
            if let Some(stamp) = why.as_ref().and_then(|why| why.stamp) {
                (about.stamp, about.may_not_last) = (Some(stamp.keep()), true);
            }
            draft.write(&document, &about)
        });
        if kept.is_some() {
            tells.iter().for_each(Tells::tell);
        }
        match (why, kept) {
            (Some(why), kept) => {
                Done::NotInFile { why, in_draft: kept.is_some_and(|kept| kept.is_ok()) }
            }
            (None, Some(Err(error))) => Done::Nowhere(error),
            (None, _) => Done::InDraft,
        }
    }
}

/// What `file` is, which an administrator had hold `bytes`. It is read for
/// that, so that they can be asked again.
fn taken(file: &FileRef, bytes: &[u8]) -> Result<Stamp, NotInFile> {
    let before = file.stamp()?;
    let is_as_saved = file.read_blocking()? == bytes && file.stamp()? == before;
    if is_as_saved { Ok(before) } else { Err(NotWritten::Changed.into()) }
}

/// Fails for a `file` that is another now than `before`, or gone.
pub(super) fn is_still(file: &FileRef, before: Stamp) -> Result<(), NotInFile> {
    match file.stamp() {
        Ok(now) if now == before => Ok(()),
        Ok(_) => Err(NotWritten::Changed.into()),
        Err(error) if error.kind() == FileErrorKind::NotFound => Err(NotWritten::Gone.into()),
        Err(error) => Err(error.into()),
    }
}

impl Target {
    /// Writes `document` to the file, whose `draft` is to go after that.
    pub(super) fn write<T: Document>(
        &self,
        document: &T,
        draft: Option<&Draft>,
    ) -> Result<Stamp, NotInFile> {
        if let Some((spared, why)) = &self.spares
            && is_one_file(&self.file, spared)
        {
            return Err(DocumentError::new(why.clone()).into());
        }
        if self.kind.is_package() {
            let stamp = self.write_package(document)?;
            draft.into_iter().for_each(|draft| draft.is_written_as(stamp.keep()));
            Ok(stamp)
        } else {
            self.write_file(document, draft)
        }
    }

    fn write_file<T: Document>(
        &self,
        document: &T,
        draft: Option<&Draft>,
    ) -> Result<Stamp, NotInFile> {
        let (mut refused, mut not_kept, mut same) = (None, None, None);
        let written = self.file.replace(self.stamp, |new| {
            let mut previous = self.previous();
            fill(document, new, self.kind, previous.as_mut())
                .map_err(|error| set_aside(error, &mut refused))?;
            if let Some(draft) = draft {
                draft.is_written_as(self.file.stamp_of(&new.metadata()?).keep());
            }
            let path = self.file.path();
            let Ok(mut there) = File::open(&path) else { return Ok(()) };
            if !self.may_not_last && holds_the_same(new, &mut there)? {
                // It may be there only since a write that did not last.
                there.sync_all()?;
                path.parent().map_or(Ok(()), sync_folder)?;
                same = Some(self.file.stamp_of(&there.metadata()?));
                return Err(io::Error::other("the file holds the document already"));
            }
            if let Some(why) = self.before.filter(|_| there.metadata().is_ok_and(|m| m.len() > 0))
                && let Err(why) = self.keep(why)
                && self.must_keep
            {
                not_kept = Some(why);
                return Err(io::Error::other("no version was kept of the file"));
            }
            Ok(())
        });
        let error = match written {
            Ok(stamp) => return Ok(stamp),
            Err(error) => error,
        };
        if let Some(stamp) = same {
            return Ok(stamp);
        }
        if let Some(error) = refused {
            return Err(error.into());
        }
        if let Some(why) = not_kept {
            return Err(NotWritten::NotKept(Box::new(why)).into());
        }
        Err(match error {
            NotReplaced::Changed => NotWritten::Changed.into(),
            NotReplaced::Gone => NotWritten::Gone.into(),
            NotReplaced::Failed(error) => error.into(),
            NotReplaced::Unsure(stamp, error) => NotInFile { stamp: Some(stamp), ..error.into() },
        })
    }

    fn write_package<T: Document>(&self, document: &T) -> Result<Stamp, NotInFile> {
        self.is_as_it_was()?;
        let mut writer = PackageWriter::to(self.file.path())?;
        document.write_package(&mut writer, &self.kind)?;
        // Writing it may have taken a while.
        self.is_as_it_was()?;
        writer
            .finish()
            .map_err(|error| NotInFile { stamp: self.file.stamp().ok(), ..error.into() })?;
        Ok(self.file.stamp()?)
    }

    /// Fails for a package that is another now, or gone.
    fn is_as_it_was(&self) -> Result<(), NotInFile> {
        self.stamp.map_or(Ok(()), |before| is_still(&self.file, before))
    }

    /// What reads the document as it was written last, if that is as it was.
    fn previous(&self) -> Option<DocumentReader> {
        let (file, stamp) = self.previous.as_ref()?;
        let (opened, now) = file.open_stamped().ok()?;
        (now == *stamp).then(|| DocumentReader::new(opened))
    }

    /// Keeps a version of what the file holds, or says why there is none.
    fn keep(&self, why: Kept) -> Result<(), Text> {
        if self.kind.is_package() {
            return Err(keeper::never());
        }
        self.keeper.as_ref().ok_or_else(keeper::none)?.keep(&self.file, why)
    }

    /// What the file is, if it is what it was and holds just what would be
    /// written.
    fn holds<T: Document>(&self, document: &T) -> Option<Stamp> {
        let now = self.file.stamp().ok().filter(|now| Some(*now) == self.stamp)?;
        holds(&self.file, self.kind, document).then_some(now)
    }
}

/// Whether both lead to one file, through links or not.
fn is_one_file(one: &FileRef, other: &FileRef) -> bool {
    let leads_to = |file: &FileRef| fs::canonicalize(file.path()).ok();
    one.path() == other.path() || leads_to(one).is_some_and(|one| Some(one) == leads_to(other))
}

/// Whether `file` holds just what `document` is written as in a file of
/// `kind`. Of a large file or a package it says no without a look.
pub(super) fn holds<T: Document>(file: &FileRef, kind: FileKind, document: &T) -> bool {
    let small = fs::metadata(file.path()).is_ok_and(|there| there.len() <= COMPARED);
    if kind.is_package() || !small {
        return false;
    }
    let Ok(bytes) = bytes(document, kind) else { return false };
    file.read_blocking().is_ok_and(|there| there == bytes)
}

/// Whether `one` and `other` hold the same bytes.
fn holds_the_same(one: &mut File, other: &mut File) -> io::Result<bool> {
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    one.rewind()?;
    other.rewind()?;
    let (mut one, mut other) = (io::BufReader::new(one), io::BufReader::new(other));
    let (mut ours, mut theirs) = ([0; 8192], [0; 8192]);
    loop {
        let read = one.read(&mut ours)?;
        if read == 0 {
            return Ok(true);
        }
        match other.read_exact(&mut theirs[..read]) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            done => done?,
        }
        if ours[..read] != theirs[..read] {
            return Ok(false);
        }
    }
}
