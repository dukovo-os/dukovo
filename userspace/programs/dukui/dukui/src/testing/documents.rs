// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Documents in a test (section 21.4 of the design): files opened with the
//! app, what each window's document holds and how it stands to its file, and
//! the earlier versions, which the test keeps in memory in docd's place.

use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use file_work::apps::{Saves, Settings};
use file_work::versions::{Draft, Kept};

use super::{TestApp, TestFile, TestWindow};
use crate::document::{Keep, MadeBy, Seen, Version, Versions};
use crate::{DateTime, DocState, FileRef, Text, context};

/// The versions a test's documents have.
pub(crate) struct TestVersions {
    now: Mutex<DateTime>,
    kept: Mutex<Vec<Held>>,
    drafts: Mutex<Listed>,
    settings: Mutex<Settings>,
    /// Whether the person turned them off.
    is_off: AtomicBool,
}

/// The person's list of what was never saved.
#[derive(Default)]
struct Listed {
    drafts: Vec<Draft>,
    /// The IDs of those the person deleted there.
    dropped: Vec<String>,
}

/// A version of the file at `path`.
struct Held {
    path: PathBuf,
    moment: DateTime,
    by: MadeBy,
    bytes: Vec<u8>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TestVersions {
    pub(super) fn new(now: DateTime) -> TestVersions {
        TestVersions {
            now: Mutex::new(now),
            kept: Mutex::default(),
            drafts: Mutex::default(),
            settings: Mutex::default(),
            is_off: AtomicBool::new(false),
        }
    }

    /// The test's clock stands at `now`.
    pub(super) fn set_now(&self, now: DateTime) {
        *locked(&self.now) = now;
    }

    /// Fails where no more are kept.
    fn takes(&self) -> Result<(), Text> {
        let is_off = self.is_off.load(Ordering::Relaxed);
        if is_off { Err(Text::message("dukui-versions-off")) } else { Ok(()) }
    }

    fn add(&self, file: &FileRef, by: MadeBy, bytes: Vec<u8>) {
        let (path, moment) = (file.path(), *locked(&self.now));
        let mut kept = locked(&self.kept);
        // docd keeps nothing twice in a row either.
        if kept.iter().rfind(|held| held.path == path).is_none_or(|last| last.bytes != bytes) {
            kept.push(Held { path, moment, by, bytes });
        }
    }
}

impl Keep for TestVersions {
    fn keep(&self, file: &FileRef, why: Kept) -> Result<(), Text> {
        self.takes()?;
        let by = MadeBy::App(String::new(), why);
        self.add(file, by, file.read_blocking().unwrap_or_default());
        Ok(())
    }

    fn keep_left_out(&self, file: &FileRef, left_out: &[u8]) -> Result<(), Text> {
        self.takes()?;
        self.add(file, MadeBy::App(String::new(), Kept::LeftOut), left_out.to_vec());
        Ok(())
    }

    fn versions(&self, file: &FileRef) -> Versions {
        let kept = locked(&self.kept);
        let of_file = kept.iter().enumerate().filter(|(_, held)| held.path == file.path());
        let versions = of_file.rev().map(|(id, held)| Version {
            id: id.to_string(),
            moment: held.moment,
            size: held.bytes.len() as u64,
            by: held.by.clone(),
        });
        (versions.collect(), self.takes().err())
    }

    fn open(&self, _file: &FileRef, id: &str) -> io::Result<File> {
        let kept = locked(&self.kept);
        let held = id.parse().ok().and_then(|id: usize| kept.get(id));
        let held = held.ok_or(io::ErrorKind::NotFound)?;
        let (mut file, path) = scratch()?;
        std::fs::remove_file(path)?;
        file.write_all(&held.bytes)?;
        file.rewind()?;
        Ok(file)
    }

    fn drafts(&self, drafts: Vec<Draft>) -> Vec<String> {
        let mut listed = locked(&self.drafts);
        let dropped = std::mem::take(&mut listed.dropped);
        listed.drafts = drafts.into_iter().filter(|draft| !dropped.contains(&draft.id)).collect();
        dropped
    }

