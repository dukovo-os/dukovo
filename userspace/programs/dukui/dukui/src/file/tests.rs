// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::*;
use crate::Reason;

/// A folder of one test's own, removed when it ends.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Folder {
    pub(crate) fn new() -> Folder {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("dukui-files-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).expect("a new folder");
        Folder(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).expect("a file");
        path
    }

    /// The folder as the person hands one over.
    fn chosen(&self) -> FileRef {
        handed(&self.0)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn handed(path: &Path) -> FileRef {
    FileRef::chosen(path.to_path_buf())
}

/// An editor's save: a new file renamed over the old one.
fn save_by_rename(path: &Path, bytes: &[u8]) {
    let new = path.with_extension("new");
    fs::write(&new, bytes).unwrap();
    fs::rename(new, path).unwrap();
}

fn kind_of<T: std::fmt::Debug>(result: Result<T, FileError>) -> FileErrorKind {
    result.expect_err("the call fails").kind()
}

fn run<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(future)
}

fn names(files: &mut Files) -> Vec<String> {
    let mut names = Vec::new();
    while let Some(file) = files.next_blocking() {
        names.push(file.expect("it reads").name());
    }
    names.sort();
    names
}

#[test]
fn a_file_is_read_and_written_whole_and_keeps_its_mode() {
    let folder = Folder::new();
    let path = folder.file("note.txt", b"one");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let file = handed(&path);
    assert_eq!(file.read_blocking().unwrap(), b"one");
    file.write_blocking(b"two").unwrap();
    assert_eq!(file.read_blocking().unwrap(), b"two");
    assert_eq!(fs::read(&path).unwrap(), b"two");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
    assert_eq!(file.name(), "note.txt");
}

#[test]
fn a_file_renamed_in_its_folder_is_still_the_same_file() {
    let folder = Folder::new();
    let file = handed(&folder.file("a.txt", b"mine"));
    fs::rename(folder.0.join("a.txt"), folder.0.join("b.txt")).unwrap();
    folder.file("a.txt", b"another");
    assert_eq!(file.read_blocking().unwrap(), b"mine");
    assert_eq!(file.name(), "b.txt");
    file.write_blocking(b"changed").unwrap();
    assert_eq!(fs::read(folder.0.join("b.txt")).unwrap(), b"changed");
    assert_eq!(fs::read(folder.0.join("a.txt")).unwrap(), b"another");
}

#[test]
fn a_part_of_a_file_ends_where_the_file_does() {
    let folder = Folder::new();
    let file = handed(&folder.file("log.txt", b"one two three"));
    let part = |range| file.read_part_blocking(range).unwrap();
    assert_eq!(part(4..7), b"two");
    assert_eq!(part(8..100), b"three");
    assert_eq!(part(100..200), b"");
    assert_eq!(part(0..0), b"");
}

#[test]
fn a_file_moved_away_is_read_through_its_handle_and_not_written() {
    let folder = Folder::new();
    let other = Folder::new();
    let file = handed(&folder.file("a.txt", b"mine"));
    fs::rename(folder.0.join("a.txt"), other.0.join("a.txt")).unwrap();
    assert_eq!(file.read_blocking().unwrap(), b"mine");
    assert_eq!(kind_of(file.write_blocking(b"lost")), FileErrorKind::NotFound);
    assert!(!folder.0.join("a.txt").exists());
}

#[test]
fn a_file_saved_by_rename_is_the_new_file_at_its_path() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"old");
    let file = handed(&path);
    let child = folder.chosen().child_blocking(&RelativePath::new("a.txt").unwrap()).unwrap();
    save_by_rename(&path, b"saved");
    assert_eq!(file.read_blocking().unwrap(), b"saved");
    assert_eq!(child.read_blocking().unwrap(), b"saved");
}

#[test]
fn a_file_replaced_between_a_look_and_the_open_is_still_written() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"old");
    let file = handed(&path);
    let looked = fs::metadata(&path).unwrap();
    save_by_rename(&path, b"new");
    file.take(&path, &looked);
    assert_eq!(file.read_blocking().unwrap(), b"new");
    file.write_blocking(b"mine").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"mine");
}

