// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture on its way from windowd's memory: the PNG, the clipboard, the
//! file, and the notification with its buttons.
//!
//! A [`Saver`] does all of it on a thread of its own, since a large screen
//! takes a good part of a second to encode and no frame waits for that. It
//! hands the bytes back for the clipboard first ([`Heard::Copied`]), which
//! windowd keeps until another copy takes their place.
//!
//! The file ([`file`]) is written when windowd asks for it
//! ([`Saver::write`]), which is once the picture stands small on the screen no
//! more. The thread holds the picture until then, and writes it unasked before
//! the next one and at its own end, so that none is lost to anything but the
//! end of windowd itself.
//!
//! windowd runs as the person whose desktop it is, so the folder and the
//! file are made with their rights and are theirs. In root's own desktop it
//! is root, and saves only into folders that no other account could have
//! put a link in.
//!
//! The notification is sent on one connection to notifyd that stays open
//! for the answers. Copy hands the file's bytes back again and Delete
//! removes the file, each only while the file is the one that was written.
//! Of a picture whose file could not be written Copy has the picture itself:
//! something else may be on the clipboard by the time that is known.
//! A notification that notifyd closed is forgotten, and so are the oldest
//! beyond what notifyd keeps.

pub mod file;

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notifications::{Action, Answer, Client, Kind, PICTURE_MAX, Request, Send, Told};
use sysapi::poll::{PollFd, poll};

use self::file::Written;
use super::taking::Pixels;
use super::{Taken, WAITING_MOST};
use crate::screens::scale_down;

/// How wide the small picture on the notification is at most, in pixels.
const SMALL_WIDTH: u32 = 480;

/// How long notifyd has to number a notification.
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// How long the end of the desktop waits for the pictures that are not saved
/// yet: longer than those of large screens take, and with what else the end
/// waits for less than the keeper gives it.
const FINISH_MOST: Duration = Duration::from_secs(2);

/// How many pictures whose files could not be written are kept to be copied:
/// each is a few megabytes, and on a disk that is full every one that is taken
/// comes to them.
const UNSAVED_MOST: usize = 3;

/// Whom the notifications are from, as they say it.
const APP: &str = "Pictures of the screen";

/// The actions of the notification.
const COPY: &str = "copy";
const DELETE: &str = "delete";

/// The bytes of a PNG, which the clipboard and the saver share.
pub type Png = Arc<Vec<u8>>;

/// The pixel `[blue, green, red, cover]`, whose colors are times what it
/// covers, as a PNG has it: red, green and blue whole, and the cover.
pub fn whole_colors([blue, green, red, cover]: [u8; 4]) -> [u8; 4] {
    let whole = |part: u8| match u32::from(cover) {
        0 => 0,
        cover => ((u32::from(part) * 255 + cover / 2) / cover).min(255) as u8,
    };
    [whole(red), whole(green), whole(blue), cover]
}

/// What the thread has for the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The clipboard is to hold this picture.
    Copied(Png),
    /// A picture was taken, whose file is written once that is asked for.
    Made(Made),
    /// The picture with this number is saved in this file, or could not be.
    Written(u32, Option<PathBuf>),
}

/// A picture that is encoded and not written yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// What tells it from the others.
    pub number: u32,
    /// Its width and height in pixels.
    pub size: (u32, u32),
    /// Its bytes.
    pub png: Png,
    /// A small one of it, as [`small`] makes it.
    pub small: Png,
    /// Where its file will be, if no other takes the name before.
    pub path: PathBuf,
}

/// What the thread is asked for.
#[derive(Debug)]
enum Job {
    /// Encode this picture, and hold it.
    Take(Taken),
    /// Write the file of the picture with this number.
    Write(u32),
}

/// `pixels` as a PNG: with no transparency where every pixel covers all,
/// which most pictures are and which is a quarter fewer bytes.
///
/// # Errors
///
/// What the encoder fails with, as for a picture of no pixels.
pub fn encoded(pixels: &Pixels) -> io::Result<Vec<u8>> {
    let sources = pixels.bytes.as_chunks::<4>().0;
    let opaque = sources.iter().all(|[_, _, _, cover]| *cover == u8::MAX);
    let mut rows = Vec::with_capacity(sources.len() * if opaque { 3 } else { 4 });
    for source in sources {
        let pixel = whole_colors(*source);
        rows.extend(if opaque { &pixel[..3] } else { &pixel });
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, pixels.size.0, pixels.size.1);
    encoder.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rows)?;
    writer.finish()?;
    Ok(bytes)
}

