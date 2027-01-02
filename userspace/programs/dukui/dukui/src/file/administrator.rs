// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files that the person may read and not change, as the system's settings
//! are (ADR 1351): how one can be saved ([`FileRef::saving`]), and what is
//! said of a save that asks for an administrator and of a check by the
//! program that reads the file.
//!
//! DukUI writes no such file. It hands docd(8) the new text and the hash of
//! what the app read, and the system asks the person in its own words. The
//! calls are in `cx/administrator.rs` and their work is in
//! `runtime/administrator.rs`.
//!
//! A save is refused as [`NotSaved::Changed`] when the app has not read the
//! file whole by the [`FileRef`] it saves with ([`FileRef::read`]): that is
//! where the hash is from. The app's log says so then.

use std::fmt;
use std::fs;

use file_work::apps::{self, Refused, SaveReply};
use file_work::places::Keeper;
use file_work::write::{Check, Hash, Mistake, Never, NoSave, Saving, TEXT_MAX};
use sha2::{Digest, Sha256};

use super::job::on_pool;
use super::service::{self, NotDone, OpenLink, sealed};
use super::{FileError, FileRef};
use crate::recording::kept::{own_lists, own_record, own_variants};
use crate::{Reason, Text, log};

/// How the text of a file can be saved that the app may change
/// ([`FileRef::may_change`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSaving {
    /// By [`FileRef::write`], as any other.
    Freely,
    /// By [`Cx::save_as_administrator`](crate::Cx::save_as_administrator):
    /// the person is an administrator, and is asked each time.
    AsAdministrator,
    /// By an administrator, and the person is none: they can read it, and
    /// save what they make of it elsewhere.
    NotAdministrator,
    /// By nobody, an administrator neither.
    Never(NeverSaved),
}

/// Why nobody saves a file by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NeverSaved {
    /// It is part of the system, which updates replace.
    OfSystem,
    /// It is part of an app.
    OfApp,
    /// It is a link, which leads to this path: that file can be opened.
    Link(String),
    /// It has several names, and the others would keep the old text.
    Names,
    /// It is no file with a text.
    Special,
    /// It is larger than 20 MB.
    TooLarge,
}

/// Why a file was not saved as an administrator. It is as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// Another program changed the file since the app read it, before or
    /// while the person was asked.
    Changed,
    /// The person said no, or did not answer.
    Canceled,
    /// The person is no administrator. They were not asked.
    NotAdministrator,
    /// The app may not have them asked for this: a client or a web page set
    /// it going, or the file is not in the app's hands.
    NotAllowed,
    /// They are being asked already, or closed the question too often just
    /// now.
    Busy,
    /// Nobody saves this file by hand.
    Never(NeverSaved),
    /// The new file could not have the owner and the rights of the old one.
    NotKept,
    /// The disk is full.
    Full,
    /// Something else, which the app's log says.
    Failed,
}

/// A file that was saved as an administrator, by which
/// [`Cx::undo_as_administrator`](crate::Cx::undo_as_administrator) takes that
/// back. The system keeps what the last few files held before until the
/// person signs out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedAsAdministrator {
    file: FileRef,
    act: u64,
}

impl SavedAsAdministrator {
    pub(crate) fn new(file: FileRef, act: u64) -> SavedAsAdministrator {
        SavedAsAdministrator { file, act }
    }

    /// The number that docd has it by.
    #[cfg(feature = "testing")]
    pub(crate) fn act(&self) -> u64 {
        self.act
    }

    /// The file.
    #[must_use]
    pub fn file(&self) -> &FileRef {
        &self.file
    }
}

/// A program of the system's that can say what is wrong with a text before
/// that is the file which the program reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileCheck {
    /// The file of the service of this name, by `service check`.
    Service(String),
    /// The settings of the SSH server, by `sshd -t`.
    Sshd,
}

/// One mistake that a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMistake {
    /// The line it is on, from 1, if it is on one.
    pub line: Option<u32>,
    /// Which character of the line it begins at, from 1, if that is known.
    pub column: Option<u32>,
    /// What is wrong, in the program's own words.
    pub words: String,
}

/// Why a text was not checked, which says nothing of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotChecked {
    /// The app has a check running, or the system has too many.
    Busy,
    /// The program is not there or did not end, which the app's log says.
    Failed,
}

own_variants!(FileSaving { Freely, AsAdministrator, NotAdministrator; Never(why) });
own_variants!(NeverSaved { OfSystem, OfApp, Names, Special, TooLarge; Link(leads) });
own_variants!(NotSaved {
    Changed, Canceled, NotAdministrator, NotAllowed, Busy, NotKept, Full, Failed;
    Never(why)
});
own_record!(SavedAsAdministrator { file, act });
own_record!(FileMistake { line, column, words });
own_lists!(FileMistake);
own_variants!(NotChecked { Busy, Failed });