#[test]
fn a_dropped_file_the_app_cannot_see_is_denied_and_an_own_missing_one_not_found() {
    let folder = Folder::new();
    let missing = folder.0.join("none");
    let dropped = FileRef::handed(missing.clone());
    assert_eq!(kind_of(dropped.read_blocking()), FileErrorKind::Denied);
    assert_eq!(kind_of(dropped.metadata_blocking()), FileErrorKind::Denied);
    assert_eq!(kind_of(FileRef::at(missing).read_blocking()), FileErrorKind::NotFound);
}

#[test]
fn a_drops_file_is_opened_at_its_first_call_and_read_after_it_is_moved() {
    let folder = Folder::new();
    let other = Folder::new();
    let dropped = FileRef::handed(folder.file("a", b"mine"));
    dropped.metadata_blocking().unwrap();
    fs::rename(folder.0.join("a"), other.0.join("a")).unwrap();
    assert_eq!(dropped.read_blocking().unwrap(), b"mine");
}

#[test]
fn a_folders_child_keeps_no_file_open() {
    let folder = Folder::new();
    folder.file("a", b"a");
    let child = folder.chosen().child_blocking(&RelativePath::new("a").unwrap()).unwrap();
    child.write_blocking(b"b").unwrap();
    assert!(child.state().held.is_none());
    fs::remove_file(folder.0.join("a")).unwrap();
    assert_eq!(kind_of(child.read_blocking()), FileErrorKind::NotFound);
}

/// How `file` hashes.
fn hashed(file: &FileRef) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    file.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn a_file_opened_again_after_the_app_saved_it_is_the_one_that_is_open() {
    let folder = Folder::new();
    let path = folder.file("notes.txt", b"one");
    let open = handed(&path);
    for bytes in [b"two", b"six"] {
        let before = fs::metadata(&path).unwrap().ino();
        open.write_blocking(bytes).unwrap();
        assert_ne!(fs::metadata(&path).unwrap().ino(), before, "the save made a new file");
        let again = handed(&path);
        assert_eq!(again, open);
        assert_eq!(hashed(&again), hashed(&open));
    }
    assert_eq!(open.keep().open_blocking().unwrap(), open);
    // What the last save replaced is not this file, whoever wrote it.
    let other = handed(&folder.file("other.txt", b"six"));
    assert_ne!(other, open);
    // A save through another `FileRef` of the file, made from its path.
    FileRef::at(&path).write_blocking(b"ten").unwrap();
    assert_eq!(handed(&path), open);
}

#[test]
fn a_file_another_program_replaced_is_the_open_one_once_a_call_has_met_it() {
    let folder = Folder::new();
    let path = folder.file("notes.txt", b"one");
    let open = handed(&path);
    save_by_rename(&path, b"two");
    assert_ne!(handed(&path), open);
    assert_eq!(open.read_blocking().unwrap(), b"two");
    assert_eq!(handed(&path), open);
}

/// Has `file` think that what it saw last has the number of the file at
/// `path`, as on a filesystem that gives a removed file's number to the next
/// one, and that it was made at the time `made` gives of that file's.
fn takes_the_number_of(file: &FileRef, path: &Path, made: impl Fn(u64) -> Option<u64>) {
    let mut seen = Seen::of(&fs::metadata(path).unwrap());
    seen.identity.created = seen.identity.created.and_then(made);
    file.state().seen = Some(seen);
}

