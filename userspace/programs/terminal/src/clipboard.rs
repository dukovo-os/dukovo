// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard's text on its way: what the terminal copied, going to
//! the programs that paste it, and what the terminal pastes, coming
//! from the program that copied it.
//!
//! Both go through pipes the window server hands on, and the other end
//! is a program that writes and reads when it likes. So neither is
//! waited for: the pipes do not block, the terminal's loop waits on
//! them with everything else ([`Clipboard::waited`]), and each moves
//! on when its pipe is ready ([`Clipboard::ready`]).

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;

use sysapi::{Pid, fd};
use wayland_client::backend::ObjectId;

use crate::desktop::{Desktop, Dropped, Number};
use crate::paste;
use crate::tab::OWED_MOST;

/// The most text a paste is: what a tab owes its program at the most,
/// with room for the marks around it. A longer one is not pasted: part
/// of a text is not what was copied.
pub const PASTE_MOST: usize = OWED_MOST - 64;

/// How many pastes are on their way at once. A program that copied and
/// never writes holds its paste for as long as it likes; another paste
/// beyond these lets the oldest go.
const PASTES_MOST: usize = 4;

const POLL_GONE: i16 = libc::POLLHUP | libc::POLLERR | libc::POLLNVAL;

/// The copied text on its way to a program that pastes.
#[derive(Debug)]
struct Sending {
    to: OwnedFd,
    text: Rc<[u8]>,
    sent: usize,
}

/// A paste on its way to a tab.
#[derive(Debug)]
struct Pasting {
    from: OwnedFd,
    window: Number,
    tab: Pid,
    text: Vec<u8>,
    /// What it was dropped from, if it was not pasted.
    dropped: Option<Dropped>,
    /// The clipboard's text whose client's name this is, if it is that.
    names: Option<ObjectId>,
}

/// What came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came {
    /// The text to paste.
    Text(String),
    /// The text of what was dropped.
    Dropped(String),
    /// The name of the AI client that put the text `of` on the clipboard.
    Client { name: String, of: ObjectId },
}

/// A paste that came whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pasted {
    /// The window it was asked for in.
    pub window: Number,
    /// The tab it is for, by its program's process.
    pub tab: Pid,
    pub came: Came,
}

/// What the terminal copied, and the texts on their way.
#[derive(Debug, Default)]
pub struct Clipboard {
    copied: Option<Rc<[u8]>>,
    sends: Vec<Sending>,
    pastes: Vec<Pasting>,
}

impl Clipboard {
    /// The terminal copied `text`: it is what a program that pastes is
    /// sent from now on.
    pub fn copy(&mut self, text: String) {
        self.copied = Some(text.into_bytes().into());
    }

    /// Another program copied: the terminal's text is asked for no
    /// more. What is on its way to a program still goes.
    pub fn replaced(&mut self) {
        self.copied = None;
    }

    /// The window server is gone, and every pipe it handed on with it.
    pub fn lost(&mut self) {
        *self = Clipboard::default();
    }

    /// A program pastes the terminal's text: it is written to `to`.
    pub fn send(&mut self, to: OwnedFd) {
        // A pipe that cannot be kept from blocking is not written: its
        // program reads an empty paste.
        if let Some(text) = self.copied.clone()
            && fd::set_nonblocking(&to, true).is_ok()
        {
            self.sends.push(Sending { to, text, sent: 0 });
        }
    }

    /// Asks the window server for the clipboard's text, for the tab of
    /// the process `tab` in the window `window`. It comes with a later
    /// [`Clipboard::ready`], if the clipboard has text.
    ///
    /// # Errors
    ///
    /// When no pipe can be made.
    pub fn paste(&mut self, desktop: &Desktop, window: Number, tab: Pid) -> io::Result<()> {
        let (from, to) = pipe()?;
        if desktop.paste(to) {
            let text = Vec::new();
            self.comes(Pasting { from, window, tab, text, dropped: None, names: None });
        }
        Ok(())
    }

