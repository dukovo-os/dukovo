// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A docd that a test plays for what is inside files. What a test's file
//! holds is its answer: a photo the size of its picture, as `1200 800`, and
//! any other file what was set for it.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::thread;

use file_kit::work::Docd;
use file_work::ask::{Answer, Answered, Ask, Asked, Hello};
use file_work::inside::{self, Name, Nothing, Picture, Preview};
use file_work::said::Group;
use file_work::{lines, wire};
use sysapi::memory::MemoryFile;

use crate::scratch::Scratch;

/// What a file has inside, and for an archive what it holds.
type Inside = (Preview, Vec<Name>);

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
            let size = away.or_else(|| fs::read_to_string(&file).ok());
            let photo = size.and_then(|size| photo(&file, &size, side));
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

fn say(
    stream: &UnixStream,
    id: u32,
    answer: inside::Answer,
    pixels: Option<&File>,
) -> std::io::Result<()> {
    let mut line = Vec::new();
    lines::write(&mut line, &Answered { id, answer: Answer::Inside(answer) })?;
    let beside: Vec<_> = pixels.iter().map(|file| file.as_fd()).collect();
    wire::send(stream, &line, &beside)
}

/// The photo of the size `size` at `path`, no larger than `side`: hills
/// under the sun. None if that is no size.
fn photo(path: &str, size: &str, side: u32) -> Option<(Picture, File)> {
    let (width, height) = size.trim().split_once(' ')?;
    let (width, height) = (width.parse::<u32>().ok()?, height.parse::<u32>().ok()?);
    let share = (f64::from(side) / f64::from(width.max(height))).min(1.0);
    let of = |length: u32| ((f64::from(length) * share).round() as u32).max(1);
    let (across, down) = (of(width), of(height));
    // Another name has other colors.
    // By its name alone, as the folder of a test has another name each time.
    let name = path.rsplit('/').next().unwrap();
    let hue = name.bytes().fold(0_u8, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte));
    let mut pixels = Vec::with_capacity(across as usize * down as usize * 4);
    for y in 0..down {
        for x in 0..across {
            let (x, y) = (f64::from(x) / f64::from(across), f64::from(y) / f64::from(down));
            let hill = 0.62 + 0.08 * (x * 7.0 + f64::from(hue)).sin();
            let from_the_sun = (x - 0.7).hypot((y - 0.3) * f64::from(down) / f64::from(across));
            let color = if y > hill {
                [hue / 3, 90, 60, 255]
            } else if from_the_sun < 0.07 {
                [255, 240, 200, 255]
            } else {
                [150 + hue / 4, 190, 230 - hue / 3, 255]
            };
            pixels.extend(color);
        }
    }
    let mut memory = File::from(MemoryFile::new().and_then(MemoryFile::into_fd).unwrap());
    memory.write_all(&pixels).unwrap();
    Some((Picture { width: across, height: down, frames: Vec::new() }, memory))
}