#[test]
fn a_file_with_the_number_of_a_removed_one_is_not_taken_for_it() {
    let folder = Folder::new();
    folder.file("a.txt", b"a");
    let other = folder.file("b.txt", b"b");
    let child = folder.chosen().child_blocking(&RelativePath::new("a.txt").unwrap()).unwrap();
    fs::remove_file(folder.0.join("a.txt")).unwrap();
    // Made at another time, or on a filesystem that does not say when.
    for made in [|created| Some(created - 1), |_| None] {
        takes_the_number_of(&child, &other, made);
        assert_eq!(kind_of(child.write_blocking(b"lost")), FileErrorKind::NotFound);
        assert_eq!(child.name(), "a.txt");
    }
    assert_eq!(fs::read(&other).unwrap(), b"b");

    let number = fs::metadata(&other).unwrap().ino();
    let path = folder.0.join("a.txt");
    for created in ["", r#","created":"1""#] {
        let stored = format!(r#"{{"path":{:?},"number":"{number}"{created}}}"#, path.display());
        let token: FileToken = serde_json::from_str(&stored).unwrap();
        assert_eq!(kind_of(token.open_blocking()), FileErrorKind::Gone, "{stored}");
    }
}

#[test]
fn a_held_file_with_no_name_left_is_not_looked_for() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"mine");
    let other = folder.file("b.txt", b"b");
    let file = handed(&path);
    fs::remove_file(&path).unwrap();
    takes_the_number_of(&file, &other, Some);
    assert_eq!(kind_of(file.write_blocking(b"lost")), FileErrorKind::NotFound);
    assert_eq!(file.read_blocking().unwrap(), b"mine", "the handle still reads it");
    assert_eq!(fs::read(&other).unwrap(), b"b");
}

#[test]
fn a_file_whose_handle_was_closed_goes_on_by_its_path_and_identity() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"mine");
    let file = handed(&path);
    file.state().held = None;
    fs::rename(&path, folder.0.join("b.txt")).unwrap();
    assert_eq!(file.read_blocking().unwrap(), b"mine");
    assert_eq!(file.name(), "b.txt");
    file.write_blocking(b"changed").unwrap();
    assert_eq!(fs::read(folder.0.join("b.txt")).unwrap(), b"changed");
}

#[test]
fn a_file_an_editor_renamed_to_its_backup_is_the_new_one_at_its_path() {
    let folder = Folder::new();
    for backup in ["a.txt~", "a.txt.~2~", "a.txt.bak"] {
        let path = folder.file("a.txt", b"old");
        let file = handed(&path);
        fs::rename(&path, folder.0.join(backup)).unwrap();
        folder.file("a.txt", b"new");
        assert_eq!(file.read_blocking().unwrap(), b"new", "{backup}");
        file.write_blocking(b"mine").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        assert_eq!(fs::read(folder.0.join(backup)).unwrap(), b"old");
    }
}

#[test]
fn what_is_no_regular_file_is_not_written_over() {
    let folder = Folder::new();
    let path = folder.0.join("socket");
    let _socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
    assert_eq!(kind_of(handed(&path).write_blocking(b"x")), FileErrorKind::Other);
    assert!(!fs::metadata(&path).unwrap().is_file());
}

#[test]
fn a_token_names_a_window_by_the_whole_path_and_does_not_show_it() {
    let name = |path: &str| FileRef::at(path).keep().window_name();
    assert_eq!(name("/home/kim/a/notes.txt"), name("/home/kim/a/notes.txt"));
    assert_ne!(name("/home/kim/a/notes.txt"), name("/home/kim/b/notes.txt"));
    assert!(!name("/home/kim/a/notes.txt").contains("kim"));
}

// The lock inside a `FileRef` holds nothing its `Hash` reads.
#[allow(clippy::mutable_key_type)]
#[test]
fn files_of_one_identity_are_equal_and_hash_alike_whatever_their_paths() {
    let folder = Folder::new();
    folder.file("a.txt", b"a");
    let chosen = folder.chosen();
    let first = chosen.child_blocking(&RelativePath::new("a.txt").unwrap()).unwrap();
    let map = HashMap::from([(first.clone(), 1)]);
    fs::rename(folder.0.join("a.txt"), folder.0.join("b.txt")).unwrap();
    let second = chosen.child_blocking(&RelativePath::new("b.txt").unwrap()).unwrap();
    assert_eq!(map.get(&second), Some(&1));
    let by_path = FileRef::at(folder.0.join("b.txt"));
    assert_eq!(by_path, FileRef::at(folder.0.join("b.txt")));
    assert_ne!(by_path, second, "a path not looked at yet is compared by the path");
    let map = HashSet::from([by_path.clone()]);
    by_path.read_blocking().unwrap();
    assert!(map.contains(&by_path), "a call changes nothing a map relies on");
}

