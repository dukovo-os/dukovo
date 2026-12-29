// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A docd that a test plays on a thread, for the programs that have docd(8)
//! work on files.

use std::fs::{self, DirEntry, File};
use std::io::{self, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use sysapi::memory::MemoryFile;

use crate::ask::{Answer, Answered, Ask, Asked, End, Hello};
use crate::inside::{self, Nothing, Picture};
use crate::said::{Checked, Ended, How};
use crate::{lines, wire};

/// How long a test waits for what is to come, however busy the machine is.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// A docd that answers each request as its script says, and hands on what was
/// asked. Of what is inside files it knows photos alone ([`photo`]), and does
/// not hand that on: views ask for small pictures by themselves.
#[derive(Debug)]
pub struct Played {
    /// Its socket.
    pub socket: String,
    asked: Receiver<Ask>,
}

impl Played {
    /// The docd of the socket `docd` in `folder`, which answers what is asked
    /// with what `script` makes of it.
    ///
    /// # Panics
    ///
    /// If the socket cannot be made.
    #[must_use]
    pub fn new(folder: &Path, script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static) -> Played {
        let socket = folder.join("docd").into_os_string().into_string().unwrap();
        let listener = UnixListener::bind(&socket).unwrap();
        let (sender, asked) = channel();
        let script = Arc::new(Mutex::new(script));
        thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let (script, sender) = (Arc::clone(&script), sender.clone());
                thread::spawn(move || {
                    // Whoever asked may go before it has the answer.
                    let _ = serve(stream, |ask| {
                        let answers = script.lock().unwrap()(&ask);
                        let _ = sender.send(ask);
                        answers
                    });
                });
            }
        });
        Played { socket, asked }
    }

    /// What was asked next.
    ///
    /// # Panics
    ///
    /// If nothing is asked.
    #[must_use]
    pub fn asked(&self) -> Ask {
        self.asked.recv_timeout(PATIENCE).expect("nothing was asked of docd")
    }

    /// What was asked next, if something was yet.
    #[must_use]
    pub fn asked_yet(&self) -> Option<Ask> {
        self.asked.try_recv().ok()
    }

    /// Whether nothing was asked.
    #[must_use]
    pub fn was_left_alone(&self) -> bool {
        self.asked_yet().is_none()
    }
}

/// Answers what comes on `stream` with what `answers` makes of it.
fn serve(stream: UnixStream, mut answers: impl FnMut(Ask) -> Vec<Answer>) -> io::Result<()> {
    let mut to = stream.try_clone()?;
    let mut from = BufReader::new(stream);
    let Some(hello) = lines::read::<Hello>(&mut from)? else { return Ok(()) };
    lines::write(&mut to, &hello)?;
    while let Some(Asked { id, ask }) = lines::read(&mut from)? {
        if let Ask::Inside(ask) = ask {
            let photo = match ask {
                inside::Ask::Picture { file, side, .. } => photo(&file, side),
                _ => None,
            };
            let (answer, pixels) = match photo {
                Some((picture, pixels)) => (inside::Answer::Picture(picture), Some(pixels)),
                None => (inside::Answer::Nothing(Nothing::Unknown), None),
            };
            say(&to, id, answer, pixels.as_ref())?;
            continue;
        }
        for answer in answers(ask) {
            lines::write(&mut to, &Answered { id, answer })?;
        }
    }
    to.flush()
}

/// docd's word that work on one file is done: it can be undone as `act`,
/// and made `made`.
#[must_use]
pub fn done(act: Option<u64>, made: Vec<String>) -> Answer {
    let ended = Ended {
        how: How::Done,
        done: 1,
        of: 1,
        bytes: 0,
        stayed: 0,
        left: 0,
        not_kept: Vec::new(),
        checked: Checked::No,
    };
    Answer::Ended(Box::new(End { act, ended, left: Vec::new(), made, went: Vec::new() }))
}

/// Says `answer` to the question number `id`, with the `pixels` of the
/// picture in it.
///
/// # Errors
///
/// When nobody listens any more.
pub fn say(
    stream: &UnixStream,
    id: u32,
    answer: inside::Answer,
    pixels: Option<&File>,
) -> io::Result<()> {
    let mut line = Vec::new();
    lines::write(&mut line, &Answered { id, answer: Answer::Inside(answer) })?;
    let beside: Vec<_> = pixels.iter().map(|file| file.as_fd()).collect();
    wire::send(stream, &line, &beside)
}

/// The photo in the file at `path`, no larger than `side`: hills under the
/// sun. None if it holds no size. A folder with a photo in it has a strip.
///
/// # Panics
///
/// If there is no memory for it.
#[must_use]
pub fn photo(path: &str, side: u32) -> Option<(Picture, File)> {
    let text = match fs::read_dir(path) {
        Ok(mut files) => {
            let is_photo = |file: DirEntry| file.path().extension().is_some_and(|its| its == "jpg");
            files.any(|file| file.is_ok_and(is_photo)).then(|| "800 400".to_owned())?
        }
        Err(_) => fs::read_to_string(path).ok()?,
    };
    hills(path, &text, side)
}

/// The photo of the size `size` at `path`, as [`photo`] has it: for one that
/// is in no folder of the test's.
///
/// # Panics
///
/// If there is no memory for it.
#[must_use]
pub fn hills(path: &str, size: &str, side: u32) -> Option<(Picture, File)> {
    let (width, height) = size.trim().split_once(' ')?;
    let (width, height) = (width.parse::<u32>().ok()?, height.parse::<u32>().ok()?);
    let share = (f64::from(side) / f64::from(width.max(height))).min(1.0);
    let of = |length: u32| ((f64::from(length) * share).round() as u32).max(1);
    let (across, down) = (of(width), of(height));
    // Another name has other colors. The folder has no say in them, as it has
    // another name in each test.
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
