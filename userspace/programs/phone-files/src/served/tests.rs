// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::fake::Fake;
use crate::mtp;
use crate::ptp::{event, operation};

const WHO: Who = Who { uid: 1000, gid: 1000 };
const STORAGE_NAME: &str = "Internal shared storage";

fn served(fake: Fake) -> (Served<Fake>, Shared<Fake>) {
    let shared = Arc::new(Turns::new(Used::new(Phone::new(fake).unwrap())));
    (Served::new(shared.clone(), WHO), shared)
}

/// The node at `path`, by one look after the other.
fn at(files: &mut Served<Fake>, path: &[&str]) -> Result<FileAttr, Errno> {
    let top = files.attributes(WHO, ROOT)?;
    path.iter().try_fold(top, |folder, name| files.look_up(WHO, folder.ino, OsStr::new(name)))
}

fn names(files: &mut Served<Fake>, node: u64) -> Vec<String> {
    let listed = files.list(WHO, node).unwrap();
    listed.into_iter().map(|listed| listed.name.into_string().unwrap()).collect()
}

fn name(name: &str) -> &OsStr {
    OsStr::new(name)
}

#[test]
fn a_phones_storages_and_folders_are_folders() {
    let mut fake = Fake::android();
    let dcim = fake.folder(0, "DCIM");
    fake.file(dcim, "a.jpg", &[7; 1000]);
    let (mut files, _) = served(fake);
    assert_eq!(names(&mut files, ROOT), [STORAGE_NAME]);
    let storage = at(&mut files, &[STORAGE_NAME]).unwrap();
    assert_eq!((storage.kind, storage.perm, storage.uid), (FileType::Directory, 0o700, 1000));
    assert_eq!(names(&mut files, storage.ino), ["DCIM"]);
    let file = at(&mut files, &[STORAGE_NAME, "DCIM", "a.jpg"]).unwrap();
    assert_eq!((file.kind, file.size, file.perm), (FileType::RegularFile, 1000, 0o600));
    assert_eq!(files.attributes(WHO, file.ino).unwrap(), file);
    assert_eq!(at(&mut files, &["Card"]).unwrap_err(), libc::ENOENT);
    assert_eq!(at(&mut files, &[STORAGE_NAME, "a.jpg"]).unwrap_err(), libc::ENOENT);
    let space = files.space(WHO, ROOT).unwrap();
    assert_eq!(space.blocks * u64::from(space.block), 64 << 30);
    assert_eq!(space.available * u64::from(space.block), 20 << 30);
}

#[test]
fn a_locked_phone_is_empty_until_it_tells_that_it_is_not() {
    let mut fake = Fake::android();
    fake.is_locked = true;
    let (mut files, shared) = served(fake);
    assert!(names(&mut files, ROOT).is_empty());
    let mut used = shared.take();
    used.phone.pipe().is_locked = false;
    used.phone.pipe().tell(event::STORE_ADDED, 1);
    drop(used);
    assert_eq!(names(&mut files, ROOT), [STORAGE_NAME]);
}

#[test]
fn a_copy_to_the_phone_is_whole_before_it_has_its_name() {
    let (mut files, shared) = served(Fake::android());
    let top = at(&mut files, &[STORAGE_NAME]).unwrap().ino;
    let music = files.make(WHO, top, name("Music"), Made::Folder, 0o755).unwrap().ino;
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL;
    let (part, handle) = files.create(WHO, music, name(".a.part"), 0o600, flags).unwrap();
    assert!(shared.take().is_at_work());
    let twice = files.create(WHO, music, name(".a.part"), 0o600, flags);
    assert_eq!(twice.unwrap_err(), libc::EEXIST);
    let bytes: Vec<u8> = (0..3 << 20).map(|at| (at % 251) as u8).collect();
    for (at, piece) in bytes.chunks(1 << 20).enumerate() {
        assert_eq!(files.write(handle, (at << 20) as u64, piece).unwrap(), 1 << 20);
    }
    files.sync(handle).unwrap();
    files.close(handle).unwrap();
    files.rename(WHO, (music, name(".a.part")), (music, name("a.flac")), false).unwrap();
    assert_eq!(names(&mut files, music), ["a.flac"]);
    let there = at(&mut files, &[STORAGE_NAME, "Music", "a.flac"]).unwrap();
    assert_eq!((there.ino, there.size), (part.ino, 3 << 20));
    let handle = files.open(WHO, there.ino, libc::O_RDONLY).unwrap();
    assert!(files.read(handle, 0, 4 << 20).unwrap() == bytes);
    assert!(files.read(handle, 4 << 20, 10).unwrap().is_empty());
    assert_eq!(files.write(handle, 0, b"x").unwrap_err(), libc::EBADF);
    files.close(handle).unwrap();
    assert!(shared.take().phone.pipe().is_quiet());
}

