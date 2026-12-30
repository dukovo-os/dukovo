// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::fake::{Fake, Oddities, STORAGE};
use crate::pipe::TRANSFER;

const TOP_FOLDER: Folder = Folder { storage: STORAGE, handle: 0 };

fn within(handle: u32) -> Folder {
    Folder { storage: STORAGE, handle }
}

fn open(fake: Fake) -> Phone<Fake> {
    let mut phone = Phone::new(fake).unwrap();
    assert!(phone.look_again().unwrap());
    phone
}

fn listed(phone: &mut Phone<Fake>, folder: Folder) -> Vec<String> {
    phone.names(folder).unwrap().keys().cloned().collect()
}

fn whole(phone: &mut Phone<Fake>, handle: u32, piece: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut part = vec![0; piece];
    loop {
        match phone.read(handle, bytes.len() as u64, &mut part)? {
            0 => return Ok(bytes),
            count => bytes.extend(&part[..count]),
        }
    }
}

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|at| (at % 251) as u8).collect()
}

fn count(phone: &mut Phone<Fake>, operation: u16) -> usize {
    phone.pipe().asked.iter().filter(|&&asked| asked == operation).count()
}

#[test]
fn a_phone_says_what_it_is() {
    let phone = Phone::new(Fake::android()).unwrap();
    assert_eq!((phone.name(), phone.kind(), phone.serial()), ("Pixel 9", Kind::Phone, "0A1B"));
    let camera = Phone::new(Fake::camera()).unwrap();
    assert_eq!((camera.name(), camera.kind()), ("X100", Kind::Camera));
    let iphone = Phone::new(Fake::iphone()).unwrap();
    assert_eq!((iphone.name(), iphone.kind()), ("iPhone", Kind::Phone));
}

#[test]
fn a_locked_phone_shows_its_storage_once_it_is_unlocked() {
    let mut fake = Fake::android();
    fake.is_locked = true;
    let mut phone = Phone::new(fake).unwrap();
    assert!(!phone.look_again().unwrap());
    assert!(phone.storages().is_empty());
    phone.pipe().is_locked = false;
    assert!(phone.look_again().unwrap());
    assert_eq!(phone.storages()[0].name, "Internal shared storage");
    assert!(!phone.look_again().unwrap(), "asked again for nothing");
    phone.pipe().is_locked = true;
    phone.pipe().tell(event::STORE_REMOVED, STORAGE);
    assert!(phone.hear().unwrap());
    assert!(phone.look_again().unwrap());
    assert!(phone.storages().is_empty());
}

#[test]
fn an_iphone_that_shows_a_storage_with_nothing_on_it_is_locked() {
    let mut phone = Phone::new(Fake::iphone()).unwrap();
    assert!(!phone.look_again().unwrap());
    assert!(phone.storages().is_empty());
    phone.pipe().folder(0, "DCIM");
    assert!(phone.look_again().unwrap());
    assert_eq!(phone.storages().len(), 1);
    assert_eq!(count(&mut phone, operation::OPEN_SESSION), 3, "one more each time it looked");
}

/// A phone with folders of a few and of many files, asked in every way.
#[test]
fn folders_are_listed_whatever_is_odd_about_a_device() {
    let on = Oddities::default();
    let all = [
        on,
        Oddities { no_empty_packets: true, ..on },
        Oddities { header_alone: true, ..on },
        Oddities { no_length: true, ..on },
        Oddities { halts: true, ..on },
        Oddities { no_folders: true, ..on },
        Oddities { short_lists: true, ..on },
        Oddities { no_numbers: true, ..on },
        Oddities { left_open: true, ..on },
    ];
    for odd in all {
        for mut fake in [Fake::android(), Fake::camera()] {
            fake.odd = odd;
            let dcim = fake.folder(0, "DCIM");
            let camera = fake.folder(dcim, "Camera");
            for number in 0..200 {
                fake.file(camera, &format!("IMG_{number:04}.jpg"), &pattern(number));
            }
            fake.file(0, "note.txt", b"hello");
            let mut phone = open(fake);
            assert_eq!(listed(&mut phone, TOP_FOLDER), ["DCIM", "note.txt"], "{odd:?}");
            assert_eq!(listed(&mut phone, within(dcim)), ["Camera"], "{odd:?}");
            let names = listed(&mut phone, within(camera));
            assert_eq!(names.len(), 200, "{odd:?}");
            let handle = phone.names(within(camera)).unwrap()["IMG_0199.jpg"];
            let object = phone.object(handle).unwrap();
            assert_eq!((object.size, object.is_folder), (199, false));
            assert_eq!(object.changed, dates::seconds("20261220T101112Z"));
            assert_eq!(phone.pipe().resets, 0, "{odd:?}");
        }
    }
}

