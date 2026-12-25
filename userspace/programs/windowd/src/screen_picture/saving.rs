// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture on its way from windowd's memory: the PNG, the clipboard, the
//! file, and the notification with its buttons.
//!
//! A [`Saver`] does all of it on a thread of its own, since a large screen
//! takes a good part of a second to encode and no frame waits for that. It
//! hands the bytes back for the clipboard first ([`Saver::copies`]), which
//! windowd keeps until another copy takes their place, and then writes the
//! file ([`file`]).
//!
//! windowd runs as the person whose desktop it is, so the folder and the
//! file are made with their rights and are theirs. In root's own desktop it
//! is root, and saves only into folders that no other account could have
//! put a link in.
//!
//! The notification is sent on one connection to notifyd that stays open
//! for the answers. Copy hands the file's bytes back again and Delete
//! removes the file, each only while the file is the one that was written.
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

/// The folder pictures are saved in unless the person sets another.
pub const FOLDER: &str = "~/pictures/screenshots";

/// How wide the small picture on the notification is at most, in pixels.
const SMALL_WIDTH: u32 = 480;

/// How long notifyd has to number a notification.
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// How long the end of the desktop waits for the pictures that are not saved
/// yet: longer than those of large screens take, and with what else the end
/// waits for less than the keeper gives it.
const FINISH_MOST: Duration = Duration::from_secs(2);

/// Whom the notifications are from, as they say it.
const APP: &str = "Pictures of the screen";

/// The actions of the notification.
const COPY: &str = "copy";
const DELETE: &str = "delete";

/// The bytes of a PNG, which the clipboard and the saver share.
pub type Png = Arc<Vec<u8>>;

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
    for [blue, green, red, cover] in sources {
        // The colors are times what the pixel covers, and in a PNG are not.
        let whole = |part: &u8| match u32::from(*cover) {
            0 => 0,
            cover => ((u32::from(*part) * 255 + cover / 2) / cover).min(255) as u8,
        };
        rows.extend([whole(red), whole(green), whole(blue)]);
        if !opaque {
            rows.push(*cover);
        }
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
            let why = in_words(why);
            ("Picture not saved", format!("{why} It is copied, to paste.{left_out}"), Vec::new())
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
        io::ErrorKind::NotADirectory => "A file is where the folder would be.".into(),
        _ => format!("The file could not be written: {why}."),
    }
}

/// The thread that saves pictures, as the window server has it.
#[derive(Debug)]
pub struct Saver {
    jobs: SyncSender<Taken>,
    /// A byte in it wakes the thread for a picture.
    wake: PipeWriter,
    copies: Receiver<Png>,
    /// A byte in it says that a PNG waits in `copies`.
    copied: PipeReader,
}

impl Saver {
    /// Starts the thread. `home` is the person's home folder, and `socket`
    /// is notifyd's. `as_root` is whether windowd is root's.
    ///
    /// # Errors
    ///
    /// When the pipes or the thread cannot be made.
    pub fn start(home: PathBuf, socket: PathBuf, as_root: bool) -> io::Result<Saver> {
        let (jobs, waiting) = mpsc::sync_channel(WAITING_MOST);
        let (give, copies) = mpsc::channel();
        let (woken, wake) = io::pipe()?;
        let (copied, tell) = io::pipe()?;
        let thread = Thread {
            home,
            socket,
            as_root,
            jobs: waiting,
            woken,
            copies: give,
            tell,
            notifyd: None,
            sent: VecDeque::new(),
        };
        std::thread::Builder::new().name("pictures".to_owned()).spawn(move || thread.run())?;
        Ok(Saver { jobs, wake, copies, copied })
    }