#[test]
fn only_an_empty_folder_is_removed() {
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Music");
    fake.file(folder, "a", b"a");
    let (mut files, _) = served(fake);
    let top = at(&mut files, &[STORAGE_NAME]).unwrap().ino;
    let music = at(&mut files, &[STORAGE_NAME, "Music"]).unwrap().ino;
    let refused = files.remove(WHO, top, name("Music"), true);
    assert_eq!(refused.unwrap_err(), libc::ENOTEMPTY);
    assert_eq!(files.remove(WHO, top, name("Music"), false).unwrap_err(), libc::EISDIR);
    files.remove(WHO, music, name("a"), false).unwrap();
    files.remove(WHO, top, name("Music"), true).unwrap();
    assert!(names(&mut files, top).is_empty());
    assert_eq!(files.attributes(WHO, music).unwrap_err(), libc::ENOENT);
}

#[test]
fn a_folder_with_files_that_the_phone_did_not_describe_stays() {
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Camera");
    let hidden = fake.file(folder, "1.jpg", b"1");
    fake.file(folder, "2.jpg", b"2");
    let empty = fake.folder(0, "Empty");
    let (mut files, shared) = served(fake);
    let top = at(&mut files, &[STORAGE_NAME]).unwrap().ino;
    let camera = at(&mut files, &[STORAGE_NAME, "Camera"]).unwrap().ino;
    let busy = (operation::GET_OBJECT_INFO, response::DEVICE_BUSY);
    shared.take().phone.pipe().fails = Some(busy);
    assert_eq!(names(&mut files, camera), ["2.jpg"]);
    files.remove(WHO, camera, name("2.jpg"), false).unwrap();
    assert_eq!(files.remove(WHO, top, name("Camera"), true).unwrap_err(), libc::ENOTEMPTY);
    // Nor does another folder take its place.
    let (from, to) = ((top, name("Empty")), (top, name("Camera")));
    assert_eq!(files.rename(WHO, from, to, true).unwrap_err(), libc::ENOTEMPTY);
    let mut used = shared.take();
    let items = &used.phone.pipe().items;
    assert!(items.contains_key(&hidden) && items.contains_key(&empty));
    drop(used);
    assert_eq!(names(&mut files, camera), ["1.jpg"]);
}

#[test]
fn a_rename_replaces_only_when_it_may_and_loses_nothing_when_it_fails() {
    let mut fake = Fake::android();
    let old = fake.file(0, "a.txt", b"old");
    let new = fake.file(0, "b.txt", b"new");
    let folder = fake.folder(0, "Music");
    let (mut files, shared) = served(fake);
    let top = at(&mut files, &[STORAGE_NAME]).unwrap().ino;
    let (from, to) = ((top, name("b.txt")), (top, name("a.txt")));
    assert_eq!(files.rename(WHO, from, to, false).unwrap_err(), libc::EEXIST);
    assert_eq!(files.rename(WHO, from, (top, name("Music")), true).unwrap_err(), libc::EISDIR);
    // The phone fails once the file that is there is out of the way.
    let denied = (operation::MOVE_OBJECT, response::ACCESS_DENIED);
    shared.take().phone.pipe().fails = Some(denied);
    let music = at(&mut files, &[STORAGE_NAME, "Music"]).unwrap().ino;
    assert_eq!(files.rename(WHO, from, (music, name("b.txt")), true).unwrap_err(), libc::EACCES);
    assert_eq!(names(&mut files, top), ["Music", "a.txt", "b.txt"]);
    files.rename(WHO, from, to, true).unwrap();
    assert_eq!(names(&mut files, top), ["Music", "a.txt"]);
    files.rename(WHO, (top, name("a.txt")), (music, name("c.txt")), false).unwrap();
    let mut used = shared.take();
    let items = &used.phone.pipe().items;
    assert!(!items.contains_key(&old));
    assert_eq!((items[&new].name.as_str(), items[&new].parent), ("c.txt", folder));
}

