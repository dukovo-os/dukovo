// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The write on a model of a computer's files, with an error, a power cut
//! or a change by somebody else at each of its calls, and on real files.

use std::collections::BTreeMap;

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::write::NotWritten;

use super::{Old, hash, read, write};
use crate::files::{Files, Held, Lists, reach};
use crate::model::{Computer, DiskKind, Model, Trouble, What};

const FOLDER: &str = "/system/settings/ssh";
const PATH: &str = "/system/settings/ssh/sshd_config";
const OLD: &str = "PasswordAuthentication no\n";
const NEW: &str = "PasswordAuthentication yes\nAllowUsers alex\n";
const OWNER: (u32, u32) = (0, 44);
const MODE: u32 = 0o2640;

fn file(text: &str) -> What {
    What::File(text.as_bytes().to_vec())
}

fn lists() -> Lists {
    let mut list = Acl::from_mode(MODE);
    list.set(Entry { tag: Tag::User, id: 1001, perm: 4 });
    list.set(Entry { tag: Tag::Mask, id: NO_ID, perm: 4 });
    Lists { access: Some(list.to_value()), inherited: None }
}

/// A computer with the file, whose rights and marks are its own.
fn computer() -> Computer {
    let mut computer = Computer::new(1);
    // One that can lose what a file holds and keep its name, so that a text
    // that was not written out is missed.
    computer.attach("/", "sda2", DiskKind { removable: true, ..DiskKind::default() });
    computer.put(FOLDER, What::Folder(BTreeMap::new()));
    // What is made in the folder is open to more people than the file.
    let mut open = Acl::from_mode(0o777);
    open.set(Entry { tag: Tag::User, id: 1002, perm: 7 });
    open.set(Entry { tag: Tag::Mask, id: NO_ID, perm: 7 });
    computer.give_lists(FOLDER, Lists { access: None, inherited: Some(open.to_value()) });
    computer.put(PATH, file(OLD));
    computer.give(PATH, OWNER, MODE);
    computer.give_lists(PATH, lists());
    computer.give_marks(PATH, vec![("user.xdg.origin.url", b"https://a.example".to_vec())]);
    computer
}

/// Writes `text` over the file as it is there, with `trouble` at a call
/// from then on.
fn over(
    model: &Model,
    text: &str,
    trouble: Option<(u64, Trouble)>,
) -> Result<super::Seen, NotWritten> {
    let folder = reach(model, FOLDER).unwrap();
    let held = model.open(&folder, "sshd_config").unwrap();
    let facts = model.facts_of(Held::File(&held)).unwrap();
    let hash = hash(&read(model, &held, facts.seen.size).unwrap());
    {
        let mut now = model.now();
        now.trouble = trouble.map(|(at, trouble)| (now.calls + at, trouble));
    }
    let old = Old { folder: &folder, name: "sshd_config", file: &held, facts, hash };
    write(model, old, text.as_bytes())
}

/// What the file holds, once it is certain that nothing else of it is
/// another.
fn holds(computer: &Computer) -> String {
    let facts = computer.facts_of(PATH).expect("the name always stands for a file");
    assert_eq!((facts.owner, facts.mode), (OWNER, MODE));
    assert_eq!(computer.lists_of(PATH), Some(lists()));
    assert_eq!(computer.marks_of(PATH).len(), 1);
    let Some(What::File(text)) = computer.what(PATH) else { panic!("no file") };
    String::from_utf8(text.clone()).unwrap()
}

fn is_alone(computer: &Computer) -> bool {
    computer.everything().keys().filter(|path| path.contains("sshd_config")).count() == 1
}

#[test]
fn the_new_text_has_all_that_the_old_file_had() {
    let model = Model::new(computer());
    let seen = over(&model, NEW, None).unwrap();
    let now = model.now();
    assert_eq!(holds(&now), NEW);
    assert_eq!(now.facts_of(PATH).unwrap().seen, seen);
    assert!(is_alone(&now));
}

/// How many calls a write makes that nothing goes wrong with.
fn calls() -> u64 {
    let model = Model::new(computer());
    reach(&model, FOLDER).unwrap();
    let before = model.now().calls;
    over(&model, NEW, None).unwrap();
    model.now().calls - before
}