impl From<Never> for NeverSaved {
    fn from(never: Never) -> NeverSaved {
        match never {
            Never::Kept(Keeper::System | Keeper::Home | Keeper::HomeFolder) => NeverSaved::OfSystem,
            Never::Kept(Keeper::App) => NeverSaved::OfApp,
            Never::Link(leads) => NeverSaved::Link(leads),
            Never::Names => NeverSaved::Names,
            // A place on another computer or a phone is a folder.
            Never::Special | Never::Kept(Keeper::Device) => NeverSaved::Special,
            Never::TooLarge => NeverSaved::TooLarge,
        }
    }
}

impl From<Saving> for FileSaving {
    fn from(saving: Saving) -> FileSaving {
        match saving {
            Saving::Freely => FileSaving::Freely,
            Saving::AsAdministrator => FileSaving::AsAdministrator,
            Saving::NotAdministrator => FileSaving::NotAdministrator,
            Saving::Never(never) => FileSaving::Never(never.into()),
        }
    }
}

impl From<NoSave> for NotSaved {
    fn from(why: NoSave) -> NotSaved {
        match why {
            NoSave::Changed => NotSaved::Changed,
            NoSave::Canceled => NotSaved::Canceled,
            NoSave::NotAdministrator => NotSaved::NotAdministrator,
            NoSave::Busy => NotSaved::Busy,
            NoSave::Never(never) => NotSaved::Never(never.into()),
            NoSave::NotKept => NotSaved::NotKept,
            NoSave::Full => NotSaved::Full,
            NoSave::NoScreen | NoSave::Failed(_) => failed(&format_args!("{why:?}")),
        }
    }
}

impl From<NotDone> for NotSaved {
    fn from(why: NotDone) -> NotSaved {
        match why {
            NotDone::Refused(Refused::NotAllowed | Refused::NotYours | Refused::Unknown) => {
                NotSaved::NotAllowed
            }
            NotDone::Refused(Refused::TooMany) => NotSaved::Busy,
            _ => failed(&why),
        }
    }
}

fn failed(why: &dyn fmt::Display) -> NotSaved {
    log::info(format_args!("a file was not saved as an administrator: {why}"));
    NotSaved::Failed
}

impl From<Mistake> for FileMistake {
    fn from(Mistake { line, column, words }: Mistake) -> FileMistake {
        FileMistake { line, column, words }
    }
}

impl From<FileCheck> for Check {
    fn from(check: FileCheck) -> Check {
        match check {
            FileCheck::Service(name) => Check::Service(name),
            FileCheck::Sshd => Check::Sshd,
        }
    }
}

impl Reason for NeverSaved {
    fn reason(&self) -> Text {
        Text::message(match self {
            NeverSaved::OfSystem => "dukui-save-never-system",
            NeverSaved::OfApp => "dukui-save-never-app",
            NeverSaved::Link(leads) => {
                return Text::message("dukui-save-never-link").arg("path", leads.clone());
            }
            NeverSaved::Names => "dukui-save-never-names",
            NeverSaved::Special => "dukui-save-never-special",
            NeverSaved::TooLarge => "dukui-save-never-too-large",
        })
    }
}

impl Reason for NotSaved {
    fn reason(&self) -> Text {
        Text::message(match self {
            NotSaved::Changed => "dukui-save-changed",
            NotSaved::Canceled => "dukui-save-canceled",
            NotSaved::NotAdministrator => "dukui-save-not-administrator",
            NotSaved::NotAllowed => "dukui-save-not-allowed",
            NotSaved::Busy => "dukui-save-busy",
            NotSaved::Never(never) => return never.reason(),
            NotSaved::NotKept => "dukui-save-not-kept",
            NotSaved::Full => "dukui-file-full",
            NotSaved::Failed => "dukui-save-failed",
        })
    }
}

impl Reason for NotChecked {
    fn reason(&self) -> Text {
        Text::message(match self {
            NotChecked::Busy => "dukui-check-busy",
            NotChecked::Failed => "dukui-check-failed",
        })
    }
}

