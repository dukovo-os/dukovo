// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runtime's side of copying and pasting: what `cx.copy` and
//! `cx.paste` recorded, held to the person's input, and carried out on
//! the platform's clipboard after `run` returns (section 16.5 of the
//! design).
//!
//! A paste is asked of the platform on the UI thread, which gives back the
//! read end of a pipe; the bytes are read from it on the blocking pool
//! (`read`), since the program that holds the clipboard may be slow, and
//! arrive as the command the paste's `make` builds.

use std::io::Read;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use dukui_platform::Clipboard;
use dukui_platform::clipboard::Lacking;

use super::{ClipboardData, DataKind, PasteError, pick};
use crate::Origin;
use crate::chain::Chain;
use crate::log;

/// How soon after the person's input an app's own work may copy, which
/// is how soon windowd takes a copy after the window's input.
const RECENT: Duration = Duration::from_secs(1);

/// The most bytes a paste reads.
pub(super) const READ_MOST: u64 = 64 << 20;

/// The IDs of the standard commands that paste.
const PASTES: [&str; 2] = ["edit.paste", "edit.paste-as-text"];

/// A paste's question, which the platform's answer goes back through.
pub(crate) struct Ask {
    kinds: Vec<DataKind>,
    answer: Sender<Result<Reading, PasteError>>,
}

/// The kind the platform will give, and the pipe it comes through.
pub(crate) struct Reading {
    kind: DataKind,
    mime: String,
    pipe: OwnedFd,
}

/// What one `run` or `start` copied and asked to paste, and what holds
/// them to the person's input.
#[derive(Default)]
pub(crate) struct Calls {
    pub(crate) copies: Vec<ClipboardData>,
    pub(crate) asks: Vec<Ask>,
    /// The person's real input came in the last second.
    pub(crate) recent_input: bool,
    /// The command that runs is the standard Paste.
    pub(crate) standard_paste: bool,
    /// The command that runs reports work already done, as a task's
    /// result or an answer does, which the person did not ask for even in
    /// a chain the person began.
    pub(crate) reports: bool,
}

impl Calls {
    /// Notes whether the command running with `id` is the standard Paste,
    /// which answers a paste whoever began its chain.
    pub(crate) fn running(&mut self, standard: Option<&str>) {
        self.standard_paste = standard.is_some_and(|id| PASTES.contains(&id));
    }

    /// Records a copy of `data` by `command`, unless its `chain` may not
    /// copy: a client's or a page's never, nor one it set going apart, whose
    /// text the person would paste next; and the app's own, or a task's
    /// result, only shortly after the person's input, as windowd takes no
    /// copy later.
    pub(crate) fn copy(&mut self, chain: &Chain, command: &str, data: ClipboardData) {
        let origin = chain.origin();
        let asked = origin.is_person() && !self.reports;
        if chain.leaves_marks() {
            log::info(format_args!(
                "{command} copied in a chain begun by {origin:?} that a client or a page set \
                 going; nothing is copied"
            ));
            chain.note_not_copied(command);
        } else if asked || self.recent_input {
            self.copies.push(data);
        } else {
            log::info(format_args!(
                "{command} copied in a chain begun by {origin:?} without the person's input a \
                 moment before; nothing is copied"
            ));
        }
    }

    /// Records a paste of `kinds` by `command`, and gives the receiver the
    /// bytes arrive through, unless the person did not ask for it: only a
    /// command the person's input started, or the standard Paste in the
    /// app's own chain a moment after the person's input, pastes. A task's
    /// result, a client's call and a page's never do (section 16.5).
    pub(crate) fn paste(
        &mut self,
        origin: &Origin,
        command: &str,
        kinds: &[DataKind],
    ) -> Option<Receiver<Result<Reading, PasteError>>> {
        let standard = self.standard_paste && self.recent_input && *origin == Origin::App;
        let asked = !self.reports && (origin.is_person() || standard);
        if !asked {
            log::info(format_args!(
                "{command} pasted in a chain begun by {origin:?}, which the person did not ask \
                 for; it is answered with NotAsked"
            ));
            return None;
        }
        let (answer, receiver) = mpsc::channel();
        self.asks.push(Ask { kinds: kinds.to_vec(), answer });
        Some(receiver)
    }
}

/// Reads what a paste's answer points at, to its end. It waits for the
/// runtime's answer and then for the pipe, so it runs on the blocking pool.
pub(crate) fn read(
    answer: &Receiver<Result<Reading, PasteError>>,
) -> Result<ClipboardData, PasteError> {
    // A runtime that ended before it answered leaves nothing to read.
    read_from(answer.recv().map_err(|_| PasteError::Unreadable)??)
}

