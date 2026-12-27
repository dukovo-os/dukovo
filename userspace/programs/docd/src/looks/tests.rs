// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use file_inside::words::{Ask as AskWorker, Question, Said};
use file_inside::{Worker, Workers};
use file_work::inside::{Answer, Ask, Colored, Holds, Kind, Name, Nothing, Picture, Preview};
use file_work::lines;
use file_work::phones::{Ask as Small, Say};
use file_work::said::{Group, Why};
use file_work::wire::{self, Reader};
use sysapi::memory::is_sealed;

use super::kept::Kept;
use super::{Looks, Queue, SETTINGS, Told, Wanted, beside};
use crate::desk::Conn;

const ONE: Conn = Conn(1);

/// Plays a worker that `answers` the question it reads.
pub(crate) fn played(
    answers: impl Fn(&Question) -> Vec<(Said, Vec<u8>)> + Send + Sync + 'static,
) -> Workers {
    let answers = Arc::new(answers);
    Workers::with(Box::new(move || {
        let (here, there) = UnixStream::pair()?;
        let answers = answers.clone();
        thread::spawn(move || {
            let mut reader = Reader::default();
            let line = loop {
                if let Some(line) = reader.line().unwrap() {
                    break line.to_vec();
                }
                if !reader.receive(&there).unwrap() {
                    return;
                }
            };
            for (said, bytes) in answers(&serde_json::from_slice(&line).unwrap()) {
                let _ = lines::write(&mut &there, &said).and_then(|()| (&there).write_all(&bytes));
            }
            let _ = (&there).read(&mut [0]);
        });
        Ok(Worker::played(here))
    }))
}

/// A plain picture as large as is asked for, half as high as it is wide.
pub(crate) fn plain(side: u32) -> (Said, Vec<u8>) {
    let picture = Picture { width: side, height: side.div_ceil(2), frames: vec![] };
    let bytes = [90, 90, 90, 255].repeat(picture.bytes().unwrap() / 4);
    (Said::Inside(Answer::Picture(picture)), bytes)
}

