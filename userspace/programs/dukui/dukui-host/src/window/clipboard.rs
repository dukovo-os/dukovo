// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard of the developer's own system.
//!
//! What another program copied is read when the window gets the keyboard and
//! before each paste, and what the app copied is put there. The program
//! that holds what was copied may take its time to give it, so all of this
//! is done on a thread of its own, which the window waits for only at a
//! paste, and not for long.
//!
//! A secret that the app copies is kept out of the system's history. One
//! that a password manager copied reaches the app as anything else does:
//! arboard does not say how it was marked.

use std::io;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

#[cfg(target_os = "macos")]
use arboard::SetExtApple as _;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux as _;
#[cfg(windows)]
use arboard::SetExtWindows as _;
use arboard::{Error, ImageData, Set};
use dukui_platform::Offer;

use crate::desk::Desk;

mod copied;
mod files;

use copied::Copied;

/// How long a paste waits for what was copied last.
const PASTE_WAIT: Duration = Duration::from_millis(300);

/// How long the window's end waits for the clipboard's: on X11 what the app
/// copied is handed to the program that keeps it.
const END_WAIT: Duration = Duration::from_secs(1);

/// How long a copy that failed waits to be tried again: another program has
/// the clipboard of Windows open only while it reads or writes there.
const COPY_AGAIN: Duration = Duration::from_millis(50);

/// What the clipboard's thread is asked. Only the newest copy counts, so no
/// more than one waits.
#[derive(Default)]
struct Asked {
    /// To copy this.
    copy: Option<Offer>,
    /// To read what is copied.
    read: bool,
    /// Hangs up once that is done.
    waits: Option<SyncSender<()>>,
    /// The window is gone.
    ended: bool,
}

/// The way to the thread.
#[derive(Default)]
struct Asks {
    asked: Mutex<Asked>,
    bell: Condvar,
}

impl Asks {
    fn ask(&self, ask: impl FnOnce(&mut Asked)) {
        ask(&mut self.asked.lock().unwrap_or_else(PoisonError::into_inner));
        self.bell.notify_one();
    }

    /// Waits for something to do. Once the window is gone, a copy is done
    /// yet, and then there is no more.
    fn next(&self) -> Option<Asked> {
        let idle = |asked: &mut Asked| asked.copy.is_none() && !asked.read && !asked.ended;
        let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let mut asked = self.bell.wait_while(asked, idle).unwrap_or_else(PoisonError::into_inner);
        let ended = asked.ended;
        let next = std::mem::replace(&mut *asked, Asked { ended, ..Asked::default() });
        (!ended || next.copy.is_some()).then_some(next)
    }
}

/// The system's clipboard.
pub(super) struct Clipboard {
    asks: Arc<Asks>,
    /// Hangs up when the thread ended.
    ended: Receiver<()>,
}

impl Clipboard {
    /// Begins the thread, which tells `desk` what other programs copy.
    pub fn new(desk: Desk) -> io::Result<Clipboard> {
        let asks = Arc::new(Asks::default());
        let asked = Arc::clone(&asks);
        let (ends, ended) = mpsc::sync_channel(0);
        thread::Builder::new().name("clipboard".into()).spawn(move || {
            let _ends: SyncSender<()> = ends;
            Keeper::<arboard::Clipboard> { desk, board: None, known: None, ours: None }
                .serve(&asked);
        })?;
        Ok(Clipboard { asks, ended })
    }

    /// Reads what is copied, and waits for none of it.
    pub fn read(&self) {
        self.asks.ask(|asked| asked.read = true);
    }

    /// Reads what is copied before a paste, and waits a moment for it.
    pub fn read_now(&self) {
        let (waits, read) = mpsc::sync_channel(0);
        self.asks.ask(|asked| (asked.read, asked.waits) = (true, Some(waits)));
        // It hangs up in time, or the app pastes what it knows of.
        let _ = read.recv_timeout(PASTE_WAIT);
    }

    /// Puts there what the app copied.
    pub fn copy(&self, offer: Offer) {
        self.asks.ask(|asked| asked.copy = Some(offer));
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        self.asks.ask(|asked| asked.ended = true);
        // It hangs up in time, or the program ends without it.
        let _ = self.ended.recv_timeout(END_WAIT);
    }
}

/// A clipboard as the thread works it: arboard's, and one of the tests'.
trait Board: Sized {
    fn open() -> Result<Self, Error>;
    fn read(&mut self) -> Result<Copied, Error>;
    /// Puts `copied` there and nothing beside it, kept out of every history
    /// if it is `sensitive`.
    fn write(&mut self, copied: Copied, sensitive: bool) -> Result<(), Error>;
    fn empty(&mut self) -> Result<(), Error>;
}