/// The small picture for the notification: at most [`SMALL_WIDTH`] wide,
/// and smaller still until it is no more than notifyd takes.
fn small(mut pixels: Pixels) -> io::Result<Vec<u8>> {
    let (width, height) = pixels.size;
    let mut wide = width.min(SMALL_WIDTH);
    loop {
        let high = (u64::from(height) * u64::from(wide) / u64::from(width.max(1))).max(1);
        let to = (wide, u32::try_from(high).unwrap_or(1));
        let bytes = if to == pixels.size {
            encoded(&pixels)?
        } else {
            let cells = Cell::from_mut(&mut pixels.bytes[..]).as_slice_of_cells();
            encoded(&Pixels {
                size: to,
                bytes: scale_down(cells, width as usize * 4, (width, height), to),
            })?
        };
        if bytes.len() <= PICTURE_MAX as usize || wide <= 1 {
            return Ok(bytes);
        }
        wide /= 2;
    }
}

/// What became of a picture's file, as the notification says it.
fn notification(saved: Result<&Written, &io::Error>, left_out: usize) -> Send {
    let left_out = match left_out {
        0 => String::new(),
        1 => "\n1 window was left out.".to_owned(),
        count => format!("\n{count} windows were left out."),
    };
    let action =
        |id: &str, label: &str| Action { id: id.to_owned(), label: label.to_owned(), does: None };
    let (title, body, actions) = match saved {
        Ok(written) => {
            let actions = vec![action(COPY, "Copy"), action(DELETE, "Delete")];
            ("Picture saved", format!("{}{left_out}", written.name()), actions)
        }
        Err(why) => {
            let body = format!("{} Copy it to paste it elsewhere.{left_out}", in_words(why));
            ("Picture not saved", body, vec![action(COPY, "Copy")])
        }
    };
    Send { title: title.to_owned(), body, app: Some(APP.to_owned()), actions, ..Send::default() }
}

/// Why a file could not be written, in a sentence for the person.
fn in_words(why: &io::Error) -> String {
    match why.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "The disk is full.".into(),
        io::ErrorKind::PermissionDenied => "The folder is not yours to write in.".into(),
        io::ErrorKind::ReadOnlyFilesystem => "The disk can only be read.".into(),
        io::ErrorKind::NotFound => {
            "The folder is not there. If it is on a drive, plug that in.".into()
        }
        io::ErrorKind::NotADirectory => "A file is where the folder would be.".into(),
        _ => format!("The file could not be written: {why}."),
    }
}

/// The thread that saves pictures, as the window server has it.
#[derive(Debug)]
pub struct Saver {
    jobs: SyncSender<Job>,
    /// A byte in it wakes the thread for a job.
    wake: PipeWriter,
    said: Receiver<Heard>,
    /// A byte in it says that something waits in `said`.
    says: PipeReader,
}

impl Saver {
    /// Starts the thread. `home` is the person's home folder, and `socket`
    /// is notifyd's. `as_root` is whether windowd is root's.
    ///
    /// # Errors
    ///
    /// When the pipes or the thread cannot be made.
    pub fn start(home: PathBuf, socket: PathBuf, as_root: bool) -> io::Result<Saver> {
        // Each picture that waits may be asked to be written, too.
        let (jobs, waiting) = mpsc::sync_channel(2 * WAITING_MOST);
        let (give, said) = mpsc::channel();
        let (woken, wake) = io::pipe()?;
        let (says, tell) = io::pipe()?;
        let thread = Thread {
            home,
            socket,
            as_root,
            jobs: waiting,
            woken,
            said: give,
            tell,
            held: None,
            last: 0,
            notifyd: None,
            sent: VecDeque::new(),
        };
        std::thread::Builder::new().name("pictures".to_owned()).spawn(move || thread.run())?;
        Ok(Saver { jobs, wake, said, says })
    }

    /// Has `taken` encoded and held to be saved. Returns whether it is: not
    /// while as many wait as may.
    pub fn save(&mut self, taken: Taken) -> bool {
        self.ask(Job::Take(taken))
    }

    /// Has the file of the picture `number` written. One that is written
    /// already is passed over, and one that this cannot ask for any more is
    /// written before the next.
    pub fn write(&mut self, number: u32) {
        self.ask(Job::Write(number));
    }