/// The hash by which docd tells whether a file is still the one that was read.
pub(super) fn hash(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

/// What an app has the system ask or say, as the blocking work it is.
impl FileRef {
    /// How the file's text can be saved, by a look at the file: it is told
    /// before the person begins to write in it. A file that the app may not
    /// change ([`FileRef::may_change`]) is saved elsewhere, whatever this
    /// says.
    ///
    /// # Errors
    ///
    /// [`FileError`] when the file is gone or the system refuses.
    pub async fn saving(&self) -> Result<FileSaving, FileError> {
        let file = self.clone();
        on_pool(move || file.saving_blocking()).await
    }

    /// [`FileRef::saving`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileRef::saving`].
    pub fn saving_blocking(&self) -> Result<FileSaving, FileError> {
        let path = self.locate_for_change()?;
        #[cfg(any(test, feature = "testing"))]
        if let Some(saving) = said::saving(&path) {
            return Ok(saving);
        }
        let service = self.service();
        let asked = service.as_ref().and_then(|service| Some((service, service.saves(&path)?)));
        let Some((service, file)) = asked else {
            return Ok(FileSaving::Freely);
        };
        let what = "how a file can be saved is not known";
        let saving = file.map_err(NotDone::from).and_then(|file| service.saving(file));
        Ok(service::or_said(what, saving).map_or(FileSaving::Freely, <_>::from))
    }

    /// The hash of what the app read or wrote last by it, if that was the
    /// whole file. A later read takes its place, so whoever is to save what
    /// they made of this one asks for it before that.
    pub(crate) fn was_read(&self) -> Option<Hash> {
        self.state().read
    }

    /// Has an administrator asked to let `bytes` be what the file holds, if
    /// that is still what has the hash `was`. `link` ends the question when
    /// nobody waits for the answer.
    pub(crate) fn save_as_administrator(
        &self,
        was: Option<Hash>,
        bytes: &[u8],
        link: &OpenLink,
    ) -> Result<SavedAsAdministrator, NotSaved> {
        let path = self.locate_for_change().map_err(|error| failed(&error))?;
        let service = self.service();
        let asked = service.as_ref().and_then(|service| Some((service, service.saves(&path)?)));
        let Some((service, file)) = asked else {
            log::info(format_args!("the file service has no say in how this file is saved"));
            return Err(NotSaved::NotAllowed);
        };
        if bytes.len() as u64 > TEXT_MAX {
            return Err(NotSaved::Never(NeverSaved::TooLarge));
        }
        let Some(was) = was else {
            log::info(format_args!("the app saves a file that it did not read whole"));
            return Err(NotSaved::Changed);
        };
        let file = file.map_err(|error| failed(&error))?;
        let text = sealed(bytes).map_err(|error| failed(&error))?;
        let ask = apps::Ask::Write { file, hash: was };
        let act = written(service.asks(ask, Some(&text), link))?;
        self.is_saved(Some(hash(bytes)));
        Ok(SavedAsAdministrator::new(self.clone(), act))
    }

    /// Takes the file for the one that is at its path, which another program
    /// wrote for the app: it holds what has the hash `read`, if that is known.
    pub(super) fn is_saved(&self, read: Option<Hash>) {
        let path = self.path();
        if let Ok(metadata) = fs::metadata(&path) {
            self.take(&path, &metadata);
        }
        self.state().read = read;
    }
}

impl SavedAsAdministrator {
    /// Has an administrator asked to let the file hold what it did before.
    pub(crate) fn undo(&self, link: &OpenLink) -> Result<SavedAsAdministrator, NotSaved> {
        let service = self.file.service().ok_or(NotSaved::NotAllowed)?;
        let act = written(service.asks(apps::Ask::Unwrite { act: self.act }, None, link))?;
        // Only docd has what is there, until the app reads it.
        self.file.is_saved(None);
        Ok(SavedAsAdministrator::new(self.file.clone(), act))
    }
}

/// What docd's answer says of a save.
fn written(answer: Result<SaveReply, NotDone>) -> Result<u64, NotSaved> {
    match answer? {
        SaveReply::Written(act) => Ok(act),
        SaveReply::NotWritten(why) => Err(why.into()),
        SaveReply::Refused(why) => Err(NotDone::Refused(why).into()),
        SaveReply::Checked(_) => Err(service::unknown().into()),
    }
}

/// What `check` finds in `bytes`, by the docd of who runs the app.
pub(crate) fn check(
    check: FileCheck,
    bytes: &[u8],
    link: &OpenLink,
) -> Result<Vec<FileMistake>, NotChecked> {
    let failed = |why: &dyn fmt::Display| {
        log::info(format_args!("a text was not checked: {why}"));
        NotChecked::Failed
    };
    let Some(service) = service::Service::of_the_person() else {
        return Err(failed(&"there is no file service"));
    };
    let text = sealed(bytes).map_err(|error| failed(&error))?;
    match service.asks(apps::Ask::Check(check.into()), Some(&text), link) {
        Ok(SaveReply::Checked(mistakes)) => {
            Ok(mistakes.into_iter().map(FileMistake::from).collect())
        }
        Ok(SaveReply::Refused(Refused::Busy | Refused::TooMany)) => Err(NotChecked::Busy),
        Ok(SaveReply::Refused(why)) => Err(failed(&NotDone::Refused(why))),
        Ok(SaveReply::Written(_) | SaveReply::NotWritten(_)) => Err(failed(&service::unknown())),
        Err(why) => Err(failed(&why)),
    }
}

/// What a test says of its files.
#[cfg(any(test, feature = "testing"))]
pub(crate) mod said {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

    use super::FileSaving;

    /// By the files' paths, which are of one test each. The pool's threads
    /// ask for it, and know of no test.
    static SAID: LazyLock<Mutex<HashMap<PathBuf, FileSaving>>> = LazyLock::new(Mutex::default);

    fn said() -> MutexGuard<'static, HashMap<PathBuf, FileSaving>> {
        SAID.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn saving(path: &Path) -> Option<FileSaving> {
        said().get(path).cloned()
    }

    /// Has the file at `path` be saved as `saving` says.
    pub(crate) fn is_saved_by(path: &Path, saving: FileSaving) {
        said().insert(path.to_owned(), saving);
    }
}