/// The thread's side.
struct Keeper<B> {
    desk: Desk,
    board: Option<B>,
    /// What the app was last told of or copied itself, in short: it is not
    /// told of the same twice.
    known: Option<u64>,
    /// What the app copied last, as the system shows it.
    ours: Option<u64>,
}

impl<B: Board> Keeper<B> {
    fn serve(mut self, asks: &Asks) {
        while let Some(asked) = asks.next() {
            if let Some(offer) = asked.copy
                && let Err(error) = self.copy_or_again(&offer)
            {
                eprintln!("What was copied is not on the system's clipboard: {error}");
            }
            if asked.read && self.read().is_err() {
                // It is opened anew, and may be read the next time.
                self.board = None;
            }
        }
    }

    fn board(&mut self) -> Result<&mut B, Error> {
        match &mut self.board {
            Some(board) => Ok(board),
            none => Ok(none.insert(B::open()?)),
        }
    }

    fn read(&mut self) -> Result<(), Error> {
        let since = self.desk.copies();
        let copied = self.board()?.read()?;
        let known = Some(copied.in_short());
        // What the app copied while this was read is put there next.
        if self.known != known && self.desk.copied_elsewhere(copied.offer(), since) {
            self.known = known;
        }
        Ok(())
    }

    fn copy_or_again(&mut self, offer: &Offer) -> Result<(), Error> {
        self.copy(offer).or_else(|_| {
            thread::sleep(COPY_AGAIN);
            self.board = None;
            self.copy(offer)
        })
    }

    fn copy(&mut self, offer: &Offer) -> Result<(), Error> {
        let copied = Copied::of(offer);
        if copied == Copied::default() {
            // The app takes back what it copied, or copied what the system
            // has no kind for: its last copy goes, if it is still there.
            let ours = self.ours.take();
            if ours.is_some() && Some(self.board()?.read()?.in_short()) == ours {
                self.board()?.empty()?;
                self.known = Some(Copied::default().in_short());
            }
            return Ok(());
        }
        let board = self.board()?;
        board.write(copied, offer.sensitive)?;
        // What the system makes of it is not told as another's.
        self.ours = Some(board.read()?.in_short());
        self.known = self.ours;
        Ok(())
    }
}

impl Board for arboard::Clipboard {
    fn open() -> Result<arboard::Clipboard, Error> {
        arboard::Clipboard::new()
    }

    fn read(&mut self) -> Result<Copied, Error> {
        let text = self.get().text();
        let html = self.get().html();
        let files = self.get().file_list();
        Copied::found(text, html, files, || self.get().image())
    }

    /// The system takes one of the kinds at a time: the one that says the
    /// most. Only text goes with what is marked up.
    fn write(&mut self, copied: Copied, sensitive: bool) -> Result<(), Error> {
        if cfg!(windows) && !copied.files.is_empty() {
            // arboard leaves what was there beside the files.
            self.clear()?;
        }
        let set = if sensitive { hidden(self.set()) } else { self.set() };
        let text = copied.text.map(|text| if cfg!(windows) { with_returns(&text) } else { text });
        match copied {
            Copied { files, .. } if !files.is_empty() => set.file_list(&files),
            Copied { html: Some(html), .. } => set.html(html, text),
            Copied { picture: Some(picture), .. } if text.is_none() => set.image(ImageData {
                width: picture.width,
                height: picture.height,
                bytes: picture.pixels.into(),
            }),
            _ => set.text(text.unwrap_or_default()),
        }
    }

    fn empty(&mut self) -> Result<(), Error> {
        self.clear()
    }
}

