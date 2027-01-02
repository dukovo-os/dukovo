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
//! on a text control reads the primary selection the same way, and a field
//! that shows a file has it looked at there.

use std::mem;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use dukui_platform::Platform;
use dukui_platform::capture::{Link, Reason};

use super::{Common, WindowHost};
use crate::Priority;
use crate::access::{Action, Politeness};
use crate::clipboard::{self, ClipboardData, DataKind, PasteError, Reading};
use crate::controls::file::Found;
use crate::file::FileRef;
use crate::inspector::record::SystemValue;
use crate::key::ElementKey;
use crate::log;
use crate::pool::{self, BlockingKind};
use crate::text::Text;
use crate::widget::{Effect, Event};
use crate::window_tree::focus::Step;

/// A paste being read, for the widget it goes back to.
#[derive(Debug)]
pub(super) struct Paste {
    /// The serial of the widget that asked.
    serial: u64,
    /// Where the blocking pool hands back what it read.
    read: Receiver<Result<ClipboardData, PasteError>>,
}

/// A file being looked at, for the widget that shows it.
#[derive(Debug)]
pub(super) struct Look {
    serial: u64,
    file: FileRef,
    found: Receiver<Found>,
}

/// A page stack that showed another page (`Effect::FocusPage`).
pub(super) struct PageShown {
    stack: u64,
    back: Option<ElementKey>,
    content: usize,
    title: Option<Text>,
}

/// A color from the screen that a widget waits for. Whoever drops it takes
/// the question back.
pub(super) struct ColorAsk {
    /// The number the window server was asked with.
    number: u32,
    /// The widget's serial.
    serial: u64,
    link: Arc<dyn Link>,
}

impl Drop for ColorAsk {
    fn drop(&mut self) {
        self.link.stop();
    }
}

impl WindowHost {
    /// Carries out what the widgets' events asked since this was last
    /// called, in order.
    pub(super) fn carry_out_effects<P: Platform>(&mut self, app: &mut Common<P>) {
        let effects = self.tree.take_effects();
        self.carry_out(app, effects);
    }