    fn ask(&mut self, job: Job) -> bool {
        match self.jobs.try_send(job) {
            Ok(()) => self.wake.write_all(&[0]).is_ok(),
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// What to wait on for what the thread says next.
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.says.as_fd()
    }

    /// What the thread said since this was last asked, in its order, once
    /// [`Saver::waited_on`] has something to read.
    pub fn heard(&mut self) -> Vec<Heard> {
        let mut bytes = [0; 4 * WAITING_MOST];
        // An end of the pipe is an end of the thread, which leaves nothing
        // in the channel either.
        let _ = self.says.read(&mut bytes);
        self.said.try_iter().collect()
    }

    /// Ends the thread once it has saved the pictures that wait and the one
    /// it holds, for which it has [`FINISH_MOST`]. Returns whether it has.
    pub fn finish(self) -> bool {
        let Saver { jobs, wake, said, says: _ } = self;
        drop((jobs, wake));
        let until = Instant::now() + FINISH_MOST;
        loop {
            // The thread holds the other end for as long as it runs.
            match said.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return true,
                Err(RecvTimeoutError::Timeout) => return false,
            }
        }
    }
}

/// A picture that the thread holds, whose file is not written.
struct Held {
    made: Made,
    /// When it was taken, in seconds since 1970, which is its name.
    seconds: i64,
    left_out: usize,
    /// The folder it goes to, as the settings name it.
    folder: String,
}

/// What the buttons of a picture's notification are for.
enum Of {
    /// The file that was written.
    File(Written),
    /// A picture whose file could not be, while it is one of the last
    /// [`UNSAVED_MOST`].
    Unsaved(Option<Png>),
}

/// The thread's own side.
struct Thread {
    home: PathBuf,
    socket: PathBuf,
    as_root: bool,
    jobs: Receiver<Job>,
    woken: PipeReader,
    said: Sender<Heard>,
    tell: PipeWriter,
    held: Option<Held>,
    /// The number of the last picture.
    last: u32,
    /// The connection that hears the buttons, once one was made.
    notifyd: Option<Client>,
    /// The notifications that are kept, by their numbers, and what each is of:
    /// as many as notifyd keeps of one sender, the oldest first.
    sent: VecDeque<(u64, Of)>,
}