#[test]
fn a_folders_listing_gives_every_entry_in_batches() {
    let folder = Folder::new();
    for number in 0..600 {
        folder.file(&format!("{number:03}.txt"), b"");
    }
    let chosen = folder.chosen();
    let listed = names(&mut chosen.children());
    assert_eq!(listed.len(), 600);
    assert_eq!((listed[0].as_str(), listed[599].as_str()), ("000.txt", "599.txt"));
    let awaited = run(async {
        let mut files = chosen.children();
        let mut count = 0;
        while let Some(file) = files.next().await {
            assert!(file.is_ok());
            count += 1;
        }
        count
    });
    assert_eq!(awaited, 600);
    assert_eq!(
        kind_of(handed(&folder.0.join("000.txt")).children().next_blocking().unwrap()),
        FileErrorKind::NotFound
    );
}

#[test]
fn a_folders_files_are_made_renamed_and_deleted_under_its_grant() {
    let folder = Folder::new();
    let chosen = folder.chosen();
    let inner = chosen.create_folder_blocking("Albums").unwrap();
    assert_eq!(inner.kind(), FileKind::Folder);
    let file = inner.create_blocking("a.md").unwrap();
    assert_eq!(file.kind(), FileKind::Markdown);
    assert_eq!(kind_of(inner.create_blocking("a.md")), FileErrorKind::Exists);
    let relative = chosen.path_of(&file).unwrap();
    assert_eq!(relative.as_str(), "Albums/a.md");
    assert_eq!(chosen.child_blocking(&relative).unwrap(), file);
    assert_eq!(inner.path_of(&chosen), None);
    inner.create_blocking("taken.md").unwrap();
    assert_eq!(kind_of(file.rename_blocking("taken.md")), FileErrorKind::Exists);
    file.rename_blocking("b.md").unwrap();
    assert_eq!(file.name(), "b.md");
    assert_eq!(names(&mut inner.children()), ["b.md", "taken.md"]);
    assert!(inner.delete_blocking().is_err(), "a folder that holds files is kept");
    file.delete_blocking().unwrap();
    assert_eq!(names(&mut inner.children()), ["taken.md"]);
}

#[test]
fn a_file_handed_over_alone_is_not_renamed_or_deleted() {
    let folder = Folder::new();
    let file = handed(&folder.file("a.txt", b"a"));
    assert_eq!(kind_of(file.rename_blocking("b.txt")), FileErrorKind::Denied);
    assert_eq!(kind_of(file.delete_blocking()), FileErrorKind::Denied);
    let own = FileRef::at(folder.0.join("a.txt"));
    own.rename_blocking("b.txt").unwrap();
    own.delete_blocking().unwrap();
    assert!(!folder.0.join("b.txt").exists());
}

#[test]
fn a_name_or_a_path_that_leaves_the_folder_is_refused() {
    for path in ["", ".", "..", "a/../b", "/a", "a//b", "a/", "a\0b"] {
        assert_eq!(kind_of(RelativePath::new(path)), FileErrorKind::Denied, "{path:?}");
    }
    assert!(RelativePath::new("Albums/Blue/01 ..flac").is_ok());
    let folder = Folder::new();
    let chosen = folder.chosen();
    for name in ["", "..", "a/b"] {
        assert_eq!(kind_of(chosen.create_blocking(name)), FileErrorKind::Denied, "{name:?}");
    }
}

