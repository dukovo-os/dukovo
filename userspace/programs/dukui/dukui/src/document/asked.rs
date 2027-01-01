// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A save that others have a say in (section 21.4 of the design): the program
//! that reads the file looks at the document first ([`SystemFile`]), and an
//! administrator is asked where the file belongs to the system.
//!
//! Such a file is written only as the person presses Save, and until then a
//! draft has the document. The save takes these steps, each of which comes
//! back as an [`Act`]: the document as bytes (`Bytes`), what the program says
//! of them (`Judged`), and the administrator's answer (`ByAdministrator`).
//! `disk.rs` takes it up from there, whether it went well or not. While it
//! goes on, [`Saving`](super::saving::Saving) has a write under way, so that
//! no other begins. The others take their time, and the draft has the document
//! before they are asked.
//!
//! What an administrator says yes to goes for what the document was made of:
//! the hash of that is taken as the save begins, since another look at the file
//! may read what somebody else wrote.
//!
//! A save that ends with nothing written and nothing said was answered with
//! no.

use file_work::write::Hash;

use super::contract::{Document, DocumentError};
use super::disk::{self, Found, NotInFile, NotWritten};
use super::doc::DocChange;
use super::drafts::Tells;
use super::open::{Act, NotAs, Open, Saves, Touched};
use super::raw;
use super::saving::{Save, To};
use crate::cx::ModelCx;
use crate::recording::kept::{self, Own, Unkept};
use crate::{FileMistake, FileSaving, NotChecked, NotSaved, Reason, SavedAsAdministrator, Text};

/// What others said of the document as it was to be saved last.
#[derive(Default)]
pub(super) struct Told {
    /// What the program that reads the file found wrong with it.
    pub(super) mistakes: Vec<FileMistake>,
    /// Why the program was not asked, if it was not.
    pub(super) unchecked: Option<NotChecked>,
    /// The revision that the person is asked about: whether it is saved
    /// though the program cannot use it, or though nobody knows.
    pub(super) asks: Option<u64>,
    /// The revision that they said yes to.
    anyway: Option<u64>,
    /// The save that is to be told of, until the next.
    pub(super) saved: Option<WasSaved>,
}

/// A save of a file of the system's.
pub(super) struct WasSaved {
    /// What takes it back, if an administrator said yes to it.
    pub(super) by_administrator: Option<SavedAsAdministrator>,
}

/// What is being saved while others are asked.
pub(super) struct Handed<T> {
    document: T,
    to: To,
    /// The revision of the document that this is.
    revision: u64,
    /// Whether only a client or a web page had it saved.
    is_outside: bool,
    ready: Ready,
    by_administrator: Option<SavedAsAdministrator>,
}

/// What the others are asked about.
#[derive(Default)]
pub(super) struct Ready {
    bytes: Vec<u8>,
    /// The hash of what the file held, for an administrator.
    was: Option<Hash>,
}

/// As of a file that is read (`raw.rs`), a recording holds the bytes of a
/// small one alone.
impl Own for Ready {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        if self.bytes.len() as u64 > raw::MOST {
            return Err(Unkept("a document of more than 4 MB"));
        }
        kept::record([
            ("bytes", self.bytes.keep()),
            ("was", self.was.map(|was| was.to_vec()).keep()),
        ])
    }

    fn back(from: &serde_json::Value) -> Option<Ready> {
        let was: Option<Vec<u8>> = Own::back(from.get("was")?)?;
        let was = was.map(Hash::try_from).transpose().ok()?;
        Some(Ready { bytes: Own::back(from.get("bytes")?)?, was })
    }
}

impl<T> Handed<T> {
    /// What there is to tell of it once the file has it.
    pub(super) fn done(self) -> WasSaved {
        WasSaved { by_administrator: self.by_administrator }
    }
}

impl Saves {
    pub(super) fn needs_administrator(&self) -> bool {
        self.saving_by == FileSaving::AsAdministrator
    }

    /// Whether others may have a say in a save, which nobody but the person
    /// begins then.
    pub(super) fn asks_others(&self) -> bool {
        self.needs_administrator() || self.system.is_some()
    }

    /// Why the file can only be read, if that is known.
    pub(super) fn why_only_read(&self) -> Option<Text> {
        let by = match &self.saving_by {
            FileSaving::NotAdministrator => Some(NotSaved::NotAdministrator.reason()),
            FileSaving::Never(why) => Some(why.reason()),
            _ => None,
        };
        by.or_else(|| self.only_read.clone())
    }
}