    /// Has `taken` saved. Returns whether it is: not while as many wait as
    /// may.
    pub fn save(&mut self, taken: Taken) -> bool {
        match self.jobs.try_send(taken) {
            Ok(()) => self.wake.write_all(&[0]).is_ok(),
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// What to wait on for the next PNG.
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.copied.as_fd()
    }

    /// The PNG for the clipboard, once [`Saver::waited_on`] has something
    /// to read: the last of those that came.
    pub fn copies(&mut self) -> Option<Png> {
        let mut bytes = [0; WAITING_MOST];
        // An end of the pipe is an end of the thread, which leaves nothing
        // in the channel either.
        let _ = self.copied.read(&mut bytes);
        self.copies.try_iter().last()
    }

    /// Ends the thread once it has saved the pictures that wait, for which it
    /// has [`FINISH_MOST`]. Returns whether it has.
    pub fn finish(self) -> bool {
        let Saver { jobs, wake, copies, copied: _ } = self;
        drop((jobs, wake));
        let until = Instant::now() + FINISH_MOST;
        loop {
            // The thread holds the other end for as long as it runs.
            match copies.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return true,
                Err(RecvTimeoutError::Timeout) => return false,
            }
        }
    }
}

/// The thread's own side.
struct Thread {
    home: PathBuf,
    socket: PathBuf,
    as_root: bool,
    jobs: Receiver<Taken>,
    woken: PipeReader,
    copies: Sender<Png>,
    tell: PipeWriter,
    /// The connection that hears the buttons, once one was made.
    notifyd: Option<Client>,
    /// The notifications that are kept, by their numbers, and the file of
    /// each: as many as notifyd keeps of one sender, the oldest first.
    sent: VecDeque<(u64, Written)>,
}

impl Thread {
    /// Saves what comes and hears the buttons, until the window server
    /// drops its side.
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
                    return;
                }
                while let Ok(taken) = self.jobs.try_recv() {
                    self.save(taken);
                }
            }
            // Always, and last: a button's line may have come together with
            // the answer to a notification, and is out of the socket then.
            self.hear();
        }
    }

    /// Hands `png` to the clipboard.
    fn copy(&mut self, png: Png) {
        // Without a window server there is no clipboard, and the thread
        // ends when it looks for its next picture.
        if self.copies.send(png).is_ok() {
            let _ = self.tell.write_all(&[0]);
        }
    }

    /// Encodes `taken`, copies it, writes its file and says so.
    fn save(&mut self, taken: Taken) {
        let Taken { pixels, left_out, folder } = taken;
        let png = match encoded(&pixels) {
            Ok(png) => Arc::new(png),
            Err(why) => return eprintln!("desktop: a picture could not be encoded: {why}"),
        };
        self.copy(png.clone());
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let into = file::folder_of(&folder, &self.home);
        let written = file::write(&into, seconds as i64, &png, self.as_root);
        if let Err(why) = &written {
            eprintln!("desktop: a picture is not saved in {folder}: {why}");
        }
        // A picture of any size makes a small one; without it the
        // notification says as much.
        let small = small(pixels).unwrap_or_default();
        let send = notification(written.as_ref(), left_out);
        match (self.send(send, &small), written) {
            (Ok(id), Ok(written)) => {
                self.sent.push_back((id, written));
                if self.sent.len() > notifications::KEPT_EACH {
                    self.sent.pop_front();
                }
            }
            (Ok(_), Err(_)) => {}
            (Err(why), _) => {
                self.notifyd = None;
                eprintln!("desktop: a picture's notification could not be sent: {why}");
            }
        }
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

    /// Tells the person that the button `action` did nothing with the file
    /// `written`, and why.
    fn did_not(&mut self, action: &str, written: &Written, why: &io::Error) {
        eprintln!("desktop: {}: {why}", written.name());
        let title =
            if action == COPY { "Picture not copied" } else { "Picture not deleted" }.to_owned();
        let body = format!("{} is gone, or another file has its name.", written.name());
        let app = Some(APP.to_owned());
        // The line above has said it where a notification cannot.
        let _ = self.send(Send { title, body, app, ..Send::default() }, &[]);
    }

    /// Does what `told` says: a button that was pressed, or a notification
    /// that is gone.
    fn told(&mut self, told: Told) {
        match told {
            Told::Answer(Answer { id, action: Some(action), .. }) => {
                let written = self.sent.iter().find(|(of, _)| *of == id);
                let Some((_, written)) = written.cloned() else { return };
                let done = match action.as_str() {
                    COPY => written.read().map(|bytes| self.copy(Arc::new(bytes))),
                    DELETE => written.delete(),
                    _ => return,
                };
                if let Err(why) = done {
                    self.did_not(&action, &written, &why);
                }
            }
            Told::Closed { id, .. } => self.sent.retain(|(of, _)| *of != id),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