/// Asks `port`, the clipboard or the primary selection, for the kind of
/// what it holds that `kinds` prefers, and gives the pipe it comes
/// through.
pub(crate) fn ask(port: &dyn Clipboard, kinds: &[DataKind]) -> Result<Reading, PasteError> {
    let held = port.kinds();
    let (kind, mime) = pick(&held, kinds).ok_or(PasteError::NothingFits)?;
    match port.receive(&mime) {
        Ok(pipe) => Ok(Reading { kind, mime, pipe }),
        Err(error) => {
            log::info(format_args!("the clipboard could not be read: {error}"));
            Err(PasteError::Unreadable)
        }
    }
}

/// Reads `reading`'s pipe to its end. It waits for the program that holds
/// the clipboard, so it runs on the blocking pool.
pub(crate) fn read_from(reading: Reading) -> Result<ClipboardData, PasteError> {
    let Reading { kind, mime, pipe } = reading;
    let mut bytes = Vec::new();
    let mut file = std::fs::File::from(pipe).take(READ_MOST + 1);
    file.read_to_end(&mut bytes).map_err(|_| PasteError::Unreadable)?;
    // windowd answers a paste it refuses by closing the pipe unwritten.
    if bytes.is_empty() {
        return Err(PasteError::Unreadable);
    }
    if u64::try_from(bytes.len()).is_ok_and(|length| length > READ_MOST) {
        return Err(PasteError::TooLarge);
    }
    ClipboardData::read(kind, mime, bytes)
}

/// The platform's clipboard, and what the runtime knows of when the person
/// last gave input and when its own copy expires, both on the monotonic
/// clock: a wall clock that is set back would keep a secret on the clipboard
/// for longer.
pub(crate) struct Exchange {
    port: Arc<dyn Clipboard>,
    last_input: Option<Duration>,
    expires_at: Option<Duration>,
}

impl Exchange {
    /// An exchange with `port`.
    pub(crate) fn new(port: Arc<dyn Clipboard>) -> Exchange {
        Exchange { port, last_input: None, expires_at: None }
    }

    /// An exchange with a platform that has no clipboard.
    pub(crate) fn lacking() -> Exchange {
        Exchange::new(Arc::new(Lacking))
    }

    /// Has the runtime use `port`.
    pub(crate) fn attach(&mut self, port: Arc<dyn Clipboard>) {
        self.port = port;
    }

    /// The person gave real input at `at`: a key, a button, the screen
    /// reader's action.
    pub(crate) fn person_input(&mut self, at: Duration) {
        self.last_input = Some(at);
    }

    /// Whether the person's input came within [`RECENT`] before `now`.
    pub(crate) fn recent_input(&self, now: Duration) -> bool {
        self.last_input.is_some_and(|at| now.saturating_sub(at) <= RECENT)
    }

    /// Carries out what a `run` copied and asked, at `now`: the last copy
    /// is the one on the clipboard, and each paste asks for the kind of
    /// the clipboard that its list prefers.
    pub(crate) fn serve(&mut self, calls: Calls, now: Duration) {
        let Calls { copies, asks, .. } = calls;
        if let Some(data) = copies.into_iter().next_back() {
            match self.port.set(data.offer()) {
                Ok(()) => self.expires_at = data.expiry().and_then(|after| now.checked_add(after)),
                Err(error) => log::info(format_args!("the clipboard could not be set: {error}")),
            }
        }
        for Ask { kinds, answer } in asks {
            // A task that was canceled before it started has nothing to hear.
            let _ = answer.send(ask(&*self.port, &kinds));
        }
    }

    /// Asks the clipboard for its text, as a text control's paste does,
    /// when the person's real input came a moment before `now`, as
    /// windowd asks of every paste; the log says when it did not.
    pub(crate) fn ask_text(&self, now: Duration) -> Result<Reading, PasteError> {
        if !self.recent_input(now) {
            log::info(format_args!(
                "a text control pasted without the person's input a moment before; it is not \
                 answered"
            ));
            return Err(PasteError::NotAsked);
        }
        ask(&*self.port, &[DataKind::Text])
    }

    /// Puts `data` on the clipboard, as a text control's copy or cut does,
    /// when the person's real input came a moment before `now`, as windowd
    /// asks of every copy; the log says when it did not.
    pub(crate) fn copy_text(&mut self, data: ClipboardData, now: Duration) {
        if !self.recent_input(now) {
            log::info(format_args!(
                "a text control copied without the person's input a moment before; nothing is \
                 copied"
            ));
            return;
        }
        let calls = Calls { copies: vec![data], ..Calls::default() };
        self.serve(calls, now);
    }

    /// Takes the app's copy off the clipboard if it expired by `now`.
    pub(crate) fn expire(&mut self, now: Duration) {
        if self.expires_at.is_some_and(|due| due <= now) {
            self.expires_at = None;
            self.port.clear();
        }
    }

    /// How long from `now` until the app's copy expires, if one will.
    pub(crate) fn expires_in(&self, now: Duration) -> Option<Duration> {
        self.expires_at.map(|due| due.saturating_sub(now))
    }
}
