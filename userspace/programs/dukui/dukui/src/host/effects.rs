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
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use dukui_platform::Platform;

use super::WindowHost;
use crate::Priority;
use crate::access::{Action, Politeness};
use crate::clipboard::{self, ClipboardData, DataKind, PasteError, Reading};
use crate::key::ElementKey;
use crate::log;
use crate::pool::{self, BlockingKind};
use crate::text::Text;
use crate::widget::{Effect, Event};

/// A paste being read, for the widget it goes back to.
#[derive(Debug)]
pub(super) struct Paste {
    /// The serial of the widget that asked.
    serial: u64,
    /// Where the blocking pool hands back what it read.
    read: Receiver<Result<ClipboardData, PasteError>>,
}

/// A page stack that showed another page (`Effect::FocusPage`).
pub(super) struct PageShown {
    stack: u64,
    back: Option<ElementKey>,
    content: usize,
    title: Option<Text>,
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
                Effect::Announce(text, politeness) => {
                    let words = self.tree.env().text(&text);
                    self.tree.say(words, politeness);
                }
                Effect::Renamed(text) => self.renamed(serial, text),
                Effect::Confirmed(yes) => self.answer_confirm(yes),
                Effect::BarPressed => self.press_bar(),
                Effect::Standard(standard) => self.surfaces.chosen = Some(standard),
                Effect::Details(path) => self.details_chosen = Some(path),
                Effect::FocusChild(index) => {
                    if let Some(mut path) = self.tree.path_of_serial(serial) {
                        path.push(index);
                        self.tree.set_focus(Some(path));
                        self.tree.show_ring(true);
                    }
                }
                Effect::FocusSibling(index) => {
                    if let Some(mut path) = self.tree.path_of_serial(serial)
                        && path.pop().is_some()
                    {
                        path.push(index);
                        self.tree.set_focus(Some(path));
                        self.tree.show_ring(true);
                    }
                }
                Effect::FocusPage { back, content, title } => {
                    self.pages_due.push(PageShown { stack: serial, back, content, title });
                }
                Effect::ActivateChild(index) => {
                    if let Some(mut path) = self.tree.path_of_serial(serial) {
                        path.push(index);
                        let done = self.tree.deliver(&[path], &Event::Action(Action::Default));
                        self.send(&done.sent);
                        self.carry_out_effects();
                    }
                }
                Effect::StepBar(by) => {
                    if let Some(path) = self.tree.path_of_serial(serial) {
                        self.step_bar(&path, by);
                    }
                }
                Effect::Retry(source) => self.shared.pictures.retry(&source),
                Effect::ViewDue => self.runtime.rebuild_every_view(),
            }
        }
    }

    /// Moves the focus into the pages the stacks that showed another page
    /// show, after the layout that placed their controls; the screen reader
    /// hears the title of a page the focus did not land in.
    pub(super) fn focus_pages(&mut self) {
        for shown in std::mem::take(&mut self.pages_due) {
            if !self.focus_page(shown.stack, shown.back.as_ref(), shown.content)
                && let Some(title) = shown.title
            {
                let words = self.tree.env().text(&title);
                self.tree.say(words, Politeness::Polite);
            }
        }
    }

    /// Moves the focus into the page a stack, the widget whose serial is
    /// `stack`, now shows, when the focus was in the stack: back to the
    /// widget that had it in the page keyed `back` as that page left, or
    /// to the page's stop marked `.initial_focus()`, or to the first stop
    /// of its content, else of its header. A stack the focus is not in
    /// leaves it where it is. Returns whether the focus is in the page.
    fn focus_page(&mut self, stack: u64, back: Option<&ElementKey>, content: usize) -> bool {
        let Some(at) = self.tree.path_of_serial(stack) else { return false };
        if !self.tree.focus().is_some_and(|focus| focus.starts_with(&at)) {
            return false;
        }
        let held = back
            .and_then(|key| self.tree.stashed_focus(stack, key))
            .and_then(|serial| self.tree.path_of_serial(serial));
        let mut page = at;
        page.push(0);
        let mut body = page.clone();
        body.push(content);
        let target = held
            .or_else(|| self.tree.marked_within(&page))
            .or_else(|| self.tree.stop_within(&body))
            .or_else(|| self.tree.stop_within(&page));
        if let Some(target) = target {
            self.tree.set_focus(Some(target));
        }
        self.tree.focus().is_some_and(|focus| focus.starts_with(&page))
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

    /// Lays out again the widgets whose pictures arrived, and takes back
    /// the decoding queued for widgets that are gone.
    pub(super) fn deliver_pictures(&mut self) {
        let pictures = Rc::clone(&self.shared.pictures);
        for serial in pictures.arrived() {
            self.tree.relayout_serial(serial);
        }
        for serial in pictures.frames_due(self.tree.time()) {
            self.tree.repaint_serial(serial);
        }
        if pictures.pending() > 0 {
            pictures.withdraw_unless(|serial| self.tree.path_of_serial(serial).is_some());
        }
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
