// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a widget's event asks of the window beyond its commands
//! (`widget::Effect`), carried out once the event is handled: a text
//! control's copy, its paste and its primary selection, what it has the
//! screen reader say, and the end of a list row's renaming
//! (`host/lists.rs`).
//!
//! A copy and a paste go through the runtime's clipboard, which serves
//! them only when the person's own input came a moment before, as it does
//! for an app's commands. A paste is read off the UI thread, on the
//! blocking pool, as the program that holds the clipboard may be slow;
//! the text comes back to the widget that asked as `Event::Pasted` in a
//! later turn, or nothing does when it no longer shows. A middle press
//! on a text control reads the primary selection the same way.

use std::mem;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use dukui_platform::Platform;

use super::WindowHost;
use crate::Priority;
use crate::access::Politeness;
use crate::clipboard::{self, ClipboardData, DataKind, PasteError, Reading};
use crate::log;
use crate::pool::{self, BlockingKind};
use crate::widget::{Effect, Event};

/// A paste being read, for the widget it goes back to.
#[derive(Debug)]
pub(super) struct Paste {
    /// The serial of the widget that asked.
    serial: u64,
    /// Where the blocking pool hands back what it read.
    read: Receiver<Result<ClipboardData, PasteError>>,
}

impl<P: Platform> WindowHost<P> {
    /// Carries out what the widgets' events asked since this was last
    /// called, in order.
    pub(super) fn carry_out_effects(&mut self) {
        let effects = self.tree.take_effects();
        self.carry_out(effects);
    }

    /// Carries out `effects`, each with the serial of the widget that
    /// asked, in order.
    fn carry_out(&mut self, effects: Vec<(u64, Effect)>) {
        for (serial, effect) in effects {
            match effect {
                Effect::Copy(data) => self.runtime.copy_for_control(data),
                Effect::Paste => match self.runtime.paste_for_control() {
                    Ok(reading) => self.read_paste(serial, reading),
                    Err(error) => log::debug(format_args!("a text control's paste: {error}")),
                },
                Effect::PrimarySelection(text) => self.offer_primary(text),
                Effect::Announce(text) => {
                    let words = self.tree.env().text(&text);
                    self.tree.say(words, Politeness::Polite);
                }
                Effect::Renamed(text) => self.renamed(serial, text),
            }
        }
    }

    /// Reads `reading` on the blocking pool for the widget whose serial
    /// is `serial`, and wakes the loop once it is read.
    fn read_paste(&mut self, serial: u64, reading: Reading) {
        let (answer, read) = mpsc::channel();
        let waker = self.event_loop.waker();
        let job = move || {
            // A window that closed meanwhile has no one to hear it.
            let _ = answer.send(clipboard::read_from(reading));
            waker.wake();
        };
        pool::pools().blocking.push(
            Priority::UserInitiated,
            BlockingKind::App,
            true,
            Box::new(job),
        );
        self.pastes.push(Paste { serial, read });
    }

    /// Hands each paste read since the last turn to the widget that asked,
    /// as its text.
    pub(super) fn deliver_pastes(&mut self) {
        if self.pastes.is_empty() {
            return;
        }
        let mut sent = Vec::new();
        for paste in mem::take(&mut self.pastes) {
            let text = match paste.read.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.pastes.push(paste);
                    continue;
                }
                // The pool drops a job only when the app ends.
                Err(TryRecvError::Disconnected) => continue,
                Ok(Err(error)) => {
                    log::info(format_args!("the clipboard's text could not be read: {error}"));
                    continue;
                }
                Ok(Ok(data)) => match data.as_text() {
                    Some(text) => text.to_owned(),
                    None => continue,
                },
            };
            self.lay_out();
            sent.extend(self.tree.deliver_to_serial(paste.serial, &Event::Pasted(text)).sent);
        }
        self.send(&sent);
        self.carry_out_effects();
    }

    /// How many pastes are still being read.
    pub(super) fn pastes_left(&self) -> usize {
        self.pastes.len()
    }

    /// Offers `text` as the primary selection, or takes the window's offer
    /// back with none, when windowd offers a primary selection.
    fn offer_primary(&mut self, text: Option<String>) {
        let Some(port) = self.platform.primary_selection() else { return };
        let Some(text) = text else {
            port.clear();
            return;
        };
        if let Err(error) = port.set(ClipboardData::text(text).offer()) {
            log::info(format_args!("the primary selection could not be set: {error}"));
        }
    }

    /// Pastes the primary selection into the focused text control, if the
    /// middle press that went to `chain` went to it and windowd offers a
    /// primary selection. The text goes in where the press landed.
    ///
    /// An effect that takes back the control's selection before the paste
    /// is read is dropped: the offer stays until another selection replaces
    /// it, as X11 keeps one, so the window can still serve the paste.
    pub(super) fn paste_primary(&mut self, chain: &[Vec<usize>]) {
        let Some(port) = self.platform.primary_selection() else { return };
        let Some(focus) = self.tree.focus() else { return };
        if !chain.iter().any(|path| path.as_slice() == focus)
            || self.tree.focused_text_input().is_none()
        {
            return;
        }
        let Some(serial) = self.tree.focused_serial() else { return };
        let effects = self.tree.take_effects();
        let kept = effects
            .into_iter()
            .filter(|(_, effect)| !matches!(effect, Effect::PrimarySelection(None)))
            .collect();
        self.carry_out(kept);
        match clipboard::ask(&*port, &[DataKind::Text]) {
            Ok(reading) => self.read_paste(serial, reading),
            Err(error) => log::debug(format_args!("the primary selection's paste: {error}")),
        }
    }
}