impl<T: Document> Open<T> {
    /// Why it was not saved, as [`Doc::trouble`](super::Doc::trouble) says.
    pub(super) fn trouble(&self) -> Option<Text> {
        let unchecked = self.told().unchecked.map(|why| why.reason());
        unchecked.or_else(|| Some(self.saves()?.trouble.as_ref()?.reason.clone()))
    }

    /// Begins the save `to` of the file, by asking the others.
    pub(super) fn ask_others(&mut self, to: To, cx: &mut ModelCx<Open<T>>) {
        let wished_outside = self.saves.as_mut().and_then(|saves| saves.wished_outside.take());
        let is_outside = cx.core.chain.leaves_marks() || wished_outside == Some(true);
        let Some((saves, kind)) = self.saves().and_then(|saves| Some((saves, saves.kind?))) else {
            return;
        };
        let file = saves.file.clone().filter(|_| saves.needs_administrator());
        let (over, stamp) = (saves.over, saves.stamp);
        let revision = saves.saving.revision();
        let (draft, tells) = (self.draft_to_write(cx), saves.means.tells());
        let document = self.copy();
        let copy = document.clone();
        let (ready, by_administrator) = (Ready::default(), None);
        self.handed = Some(Handed { document, to, revision, is_outside, ready, by_administrator });
        self.told = Told { anyway: self.told.anyway.take(), ..Told::default() };
        let work = move || {
            let was = match file {
                // What another program wrote goes only if the administrator
                // is asked of that.
                Some(file) if over => {
                    file.read_blocking()?;
                    file.was_read()
                }
                Some(file) => {
                    // As long as the file is what the document knows, no
                    // read found another.
                    let was = file.was_read();
                    stamp.map_or(Ok(()), |stamp| disk::is_still(&file, stamp))?;
                    was
                }
                None => None,
            };
            let bytes = disk::bytes(&copy, kind)?;
            // The app may end while they are asked. One that cannot be
            // written now is written later.
            if draft.is_some_and(|(draft, about)| draft.write(&copy, &about).is_ok()) {
                tells.iter().for_each(Tells::tell);
            }
            Ok(Ready { bytes, was })
        };
        cx.spawn_blocking(work, Act::Bytes).latest("write");
    }

    /// The document as the file is to hold it, or why there is no such file.
    pub(super) fn has_bytes(&mut self, ready: Result<Ready, NotInFile>, cx: &mut ModelCx<Open<T>>) {
        let Some(handed) = &mut self.handed else { return };
        handed.ready = match ready {
            Ok(ready) => ready,
            Err(why) => return self.goes_to_disk(disk::To::Not(why), cx),
        };
        let bytes = handed.ready.bytes.clone();
        let is_anyway = self.told.anyway.take() == Some(handed.revision);
        let system = self.saves().and_then(|saves| saves.system.as_ref());
        match system.and_then(|system| system.check.clone()).filter(|_| !is_anyway) {
            Some(check) => {
                cx.core.check_file(check, bytes, Act::<T>::Judged);
            }
            None => self.hands_over(cx),
        }
    }

