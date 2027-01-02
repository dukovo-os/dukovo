// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What takes too long for the desktop's own thread when an app adds a
//! launcher: its picture as a PNG, and bundled(8)'s answers.
//!
//! The thread does one job after the other, so that a launcher that is
//! removed after it was added is gone. What came of a job is taken with
//! [`Worker::done`].

use std::cell::Cell;
use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use launchers::added;
use sha2::{Digest as _, Sha256};
use sysapi::memory::MemoryFile;

use crate::log;
use crate::screen_picture::saving::{encoded, whole_colors};
use crate::screen_picture::taking::Pixels;
use crate::screens::scale_down;

/// How many pixels a picture on a card has on a side at the most: as many
/// as its place has on a screen of twice the detail, and more.
const CARD_SIDE: u32 = 64;

/// A launcher's picture, as the system keeps it and as a card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The PNG.
    pub png: Arc<Vec<u8>>,
    /// The name bundled gives the PNG, by its hash.
    pub file: String,
    /// How many pixels the card's has on a side.
    pub side: i32,
    /// The card's pixels: red, green, blue and cover, the colors whole.
    pub pixels: Arc<Vec<u8>>,
}

/// Something to do.
#[derive(Debug)]
pub enum Job {
    /// Make the picture of the launcher asked for as `number` of `pixels`.
    Picture { number: u64, pixels: Pixels },
    /// Have bundled keep the launcher asked for as `number`.
    Keep { number: u64, id: String, name: String, summary: String, png: Arc<Vec<u8>> },
    /// Have bundled remove the launcher `id`.
    Remove { id: String },
    /// Tell bundled that the app let go of its launcher `id`, which is gone.
    LetGo { id: String },
}

/// What came of a job.
#[derive(Debug)]
pub enum Done {
    /// The picture, or nothing if it makes none.
    Pictured(u64, Option<Picture>),
    /// Whether bundled keeps the launcher.
    Kept(u64, bool),
    /// Whether bundled removed the launcher of this ID.
    Removed(String, bool),
}

/// The thread, as the window server has it.
#[derive(Debug)]
pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    /// A byte in it says that something waits in `done`.
    woken: PipeReader,
}

impl Worker {
    /// Starts the thread, which asks the bundled at `socket`.
    ///
    /// # Errors
    ///
    /// When the pipe or the thread cannot be made.
    pub fn start(socket: PathBuf) -> io::Result<Worker> {
        let (jobs, waiting) = mpsc::channel::<Job>();
        let (give, done) = mpsc::channel();
        let (woken, wake) = io::pipe()?;
        let run = move || {
            let thread = Thread { socket, give, wake };
            // The window server drops its end as it ends.
            waiting.iter().all(|job| thread.does(job));
        };
        std::thread::Builder::new().name("launchers".to_owned()).spawn(run)?;
        Ok(Worker { jobs, done, woken })
    }

    /// Has `job` done after those before it. Returns whether it will be.
    pub fn does(&self, job: Job) -> bool {
        self.jobs.send(job).is_ok()
    }

    /// What to wait on for what came of a job.
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.woken.as_fd()
    }

    /// What came of the jobs that are done, once [`Worker::waited_on`] has
    /// something to read.
    pub fn done(&mut self) -> Vec<Done> {
        // More bytes than fit wake it again, and find nothing.
        let _ = self.woken.read(&mut [0; 64]);
        self.done.try_iter().collect()
    }
}

/// The thread's own side.
struct Thread {
    socket: PathBuf,
    give: Sender<Done>,
    wake: PipeWriter,
}

impl Thread {
    /// Does `job`. Returns whether the window server is there to hear of it.
    fn does(&self, job: Job) -> bool {
        let done = match job {
            Job::Picture { number, pixels } => {
                let picture = said(pictured(&pixels), "the picture of an app's launcher");
                Done::Pictured(number, picture)
            }
            Job::Keep { number, id, name, summary, png } => {
                let kept = MemoryFile::sealed_with([&png[..]]).and_then(|file| {
                    added::add(&self.socket, &id, (&name, &summary), file.as_fd())
                });
                Done::Kept(number, said(kept, &format!("{id} is not added")).is_some())
            }
            Job::Remove { id } => {
                let gone = added::remove(&self.socket, &id);
                let went = said(gone, &format!("{id} is not removed")).is_some();
                Done::Removed(id, went)
            }
            Job::LetGo { id } => {
                // It is told again when the desktop is next started.
                said(added::told(&self.socket, &id), &format!("{id} is not forgotten"));
                return true;
            }
        };
        self.give.send(done).is_ok() && (&self.wake).write_all(&[0]).is_ok()
    }
}

/// What `result` has, or nothing once the log says of `what` why not.
fn said<T>(result: io::Result<T>, what: &str) -> Option<T> {
    result.inspect_err(|why| log::say(&format!("{what}: {why}"))).ok()
}

/// The picture of `pixels`, which are as many wide as high.
fn pictured(pixels: &Pixels) -> io::Result<Picture> {
    let png = encoded(pixels)?;
    let file = format!("{:x}.png", Sha256::digest(&png));
    let (width, height) = pixels.size;
    let side = width.min(CARD_SIDE);
    let mut bytes = pixels.bytes.clone();
    let cells = Cell::from_mut(&mut bytes[..]).as_slice_of_cells();
    let small = scale_down(cells, width as usize * 4, (width, height), (side, side));
    let whole = small.as_chunks::<4>().0.iter().copied().flat_map(whole_colors).collect();
    Ok(Picture { png: Arc::new(png), file, side: side as i32, pixels: Arc::new(whole) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_named_by_its_hash_and_small_on_a_card_with_its_colors_whole() {
        // Half a cover of red, as Wayland has it: blue, green, red, cover.
        let pixels = Pixels { size: (128, 128), bytes: [0, 0, 64, 128].repeat(128 * 128) };
        let picture = pictured(&pixels).unwrap();
        assert!(picture.png.starts_with(b"\x89PNG"));
        assert_eq!(picture.file.len(), 64 + ".png".len());
        assert_eq!(picture.side, 64);
        assert_eq!(*picture.pixels, [128, 0, 0, 128].repeat(64 * 64));
        assert_eq!(pictured(&pixels).unwrap(), picture, "the same pixels are the same file");
        let small = Pixels { size: (32, 32), bytes: vec![255; 32 * 32 * 4] };
        assert_eq!(pictured(&small).unwrap().side, 32);
        assert!(pictured(&Pixels { size: (0, 0), bytes: Vec::new() }).is_err());
    }
}