#[test]
fn a_link_that_leads_out_of_the_folder_is_denied() {
    let folder = Folder::new();
    let outside = Folder::new();
    outside.file("secret", b"secret");
    symlink(&outside.0, folder.0.join("out")).unwrap();
    symlink(outside.0.join("secret"), folder.0.join("leak")).unwrap();
    symlink(outside.0.join("later"), folder.0.join("dangling")).unwrap();
    folder.file("kept", b"kept");
    symlink("kept", folder.0.join("within")).unwrap();
    let chosen = folder.chosen();
    for path in ["out/secret", "leak", "dangling"] {
        let relative = RelativePath::new(path).unwrap();
        assert_eq!(kind_of(chosen.child_blocking(&relative)), FileErrorKind::Denied, "{path}");
    }
    let mut files = chosen.children();
    while let Some(file) = files.next_blocking() {
        let file = file.unwrap();
        match file.name().as_str() {
            "leak" | "dangling" => {
                assert_eq!(kind_of(file.read_blocking()), FileErrorKind::Denied);
                assert_eq!(kind_of(file.write_blocking(b"x")), FileErrorKind::Denied);
            }
            "within" => assert_eq!(file.read_blocking().unwrap(), b"kept"),
            _ => {}
        }
    }
    assert_eq!(fs::read(outside.0.join("secret")).unwrap(), b"secret");
    assert!(!outside.0.join("later").exists());
}

#[test]
fn a_file_past_the_ceiling_is_too_large() {
    let folder = Folder::new();
    let file = handed(&folder.file("big", b"12345"));
    assert_eq!(kind_of(file.read_at_most(4)), FileErrorKind::TooLarge);
    assert_eq!(file.read_at_most(5).unwrap(), b"12345");
    let sparse = File::create(folder.0.join("sparse")).unwrap();
    sparse.set_len(READ_MOST + 1).unwrap();
    let sparse = FileRef::at(folder.0.join("sparse"));
    assert_eq!(kind_of(sparse.read_blocking()), FileErrorKind::TooLarge);
}