    /// What the program that reads the file says of the document.
    pub(super) fn judged(
        &mut self,
        said: Result<Vec<FileMistake>, NotChecked>,
        cx: &mut ModelCx<Open<T>>,
    ) {
        let (mistakes, unchecked) = match said {
            Ok(mistakes) => (mistakes, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        let is_well = mistakes.is_empty() && unchecked.is_none();
        self.told = Told { mistakes, unchecked, ..Told::default() };
        cx.touched(Touched::Told(DocChange::Checked));
        if is_well {
            return self.hands_over(cx);
        }
        // A client hears of it, and only the person says that it is saved
        // all the same.
        let is_person = !cx.core.chain.leaves_marks();
        // What was written since is not what the program looked at.
        let revision = self.handed.as_ref().filter(|handed| !handed.is_outside);
        let revision = revision.map(|handed| handed.revision);
        self.stops(cx);
        self.told.asks = revision.filter(|_| is_person);
    }

    /// The person says that what they are asked about is saved, or not.
    pub(super) fn answered(&mut self, saves_it: bool, cx: &mut ModelCx<Open<T>>) {
        cx.touched(Touched::Status);
        self.told.anyway = self.told.asks.take().filter(|_| saves_it);
        if saves_it {
            self.save(cx);
        }
    }

    /// The person leaves the question for the first line that the program
    /// cannot use.
    pub(super) fn goes_to_mistake(&mut self, cx: &mut ModelCx<Open<T>>) {
        self.told.asks = None;
        cx.touched(Touched::Status);
        if let Some(line) = self.told.mistakes.iter().find_map(|mistake| mistake.line) {
            cx.touched(Touched::Told(DocChange::ToLine(line)));
        }
    }

    /// Has the file written, by way of an administrator where that is
    /// needed.
    fn hands_over(&mut self, cx: &mut ModelCx<Open<T>>) {
        let Some((handed, saves)) = self.handed.as_mut().zip(self.saves.as_ref()) else { return };
        if !saves.needs_administrator() {
            let To::File { by_person, after_rest } = handed.to else { return };
            let versions = self.value.keeps_versions();
            if let Some(target) = saves.target(by_person, after_rest, versions) {
                self.goes_to_disk(disk::To::File(target), cx);
            }
            return;
        }
        if handed.is_outside {
            return self.by_administrator(Err(NotSaved::NotAllowed), cx);
        }
        if let Some(file) = &saves.file {
            let (was, bytes) = (handed.ready.was, handed.ready.bytes.clone());
            cx.core.save_as_administrator(file, was, bytes, Act::<T>::ByAdministrator);
        }
    }

    /// What came of asking an administrator.
    pub(super) fn by_administrator(
        &mut self,
        saved: Result<SavedAsAdministrator, NotSaved>,
        cx: &mut ModelCx<Open<T>>,
    ) {
        let Some(handed) = &mut self.handed else { return };
        let to = match saved {
            Ok(saved) => {
                let file = saved.file().clone();
                handed.by_administrator = Some(saved);
                disk::To::Taken(file, std::mem::take(&mut handed.ready.bytes))
            }
            Err(NotSaved::Canceled) => return self.stops(cx),
            Err(NotSaved::Changed) => disk::To::Not(NotWritten::Changed.into()),
            Err(why) => disk::To::Not(DocumentError::new(why).into()),
        };
        self.goes_to_disk(to, cx);
    }

    /// Has what is being saved go to the disk, with which the save ends as
    /// any other does.
    fn goes_to_disk(&mut self, to: disk::To, cx: &mut ModelCx<Open<T>>) {
        if let Some(handed) = &self.handed {
            self.writes(handed.document.clone(), to, cx);
        }
    }

    /// The save ends, and nothing was written.
    fn stops(&mut self, cx: &mut ModelCx<Open<T>>) {
        self.handed = None;
        if let Some(saves) = &mut self.saves {
            saves.saving.stopped();
            saves.wished_outside = None;
        }
        self.catches_up(cx);
        cx.touched(Touched::Status);
    }

    /// Has an administrator asked to let the file be as it was before it was
    /// saved.
    pub(super) fn unsave(&mut self, cx: &mut ModelCx<Open<T>>) {
        let Some(saves) = &mut self.saves else { return };
        let saved = self.told.saved.as_ref().and_then(|saved| saved.by_administrator.clone());
        let Some(saved) = saved.filter(|_| !saves.saving.is_writing()) else { return };
        // While they are asked the file is no other program's to change.
        if let Save::Write(_) = saves.saving.save() {
            cx.core.undo_as_administrator(&saved, Act::<T>::Unsaved);
            cx.touched(Touched::Status);
        }
    }

    /// What came of that. The document follows once the file is as it was.
    pub(super) fn unsaved(
        &mut self,
        saved: Result<SavedAsAdministrator, NotSaved>,
        cx: &mut ModelCx<Open<T>>,
    ) {
        match saved {
            Ok(saved) => {
                let file = saved.file().clone();
                self.told.saved = Some(WasSaved { by_administrator: Some(saved) });
                cx.spawn_blocking(move || disk::read(&file), Act::TookBack).latest("write");
            }
            Err(NotSaved::Canceled) => self.stops(cx),
            Err(why) => {
                // They can try once more what may go well then.
                if !matches!(why, NotSaved::Busy | NotSaved::Full | NotSaved::Failed) {
                    self.told.saved = None;
                }
                self.stops(cx);
                if let Some(saves) = &mut self.saves {
                    saves.not_as = Some(NotAs::Stays(why.reason()));
                }
                cx.touched(Touched::NotSavedAs);
            }
        }
    }

    /// The file was read, which holds what it did before it was saved.
    pub(super) fn took_back(
        &mut self,
        found: Result<Found<T>, DocumentError>,
        cx: &mut ModelCx<Open<T>>,
    ) {
        let saved = self.told.saved.take();
        self.stops(cx);
        let is_edited = self.saves().is_some_and(|saves| saves.saving.is_edited());
        match found {
            Ok(found) if !is_edited => {
                self.took(found, DocChange::Reverted, cx);
                self.told.saved = saved;
            }
            // The file is another than the document knows, which a look
            // tells of. What was written since they were asked is the
            // person's to choose.
            _ => self.look(cx),
        }
    }
}
