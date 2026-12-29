// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which files on a phone or camera are its owner's pictures and videos.

use std::collections::HashSet;

use file_work::phones::Photo;
use file_work::{join, lines};

use crate::phone::{Folder, Kind, Phone};
use crate::pipe::Pipe;
use crate::served::Shared;
use crate::session::Error;

/// The folders at the top of an Android phone's storage that hold them:
/// what the camera took, and what apps keep for the gallery.
const HOLD_PHOTOS: [&str; 2] = ["DCIM", "Pictures"];

/// How deep they are looked for.
const DEPTH: usize = 8;

/// How the names of pictures end, those of cameras' own formats too.
const PICTURES: &[&str] = &[
    "jpg", "jpeg", "heic", "heif", "avif", "png", "gif", "webp", "tif", "tiff", "bmp", "jxl",
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef",
    "srw", "x3f", "3fr", "iiq", "rwl", "gpr", "raw", "insp",
];

/// How the names of videos do.
const VIDEOS: &[&str] = &[
    "mp4", "mov", "m4v", "avi", "3gp", "3g2", "mkv", "webm", "mts", "m2ts", "mpg", "mpeg", "wmv",
    "insv", "crm", "braw", "360", "lrv",
];

/// Whether a file called `name` is a video, if it is a picture or a video at
/// all. A name that begins with a dot is one the phone hides: small
/// pictures of its own, and what is in its trash.
#[must_use]
pub fn is_video(name: &str) -> Option<bool> {
    let (start, end) = name.rsplit_once('.')?;
    if start.is_empty() || name.starts_with('.') {
        return None;
    }
    let is_one_of = |ends: &[&str]| ends.iter().any(|one| end.eq_ignore_ascii_case(one));
    if is_one_of(PICTURES) { Some(false) } else { is_one_of(VIDEOS).then_some(true) }
}

/// Looks through the phone `shared`, whose folder is `path`, and gives
/// `found` the photos of one folder after the other, in parts that fit a
/// line. Others use the phone in between. Stops when `found` says so.
/// Gives how many files the phone named and did not describe: any of them
/// may be a photo.
///
/// # Errors
///
/// Why some folder could not be looked into: the others were all the same,
/// unless the phone is gone.
pub fn each<P: Pipe>(
    shared: &Shared<P>,
    path: &str,
    mut found: impl FnMut(Vec<Photo>) -> bool,
) -> Result<usize, Error> {
    let used = shared.take();
    let era = used.phone.era();
    let has_a_gallery = used.phone.kind() == Kind::Phone && !used.phone.is_apples();
    let mut folders: Vec<(Folder, String, usize)> = Vec::new();
    for storage in used.phone.storages() {
        let top = Folder { storage: storage.id, handle: 0 };
        folders.push((top, join(path, &storage.name), 0));
    }
    drop(used);
    let mut failed = Ok(());
    let mut left_out = HashSet::new();
    while let Some((folder, path, depth)) = folders.pop() {
        let mut used = shared.take();
        let phone = &mut used.phone;
        phone.ready()?;
        if phone.era() != era {
            // The folders that are left have other numbers now.
            return Err(Error::Broken);
        }
        let looked = phone.look_at(folder).map(|more| left_out.extend(more));
        let names: Vec<(String, u32)> = match looked.and_then(|()| phone.names(folder)) {
            Ok(names) => names.iter().map(|(name, &handle)| (name.clone(), handle)).collect(),
            Err(Error::Unplugged) => return Err(Error::Unplugged),
            Err(error) => {
                failed = Err(error);
                continue;
            }
        };
        let mut photos = Vec::new();
        for (name, handle) in names {
            let Some(object) = phone.object(handle) else { continue };
            let path = join(&path, &name);
            if object.is_folder {
                let is_wanted = depth > 0
                    || !has_a_gallery
                    || HOLD_PHOTOS.iter().any(|one| name.eq_ignore_ascii_case(one));
                if is_wanted && depth < DEPTH && !name.starts_with('.') {
                    let inside = Folder { storage: folder.storage, handle };
                    folders.push((inside, path, depth + 1));
                }
            } else if let Some(video) = is_video(&name)
                && object.size > 0
            {
                let taken = object.taken.or(object.changed);
                photos.push(Photo { path, size: object.size, taken, video });
            }
        }
        drop(used);
        for photos in lines::grouped(photos, Photo::line) {
            if !found(photos) {
                return Ok(left_out.len());
            }
        }
    }
    failed.map(|()| left_out.len())
}