#[test]
fn a_camera_is_read_only_but_for_deleting() {
    let mut fake = Fake::camera();
    fake.file(0, "a.jpg", b"a");
    let (mut files, _) = served(fake);
    let top = at(&mut files, &[STORAGE_NAME]).unwrap().ino;
    let file = at(&mut files, &[STORAGE_NAME, "a.jpg"]).unwrap();
    assert_eq!(file.perm, 0o400);
    assert_eq!(files.open(WHO, file.ino, libc::O_RDWR).unwrap_err(), libc::EROFS);
    let made = files.make(WHO, top, name("b"), Made::Folder, 0o700);
    assert_eq!(made.unwrap_err(), libc::EROFS);
    let renamed = files.rename(WHO, (top, name("a.jpg")), (top, name("b.jpg")), false);
    assert_eq!(renamed.unwrap_err(), libc::EROFS);
    files.remove(WHO, top, name("a.jpg"), false).unwrap();
}

#[test]
fn what_a_phone_does_not_keep_is_refused() {
    let mut fake = Fake::android();
    fake.file(0, "a", b"abc");
    let (mut files, shared) = served(fake);
    let file = at(&mut files, &[STORAGE_NAME, "a"]).unwrap();
    let same = Changes { mode: Some(0o600), uid: Some(1000), ..Changes::default() };
    assert_eq!(files.set(WHO, file.ino, &same).unwrap(), file);
    for changes in [
        Changes { mode: Some(0o644), ..Changes::default() },
        Changes { uid: Some(0), ..Changes::default() },
        Changes { modified: Some(folder_server::TimeOrNow::Now), ..Changes::default() },
    ] {
        assert_eq!(files.set(WHO, file.ino, &changes).unwrap_err(), libc::EPERM);
    }
    let shorter = Changes { size: Some(1), ..Changes::default() };
    assert_eq!(files.set(WHO, file.ino, &shorter).unwrap().size, 1);
    let mut used = shared.take();
    assert_eq!(used.phone.pipe().asked.last(), Some(&mtp::operation::END_EDIT_OBJECT));
}

#[test]
fn a_number_of_an_earlier_session_is_never_another_file() {
    let mut fake = Fake::android();
    let handle = fake.file(0, "a", b"a");
    let (mut files, shared) = served(fake);
    let file = at(&mut files, &[STORAGE_NAME, "a"]).unwrap();
    let mut used = shared.take();
    used.phone.pipe().items.get_mut(&handle).unwrap().name = "b".into();
    drop(used);
    let folder = at(&mut files, &[STORAGE_NAME]).unwrap();
    let writes = files.open(WHO, file.ino, libc::O_WRONLY).unwrap();
    // It has to be reset, and nobody has asked for anything since.
    shared.take().phone.pipe().babbles = Some(mtp::operation::BEGIN_EDIT_OBJECT);
    assert_eq!(files.write(writes, 0, b"x").unwrap_err(), libc::EIO);
    assert_eq!(files.write(writes, 0, b"x").unwrap_err(), libc::ESTALE);
    let shorter = Changes { size: Some(0), ..Changes::default() };
    assert_eq!(files.set(WHO, file.ino, &shorter).unwrap_err(), libc::ESTALE);
    assert_eq!(files.remove(WHO, folder.ino, name("b"), false).unwrap_err(), libc::ESTALE);
    assert_eq!(shared.take().phone.pipe().items[&handle].bytes, b"a");
    let other = at(&mut files, &[STORAGE_NAME, "b"]).unwrap();
    assert_ne!(other.ino, file.ino);
    assert_eq!(files.attributes(WHO, file.ino).unwrap_err(), libc::ESTALE);
    assert_eq!(files.open(WHO, file.ino, libc::O_RDONLY).unwrap_err(), libc::ESTALE);
}

#[test]
fn a_file_whose_size_the_device_does_not_say_is_not_read_as_if_it_ended_there() {
    let bytes = b"the start of a very long video";
    let mut camera = Fake::camera();
    camera.operations.push(operation::GET_PARTIAL_OBJECT);
    for (fake, opens) in [(camera, false), (Fake::android(), true)] {
        let mut fake = fake;
        let handle = fake.file(0, "long.mp4", bytes);
        fake.items.get_mut(&handle).unwrap().size = Some(5 << 30);
        let (mut files, _) = served(fake);
        let file = at(&mut files, &[STORAGE_NAME, "long.mp4"]).unwrap();
        let opened = files.open(WHO, file.ino, libc::O_RDONLY);
        if opens {
            assert_eq!(file.size, 5 << 30);
            assert_eq!(files.read(opened.unwrap(), 0, 9).unwrap(), b"the start");
        } else {
            assert_eq!(opened.unwrap_err(), libc::EIO);
        }
    }
}