    fn settings(&self) -> Option<Settings> {
        Some(*locked(&self.settings))
    }
}

/// A new file in the temporary folder, and where it is.
fn scratch() -> io::Result<(File, PathBuf)> {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let number = MADE.fetch_add(1, Ordering::Relaxed);
    let name = format!("dukui-version-{}-{number}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let file = File::options().read(true).write(true).create(true).truncate(true).open(&path)?;
    Ok((file, path))
}

impl TestApp {
    /// Opens a file named `name` that holds `bytes` with the app, as the
    /// person does from Files. It is in a folder of the app's test, and what
    /// is returned changes it as another program would.
    pub fn open_document(&mut self, name: &str, bytes: impl AsRef<[u8]>) -> TestFile {
        // The sheet of a title says the nearest two folders, so they are the
        // same in each run.
        let file = self.data.file(&format!("home/documents/{name}"), bytes);
        self.open_files([&file]);
        self.settle();
        file
    }

    /// The names of the documents the person opened last, the last one first
    /// ([`recent_documents`](crate::recent_documents)).
    ///
    /// # Panics
    ///
    /// When the app has no documents.
    #[must_use]
    pub fn recent_documents(&mut self) -> Vec<String> {
        self.start();
        crate::recent_documents().iter().map(crate::RecentDocument::name).collect()
    }

    /// What Settings lists as never saved: the title and the summary of each
    /// document that is in no file.
    #[must_use]
    pub fn never_saved(&self) -> Vec<(String, String)> {
        let listed = locked(&self.versions.drafts);
        listed.drafts.iter().map(|draft| (draft.title.clone(), draft.detail.clone())).collect()
    }

    /// Has the person delete all of that in Settings, and come back to the
    /// app.
    pub fn delete_never_saved(&mut self) {
        let mut listed = locked(&self.versions.drafts);
        listed.dropped = listed.drafts.drain(..).map(|draft| draft.id).collect();
        drop(listed);
        self.go_and_come_back();
        self.settle();
    }

    /// Has the person choose in Settings that documents are saved when they
    /// say so, and `when_leaving` also as they go to another window, and come
    /// back to the app.
    pub fn save_when_asked(&mut self, when_leaving: bool) {
        let settings = Settings { saves: Saves::WhenAsked, when_leaving, paper: None };
        *locked(&self.versions.settings) = settings;
        self.go_and_come_back();
        self.settle();
    }

    /// Has the person choose in Settings that they print on `paper`.
    #[cfg(test)]
    pub(crate) fn choose_paper(&mut self, paper: file_work::apps::Paper) {
        locked(&self.versions.settings).paper = Some(paper);
    }

    /// Has the person turn earlier versions off in Settings, so that no more
    /// are kept.
    pub fn keep_no_versions(&mut self) {
        self.versions.is_off.store(true, Ordering::Relaxed);
    }

    /// What the kept versions of `file` hold, the last one first.
    #[cfg(test)]
    pub(crate) fn versions_of(&self, file: &TestFile) -> Vec<Vec<u8>> {
        let kept = locked(&self.versions.kept);
        let of_file = kept.iter().rev().filter(|held| held.path == file.path());
        of_file.map(|held| held.bytes.clone()).collect()
    }

    /// Has another program keep a version of `file` as it is now, as the
    /// computer's hourly copies do.
    pub fn keep_hourly_version(&mut self, file: &TestFile) {
        self.versions.set_now(self.clock.get());
        self.versions.add(&FileRef::at(file.path()), MadeBy::Computer, file.bytes());
    }
}

impl TestWindow<'_> {
    /// What the file of the window's document would hold if it were written
    /// now, in the first of the kinds it is written in.
    ///
    /// # Panics
    ///
    /// When the window has no document, or one that cannot be written.
    #[must_use]
    pub fn document_bytes(&mut self) -> Vec<u8> {
        self.document().1.unwrap_or_else(|why| panic!("the document cannot be written: {why:?}"))
    }

    /// How the window's document stands to its file.
    ///
    /// # Panics
    ///
    /// When the window has no document.
    #[must_use]
    pub fn doc_state(&mut self) -> DocState {
        self.document().0
    }

    fn document(&mut self) -> Seen {
        self.seen()
            .or_else(|| {
                // It is read still.
                self.app.settle();
                self.seen()
            })
            .expect("the window has a document, and it was read")
    }

    fn seen(&mut self) -> Option<Seen> {
        let desk = context::desk().expect("the app has documents: `App::documents`");
        let host = &mut self.app.engine_mut().host;
        let root = host.shown().root();
        host.runtime_mut().with_component(root, |window| desk.seen(window)).flatten()
    }
}
