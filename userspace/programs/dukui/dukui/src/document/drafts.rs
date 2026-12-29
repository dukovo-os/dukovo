// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person made and no file of theirs holds (section 21.4 of the
//! design), in the app's data folder. Each draft has a folder of its own:
//!
//! - `content`, the document as a file of its own first kind, or a folder
//!   for a package. It is written whole or not at all, and its time is when
//!   the draft was written last.
//! - `about.toml`, which file it is of and as what, or the number of a
//!   document that never had a name. It is there before the content is, and
//!   says before the file is written what that will be then.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use dukui_platform::files::write_whole;
use file_work::plan::Moment;
use file_work::versions;
use serde::{Deserialize, Serialize};

use super::contract::{Document, DocumentError};
use super::disk;
use super::keeper::Keep;
use super::raw::Raw;
use crate::file::KeptStamp;
use crate::stored::store::OWN;
use crate::{DateTime, FileKind, FileRef, FileToken, log};

const CONTENT: &str = "content";
const ABOUT: &str = "about.toml";

/// How many hexadecimal digits a draft's ID has.
const DIGITS: usize = 16;

/// What a draft is of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(super) struct About {
    /// The kind of the content.
    pub(super) kind: String,
    /// "Untitled 3" is the third, for one that has no file.
    pub(super) number: u32,
    /// The name its file had, or that the document goes by.
    pub(super) name: String,
    pub(super) file: Option<FileToken>,
    /// What the file was as the document was read from it or written to it
    /// last.
    pub(super) stamp: Option<KeptStamp>,
    /// How much it holds, in the words of the app, for the list in Settings.
    pub(super) detail: String,
    /// What of the file could not be read, in the app's words, so that the
    /// file stays as it is until the person presses Save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) lossy: Option<String>,
    /// Whether the content is a text in another encoding than its file,
    /// which cannot spell all of it: the file keeps its own until the person
    /// presses Save.
    pub(super) respelled: bool,
    /// Whether the disk did not say that the file as it is now is there after
    /// a power cut: the draft stays until a write of all of it has lasted.
    pub(super) may_not_last: bool,
    /// What the file is once a write is done that began after the draft was
    /// written. A file that is this holds what the document held last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) writes: Option<KeptStamp>,
}

/// The folder of one draft, which may not be there yet.
#[derive(Clone, Debug)]
pub(super) struct Draft {
    folder: PathBuf,
    /// Whether the document is done with it. Held while the folder is
    /// changed, so that a write that began before does not make it again.
    has_ended: Arc<Mutex<bool>>,
}

/// The app's drafts.
#[derive(Clone, Debug)]
pub(super) struct Drafts {
    folder: PathBuf,
}

impl Drafts {
    /// Those of the app whose data is in `data`.
    pub(super) fn of(data: &Path) -> Drafts {
        Drafts { folder: data.join(OWN).join("drafts") }
    }

    /// The draft `id`, which [`Drafts::id`] made; none for any other name.
    pub(super) fn draft(&self, id: &str) -> Option<Draft> {
        let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        let is_id = id.len() == DIGITS && id.bytes().all(is_digit);
        is_id.then(|| Draft::at(self.folder.join(id)))
    }

    /// An ID for a new draft, of a random number.
    pub(super) fn id(random: u64) -> String {
        format!("{random:0DIGITS$x}")
    }

    /// Those there are, the one written longest ago first. It reads the
    /// disk.
    pub(super) fn all(&self) -> Vec<Draft> {
        let Ok(entries) = fs::read_dir(&self.folder) else { return Vec::new() };
        let mut found: Vec<_> = entries
            .filter_map(|entry| self.draft(entry.ok()?.file_name().to_str()?))
            .filter_map(|draft| Some((draft.written()?, draft)))
            .collect();
        found.sort_by_key(|(written, _)| *written);
        found.into_iter().map(|(_, draft)| draft).collect()
    }
}

/// Tells the person's list of what was never saved, which docd has for
/// Settings, which drafts there are.
pub(super) struct Tells {
    pub(super) drafts: Drafts,
    pub(super) keeper: Arc<dyn Keep>,
}

impl Tells {
    /// Tells it, and deletes the drafts that the person deleted there. It
    /// reads the disk and waits for docd.
    pub(super) fn tell(&self) {
        // Another thread may have written a draft just now: whoever tells
        // last has read last.
        static TELLING: Mutex<()> = Mutex::new(());
        let _telling = locked(&TELLING);
        let listed = self.drafts.all().into_iter().filter_map(|draft| {
            let (about, written) = (draft.about(), draft.written()?);
            Some(versions::Draft {
                id: draft.id().to_owned(),
                title: about.name,
                detail: about.detail,
                changed: moment(written),
            })
        });
        for id in self.keeper.drafts(listed.collect()) {
            if let Some(draft) = self.drafts.draft(&id) {
                draft.end();
            }
        }
    }
}

/// `time` as docd says it.
fn moment(time: DateTime) -> Moment {
    let since = time.to_system().duration_since(UNIX_EPOCH).unwrap_or_default();
    Moment(i64::try_from(since.as_secs()).unwrap_or(i64::MAX), since.subsec_nanos())
}

impl Draft {
    fn at(folder: PathBuf) -> Draft {
        Draft { folder, has_ended: Arc::default() }
    }