    /// Asks which AI client put the clipboard's text `of` there, for a paste
    /// in the tab of the process `tab` in the window `window`. It comes as a
    /// paste does.
    ///
    /// # Errors
    ///
    /// When no pipe can be made.
    pub fn ask_whose(
        &mut self,
        desktop: &Desktop,
        (window, tab): (Number, Pid),
        of: ObjectId,
    ) -> io::Result<()> {
        let (from, to) = pipe()?;
        desktop.whose(to);
        let (text, names) = (Vec::new(), Some(of));
        self.comes(Pasting { from, window, tab, text, dropped: None, names });
        Ok(())
    }

    /// Asks for the text of what was dropped on the window `window`, for
    /// the tab of the process `tab`. It comes as a paste does: for files
    /// that is their paths, each quoted for a shell.
    ///
    /// # Errors
    ///
    /// When no pipe can be made.
    pub fn take_drop(&mut self, desktop: &mut Desktop, window: Number, tab: Pid) -> io::Result<()> {
        let (from, to) = pipe()?;
        if let Some(dropped) = desktop.take_drop(to) {
            let dropped = Some(dropped);
            self.comes(Pasting { from, window, tab, text: Vec::new(), dropped, names: None });
        }
        Ok(())
    }

    fn comes(&mut self, pasting: Pasting) {
        if self.pastes.len() >= PASTES_MOST {
            self.pastes.remove(0);
        }
        self.pastes.push(pasting);
    }

    /// The pipes to wait on, each with what it is waited for.
    pub fn waited(&self) -> impl Iterator<Item = (BorrowedFd<'_>, i16)> {
        let sends = self.sends.iter().map(|sending| (sending.to.as_fd(), libc::POLLOUT));
        let pastes = self.pastes.iter().map(|pasting| (pasting.from.as_fd(), libc::POLLIN));
        sends.chain(pastes)
    }

    /// Moves on what is ready: `ready` is what poll said of each pipe
    /// of [`Clipboard::waited`], in its order. Returns the pastes that
    /// came whole.
    pub fn ready(&mut self, ready: &[i16]) -> Vec<Pasted> {
        let mut ready = ready.iter().copied();
        self.sends.retain_mut(|sending| match ready.next() {
            Some(said) if said != 0 => sending.write(),
            _ => true,
        });
        let mut pasted = Vec::new();
        self.pastes.retain_mut(|pasting| match ready.next() {
            Some(said) if said & (libc::POLLIN | POLL_GONE) != 0 => match pasting.read() {
                Read::More => true,
                Read::TooLong => false,
                Read::Whole => {
                    let mut text = String::from_utf8_lossy(&pasting.text).into_owned();
                    if pasting.dropped.as_ref().is_some_and(|dropped| dropped.paths) {
                        text = paste::quoted(&text);
                    }
                    let came = match pasting.names.take() {
                        Some(of) => Came::Client { name: text, of },
                        None if pasting.dropped.is_some() => Came::Dropped(text),
                        None => Came::Text(text),
                    };
                    pasted.push(Pasted { window: pasting.window, tab: pasting.tab, came });
                    false
                }
            },
            _ => true,
        });
        pasted
    }
}

/// The two ends of a pipe that is not waited for where it is read.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (from, to) = fd::pipe()?;
    fd::set_nonblocking(&from, true)?;
    Ok((from, to))
}