impl Thread {
    /// Does what is asked for and hears the buttons, until the window server
    /// drops its side, and writes what it holds then.
    fn run(mut self) {
        loop {
            let notifyd = self.notifyd.as_ref().map(Client::as_fd);
            let mut fds = [
                PollFd::new(self.woken.as_fd(), libc::POLLIN),
                PollFd::optional(notifyd, libc::POLLIN),
            ];
            match poll(&mut fds, None) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return eprintln!("desktop: pictures are not saved: {error}"),
                Ok(_) => {}
            }
            if fds[0].revents() != 0 {
                let mut bytes = [0; WAITING_MOST];
                if !matches!(self.woken.read(&mut bytes), Ok(1..)) {
                    return self.write_held();
                }
                while let Ok(job) = self.jobs.try_recv() {
                    match job {
                        Job::Take(taken) => self.take(taken),
                        Job::Write(number) => {
                            if self.held.as_ref().is_some_and(|held| held.made.number == number) {
                                self.write_held();
                            }
                        }
                    }
                }
            }
            // Always, and last: a button's line may have come together with
            // the answer to a notification, and is out of the socket then.
            self.hear();
        }
    }

    /// Has the desktop hear `heard`.
    fn say(&mut self, heard: Heard) {
        // Without a window server nobody hears it, and the thread ends when
        // it looks for its next job.
        if self.said.send(heard).is_ok() {
            let _ = self.tell.write_all(&[0]);
        }
    }

    /// Encodes `taken`, copies it, and holds it until its file is asked for.
    /// The one that was held is written first.
    fn take(&mut self, taken: Taken) {
        self.write_held();
        let Taken { pixels, left_out, folder } = taken;
        let png = match encoded(&pixels) {
            Ok(png) => Arc::new(png),
            Err(why) => return eprintln!("desktop: a picture could not be encoded: {why}"),
        };
        self.say(Heard::Copied(png.clone()));
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let seconds = i64::try_from(seconds).unwrap_or_default();
        self.last = self.last.wrapping_add(1);
        let size = pixels.size;
        let path = file::free(&file::folder_of(&folder, &self.home), seconds);
        // A picture of any size makes a small one; without it the
        // notification says as much.
        let small = Arc::new(small(pixels).unwrap_or_default());
        let made = Made { number: self.last, size, png, small, path };
        self.held = Some(Held { made: made.clone(), seconds, left_out, folder });
        self.say(Heard::Made(made));
    }

    /// Writes the file of the picture that is held, if one is, and says so.
    fn write_held(&mut self) {
        let Some(Held { made, seconds, left_out, folder }) = self.held.take() else { return };
        let Made { number, png, small, .. } = made;
        let into = file::folder_of(&folder, &self.home);
        let written = file::write(&into, seconds, &png, self.as_root);
        if let Err(why) = &written {
            eprintln!("desktop: a picture is not saved in {folder}: {why}");
        }
        let path = written.as_ref().ok().map(|written| written.path().to_owned());
        self.say(Heard::Written(number, path));
        let send = notification(written.as_ref(), left_out);
        match self.send(send, &small) {
            Ok(id) => {
                let of = written.map_or_else(|_| Of::Unsaved(Some(png)), Of::File);
                self.keep(id, of);
            }
            Err(why) => {
                self.notifyd = None;
                eprintln!("desktop: a picture's notification could not be sent: {why}");
            }
        }
    }

    /// Keeps what the notification `id` is of, and lets the oldest go.
    fn keep(&mut self, id: u64, of: Of) {
        self.sent.push_back((id, of));
        if self.sent.len() > notifications::KEPT_EACH {
            self.sent.pop_front();
        }
        let unsaved = self.sent.iter_mut().rev().filter_map(|(_, of)| match of {
            Of::Unsaved(png) => Some(png),
            Of::File(_) => None,
        });
        unsaved.skip(UNSAVED_MOST).for_each(|png| *png = None);
    }

    /// Sends `send` with the PNG `small` and returns its number. What is
    /// heard on the way is done.
    fn send(&mut self, mut send: Send, small: &[u8]) -> io::Result<u64> {
        if !small.is_empty() {
            let bytes = u32::try_from(small.len()).unwrap_or(u32::MAX);
            send.picture = Some(notifications::Picture { kind: Kind::Png, bytes });
        }
        if self.notifyd.is_none() {
            let client = Client::connect_to(&self.socket)?;
            client.ask(&Request::Answers, &[])?;
            self.notifyd = Some(client);
        }
        let Some(client) = &self.notifyd else { return Err(io::ErrorKind::NotConnected.into()) };
        client.ask(&Request::Send(Box::new(send)), small)?;
        loop {
            let heard = match &mut self.notifyd {
                Some(client) => client.read(Some(ANSWER_TIME))?,
                None => return Err(io::ErrorKind::NotConnected.into()),
            };
            match heard.ok_or(io::ErrorKind::TimedOut)?.told {
                Told::Id(id) => return Ok(id),
                Told::Error(why) => return Err(io::Error::other(why)),
                told => self.told(told),
            }
        }
    }

    /// Hears what notifyd says of the notifications that were sent. A
    /// connection that ended is made again for the next picture.
    fn hear(&mut self) {
        while let Some(client) = &mut self.notifyd {
            match client.read(Some(Duration::ZERO)) {
                Ok(Some(heard)) => self.told(heard.told),
                Ok(None) => return,
                Err(_) => {
                    self.notifyd = None;
                    self.sent.clear();
                }
            }
        }
    }

    /// Tells the person that the button `action` did nothing, and why.
    fn did_not(&mut self, action: &str, body: String) {
        let title =
            if action == COPY { "Picture not copied" } else { "Picture not deleted" }.to_owned();
        let app = Some(APP.to_owned());
        // A line in the log has said it where a notification cannot.
        let _ = self.send(Send { title, body, app, ..Send::default() }, &[]);
    }

    /// Does what `told` says: a button that was pressed, or a notification
    /// that is gone.
    fn told(&mut self, told: Told) {
        match told {
            Told::Answer(Answer { id, action: Some(action), .. }) => self.pressed(id, &action),
            Told::Closed { id, .. } => self.sent.retain(|(of, _)| *of != id),
            _ => {}
        }
    }

    /// The person pressed the button `action` of the notification `id`.
    fn pressed(&mut self, id: u64, action: &str) {
        let of = self.sent.iter().find(|(other, _)| *other == id).map(|(_, of)| of);
        let (name, done) = match (of, action) {
            (Some(Of::File(written)), COPY) => (written.name(), written.read().map(Some)),
            (Some(Of::File(written)), DELETE) => (written.name(), written.delete().map(|()| None)),
            (Some(Of::Unsaved(Some(png))), COPY) => {
                let png = png.clone();
                return self.say(Heard::Copied(png));
            }
            (Some(Of::Unsaved(None)), COPY) => {
                eprintln!("desktop: a picture that could not be saved is kept no more");
                return self.did_not(action, "Others were taken since that are not saved.".into());
            }
            _ => return,
        };
        match done {
            Ok(Some(bytes)) => self.say(Heard::Copied(Arc::new(bytes))),
            Ok(None) => {}
            Err(why) => {
                eprintln!("desktop: {name}: {why}");
                self.did_not(action, format!("{name} is gone, or another file has its name."));
            }
        }
    }
}

#[cfg(test)]
mod tests;
