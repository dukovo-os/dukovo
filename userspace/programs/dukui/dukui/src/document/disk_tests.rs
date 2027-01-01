// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One write of a document at a time: what is on the disk after it, and what
//! the document is told.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::TextDocument;
use super::contract::{Document, DocumentError, Loaded};
use super::disk::{self, Done, Job, NotWritten, Target, To, Turns};
use super::drafts::{About, Draft, Drafts};
use super::encoding::{Encoding, LineEnding};
use super::package::PackageWriter;
use super::streams::{DocumentReader, DocumentWriter};
use crate::stored::store::OWN;
use crate::testing::TestApp;
use crate::{App, FileKind, FileRef, Text};

const PLAIN: FileKind = FileKind::named("application/x-test-plain").ending("plain");
const BOOK: FileKind = FileKind::named("application/x-test-book").ending("book").package();

/// Writes its words, after what the file held when it was written last.
#[derive(Clone, Default)]
struct Words(&'static str);

impl Document for Words {
    fn reads() -> Vec<FileKind> {
        vec![PLAIN, BOOK]
    }

    fn writes() -> Vec<FileKind> {
        vec![PLAIN, BOOK]
    }

    fn read(_bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Words>, DocumentError> {
        Err(DocumentError::damaged())
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        Ok(self.0.into())
    }

    fn write_to(
        &self,
        writer: &mut DocumentWriter<'_>,
        _kind: &FileKind,
        previous: Option<&mut DocumentReader>,
    ) -> Result<(), DocumentError> {
        if let Some(previous) = previous {
            let mut before = String::new();
            previous.read_to_string(&mut before)?;
            write!(writer, "{before}+")?;
        }
        writer.write_all(self.0.as_bytes())?;
        Ok(())
    }

    fn write_package(
        &self,
        writer: &mut PackageWriter,
        _kind: &FileKind,
    ) -> Result<(), DocumentError> {
        writer.write("a", self.0.as_bytes())?;
        writer.write("pages/1", self.0.as_bytes())?;
        Ok(())
    }
}

/// Has a folder in the place of the file `0` as it is written, so that no
/// file takes that place.
#[derive(Clone, Default)]
struct Blocked(PathBuf);

impl Document for Blocked {
    fn reads() -> Vec<FileKind> {
        vec![PLAIN]
    }

    fn writes() -> Vec<FileKind> {
        vec![PLAIN]
    }

    fn read(_bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Blocked>, DocumentError> {
        Err(DocumentError::damaged())
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        fs::remove_file(&self.0)?;
        fs::create_dir(&self.0)?;
        Ok(Vec::new())
    }
}

/// `file` as the document knows it now.
fn target(file: &FileRef, kind: FileKind, turns: &Turns) -> Target {
    let stamp = file.stamp().unwrap();
    Target {
        file: file.clone(),
        kind,
        stamp: Some(stamp),
        moves: Some(turns.moves()),
        previous: Some((file.clone(), stamp)),
        keeper: None,
        before: None,
        must_keep: false,
        by_person: false,
        may_not_last: false,
        spares: None,
    }
}

fn write(to: Target, turns: &Turns, draft: Option<&Draft>) -> Done {
    let draft = draft.map(|draft| (draft.clone(), About::default()));
    let turns = turns.clone();
    Job { document: Words("new"), to: To::File(to), draft, tells: None, turns }.run()
}

#[test]
fn a_format_that_takes_over_what_did_not_change_reads_its_own_file_alone() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let (one, turns) = (folder.file("one.plain", "one"), Turns::default());
    let file = FileRef::at(one.path());
    let to = target(&file, PLAIN, &turns);
    assert!(matches!(write(to, &turns, None), Done::InFile { .. }));
    assert_eq!(one.bytes(), b"one+new");
    // What another program put there is written over, and nothing of it is
    // taken over.
    let to = target(&file, PLAIN, &turns);
    one.write("theirs");
    let to = Target { stamp: None, ..to };
    assert!(matches!(write(to, &turns, None), Done::InFile { .. }));
    assert_eq!(one.bytes(), b"new");
}

#[test]
fn a_part_of_a_file_is_not_written_over_the_file_by_any_of_its_names() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let (one, turns) = (folder.file("one.plain", "one"), Turns::default());
    let link = folder.path().join("link.plain");
    std::os::unix::fs::symlink(one.path(), &link).unwrap();
    let file = FileRef::at(one.path());
    let over = |name: &Path| {
        let why = Text::verbatim("This is a part.");
        let to = target(&FileRef::at(name), PLAIN, &turns);
        write(Target { spares: Some((file.clone(), why)), ..to }, &turns, None)
    };
    assert!(matches!(over(one.path()), Done::NotInFile { .. }));
    assert!(matches!(over(&link), Done::NotInFile { .. }));
    assert_eq!(one.bytes(), b"one");
    assert!(matches!(over(folder.file("two.plain", "two").path()), Done::InFile { .. }));
}

#[test]
fn a_file_that_moved_before_its_write_is_not_made_again_where_it_was() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let (one, turns) = (folder.file("one.plain", "one"), Turns::default());
    let drafts = Drafts::of(folder.path());
    let draft = drafts.draft(&Drafts::id(1)).unwrap();
    let file = FileRef::at(one.path());
    let to = Target { stamp: None, ..target(&file, PLAIN, &turns) };
    let there = one.path().with_file_name("two.plain");
    let moved = turns.moved(&file, || {
        fs::rename(one.path(), &there)?;
        Ok::<_, std::io::Error>(FileRef::at(&there))
    });
    let moved = moved.unwrap();
    assert_eq!(moved.stamps.unwrap().1, moved.file.stamp().unwrap());
    let done = write(to, &turns, Some(&draft));
    assert!(
        matches!(done, Done::NotInFile { ref why, in_draft: true } if matches!(why.why, NotWritten::Gone))
    );
    assert!(!one.path().exists());
    assert!(matches!(
        write(target(&moved.file, PLAIN, &turns), &turns, Some(&draft)),
        Done::InFile { .. }
    ));
    assert_eq!(fs::read(&there).unwrap(), b"one+new");
    assert!(draft.written().is_none());
}