impl Sending {
    /// Writes as much of the text as the pipe takes. Returns whether
    /// more is to be written: not when all is, or the reader is gone.
    fn write(&mut self) -> bool {
        while self.sent < self.text.len() {
            match fd::write(&self.to, &self.text[self.sent..]) {
                Ok(count) => self.sent += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
        false
    }
}

/// What came of reading a paste's pipe.
enum Read {
    /// The program has more to write.
    More,
    /// All of it came.
    Whole,
    /// It is longer than a paste may be.
    TooLong,
}

impl Pasting {
    /// Reads what the pipe has.
    fn read(&mut self) -> Read {
        let mut buffer = [0; 16 * 1024];
        loop {
            match fd::read(&self.from, &mut buffer) {
                Ok(0) => return Read::Whole,
                Ok(count) if self.text.len() + count > PASTE_MOST => return Read::TooLong,
                Ok(count) => self.text.extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Read::More,
                // A pipe that fails has no more: what came is the paste.
                Err(_) => return Read::Whole,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clipboard with a paste on its way through a pipe whose write
    /// end is returned.
    fn pasting() -> (Clipboard, OwnedFd) {
        let (from, to) = fd::pipe().unwrap();
        fd::set_nonblocking(&from, true).unwrap();
        let text = Vec::new();
        let pasting = Pasting { from, window: 2, tab: 77, text, dropped: None, names: None };
        (Clipboard { pastes: vec![pasting], ..Clipboard::default() }, to)
    }

    #[test]
    fn a_paste_comes_when_its_program_has_written_all_of_it() {
        let (mut clipboard, to) = pasting();
        assert_eq!(clipboard.waited().count(), 1);
        fd::write(&to, b"one ").unwrap();
        assert_eq!(clipboard.ready(&[libc::POLLIN]), []);
        fd::write(&to, "tw\u{f6}".as_bytes()).unwrap();
        // Not ready: not read.
        assert_eq!(clipboard.ready(&[0]), []);
        drop(to);
        let came = Came::Text("one tw\u{f6}".to_owned());
        let whole = Pasted { window: 2, tab: 77, came };
        assert_eq!(clipboard.ready(&[libc::POLLIN | libc::POLLHUP]), [whole]);
        assert_eq!(clipboard.waited().count(), 0);
    }

    #[test]
    fn the_name_of_a_client_is_not_taken_for_a_text_to_paste() {
        let (mut clipboard, to) = pasting();
        clipboard.pastes[0].names = Some(ObjectId::null());
        fd::write(&to, b"Assistant").unwrap();
        drop(to);
        let came = Came::Client { name: "Assistant".to_owned(), of: ObjectId::null() };
        let whole = Pasted { window: 2, tab: 77, came };
        assert_eq!(clipboard.ready(&[libc::POLLIN | libc::POLLHUP]), [whole]);
    }

    #[test]
    fn a_paste_longer_than_a_tab_takes_is_let_go() {
        let (mut clipboard, to) = pasting();
        fd::set_nonblocking(&to, true).unwrap();
        let long = vec![b'x'; 64 * 1024];
        let mut written = 0;
        while written <= PASTE_MOST {
            match fd::write(&to, &long) {
                Ok(count) => written += count,
                // The pipe is full: the clipboard takes what it holds.
                Err(_) => assert_eq!(clipboard.ready(&[libc::POLLIN]), []),
            }
            if clipboard.pastes.is_empty() {
                break;
            }
        }
        assert_eq!(clipboard.ready(&[libc::POLLIN]), []);
        assert!(clipboard.pastes.is_empty());
    }

    #[test]
    fn what_was_copied_is_written_as_the_reader_takes_it() {
        let mut clipboard = Clipboard::default();
        let (from, to) = fd::pipe().unwrap();
        // Nothing copied: the reader reads an empty paste.
        clipboard.send(to);
        assert_eq!(fd::read(&from, &mut [0; 8]).unwrap(), 0);

        let text = "y".repeat(300_000);
        clipboard.copy(text.clone());
        let (from, to) = fd::pipe().unwrap();
        clipboard.send(to);
        // Another program copies while the text is on its way: it
        // still goes.
        clipboard.replaced();
        let mut read = Vec::new();
        let mut buffer = vec![0; 64 * 1024];
        while clipboard.waited().count() == 1 {
            clipboard.ready(&[libc::POLLOUT]);
            fd::set_nonblocking(&from, true).unwrap();
            while let Ok(count @ 1..) = fd::read(&from, &mut buffer) {
                read.extend_from_slice(&buffer[..count]);
            }
        }
        fd::set_nonblocking(&from, false).unwrap();
        while let Ok(count @ 1..) = fd::read(&from, &mut buffer) {
            read.extend_from_slice(&buffer[..count]);
        }
        assert_eq!(read, text.as_bytes());

        // A reader that is gone ends the sending.
        clipboard.copy(text);
        let (from, to) = fd::pipe().unwrap();
        clipboard.send(to);
        drop(from);
        clipboard.ready(&[libc::POLLERR]);
        assert_eq!(clipboard.waited().count(), 0);
    }
}
