// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A docd that a test plays for what is inside files. What a test's file
//! holds is its answer: a photo the size of its picture, as `1200 800`, and
//! any other file what was set for it.

use std::collections::HashMap;
use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dukui::access::Role;
use dukui::testing::TestApp;
use file_kit::work::Docd;
use file_work::ask::{Ask, Asked, Hello};
use file_work::inside::{self, Colored, Name, Nothing, Preview};
use file_work::lines;
use file_work::said::Group;
use file_work::testing::{PATIENCE, hills, photo, say};

use crate::scratch::Scratch;

/// What a file has inside, and for an archive what it holds.
type Inside = (Preview, Vec<Name>);

/// Waits until the preview in the window at `at` shows `text` for the file
/// `name`.
pub(crate) fn shows(app: &mut TestApp, at: usize, name: &str, text: &str) {
    let begun = Instant::now();
    app.settle();
    app.window(at);
    while !app.has(Role::TextField, name) || app.find(Role::TextField, name).value() != text {
        assert!(begun.elapsed() < PATIENCE, "the preview of {name} does not show {text:?}");
        thread::sleep(Duration::from_millis(10));
        app.settle();
    }
}

/// The docd of a test, at a socket in the test's home.
#[derive(Clone, Default)]
pub(crate) struct Insides {
    insides: Arc<Mutex<HashMap<String, Inside>>>,
    /// The sizes of the photos that are on a phone, as a file would hold
    /// them.
    away: Arc<Mutex<HashMap<String, String>>>,
    /// The files that were asked for, in turn.
    asked: Arc<Mutex<Vec<String>>>,
}

impl Insides {
    /// One that serves whoever asks at a socket in `home`, and its client.
    pub(crate) fn in_home(home: &Scratch) -> (Insides, Docd) {
        let insides = Insides::default();
        let socket = home.path("docd.socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let serves = insides.clone();
        thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let serves = serves.clone();
                thread::spawn(move || serves.serve(stream));
            }
        });
        (insides, Docd::new(socket))
    }

    /// Has `preview` be in the file at `path`, and `names` in it if it is
    /// an archive.
    pub(crate) fn put(&self, path: String, preview: Preview, names: Vec<Name>) {
        self.insides.lock().unwrap().insert(path, (preview, names));
    }

    /// Has the photo at `path`, which is on a phone, be of the size `size`.
    pub(crate) fn put_away(&self, path: String, size: &str) {
        self.away.lock().unwrap().insert(path, size.to_owned());
    }

    /// Has the file at `path` be a text, which is `text`.
    pub(crate) fn put_text(&self, path: String, text: &str) {
        let text = Colored { text: text.into(), ..Colored::default() };
        self.put(path, Preview { text: Some(text), ..Preview::default() }, Vec::new());
    }

    /// The names of the files that were asked for since the last time.
    pub(crate) fn asked(&self) -> Vec<String> {
        let asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.iter().map(|path| path.rsplit('/').next().unwrap().to_owned()).collect()
    }

    fn serve(&self, mut stream: UnixStream) {
        let mut read = BufReader::new(stream.try_clone().unwrap());
        let Ok(Some(hello)) = lines::read::<Hello>(&mut read) else { return };
        lines::write(&mut stream, &hello).unwrap();
        while let Ok(Some(Asked { id, ask })) = lines::read(&mut read) {
            let Ask::Inside(ask) = ask else { continue };
            let (file, side, is_preview) = match ask {
                inside::Ask::Picture { file, side, .. } => (file, side, false),
                inside::Ask::Preview { file, side } => (file, side, true),
                // Settings alone asks what the kept pictures take.
                inside::Ask::Kept { .. } => continue,
            };
            self.asked.lock().unwrap().push(file.clone());
            let away = self.away.lock().unwrap().get(&file).cloned();
            let photo = match away {
                Some(size) => hills(&file, &size, side),
                None => photo(&file, side),
            };
            let set = self.insides.lock().unwrap().get(&file).cloned();
            let (answer, names) = match (is_preview, &photo, set) {
                (false, Some((picture, _)), _) => {
                    (inside::Answer::Picture(picture.clone()), Vec::new())
                }
                (true, None, None) | (false, None, _) => {
                    (inside::Answer::Nothing(Nothing::Unknown), Vec::new())
                }
                (true, photo, set) => {
                    let (mut preview, names) = set.unwrap_or_default();
                    preview.picture = photo.as_ref().map(|(picture, _)| picture.clone());
                    (inside::Answer::Preview(Box::new(preview)), names)
                }
            };
            let pixels = photo.map(|(_, pixels)| pixels);
            if say(&stream, id, answer, pixels.as_ref()).is_err() {
                return;
            }
            if !names.is_empty() {
                let names = inside::Answer::Names(Group { rows: names, more: false });
                say(&stream, id, names, None).unwrap();
            }
        }
    }
}