/// The object at `parts` of the phone's folder, its storage first.
///
/// # Errors
///
/// Why the phone does not say.
pub fn find<P: Pipe>(phone: &mut Phone<P>, parts: &[&str]) -> Result<Option<u32>, Error> {
    let Some((&storage, parts)) = parts.split_first() else { return Ok(None) };
    let Some(storage) = phone.storages().iter().find(|one| one.name == storage) else {
        return Ok(None);
    };
    let mut folder = Folder { storage: storage.id, handle: 0 };
    let mut found = None;
    for &part in parts {
        if let Some(handle) = found {
            folder.handle = handle;
        }
        found = phone.names(folder)?.get(part).copied();
        if found.is_none() {
            return Ok(None);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::fake::Fake;
    use crate::ptp::{operation, response};
    use crate::served::Used;
    use crate::turns::Turns;

    fn shared(fake: Fake) -> Shared<Fake> {
        let mut phone = Phone::new(fake).unwrap();
        phone.look_again().unwrap();
        Arc::new(Turns::new(Used::new(phone)))
    }

    fn found(shared: &Shared<Fake>) -> (Vec<String>, Result<usize, Error>) {
        let mut found = Vec::new();
        let done = each(shared, "/phones/x", |photos| {
            found.extend(photos.into_iter().map(|photo| photo.path));
            true
        });
        found.sort();
        let storage = "/phones/x/Internal shared storage/";
        (found.iter().map(|path| path.strip_prefix(storage).unwrap().to_owned()).collect(), done)
    }

    #[test]
    fn pictures_and_videos_are_known_by_their_names() {
        for picture in ["IMG_1.JPG", "a.b.heic", "DSCF0001.RAF"] {
            assert_eq!(is_video(picture), Some(false), "{picture}");
        }
        assert_eq!(is_video("clip.MOV"), Some(true));
        for other in ["notes.txt", "jpg", ".jpg", ".trashed-1-a.jpg", "a.jpg.part", "IMG.AAE"] {
            assert_eq!(is_video(other), None, "{other}");
        }
    }

    #[test]
    fn a_phones_photos_are_those_of_its_gallery() {
        let mut fake = Fake::android();
        let dcim = fake.folder(0, "DCIM");
        let camera = fake.folder(dcim, "Camera");
        let hidden = fake.folder(dcim, ".thumbnails");
        let download = fake.folder(0, "Download");
        fake.file(camera, "1.jpg", b"1");
        fake.file(camera, "2.mp4", b"2");
        fake.file(camera, "empty.jpg", b"");
        fake.file(hidden, "3.jpg", b"3");
        fake.file(download, "4.jpg", b"4");
        fake.file(0, "5.jpg", b"5");
        let shared = shared(fake);
        assert_eq!(
            found(&shared),
            (vec!["5.jpg".into(), "DCIM/Camera/1.jpg".into(), "DCIM/Camera/2.mp4".into()], Ok(0))
        );
        let parts = ["Internal shared storage", "DCIM", "Camera", "1.jpg"];
        let mut used = shared.take();
        let handle = find(&mut used.phone, &parts).unwrap().unwrap();
        assert_eq!(used.phone.object(handle).unwrap().name, "1.jpg");
        assert_eq!(find(&mut used.phone, &["Card", "1.jpg"]), Ok(None));
    }

    #[test]
    fn a_camera_is_looked_through_whole_and_what_fails_is_said() {
        let mut fake = Fake::camera();
        let clips = fake.folder(0, "PRIVATE");
        fake.file(clips, "C0001.MP4", b"1");
        let dcim = fake.folder(0, "DCIM");
        fake.file(dcim, "1.jpg", b"1");
        let shared = shared(fake);
        shared.take().phone.names(Folder { storage: crate::fake::STORAGE, handle: 0 }).unwrap();
        let denied = (operation::GET_OBJECT_HANDLES, response::ACCESS_DENIED);
        shared.take().phone.pipe().fails = Some(denied);
        let (first, done) = found(&shared);
        assert_eq!((first.len(), done), (1, Err(Error::Said(response::ACCESS_DENIED))));
        assert_eq!(found(&shared), (vec!["DCIM/1.jpg".into(), "PRIVATE/C0001.MP4".into()], Ok(0)));
    }

    #[test]
    fn a_photo_that_was_not_described_is_counted_and_there_at_the_next_look() {
        let mut fake = Fake::camera();
        let dcim = fake.folder(0, "DCIM");
        fake.file(dcim, "1.jpg", b"1");
        fake.file(dcim, "2.jpg", b"2");
        let shared = shared(fake);
        shared.take().phone.names(Folder { storage: crate::fake::STORAGE, handle: 0 }).unwrap();
        let busy = (operation::GET_OBJECT_INFO, response::DEVICE_BUSY);
        shared.take().phone.pipe().fails = Some(busy);
        assert_eq!(found(&shared), (vec!["DCIM/2.jpg".into()], Ok(1)));
        assert_eq!(found(&shared), (vec!["DCIM/1.jpg".into(), "DCIM/2.jpg".into()], Ok(0)));
    }
}