#[test]
fn a_large_folder_is_asked_for_at_once_and_only_once() {
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Camera");
    for number in 0..1000 {
        fake.file(folder, &format!("{number}"), &[]);
    }
    let mut phone = open(fake);
    for _ in 0..3 {
        assert_eq!(listed(&mut phone, within(folder)).len(), 1000);
    }
    assert_eq!(count(&mut phone, operation::GET_OBJECT_INFO), 0);
    assert_eq!(count(&mut phone, mtp::operation::GET_OBJECT_PROP_LIST), 1);
}

#[test]
fn a_file_is_read_whole_and_from_anywhere() {
    let on = Oddities::default();
    let odd = [
        on,
        Oddities { no_empty_packets: true, ..on },
        Oddities { header_alone: true, ..on },
        Oddities { no_length: true, ..on },
    ];
    // Around a packet's end, and more than one transfer and one part.
    for length in [0, 1, 499, 500, 501, 1012, TRANSFER - 12, TRANSFER, 5_000_000] {
        for odd in odd {
            for mut fake in [Fake::android(), Fake::camera()] {
                fake.odd = odd;
                let bytes = pattern(length);
                let handle = fake.file(0, "a.jpg", &bytes);
                let mut phone = open(fake);
                phone.names(TOP_FOLDER).unwrap();
                assert!(whole(&mut phone, handle, 100_000).unwrap() == bytes, "{length} {odd:?}");
                if length > 1000 {
                    let mut part = [0; 10];
                    for at in [length - 10, 7, length / 2, length / 2 + 1] {
                        assert_eq!(phone.read(handle, at as u64, &mut part), Ok(10));
                        assert_eq!(part, bytes[at..at + 10]);
                    }
                }
                assert_eq!(phone.pipe().resets, 0);
            }
        }
    }
}

#[test]
fn a_folder_can_be_looked_at_while_a_file_is_sent_whole() {
    let mut fake = Fake::camera();
    let bytes = pattern(9_000_000);
    let handle = fake.file(0, "clip.mov", &bytes);
    let folder = fake.folder(0, "DCIM");
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    let mut part = vec![0; 1 << 20];
    assert!(phone.read(handle, 0, &mut part).unwrap() > 0);
    assert!(listed(&mut phone, within(folder)).is_empty());
    assert!(whole(&mut phone, handle, 1 << 20).unwrap() == bytes);
    assert!(phone.pipe().is_quiet());
}

#[test]
fn a_file_shorter_than_it_was_said_to_be_is_an_error_and_not_its_end() {
    for mut fake in [Fake::android(), Fake::camera()] {
        let handle = fake.file(0, "a.jpg", &pattern(3000));
        let mut phone = open(fake);
        phone.names(TOP_FOLDER).unwrap();
        phone.pipe().items.get_mut(&handle).unwrap().bytes.truncate(2000);
        assert_eq!(whole(&mut phone, handle, 4096), Err(Error::Broken));
        assert!(phone.names(TOP_FOLDER).is_ok(), "and it goes on");
    }
}