#[test]
fn a_power_cut_leaves_the_old_file_or_the_new_one_and_never_a_part() {
    let mut new = 0;
    let calls = calls();
    for at in 1..=calls {
        // The moment that the drive was at is by chance.
        for seed in 0..200 {
            let mut computer = computer();
            computer.rng = crate::model::Rng::new(seed);
            let model = Model::new(computer);
            let _ = over(&model, NEW, Some((at, Trouble::Cut)));
            let Some(cut) = model.cut.lock().unwrap().take() else { continue };
            let text = holds(&cut);
            assert!(text == OLD || text == NEW, "at call {at}: {text:?}");
            new += u32::from(text == NEW);
            // What it left goes with the next one.
            let after = Model::new(cut);
            over(&after, "again\n", None).unwrap();
            assert!(is_alone(&after.now()), "at call {at}");
        }
    }
    assert!(new > 0, "none was late enough");
}

#[test]
fn a_call_that_fails_leaves_the_old_file_and_nothing_beside_it() {
    for number in [libc::ENOSPC, libc::EIO, libc::EPERM, libc::EOPNOTSUPP] {
        for at in 1..=calls() {
            let model = Model::new(computer());
            let done = over(&model, NEW, Some((at, Trouble::Fails(number))));
            let now = model.now();
            if holds(&now) == OLD {
                let why = done.unwrap_err();
                assert!(number != libc::ENOSPC || why == NotWritten::Full, "at call {at}: {why:?}");
            }
            assert!(is_alone(&now), "at call {at}");
        }
    }
}

#[test]
fn what_somebody_else_does_meanwhile_stops_it() {
    type Change = fn(&mut Computer);
    let changes: [(&str, Change); 6] = [
        ("another text", |computer| computer.write_new(PATH, b"theirs".to_vec())),
        ("the same text, written again", |computer| {
            computer.write_new(PATH, OLD.as_bytes().to_vec());
        }),
        ("another file of the name", |computer| {
            computer.take(PATH);
            computer.put(PATH, file(OLD));
        }),
        ("a link in its place", |computer| {
            computer.take(PATH);
            computer.put(PATH, What::Link("/system/settings/accounts/shadow".into()));
        }),
        ("other rights", |computer| computer.give(PATH, OWNER, 0o600)),
        ("no file", |computer| computer.take(PATH)),
    ];
    for (what, change) in changes {
        let model = Model::new(computer());
        let folder = reach(&model, FOLDER).unwrap();
        let held = model.open(&folder, "sshd_config").unwrap();
        let facts = model.facts_of(Held::File(&held)).unwrap();
        change(&mut model.now());
        let before = model.now().everything();
        let old = Old {
            folder: &folder,
            name: "sshd_config",
            file: &held,
            facts,
            hash: hash(OLD.as_bytes()),
        };
        assert_eq!(write(&model, old, b"new"), Err(NotWritten::Changed), "{what}");
        assert!(model.now().everything() == before, "{what}");
    }
}

#[test]
fn a_file_longer_than_the_most_is_not_read() {
    let model = Model::new(computer());
    let folder = reach(&model, FOLDER).unwrap();
    let held = model.open(&folder, "sshd_config").unwrap();
    assert!(read(&model, &held, super::TEXT_MAX + 1).is_err());
    assert!(read(&model, &held, 3).is_err(), "it is longer than it was said to be");
}

#[test]
fn a_real_file_keeps_its_rights_and_its_attributes() {
    use std::os::unix::fs::PermissionsExt;

    use crate::system::System;

    let at = std::env::temp_dir().join(format!("file-job-write-{}", std::process::id()));
    std::fs::create_dir(&at).unwrap();
    let path = at.join("a.toml");
    std::fs::write(&path, OLD).unwrap();
    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o4751)).unwrap();
    let noted = sysapi::fs::set_xattr(&path, "user.note", b"mine").is_ok();
    let folder = reach(&System, at.to_str().unwrap()).unwrap();
    let held = System.open(&folder, "a.toml").unwrap();
    let facts = System.facts_of(Held::File(&held)).unwrap();
    let old =
        Old { folder: &folder, name: "a.toml", file: &held, facts, hash: hash(OLD.as_bytes()) };
    let seen = write(&System, old, NEW.as_bytes()).unwrap();
    assert_ne!(seen.ino, facts.seen.ino);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), NEW);
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777, 0o4751);
    if noted {
        assert_eq!(
            sysapi::fs::xattr(&path, "user.note", sysapi::fs::Link::Follow).unwrap(),
            b"mine"
        );
    }
    assert_eq!(std::fs::read_dir(&at).unwrap().count(), 1);
    std::fs::remove_dir_all(at).unwrap();
}