    /// Carries out `effects`, each with the serial of the widget that
    /// asked, in order.
    fn carry_out<P: Platform>(&mut self, app: &mut Common<P>, effects: Vec<(u64, Effect)>) {
        for (serial, effect) in effects {
            match effect {
                Effect::Copy(data) => app.runtime.copy_for_control(data),
                Effect::OpenUrl(url) => app.runtime.open_for_control(url),
                Effect::Paste => match app.runtime.paste_for_control() {
                    Ok(reading) => self.read_paste(app, serial, reading),
                    Err(error) => log::debug(format_args!("a text control's paste: {error}")),
                },
                // Nothing of a private window is kept.
                Effect::ColorUsed(color) if !self.hints.private => {
                    app.shared.used_colors.remember(color, app.runtime.store());
                }
                Effect::ColorUsed(_) => {}
                Effect::PickColor(what) => self.ask_color(app, serial, &what),
                Effect::Choose(ask) => {
                    app.runtime.choose_for_control(self.root, serial, ask);
                    self.show_view(app);
                }
                Effect::LookAt(file) => self.look_at(app, serial, file),
                Effect::PrimarySelection(text) => Self::offer_primary(app, text),
                Effect::Announce(text, politeness) => {
                    let words = self.tree.env().text(&text);
                    self.tree.say(words, politeness);
                }
                Effect::DraftEnded(end) => self.draft_ended(app, serial, end),
                Effect::DraftChanged(text) => self.draft_changed(app, serial, &text),
                Effect::Confirmed(yes) => self.answer_confirm(app, yes),
                Effect::BarPressed => self.press_bar(app),
                Effect::BarClosed => self.close_bar(app),
                Effect::NoticeAnswered(answer) => self.answer_notice(app, answer),
                Effect::Standard(standard) => self.surfaces.chosen = Some(standard),
                Effect::Details(path) => self.details_chosen = Some(path),
                Effect::OwnDetails => self.details_chosen = self.tree.path_of_serial(serial),
                Effect::FocusSelf => {
                    if let Some(path) = self.tree.path_of_serial(serial) {
                        self.tree.set_focus(Some(path));
                    }
                }
                Effect::FocusChild(index) => {
                    if let Some(mut path) = self.tree.path_of_serial(serial) {
                        path.push(index);
                        self.tree.set_focus(Some(path));
                        self.tree.note_led();
                    }
                }
                Effect::FocusSibling(index) => {
                    if let Some(mut path) = self.tree.path_of_serial(serial)
                        && path.pop().is_some()
                    {
                        path.push(index);
                        self.tree.set_focus(Some(path));
                        self.tree.note_led();
                    }
                }
                Effect::FocusPage { back, content, title } => {
                    self.pages_due.push(PageShown { stack: serial, back, content, title });
                }
                Effect::ActivateChild(index) => {
                    self.act_within(app, serial, &[index], Action::Default);
                }
                Effect::FoldRow(within, open) => {
                    let action = if open { Action::Expand } else { Action::Collapse };
                    self.act_within(app, serial, &within, action);
                }
                Effect::StepBar(by) => {
                    if let Some(path) = self.tree.path_of_serial(serial) {
                        self.step_bar(app, &path, by);
                    }
                }
                Effect::Retry(source) => app.shared.pictures.retry(&source),
                Effect::Title(act) => self.act_on_frame(app, serial, act),
                Effect::ViewDue => app.runtime.rebuild_every_view(SystemValue::Room),
                Effect::KeyBack(key) => self.key_back(app, serial, &key),
                Effect::LeaveFocus { backward } => {
                    if self.tree.focused_serial() == Some(serial) {
                        let step = if backward { Step::Previous } else { Step::Next };
                        self.tree.move_focus(step);
                        self.tree.show_ring(true);
                    }
                }
                Effect::SendAs(origin, act) => self.send_as(app, serial, origin, &act),
                Effect::OpenMenu(at) => self.open_menu_at(app, serial, at),
                Effect::BeginDrag(drag) => self.begin_drag(app, serial, drag),
                Effect::DragAsksAgain => self.drag_asks_again(app),
                Effect::PageCalls(call) => self.page_calls(app, serial, call),
            }
        }
    }