#[test]
fn a_device_that_falls_silent_is_taken_back_and_asked_again() {
    let mut fake = Fake::android();
    let handle = fake.file(0, "a.jpg", b"abc");
    fake.is_silent = Some(mtp::operation::GET_PARTIAL_OBJECT_64);
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    assert_eq!(whole(&mut phone, handle, 10), Err(Error::TimedOut));
    assert_eq!(whole(&mut phone, handle, 10).unwrap(), b"abc");
    assert_eq!(phone.pipe().resets, 0);
}

#[test]
fn an_answer_that_comes_late_is_not_taken_for_the_next() {
    let mut fake = Fake::android();
    let handle = fake.file(0, "a.jpg", b"abc");
    fake.is_late = Some(mtp::operation::GET_PARTIAL_OBJECT_64);
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    assert_eq!(whole(&mut phone, handle, 10), Err(Error::TimedOut));
    assert_eq!(whole(&mut phone, handle, 10).unwrap(), b"abc");
    assert_eq!(phone.pipe().resets, 0);
}

#[test]
fn a_device_that_does_not_stop_is_reset_and_goes_on_in_a_new_session() {
    let mut fake = Fake::android();
    let handle = fake.file(0, "a.jpg", b"abc");
    fake.babbles = Some(mtp::operation::GET_PARTIAL_OBJECT_64);
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    assert_eq!(whole(&mut phone, handle, 10), Err(Error::Broken));
    assert_eq!(phone.pipe().resets, 1);
    assert_eq!(listed(&mut phone, TOP_FOLDER), ["a.jpg"]);
    assert_eq!(whole(&mut phone, handle, 10).unwrap(), b"abc");
    assert_eq!(phone.pipe().resets, 1);
}

#[test]
fn what_the_phone_tells_of_is_followed() {
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Camera");
    let old = fake.file(folder, "1.jpg", b"1");
    let other = fake.file(folder, "2.jpg", b"2");
    let mut phone = open(fake);
    assert_eq!(listed(&mut phone, within(folder)), ["1.jpg", "2.jpg"]);
    let fake = phone.pipe();
    let new = fake.file(folder, "3.jpg", b"333");
    fake.items.remove(&old);
    fake.items.get_mut(&other).unwrap().bytes = b"22".to_vec();
    fake.tell(event::OBJECT_ADDED, new);
    fake.tell(event::OBJECT_REMOVED, old);
    fake.tell(event::OBJECT_INFO_CHANGED, other);
    assert!(phone.hear().unwrap());
    assert_eq!(listed(&mut phone, within(folder)), ["2.jpg", "3.jpg"]);
    assert_eq!(phone.object(other).unwrap().size, 2);
    assert_eq!(count(&mut phone, operation::GET_OBJECT_HANDLES), 1, "asked for by itself alone");
}

#[test]
fn what_is_not_described_is_asked_about_until_it_is() {
    let busy = Some((operation::GET_OBJECT_INFO, response::DEVICE_BUSY));
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Camera");
    let first = fake.file(folder, "1.jpg", b"1");
    fake.file(folder, "2.jpg", b"2");
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    phone.pipe().fails = busy;
    assert_eq!(phone.look_at(within(folder)), Ok(vec![first]));
    assert_eq!(listed(&mut phone, within(folder)), ["2.jpg"]);
    phone.pipe().fails = busy;
    assert_eq!(phone.look_at(within(folder)), Ok(vec![first]), "it is busy again");
    assert_eq!(phone.look_at(within(folder)), Ok(Vec::new()));
    assert_eq!(listed(&mut phone, within(folder)), ["1.jpg", "2.jpg"]);
    // One that it tells of, while it cannot say more.
    for (name, fails) in [("3.jpg", response::DEVICE_BUSY), ("4.jpg", response::ACCESS_DENIED)] {
        let new = phone.pipe().file(folder, name, b"3");
        phone.pipe().tell(event::OBJECT_ADDED, new);
        phone.pipe().fails = Some((operation::GET_OBJECT_INFO, fails));
        phone.hear().unwrap();
        assert!(!listed(&mut phone, within(folder)).contains(&name.to_owned()));
        assert_eq!(phone.look_at(within(folder)), Ok(Vec::new()));
        assert!(listed(&mut phone, within(folder)).contains(&name.to_owned()));
    }
    let new = phone.pipe().file(folder, "5.jpg", b"5");
    phone.pipe().tell(event::OBJECT_ADDED, new);
    phone.pipe().is_silent = Some(operation::GET_OBJECT_INFO);
    phone.hear().unwrap();
    assert_eq!(phone.names(within(folder)).unwrap_err(), Error::TimedOut);
    assert_eq!(phone.look_at(within(folder)), Ok(Vec::new()));
    assert_eq!(listed(&mut phone, within(folder)).len(), 5);
    assert_eq!(count(&mut phone, operation::GET_OBJECT_HANDLES), 2, "each folder once");
}