    pub(super) fn id(&self) -> &str {
        self.folder.file_name().and_then(|name| name.to_str()).unwrap_or_default()
    }

    /// When its content was written last; none if it has none. It reads the
    /// disk.
    pub(super) fn written(&self) -> Option<DateTime> {
        let written = fs::metadata(self.folder.join(CONTENT)).ok()?.modified().ok()?;
        Some(DateTime::of_system(written))
    }

    /// What it is of. One whose own words are lost is a document with no
    /// name, so that the content is not lost with them.
    pub(super) fn about(&self) -> About {
        let read = fs::read_to_string(self.folder.join(ABOUT)).map_err(|error| error.to_string());
        read.and_then(|text| toml::from_str(&text).map_err(|error| error.to_string()))
            .unwrap_or_else(|error| {
                log::info(format_args!("a draft does not say what it is of: {error}"));
                About::default()
            })
    }

    /// Writes `document` as the draft's content, unless the document is done
    /// with it.
    pub(super) fn write<T: Document>(
        &self,
        document: &T,
        about: &About,
    ) -> Result<(), DocumentError> {
        let kind = own_kind::<T>()?;
        let has_ended = locked(&self.has_ended);
        if *has_ended {
            return Ok(());
        }
        // Whoever may not read the document's file does not read it here.
        private_folder(&self.folder)?;
        let before = self.folder.join(ABOUT).exists().then(|| self.about());
        let was_respelled = before.as_ref().is_some_and(|before| before.respelled);
        let mut after = None;
        let mut says = |respelled: bool| {
            let respelled = respelled || about.respelled;
            let about = About { kind: kind.id().to_owned(), respelled, ..about.clone() };
            // The content that is there until the new one is in its place may
            // be in another encoding than that.
            let until = About { respelled: respelled || was_respelled, ..about.clone() };
            after = Some(about).filter(|about| *about != until);
            if before.as_ref() == Some(&until) { Ok(()) } else { self.says(&until) }
        };
        if before.is_none() {
            says(false)?;
        }
        disk::write_draft(document, &self.folder.join(CONTENT), kind, says)?;
        after.map_or(Ok(()), |about| self.says(&about)).map_err(DocumentError::from)
    }

    fn says(&self, about: &About) -> io::Result<()> {
        let text = toml::to_string(about).map_err(io::Error::other)?;
        write_whole(&self.folder.join(ABOUT), text.as_bytes())
    }

    /// Takes that the document's file is `stamp` once it is written, which
    /// comes next, so that a draft that outlasts the write is known for what
    /// it is.
    pub(super) fn is_written_as(&self, stamp: KeptStamp) {
        let has_ended = locked(&self.has_ended);
        if *has_ended || self.written().is_none() {
            return;
        }
        if let Err(error) = self.says(&About { writes: Some(stamp), ..self.about() }) {
            // At worst the person is asked which of two that are the same to
            // keep.
            log::info(format_args!("a draft does not say what its file will be: {error}"));
        }
    }

    /// The document it holds, and its bytes.
    pub(super) fn read<T: Document>(&self) -> Result<(T, Raw), DocumentError> {
        let kind = self.about().kind;
        let known = T::writes().into_iter().chain(T::reads()).find(|known| known.id() == kind);
        let kind = known.map_or_else(own_kind::<T>, Ok)?;
        disk::read_draft(&self.folder.join(CONTENT), kind)
    }

    /// Has `other` hold what this does, unless that is `document`: a text
    /// that is later than the one of the window goes on as a draft of its own,
    /// which comes back as any that no window has.
    pub(super) fn set_aside<T: Document>(&self, document: &T, other: &Draft) {
        let content = FileRef::at(self.folder.join(CONTENT));
        let holds = |kind| disk::holds(&content, kind, document);
        if self.written().is_none() || own_kind::<T>().is_ok_and(holds) {
            return;
        }
        if let Err(error) = fs::rename(&self.folder, &other.folder) {
            log::info(format_args!("a later draft has no place of its own: {error}"));
        }
    }

    /// Takes it away for good: the person wants its document no more, or
    /// has it in another place. Returns whether there was one.
    pub(super) fn end(&self) -> bool {
        let mut has_ended = locked(&self.has_ended);
        *has_ended = true;
        self.remove_folder()
    }

    /// Takes it away until it is written again: its document is in a file.
    /// Returns whether there was one.
    pub(super) fn remove(&self) -> bool {
        let _writing = locked(&self.has_ended);
        self.remove_folder()
    }

    fn remove_folder(&self) -> bool {
        match fs::remove_dir_all(&self.folder) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                log::info(format_args!("a draft that is no longer needed stays: {error}"));
                false
            }
        }
    }
}

/// Makes `folder`, which its owner alone may look into, as those on the way
/// to it that are not there.
fn private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The kind that holds everything a `T` can.
pub(super) fn own_kind<T: Document>() -> Result<FileKind, DocumentError> {
    let own = T::writes().into_iter().find(|kind| !kind.is_lossy());
    own.or_else(|| T::writes().into_iter().next()).ok_or_else(|| {
        log::bug(format_args!("{}::writes() names no kind", std::any::type_name::<T>()));
        DocumentError::damaged()
    })
}
