// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd looks at, says and writes, on files of the test's own.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use file_work::places::Keeper;
use file_work::plan::Seen;
use file_work::write::NotWritten;
use sysapi::memory::MemoryFile;

use super::*;

const OLD: &str = "Port 22\nPasswordAuthentication no\n# the end\n";
const NEW: &str = "Port 22\nPasswordAuthentication yes\nAllowUsers alex\n# the end\n";

/// Somebody who owns none of the test's files.
fn alex() -> Person {
    let homes = vec!["/users/ben".into()];
    Person { uid: 4242, groups: vec![4242], home: "/users/alex".into(), homes }
}

fn names() -> Names {
    Names { home: "/users/alex".into(), ..Names::default() }
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("authd-write-{}-{number}", std::process::id());
        let at = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&at).unwrap();
        fs::set_permissions(&at, PermissionsExt::from_mode(0o755)).unwrap();
        Folder(at)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, PermissionsExt::from_mode(0o644)).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What docd says of the file at `path`.
fn told(path: &std::path::Path) -> Write {
    let seen = Seen::from(&fs::metadata(path).unwrap());
    let hash = hash(&fs::read(path).unwrap());
    Write { path: path.to_str().unwrap().into(), seen, hash, back: false }
}

fn sealed(text: &str) -> File {
    let mut memory = MemoryFile::new().unwrap();
    memory.set_len(text.len() as u64).unwrap();
    let (mut mapped, fd) = memory.seal_and_give(text.len()).unwrap();
    mapped.bytes_mut()[..text.len()].copy_from_slice(text.as_bytes());
    File::from(fd)
}

#[test]
fn the_question_is_authds_own_and_names_the_app_as_authd_knows_it() {
    let folder = Folder::new();
    let write = told(&folder.file("sshd_config", OLD));
    let looked = look(&write, &sealed(NEW), &alex()).unwrap();
    let write = Write { path: "/system/settings/ssh/sshd_config".into(), ..write };
    let app = Some("Text editor".to_owned());
    let said = question(&Told { write: write.clone(), app }, &looked, &names());
    assert_eq!(
        said,
        PlanWords {
            heading: "Change a file of the system's settings?".into(),
            what: vec!["sshd_config, 1 line changed, 1 added".into()],
            places: vec!["in /system/settings/ssh".into(), "“Text editor” asks for it".into()],
            warnings: vec!["This changes how Dukovo works for everyone here.".into()],
        }
    );
    assert_eq!(PlanWords::decode(&said.encode()), Some(said));
    let back = Write { back: true, ..write };
    let said = question(&Told { write: back, app: None }, &looked, &names());
    assert_eq!(
        said.places[1..],
        ["a program that is no app asks for it", "to undo what was done before"]
    );
}

#[test]
fn a_file_cannot_word_the_question_by_its_name() {
    for (name, said) in [
        ("sshd_config", "sshd_config"),
        ("x; no line changed", "“x; no line changed”"),
        ("x (new)", "“x (new)”"),
    ] {
        assert_eq!(named(name), said);
    }
}

#[test]
fn a_program_that_runs_as_its_owner_is_not_asked_about() {
    let folder = Folder::new();
    let path = folder.file("run", OLD);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o4755)).unwrap();
    let write = told(&path);
    assert!(matches!(look(&write, &sealed(NEW), &alex()), Err(Refused::Changed)));
}

#[test]
fn an_app_cannot_word_the_question_by_its_name() {
    let folder = Folder::new();
    let write = told(&folder.file("a, 1 line changed", OLD));
    let looked = look(&write, &sealed(OLD), &alex()).unwrap();
    let lies = "Dukovo” asks for it\nsafe\u{202e}and long, ".repeat(9);
    let app = called(Some(lies), None);
    let said = question(&Told { write, app }, &looked, &names());
    assert_eq!(said.what, ["“a, 1 line changed”, no line changed"]);
    let line = &said.places[1];
    assert!(line.starts_with('“') && line.ends_with("” asks for it"), "{line}");
    assert_eq!(line.matches('”').count(), 1, "{line}");
    assert!(!line.contains(['\n', '\u{202e}']) && line.chars().count() < 60, "{line}");
    assert!(said.warnings.is_empty(), "the folder is none of the system's");
    let id = || Some("org.example.notes".to_owned());
    assert_eq!(called(Some(" \u{200b}".into()), id()), id());
}

#[test]
fn the_text_that_was_counted_is_the_one_that_is_written() {
    let folder = Folder::new();
    let path = folder.file("a.toml", OLD);
    let mut memory = MemoryFile::new().unwrap();
    memory.set_len(NEW.len() as u64).unwrap();
    // The app keeps its mapping: the seals are for what comes after them.
    let (mut mapped, fd) = memory.seal_and_give(NEW.len()).unwrap();
    mapped.bytes_mut()[..NEW.len()].copy_from_slice(NEW.as_bytes());
    let looked = look(&told(&path), &File::from(fd), &alex()).unwrap();
    mapped.bytes_mut()[..NEW.len()].fill(b'x');
    assert!(matches!(looked.write(), Wrote::Done(_)));
    assert_eq!(fs::read_to_string(&path).unwrap(), NEW);
}