/// A device that lists a storage's objects together has its folders deleted
/// too, and no other object keeps them from it.
#[test]
fn a_folder_is_deleted_only_when_the_device_says_that_nothing_is_in_it() {
    for no_folders in [false, true] {
        let mut fake = Fake::camera();
        fake.odd.no_folders = no_folders;
        let folder = fake.folder(0, "100_FUJI");
        let other = fake.folder(0, "101_FUJI");
        fake.file(other, "1.jpg", b"1");
        let mut phone = open(fake);
        phone.names(TOP_FOLDER).unwrap();
        assert!(listed(&mut phone, within(folder)).is_empty());
        let new = phone.pipe().file(folder, "2.jpg", b"2");
        assert_eq!(phone.delete(folder), Err(Error::NotEmpty), "it was not told of");
        phone.pipe().fails = Some((operation::GET_OBJECT_HANDLES, response::DEVICE_BUSY));
        let busy = Err(Error::Said(response::DEVICE_BUSY));
        assert_eq!(phone.delete(folder), busy);
        assert_eq!(listed(&mut phone, within(folder)), ["2.jpg"]);
        phone.delete(new).unwrap();
        phone.delete(folder).unwrap();
        assert_eq!(listed(&mut phone, TOP_FOLDER), ["101_FUJI"]);
        assert_eq!(phone.pipe().items.len(), 2);
    }
}

#[test]
fn names_are_ones_a_file_can_have_and_no_two_are_the_same() {
    let mut fake = Fake::android();
    for name in ["a/b", "a/b", "..", "", "x\u{1}"] {
        fake.file(0, name, &[]);
    }
    let mut phone = open(fake);
    assert_eq!(listed(&mut phone, TOP_FOLDER), ["a_b", "a_b (2)", "unnamed", "unnamed (2)", "x_"]);
}

#[test]
fn a_folder_that_is_said_to_be_in_itself_ends() {
    let mut fake = Fake::android();
    let outer = fake.folder(0, "outer");
    let inner = fake.folder(outer, "inner");
    let mut phone = open(fake);
    assert_eq!(listed(&mut phone, TOP_FOLDER), ["outer"]);
    phone.pipe().items.get_mut(&outer).unwrap().parent = inner;
    assert_eq!(listed(&mut phone, within(outer)), ["inner"]);
    assert!(listed(&mut phone, within(inner)).is_empty());
    assert_eq!(phone.object(inner), None, "nothing leads there any more");
}