/// A folder with files, and looks into them.
struct Scratch {
    folder: PathBuf,
    looks: Looks,
    /// The names and sides that workers were asked for.
    asked: Arc<Mutex<Vec<(String, u32)>>>,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let folder = std::env::temp_dir().join(format!("docd-looks-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let notes = asked.clone();
        let workers = played(move |Question { name, ask }| {
            let (AskWorker::Picture { side } | AskWorker::Preview { side }) = *ask else {
                panic!("{ask:?}")
            };
            notes.lock().unwrap().push((name.clone(), side));
            match ask {
                _ if name == "broken" => {
                    vec![(Said::Inside(Answer::Nothing(Nothing::Damaged)), vec![])]
                }
                AskWorker::Picture { .. } => vec![plain(side)],
                _ => {
                    let text = Some(Colored { text: "a".into(), ..Colored::default() });
                    let holds = Some(Holds { things: 1, ..Holds::default() });
                    let preview = Preview { text, holds, ..Preview::default() };
                    let name =
                        Name { path: "b".into(), kind: Kind::File, size: None, changed: None };
                    let names = Group { rows: vec![name], more: false };
                    vec![
                        (Said::Inside(Answer::Preview(Box::new(preview))), vec![]),
                        (Said::Inside(Answer::Names(names)), vec![]),
                    ]
                }
            }
        });
        let settings = (folder.join("system.json"), folder.join("own.json"));
        let phones = folder.join("phones");
        let looks = Looks::new(workers, Kept::new(folder.join("kept")), settings, phones);
        Scratch { folder, looks, asked }
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.folder.join(name);
        fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn told(&self, ask: Ask) -> Vec<Told> {
        let (to, from): (Sender<_>, Receiver<_>) = channel();
        self.looks.ask((ONE, 1), ask, move |told| to.send(told).unwrap());
        from.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    fn picture(&self, file: &str, side: u32) -> Result<(Picture, Vec<u8>), Nothing> {
        let mut told = self.told(Ask::Picture { file: file.into(), side, large: false });
        assert_eq!(told.len(), 1);
        match told.remove(0) {
            (Answer::Picture(picture), mut beside) => {
                let memory = beside.remove(0);
                assert!(beside.is_empty() && is_sealed(memory.as_fd()));
                let mut bytes = Vec::new();
                File::from(memory).read_to_end(&mut bytes).unwrap();
                assert_eq!(picture.bytes(), Some(bytes.len()));
                Ok((picture, bytes))
            }
            (Answer::Nothing(why), beside) if beside.is_empty() => Err(why),
            other => panic!("{other:?}"),
        }
    }

    fn asked(&self) -> Vec<(String, u32)> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_picture_is_read_once_for_all_its_sizes() {
    let scratch = Scratch::new("once");
    let photo = scratch.file("photo", "a");
    let (picture, bytes) = scratch.picture(&photo, 100).unwrap();
    assert_eq!((picture.width, picture.height), (100, 50));
    assert!(bytes.iter().all(|byte| matches!(byte, 90 | 255)));
    assert_eq!(scratch.asked(), [("photo".into(), 256)]);
    for side in [100, 256, 16] {
        assert_eq!(scratch.picture(&photo, side).unwrap().0.width, side);
    }
    assert_eq!(scratch.asked(), []);
    // One that is larger than any that is kept is read as it is asked for.
    assert_eq!(scratch.picture(&photo, 600).unwrap().0.width, 600);
    assert_eq!(scratch.picture(&photo, 257).unwrap().0.width, 257);
    assert_eq!(scratch.asked(), [("photo".into(), 600), ("photo".into(), 512)]);
    // A link shows what it leads to, and other words make another picture.
    let link = scratch.folder.join("link");
    std::os::unix::fs::symlink(&photo, &link).unwrap();
    assert!(scratch.picture(link.to_str().unwrap(), 100).is_ok());
    assert_eq!(scratch.asked(), []);
    scratch.file("photo", "other words");
    assert!(scratch.picture(link.to_str().unwrap(), 100).is_ok());
    assert_eq!(scratch.asked(), [("photo".into(), 256)]);
}

#[test]
fn a_file_without_a_picture_is_tried_again_once_it_changes() {
    let scratch = Scratch::new("broken");
    let broken = scratch.file("broken", "a");
    assert_eq!(scratch.picture(&broken, 100), Err(Nothing::Damaged));
    assert_eq!(scratch.picture(&broken, 100), Err(Nothing::Damaged));
    assert_eq!(scratch.asked().len(), 1);
    scratch.file("broken", "ab");
    assert_eq!(scratch.picture(&broken, 100), Err(Nothing::Damaged));
    assert_eq!(scratch.asked().len(), 1);
    assert_eq!(scratch.picture("/nowhere/a", 100), Err(Nothing::Unread));
    assert_eq!(scratch.picture(scratch.folder.to_str().unwrap(), 100), Err(Nothing::Unknown));
}

#[test]
fn a_folder_shows_the_first_pictures_in_it() {
    let scratch = Scratch::new("folder");
    let walks = scratch.folder.join("walks");
    fs::create_dir(&walks).unwrap();
    let shows = || scratch.picture(walks.to_str().unwrap(), 128).map(|(picture, _)| picture);
    assert_eq!(shows(), Err(Nothing::Unknown));
    scratch.file("walks/notes.txt", "none");
    scratch.file("walks/.hidden.jpg", "none");
    std::os::unix::fs::symlink("/nowhere/a.jpg", walks.join("a.jpg")).unwrap();
    assert_eq!(shows(), Err(Nothing::Unknown));
    assert_eq!(scratch.asked(), []);
    for (name, text) in [("d.jpg", "d"), ("b.jpg", "bb"), ("c.jpg", "ccc"), ("e.jpg", "eeee")] {
        scratch.file(&format!("walks/{name}"), text);
    }
    let strip = shows().unwrap();
    assert_eq!((strip.width, strip.height), (128, 64));
    assert_eq!(scratch.asked(), ["b.jpg", "c.jpg", "d.jpg"].map(|name| (name.into(), 256)));
    // They are kept as others are.
    assert!(shows().is_ok());
    assert_eq!(scratch.asked(), []);
}

#[test]
fn a_preview_comes_whole_whatever_the_settings_say_of_pictures() {
    let scratch = Scratch::new("preview");
    let file = scratch.file("a", "a");
    fs::write(scratch.folder.join("own.json"), "{\"pictures\": \"never\"}").unwrap();
    assert_eq!(scratch.picture(&file, 100), Err(Nothing::NotHere));
    let told = scratch.told(Ask::Preview { file, side: 700 });
    let [(Answer::Preview(preview), none), (Answer::Names(names), _)] = &told[..] else {
        panic!("{told:?}")
    };
    assert!(none.is_empty() && preview.picture.is_none());
    assert_eq!((names.rows.len(), names.more), (1, false));
    assert_eq!(scratch.asked(), [("a".into(), 700)]);
}

/// Plays phone-files at `socket`, whose photos have small pictures but for
/// one that is called `none`.
fn play_phones(socket: &Path) {
    let listener = UnixListener::bind(socket).unwrap();
    thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let ask = lines::read(&mut BufReader::new(&stream)).unwrap();
            let Some(Small::Small(path)) = ask else { panic!("{ask:?}") };
            if path.ends_with("/none") {
                lines::write(&mut stream, &Say::Refused(Why::Missing)).unwrap();
                continue;
            }
            let small = beside(b"small").unwrap();
            let mut line = Vec::new();
            lines::write(&mut line, &Say::Small(5)).unwrap();
            wire::send(&stream, &line, &[small.as_fd()]).unwrap();
        }
    });
}

#[test]
fn a_photo_on_a_phone_shows_the_picture_that_the_phone_has_of_it() {
    let scratch = Scratch::new("phone");
    let photo = "/phones/Pixel 9/DCIM/photo.jpg";
    // Without a phone it is a file like others, and there is none.
    assert_eq!(scratch.picture(photo, 100), Err(Nothing::Unread));
    play_phones(&scratch.folder.join("phones"));
    for _ in 0..2 {
        assert_eq!(scratch.picture(photo, 100).unwrap().0.width, 100);
        // The phone has it, so it is not kept here.
        assert_eq!(scratch.asked(), [("photo.jpg".into(), 100)]);
    }
    assert_eq!(scratch.picture("/phones/Pixel 9/DCIM/none", 100), Err(Nothing::Unread));
    fs::write(scratch.folder.join("own.json"), "{\"pictures\": \"never\"}").unwrap();
    // The settings are read again after a second.
    thread::sleep(SETTINGS);
    assert_eq!(scratch.picture(photo, 100), Err(Nothing::NotHere));
    assert_eq!(scratch.asked(), []);
}

#[test]
fn what_nobody_waits_for_is_not_read() {
    let scratch = Scratch::new("gone");
    let (go, goes) = channel::<()>();
    let goes = Mutex::new(goes);
    let started = Arc::new(Mutex::new(Vec::new()));
    let notes = started.clone();
    // Each waits until it is let go.
    let workers = played(move |question| {
        notes.lock().unwrap().push(question.name.clone());
        let _ = goes.lock().unwrap().recv();
        vec![plain(256)]
    });
    let settings = (scratch.folder.join("system.json"), scratch.folder.join("own.json"));
    let kept = Kept::new(scratch.folder.join("nobody/kept"));
    let looks = Looks::new(workers, kept, settings, scratch.folder.join("phones"));
    let count = looks.threads_most as u32;
    let told = Arc::new(Mutex::new(Vec::new()));
    let ask = |id, ask| {
        let told = told.clone();
        looks.ask((ONE, id), ask, move |_| told.lock().unwrap().push(id));
    };
    let picture =
        |name: &str| Ask::Picture { file: scratch.file(name, name), side: 100, large: false };
    for id in 0..count {
        ask(id, picture(&format!("busy{id}")));
    }
    let until = |is_so: &dyn Fn() -> bool| {
        for _ in 0..2000 {
            if is_so() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("{:?} {:?}", started.lock(), told.lock());
    };
    until(&|| started.lock().unwrap().len() == count as usize);
    ask(100, picture("scrolled away"));
    ask(101, picture("in sight"));
    ask(102, Ask::Preview { file: scratch.file("preview", ""), side: 100 });
    looks.drop((ONE, 100));
    looks.drop((ONE, 0));
    go.send(()).unwrap();
    until(&|| started.lock().unwrap().len() > count as usize);
    assert_eq!(started.lock().unwrap().last().unwrap(), "preview");
    drop(go);
    until(&|| told.lock().unwrap().len() == count as usize + 1);
    let told = told.lock().unwrap();
    assert!(!told.contains(&100) && !told.contains(&0) && told.contains(&101));
    let started = started.lock().unwrap();
    assert!(!started.contains(&"scrolled away".into()));
}

#[test]
fn what_is_away_never_takes_all_the_threads() {
    let wanted = |id, is_away| Wanted {
        asker: (ONE, id),
        ask: Ask::Picture { file: "/a".into(), side: 1, large: false },
        is_away,
        tell: Box::new(|_| {}),
    };
    let mut queue = Queue { away_most: 1, ..Queue::default() };
    assert_eq!(queue.next(), None);
    queue.waiting.extend([wanted(1, true), wanted(2, true), wanted(3, false)]);
    assert_eq!(queue.next(), Some(0));
    queue.waiting.pop_front();
    queue.away = 1;
    assert_eq!(queue.next(), Some(1));
    queue.waiting.pop_back();
    assert_eq!(queue.next(), None);
}

#[test]
fn the_room_of_the_kept_pictures_is_told_and_given_back() {
    let scratch = Scratch::new("room");
    let kept = |clear| match scratch.told(Ask::Kept { clear }).remove(0) {
        (Answer::Kept(bytes), beside) if beside.is_empty() => bytes,
        other => panic!("{other:?}"),
    };
    assert_eq!(kept(false), 0);
    let photo = scratch.file("photo", "a");
    scratch.picture(&photo, 100).unwrap();
    let on_disk = |folder: PathBuf| -> u64 {
        fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().metadata().unwrap().len()).sum()
    };
    assert!(kept(false) > 0);
    assert_eq!(kept(false), on_disk(scratch.folder.join("kept")));
    assert_eq!(kept(true), 0);
    assert_eq!(on_disk(scratch.folder.join("kept")), 0);
    // It is made again.
    scratch.asked();
    scratch.picture(&photo, 100).unwrap();
    assert_eq!(scratch.asked().len(), 1);
}