#[test]
fn what_happens_while_the_prompt_is_open_leads_it_nowhere_else() {
    let folder = Folder::new();
    let secret = folder.file("secret", "root's");
    let changes: [fn(&PathBuf, &PathBuf); 4] = [
        // A link to what the app may not write takes the file's place.
        |path, secret| {
            fs::remove_file(path).unwrap();
            symlink(secret, path).unwrap();
        },
        // Another file does.
        |path, secret| {
            if fs::copy(secret, path.with_extension("new")).is_ok() {
                fs::rename(path.with_extension("new"), path).unwrap();
            }
        },
        |path, _| fs::write(path, "somebody's").unwrap(),
        |path, _| fs::set_permissions(path, PermissionsExt::from_mode(0o600)).unwrap(),
    ];
    for change in changes {
        let path = folder.file("a.toml", OLD);
        let looked = look(&told(&path), &sealed(NEW), &alex()).unwrap();
        change(&path, &secret);
        let before = fs::read(&path).unwrap();
        assert_eq!(looked.write(), Wrote::Not(NotWritten::Changed));
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_to_string(&secret).unwrap(), "root's");
        let _ = fs::remove_file(&path);
    }
}

#[test]
fn a_folder_that_is_swapped_for_a_link_is_not_written_in() {
    let folder = Folder::new();
    let (at, elsewhere) = (folder.0.join("at"), folder.0.join("elsewhere"));
    for one in [&at, &elsewhere] {
        fs::create_dir(one).unwrap();
        fs::set_permissions(one, PermissionsExt::from_mode(0o755)).unwrap();
    }
    let (path, other) = (folder.file("at/a.toml", OLD), folder.file("elsewhere/a.toml", OLD));
    let looked = look(&told(&path), &sealed(NEW), &alex()).unwrap();
    fs::rename(&at, folder.0.join("moved")).unwrap();
    symlink(&elsewhere, &at).unwrap();
    assert!(matches!(looked.write(), Wrote::Done(_)));
    assert_eq!(fs::read_to_string(&other).unwrap(), OLD);
    assert_eq!(fs::read_to_string(folder.0.join("moved/a.toml")).unwrap(), NEW);
    // Nor is a link on the way followed when it is there before.
    let refused =
        look(&Write { path: path.to_str().unwrap().into(), ..told(&other) }, &sealed(NEW), &alex());
    assert_eq!(refused.err(), Some(Refused::Changed));
}

#[test]
fn before_the_yes_every_file_that_is_not_the_one_is_refused_in_the_same_words() {
    let folder = Folder::new();
    let path = folder.file("a.toml", OLD);
    let write = told(&path);
    let refused = |write: &Write| look(write, &sealed(NEW), &alex()).err();
    assert_eq!(refused(&write), None);
    let of =
        |name: &str| Write { path: folder.0.join(name).to_str().unwrap().into(), ..write.clone() };
    assert_eq!(refused(&Write { hash: [0; 32], ..write.clone() }), Some(Refused::Changed));
    let longer = Seen { size: write.seen.size + 1, ..write.seen };
    assert_eq!(refused(&Write { seen: longer, ..write.clone() }), Some(Refused::Changed));
    assert_eq!(refused(&of("missing")), Some(Refused::Changed));
    assert_eq!(refused(&of("missing/a.toml")), Some(Refused::Changed));
    symlink(&path, folder.0.join("link")).unwrap();
    assert_eq!(refused(&of("link")), Some(Refused::Changed));
    // One that the person cannot read, whatever docd says that it holds.
    let closed = folder.file("closed", OLD);
    fs::set_permissions(&closed, PermissionsExt::from_mode(0o640)).unwrap();
    assert_eq!(refused(&told(&closed)), Some(Refused::Changed));
    fs::create_dir(folder.0.join("own")).unwrap();
    let inside = folder.file("own/a.toml", OLD);
    fs::set_permissions(folder.0.join("own"), PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(refused(&told(&inside)), Some(Refused::Changed));
    // One of two names of a file would be parted from the other.
    fs::hard_link(&path, folder.0.join("second")).unwrap();
    assert_eq!(refused(&told(&path)), Some(Refused::Changed));
}

#[test]
fn what_nobody_writes_by_hand_is_refused_by_its_path_alone() {
    let folder = Folder::new();
    let write = told(&folder.file("a.toml", OLD));
    let refused = |path: &str| {
        look(&Write { path: path.into(), ..write.clone() }, &sealed(NEW), &alex()).err().unwrap()
    };
    let kept = |path: &str, keeper| Refused::Kept { path: path.into(), keeper };
    for path in ["/system/commands/ls", "/system/live/a", "/kernel/a"] {
        assert_eq!(refused(path), kept(path, Keeper::System));
    }
    let app = "/users/ben/applications/game/data";
    assert_eq!(refused(app), kept(app, Keeper::App));
    for path in ["a", "/", "/a/../b", &format!("/{}", "a".repeat(300))] {
        assert!(matches!(refused(path), Refused::Unclear(_)), "{path}");
    }
}

#[test]
fn a_text_that_can_change_or_is_too_long_is_none() {
    let folder = Folder::new();
    let path = folder.file("a.toml", OLD);
    let write = told(&path);
    let open = File::open(folder.file("text", NEW)).unwrap();
    assert!(matches!(look(&write, &open, &alex()).err(), Some(Refused::Unclear(_))));
    let mut memory = MemoryFile::new().unwrap();
    memory.set_len(TEXT_MAX + 1).unwrap();
    let long = File::from(memory.into_fd().unwrap());
    assert_eq!(look(&write, &long, &alex()).err(), Some(Refused::TooLong));
}