/// Keeps what is copied out of what remembers it: a history, another
/// computer's clipboard.
fn hidden(set: Set<'_>) -> Set<'_> {
    #[cfg(windows)]
    let set = set.exclude_from_monitoring();
    #[cfg(not(windows))]
    let set = set.exclude_from_history();
    set
}

/// The text with its lines ended as those of Windows are.
fn with_returns(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use dukui_platform::{Clipboard as _, Content, Look, Platform as _};

    use super::*;
    use crate::{Dress, Stage};

    /// A clipboard with no system.
    #[derive(Default)]
    struct Still {
        copied: Copied,
        sensitive: bool,
        /// It is another program's for now.
        taken: bool,
        /// The app copies this while the clipboard is read.
        meanwhile: Option<Box<dyn FnOnce()>>,
    }

    impl Board for Still {
        fn open() -> Result<Still, Error> {
            Ok(Still::default())
        }

        fn read(&mut self) -> Result<Copied, Error> {
            self.meanwhile.take().into_iter().for_each(|meanwhile| meanwhile());
            if self.taken { Err(Error::ClipboardOccupied) } else { Ok(self.copied.clone()) }
        }

        fn write(&mut self, copied: Copied, sensitive: bool) -> Result<(), Error> {
            (self.copied, self.sensitive) = (copied, sensitive);
            if self.taken { Err(Error::ClipboardOccupied) } else { Ok(()) }
        }

        fn empty(&mut self) -> Result<(), Error> {
            self.copied = Copied::default();
            Ok(())
        }
    }

    fn text(text: &str) -> Offer {
        let content = Content { mime: "text/plain".into(), bytes: text.as_bytes().into() };
        Offer { contents: vec![content], sensitive: false }
    }

    fn keeper(stage: &Stage, copied: &str) -> Keeper<Still> {
        let copied = Copied::of(&text(copied));
        let board = Some(Still { copied, ..Still::default() });
        Keeper { desk: stage.desk(), board, known: None, ours: None }
    }

    /// The text the app would paste.
    fn pasted(stage: &Stage) -> String {
        let mut text = String::new();
        if let Ok(mut pipe) = stage.clipboard().receive("text/plain") {
            io::Read::read_to_string(&mut pipe, &mut text).unwrap();
        }
        text
    }

    #[test]
    fn the_app_is_told_once_of_what_another_program_copied() {
        let mut stage = Stage::new(Dress::Bare, Look::default());
        let mut keeper = keeper(&stage, "flour");
        stage.events();
        keeper.read().unwrap();
        assert_eq!(pasted(&stage), "flour");
        assert_eq!(stage.events().len(), 1);
        keeper.read().unwrap();
        assert_eq!(stage.events(), [], "it is the same");
        keeper.copy(&text("sugar")).unwrap();
        keeper.read().unwrap();
        assert_eq!(stage.events(), [], "the app copied it itself");
        keeper.board().unwrap().copied = Copied::default();
        keeper.read().unwrap();
        assert_eq!(pasted(&stage), "", "nothing is there any more");
    }

    #[test]
    fn what_the_app_copies_while_the_clipboard_is_read_stays() {
        let stage = Stage::new(Dress::Bare, Look::default());
        let mut keeper = keeper(&stage, "flour");
        let app = std::sync::Arc::clone(&stage.desk().clipboard);
        let copy = move || app.set(text("sugar")).unwrap();
        keeper.board().unwrap().meanwhile = Some(Box::new(copy));
        keeper.read().unwrap();
        assert_eq!(pasted(&stage), "sugar");
    }

    #[test]
    fn the_app_takes_back_only_what_it_copied() {
        let stage = Stage::new(Dress::Bare, Look::default());
        let mut keeper = keeper(&stage, "flour");
        let nothing = Offer::default();
        keeper.copy(&nothing).unwrap();
        assert_eq!(keeper.board().unwrap().copied, Copied::of(&text("flour")));
        keeper.copy(&text("sugar")).unwrap();
        keeper.copy(&nothing).unwrap();
        assert_eq!(keeper.board().unwrap().copied, Copied::default());
        keeper.copy(&text("sugar")).unwrap();
        keeper.board().unwrap().copied = Copied::of(&text("salt"));
        keeper.copy(&nothing).unwrap();
        assert_eq!(keeper.board().unwrap().copied, Copied::of(&text("salt")), "another copied it");
    }

    #[test]
    fn a_secret_is_marked_as_one() {
        let stage = Stage::new(Dress::Bare, Look::default());
        let mut keeper = keeper(&stage, "");
        for sensitive in [true, false] {
            keeper.copy(&Offer { sensitive, ..text("sugar") }).unwrap();
            assert_eq!(keeper.board().unwrap().sensitive, sensitive);
        }
    }

    #[test]
    fn a_copy_that_failed_is_tried_once_more() {
        let stage = Stage::new(Dress::Bare, Look::default());
        let mut keeper = keeper(&stage, "flour");
        keeper.board().unwrap().taken = true;
        assert!(keeper.copy(&text("sugar")).is_err());
        keeper.copy_or_again(&text("sugar")).unwrap();
        assert_eq!(keeper.board().unwrap().copied, Copied::of(&text("sugar")));
    }

    #[test]
    fn only_the_newest_copy_waits_and_the_window_s_end_leaves_it() {
        let asks = Asks::default();
        asks.ask(|asked| asked.copy = Some(text("flour")));
        asks.ask(|asked| asked.copy = Some(text("sugar")));
        asks.ask(|asked| asked.read = true);
        asks.ask(|asked| asked.ended = true);
        let next = asks.next().unwrap();
        assert_eq!(next.copy, Some(text("sugar")));
        assert!(next.read);
        assert!(asks.next().is_none());
        asks.ask(|asked| asked.read = true);
        assert!(asks.next().is_none(), "nobody is left to read for");
    }

    #[test]
    fn lines_end_as_those_of_windows_do() {
        assert_eq!(with_returns("a\nb\r\nc"), "a\r\nb\r\nc");
    }
}