#[test]
fn files_are_made_written_renamed_moved_and_deleted() {
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Music");
    let mut phone = open(fake);
    assert_eq!(phone.access(STORAGE), Access::Write);
    phone.names(TOP_FOLDER).unwrap();
    let bytes = pattern(3_000_000);
    let handle = phone.make(within(folder), ".song.part", false).unwrap();
    for (at, part) in bytes.chunks(130_000).enumerate() {
        phone.write(handle, at as u64 * 130_000, part).unwrap();
    }
    assert!(whole(&mut phone, handle, 1 << 20).unwrap() == bytes, "also before it is done");
    phone.finish(handle).unwrap();
    phone.rename(handle, "song.flac").unwrap();
    assert_eq!(listed(&mut phone, within(folder)), ["song.flac"]);
    let item = phone.pipe().items[&handle].clone();
    assert!(item.name == "song.flac" && item.bytes == bytes);
    phone.move_to(handle, TOP_FOLDER).unwrap();
    assert_eq!(listed(&mut phone, TOP_FOLDER), ["Music", "song.flac"]);
    assert!(listed(&mut phone, within(folder)).is_empty());
    phone.set_size(handle, 5).unwrap();
    phone.finish(handle).unwrap();
    assert_eq!(whole(&mut phone, handle, 10).unwrap(), &bytes[..5]);
    phone.delete(handle).unwrap();
    assert_eq!(listed(&mut phone, TOP_FOLDER), ["Music"]);
    assert_eq!(phone.pipe().items.len(), 1);
    let inner = phone.make(within(folder), "Albums", true).unwrap();
    assert!(phone.object(inner).unwrap().is_folder);
    assert_eq!(phone.delete(folder), Err(Error::NotEmpty));
    phone.delete(inner).unwrap();
    assert_eq!(phone.object(inner), None);
    phone.delete(folder).unwrap();
    assert!(phone.pipe().is_quiet());
}

#[test]
fn a_phone_that_is_full_is_said_to_be() {
    let mut fake = Fake::android();
    let handle = fake.file(0, "a", &[]);
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    let general = 0x2002;
    phone.pipe().fails = Some((mtp::operation::SEND_PARTIAL_OBJECT, general));
    assert_eq!(phone.write(handle, 0, b"a"), Err(Error::Said(general)));
    phone.pipe().fails = Some((mtp::operation::SEND_PARTIAL_OBJECT, general));
    phone.pipe().free = 1000;
    assert_eq!(phone.write(handle, 0, b"a"), Err(Error::Said(response::STORE_FULL)));
    assert_eq!(phone.object(handle).unwrap().size, 0);
    assert_eq!(phone.finish(handle), Ok(()));
}

#[test]
fn a_camera_is_read_and_deleted_from() {
    let mut fake = Fake::camera();
    let handle = fake.file(0, "a.jpg", b"abc");
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    assert_eq!(phone.access(STORAGE), Access::Delete);
    assert_eq!(phone.access(7), Access::Read, "none there");
    assert_eq!(phone.thumb(handle).unwrap(), b"abc");
    phone.pipe().items.clear();
    assert_eq!(phone.delete(handle), Ok(()), "gone is gone");
    assert!(listed(&mut phone, TOP_FOLDER).is_empty());
}

#[test]
fn a_session_that_was_lost_is_opened_anew_with_nothing_known() {
    let mut fake = Fake::android();
    let handle = fake.file(0, "a", b"abc");
    let mut phone = open(fake);
    phone.names(TOP_FOLDER).unwrap();
    phone.pipe().tell(event::DEVICE_RESET, 0);
    phone.pipe().request(0x66, &[]).unwrap();
    phone.hear().unwrap();
    assert_eq!(phone.read(handle, 0, &mut [0; 3]), Err(Error::Broken), "it may be another now");
    phone.names(TOP_FOLDER).unwrap();
    assert_eq!(phone.read(handle, 0, &mut [0; 3]), Ok(3));
}

#[test]
fn a_folder_with_more_than_there_can_be_is_refused() {
    let mut fake = Fake::android();
    let folder = fake.folder(0, "Camera");
    let handles = u32::try_from(FOLDER_MAX).unwrap() + 1;
    fake.lists = Some(handles);
    let mut phone = open(fake);
    assert_eq!(phone.names(within(folder)).unwrap_err(), Error::Broken);
    assert_eq!(count(&mut phone, mtp::operation::GET_OBJECT_PROP_LIST), 0);
    assert_eq!(count(&mut phone, operation::GET_OBJECT_INFO), 0);
}