#[test]
fn a_token_opens_the_file_again_after_it_is_renamed_and_says_gone_after_it_is_removed() {
    let folder = Folder::new();
    let path = folder.file("caf\u{e9} 100%.txt", b"a");
    let token = handed(&path).keep();
    let stored = serde_json::to_string(&token).unwrap();
    let token: FileToken = serde_json::from_str(&stored).unwrap();
    assert_eq!(token, handed(&path).keep());
    assert_eq!(token.open_blocking().unwrap(), handed(&path));
    fs::rename(&path, folder.0.join("renamed.txt")).unwrap();
    assert_eq!(token.open_blocking().unwrap().name(), "renamed.txt");
    fs::remove_file(folder.0.join("renamed.txt")).unwrap();
    assert_eq!(kind_of(token.open_blocking()), FileErrorKind::Gone);
    assert!(serde_json::from_str::<FileToken>(r#"{"path":"/a","number":"x"}"#).is_err());
}

#[test]
fn a_file_saved_anew_keeps_its_token_and_names_other_content() {
    let folder = Folder::new();
    let path = folder.file("list.txt", b"one");
    let file = handed(&path);
    let (token, content) = (file.keep(), file.content_key());
    file.read_blocking().unwrap();
    assert_eq!(file.content_key(), content, "reading it changes nothing");
    file.write_blocking(b"two").unwrap();
    assert_eq!(file.keep(), token);
    assert_ne!(file.content_key(), content);
    let content = file.content_key();
    // As an editor saves: a new file in the old one's place.
    let other = folder.file("list.txt~", b"three");
    fs::rename(other, &path).unwrap();
    file.metadata_blocking().unwrap();
    assert_eq!(file.keep(), token);
    assert_ne!(file.content_key(), content);
}

#[test]
fn a_folder_listed_again_names_the_new_content_of_a_changed_file() {
    let folder = Folder::new();
    let path = folder.file("photo.png", b"old");
    let listed = |folder: &Folder| {
        let mut files = handed(&folder.0).children();
        files.next_blocking().unwrap().unwrap()
    };
    let before = listed(&folder);
    assert_eq!(listed(&folder).content_key(), before.content_key());
    fs::write(&path, b"newer").unwrap();
    let after = listed(&folder);
    assert_eq!(after, before);
    assert_ne!(after.content_key(), before.content_key());
}

#[test]
fn a_token_keeps_a_path_that_is_not_utf8_and_prints_the_name_alone() {
    use std::os::unix::ffi::OsStringExt;
    let path = PathBuf::from(std::ffi::OsString::from_vec(b"/home/kim/\xff.txt".to_vec()));
    let token = FileRef::at(path).keep();
    let stored = serde_json::to_string(&token).unwrap();
    assert_eq!(serde_json::from_str::<FileToken>(&stored).unwrap(), token);
    assert!(!format!("{token:?}").contains("kim"), "{token:?}");
}

#[test]
fn a_handle_reads_seeks_writes_and_appends_in_parts() {
    let folder = Folder::new();
    let path = folder.file("log", b"0123456789");
    let file = handed(&path);
    run(async {
        let mut handle = file.open(Access::ReadWrite).await.unwrap();
        let mut four = [0; 4];
        handle.read_exact(&mut four).await.unwrap();
        assert_eq!(&four, b"0123");
        handle.seek(SeekFrom::End(-2)).await.unwrap();
        let mut rest = String::new();
        handle.read_to_string(&mut rest).await.unwrap();
        assert_eq!(rest, "89");
        handle.seek(SeekFrom::Start(1)).await.unwrap();
        handle.write_all(b"ab").await.unwrap();
        handle.flush().await.unwrap();
        assert_eq!(handle.stream_position().await.unwrap(), 3);
        let mut appended = file.open(Access::Append).await.unwrap();
        appended.write_all(b"!").await.unwrap();
        appended.flush().await.unwrap();
        assert!(handle.seek(SeekFrom::Current(-100)).await.is_err());
    });
    assert_eq!(fs::read(&path).unwrap(), b"0ab3456789!");
}

#[test]
fn a_write_to_a_handle_opened_to_read_fails_with_the_file_error() {
    let folder = Folder::new();
    let file = handed(&folder.file("a", b"a"));
    let error = run(async {
        let mut handle = file.open(Access::Read).await.unwrap();
        handle.write_all(b"b").await.expect_err("it is open to read")
    });
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(FileError::from(error).kind(), FileErrorKind::Denied);
}

#[test]
fn async_calls_answer_as_the_blocking_ones() {
    let folder = Folder::new();
    let chosen = folder.chosen();
    run(async {
        let file = chosen.create("a.txt").await.unwrap();
        file.write("words").await.unwrap();
        assert_eq!(file.read().await.unwrap(), b"words");
        assert_eq!(file.metadata().await.unwrap().size(), 5);
        let token = file.keep();
        assert_eq!(token.open().await.unwrap().read().await.unwrap(), b"words");
        file.delete().await.unwrap();
        assert_eq!(file.read().await.unwrap_err().kind(), FileErrorKind::NotFound);
    });
}

#[test]
fn kinds_come_from_the_name_and_belong_to_families() {
    let kind = |name: &str| FileRef::at(name).kind();
    assert_eq!(kind("/a/b.PNG"), FileKind::Png);
    assert!(kind("a.gif").is(FileKind::Image));
    assert!(kind("a.srt") == FileKind::Captions && kind("a.vtt").is(FileKind::Text));
    assert!(kind("a.json").is(FileKind::Text));
    assert!(!kind("a.mp4").is(FileKind::Audio));
    assert_eq!(kind("a.unknown"), FileKind::Other);
    assert!(!FileKind::named("org.example.drawing").is(FileKind::Image));
}

#[test]
fn an_error_reads_as_a_sentence_and_survives_an_io_error() {
    let error = FileError::from(io::Error::from_raw_os_error(28));
    assert_eq!(error.kind(), FileErrorKind::Full);
    assert_eq!(error.reason(), crate::Text::message("dukui-file-full"));
    assert_eq!(FileError::from(error.clone().into_io()), error);
}