    /// Has the widget at `within`, under the one whose serial is `serial`,
    /// take `action`, as if the reader asked it there.
    fn act_within<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        within: &[usize],
        action: Action,
    ) {
        let Some(mut path) = self.tree.path_of_serial(serial) else { return };
        path.extend(within);
        let done = self.tree.deliver(&[path], &Event::Action(action));
        self.send(app, &done.sent);
        self.carry_out_effects(app);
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
            // A flow's page with nothing to fill in takes its main button,
            // so that Enter goes on and never back.
            .or_else(|| self.tree.flow_main(&page))
            .or_else(|| self.tree.stop_within(&page));
        if let Some(target) = target {
            self.tree.set_focus(Some(target));
        }
        self.tree.focus().is_some_and(|focus| focus.starts_with(&page))
    }

    /// Reads `reading` on the blocking pool for the widget whose serial
    /// is `serial`, and wakes the loop once it is read.
    fn read_paste<P: Platform>(&mut self, app: &mut Common<P>, serial: u64, reading: Reading) {
        let (answer, read) = mpsc::channel();
        let waker = app.event_loop.waker();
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
    pub(super) fn deliver_pastes<P: Platform>(&mut self, app: &mut Common<P>) {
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
            self.lay_out(app);
            sent.extend(self.tree.deliver_to_serial(paste.serial, &Event::Pasted(text)).sent);
        }
        self.send(app, &sent);
        self.carry_out_effects(app);
    }

    /// Has the person point at a color of the screen for the widget with the
    /// `serial`, which wants it for `what`. The person points for one widget
    /// of a window at a time: the last that asked.
    fn ask_color<P: Platform>(&mut self, app: &mut Common<P>, serial: u64, what: &Text) {
        self.color_asked = None;
        let number = app.runtime.capture_number();
        let what = self.tree.env().text(what);
        match app.platform.pick_color(number, self.id, &what) {
            Ok(link) => self.color_asked = Some(ColorAsk { number, serial, link }),
            Err(error) => log::info(format_args!("nobody can be asked for a color: {error}")),
        }
    }

    /// Gives the color the person pointed at to the widget that asked for it
    /// with `number`. Where there is none the widget keeps its own.
    pub(super) fn color_told<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        number: u32,
        color: Result<[u8; 3], Reason>,
    ) {
        let Some(ask) = self.color_asked.take_if(|ask| ask.number == number) else { return };
        let [red, green, blue] = match color {
            Ok(color) => color,
            Err(Reason::Canceled) => return,
            Err(why) => {
                return log::info(format_args!("no color came from the screen: {why:?}"));
            }
        };
        let color = crate::style::Color::rgb8(red, green, blue);
        let picked = crate::controls::color::picked(color);
        let dispatched = self.tree.deliver_to_serial(ask.serial, &picked);
        self.send(app, &dispatched.sent);
        self.carry_out_effects(app);
    }

    /// Looks at `file` on the blocking pool, as its disk may be slow or gone,
    /// for the widget with the `serial`.
    fn look_at<P: Platform>(&mut self, app: &mut Common<P>, serial: u64, file: FileRef) {
        let (answer, found) = mpsc::channel();
        let (waker, looked_at) = (app.event_loop.waker(), file.clone());
        let job = move || {
            // A window that closed meanwhile has no one to hear it.
            let _ = answer.send(Found::of(&looked_at));
            waker.wake();
        };
        pool::pools().blocking.push(
            Priority::UserInitiated,
            BlockingKind::App,
            false,
            Box::new(job),
        );
        self.looks.push(Look { serial, file, found });
    }

    /// Tells each widget what was found of its file since the last turn.
    pub(super) fn deliver_looks<P: Platform>(&mut self, app: &mut Common<P>) {
        let mut sent = Vec::new();
        for look in mem::take(&mut self.looks) {
            match look.found.try_recv() {
                Err(TryRecvError::Empty) => self.looks.push(look),
                // The pool drops a job only when the app ends.
                Err(TryRecvError::Disconnected) => {}
                Ok(found) => {
                    // The disk may answer before the widget was ever laid out.
                    self.lay_out(app);
                    let event = crate::controls::file::looked(look.file, found);
                    sent.extend(self.tree.deliver_to_serial(look.serial, &event).sent);
                }
            }
        }
        self.send(app, &sent);
        self.carry_out_effects(app);
    }

    /// Hands each control the file that the person chose for it.
    pub(super) fn deliver_chosen<P: Platform>(&mut self, app: &mut Common<P>) {
        for (serial, file) in app.runtime.take_chosen(self.root) {
            let event = crate::controls::file::chosen(file);
            let dispatched = self.tree.deliver_to_serial(serial, &event);
            self.send(app, &dispatched.sent);
            self.carry_out_effects(app);
        }
    }

    /// How many files are still being looked at.
    pub(super) fn looks_left(&self) -> usize {
        self.looks.len()
    }

    /// How many pastes are still being read.
    pub(super) fn pastes_left(&self) -> usize {
        self.pastes.len()
    }

    /// Offers `text` as the primary selection, or takes the window's offer
    /// back with none, when windowd offers a primary selection.
    fn offer_primary<P: Platform>(app: &mut Common<P>, text: Option<String>) {
        let Some(port) = app.platform.primary_selection() else { return };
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
    pub(super) fn paste_primary<P: Platform>(&mut self, app: &mut Common<P>, chain: &[Vec<usize>]) {
        let Some(port) = app.platform.primary_selection() else { return };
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
        self.carry_out(app, kept);
        match clipboard::ask(&*port, &[DataKind::Text], None) {
            Ok(reading) => self.read_paste(app, serial, reading),
            Err(error) => log::debug(format_args!("the primary selection's paste: {error}")),
        }
    }
}