#[test]
fn a_package_that_was_written_in_part_is_no_change_of_another_programs() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let (book, turns) = (folder.folder("Trip.book"), Turns::default());
    // No folder can be made where a file is.
    fs::write(book.path().join("pages"), "in the way").unwrap();
    let file = FileRef::at(book.path());
    let done = write(target(&file, BOOK, &turns), &turns, None);
    let Done::NotInFile { why, .. } = done else { panic!("it was written") };
    assert!(matches!(why.why, NotWritten::Failed(_)));
    assert_eq!(why.stamp, Some(file.stamp().unwrap()), "what is in place is its own");
    fs::remove_file(book.path().join("pages")).unwrap();
    let to = Target { stamp: why.stamp, ..target(&file, BOOK, &turns) };
    let done = write(to, &turns, None);
    assert!(
        matches!(done, Done::NotInFile { ref why, .. } if matches!(why.why, NotWritten::Changed)),
        "now another program changed it"
    );
    assert!(matches!(write(target(&file, BOOK, &turns), &turns, None), Done::InFile { .. }));
    assert_eq!(fs::read(book.path().join("pages/1")).unwrap(), b"new");
}

#[test]
fn a_draft_is_its_owners_alone_and_is_not_written_once_it_ended() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let draft = Drafts::of(folder.path()).draft(&Drafts::id(1)).unwrap();
    draft.write(&Words("new"), &About::default()).unwrap();
    assert!(draft.written().is_some());
    let at = Drafts::of(folder.path()).all();
    assert_eq!(at.len(), 1);
    let own = folder.path().join(crate::stored::store::OWN).join("drafts");
    for private in [own.clone(), own.join(Drafts::id(1))] {
        assert_eq!(fs::metadata(&private).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let writes = draft.clone();
    assert!(draft.end());
    writes.write(&Words("newer"), &About::default()).unwrap();
    assert!(!own.join(Drafts::id(1)).exists(), "a write that had begun does not bring it back");
}

#[test]
fn a_draft_says_that_its_text_is_in_another_encoding_as_long_as_it_is() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let id = Drafts::id(1);
    let draft = Drafts::of(folder.path()).draft(&id).unwrap();
    draft.write(&Words("ă"), &About { respelled: true, ..About::default() }).unwrap();
    let content = folder.path().join(OWN).join("drafts").join(id).join("content");
    assert_eq!(fs::read(&content).unwrap(), "ă".as_bytes());
    assert!(draft.write(&Blocked(content), &About::default()).is_err());
    assert!(draft.about().respelled, "it may have the old content yet");
    let draft = Drafts::of(folder.path()).draft(&Drafts::id(2)).unwrap();
    for respelled in [true, false] {
        draft.write(&Words("a"), &About { respelled, ..About::default() }).unwrap();
        assert_eq!(draft.about().respelled, respelled);
    }
}

#[test]
fn a_draft_says_what_its_file_is_once_that_has_the_document() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let turns = Turns::default();
    let (one, two) = (folder.file("one.plain", "one"), folder.path().join("two.book"));
    fs::create_dir(&two).unwrap();
    for (n, path, kind) in [(1, one.path(), PLAIN), (2, two.as_path(), BOOK)] {
        let draft = Drafts::of(folder.path()).draft(&Drafts::id(n)).unwrap();
        draft.write(&Words("new"), &About::default()).unwrap();
        assert_eq!(draft.about().writes, None);
        let file = FileRef::at(path);
        assert!(target(&file, kind, &turns).write(&Words("new"), Some(&draft)).is_ok());
        assert_eq!(draft.about().writes, Some(file.stamp().unwrap().keep()));
        // What is written later is newer than the file.
        draft.write(&Words("newer"), &About::default()).unwrap();
        assert_eq!(draft.about().writes, None);
    }
}

/// A text, as an editor has it.
#[derive(Clone, Default)]
struct Long(TextDocument);

impl Document for Long {
    fn reads() -> Vec<FileKind> {
        vec![PLAIN]
    }

    fn writes() -> Vec<FileKind> {
        vec![PLAIN]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Long>, DocumentError> {
        Ok(Loaded::new(Long(TextDocument::decode(bytes).into_document())))
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        Ok(self.0.encode(Encoding::Utf8, LineEnding::Lf)?)
    }
}

#[test]
fn ten_megabytes_of_text_are_soon_read_and_soon_written() {
    let app = TestApp::new(App::new("org.example.disk"));
    let folder = app.test_folder();
    let text = "The ferry leaves the harbor at ten to seven each day.\n".repeat(185_000);
    assert!(text.len() >= 9_900_000);
    let (one, turns) = (folder.file("one.plain", &text), Turns::default());
    let file = FileRef::at(one.path());
    // The limit is for a release build; a test's own is many times slower.
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 5000 } else { 150 });

    let began = Instant::now();
    let document = disk::read::<Long>(&file).expect("the file is read").loaded.document;
    let took = began.elapsed();
    assert!(took < limit, "read in {took:?}");

    let to = To::File(target(&file, PLAIN, &turns));
    let began = Instant::now();
    let done = Job { document, to, draft: None, tells: None, turns }.run();
    let took = began.elapsed();
    assert!(matches!(done, Done::InFile { .. }));
    assert!(took < limit, "written in {took:?}");
    assert!(one.bytes() == text.as_bytes());
}
